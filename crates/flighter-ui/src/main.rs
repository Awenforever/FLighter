//! FLighter native UI process. It is stateless: it polls the daemon over the
//! current-user-only named pipe, sends explicit commands, and renders the
//! returned snapshot. Closing this window ends only this process; the tray and
//! lighting engine stay in the daemon.

mod bridge;

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use bridge::UiState;
use flighter_core::ipc::{IPC_PROTOCOL_VERSION, Request, Response};
use flighter_core::model::Mode;
use flighter_win::ipc::PipeClient;
use slint::{ComponentHandle, Model, Weak};

slint::include_modules!();

fn connect() -> Option<PipeClient> {
    for _ in 0..8 {
        if let Ok(client) = PipeClient::connect() {
            return Some(client);
        }
        thread::sleep(Duration::from_millis(150));
    }
    None
}

fn fetch_state(client: &PipeClient, request: Request) -> Option<UiState> {
    match client.request(&request) {
        Ok(Response::State { state, notice }) => Some(UiState::from_snapshot(&state, notice)),
        Ok(Response::Error { message }) => {
            eprintln!("daemon rejected request: {message}");
            None
        }
        Err(error) => {
            eprintln!("IPC error: {error}");
            None
        }
    }
}

/// Send one command from the UI thread and render the fresh state. A failed
/// connection flips the UI to its offline presentation without crashing.
fn send_and_apply(weak: &Weak<MainWindow>, request: Request) {
    let Some(ui) = weak.upgrade() else { return };
    let Ok(client) = PipeClient::connect() else {
        bridge::set_disconnected(&ui);
        return;
    };
    if let Some(state) = fetch_state(&client, request) {
        bridge::apply_state(&ui, &state);
    }
}

fn main() {
    let window = MainWindow::new().expect("create FLighter window");
    bridge::wire_callbacks(&window, send_and_apply);
    let args: Vec<String> = std::env::args().skip(1).collect();
    // Optional entry point used by documentation screenshots and deep links.
    if args.iter().any(|arg| arg == "--settings") {
        window.set_show_settings(true);
    }
    // Scripted UI self-test: drives the same Slint callbacks a pointer would.
    if args.iter().any(|arg| arg == "--selftest") {
        let step1 = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(700), move || {
            if let Some(ui) = step1.upgrade() {
                ui.invoke_mode_selected(3);
                ui.invoke_brightness_changed(55.0);
            }
        });
        let step2 = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(1800), move || {
            if let Some(ui) = step2.upgrade() {
                ui.invoke_set_autostart(true);
                ui.invoke_schedule_add(1);
            }
        });
        let ui = window.as_weak();
        slint::Timer::single_shot(Duration::from_millis(3400), move || {
            if let Ok(client) = PipeClient::connect()
                && let Ok(Response::State { state, .. }) = client.request(&Request::GetState)
            {
                eprintln!(
                    "selftest daemon: mode={:?} power={} brightness={} autostart={} schedules={}",
                    state.config.mode,
                    state.config.power,
                    state.config.brightness,
                    state.autostart_enabled,
                    state.config.schedules.len()
                );
            }
            if let Some(ui) = ui.upgrade() {
                eprintln!(
                    "selftest ui: mode={} powered={} autostart={} schedules={}",
                    ui.get_mode(),
                    ui.get_power(),
                    ui.get_autostart(),
                    ui.get_schedules().row_count()
                );
            }
            let _ = slint::quit_event_loop();
        });
    }

    match connect() {
        Some(client) => match fetch_state(
            &client,
            Request::Hello {
                protocol: IPC_PROTOCOL_VERSION,
            },
        ) {
            Some(state) => bridge::apply_state(&window, &state),
            None => bridge::set_disconnected(&window),
        },
        None => {
            bridge::set_disconnected(&window);
            eprintln!("FLighter daemon is not running; start flighter-daemon first");
        }
    }

    // Poll at 8 Hz on a background thread; Slint updates happen on the UI thread.
    let weak = window.as_weak();
    let stop = Arc::new(AtomicBool::new(false));
    let stop_thread = Arc::clone(&stop);
    let _poller = thread::Builder::new()
        .name("flighter-ui-poll".into())
        .spawn(move || {
            while !stop_thread.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_millis(125));
                let Ok(client) = PipeClient::connect() else {
                    let _ = weak.upgrade_in_event_loop(|ui| bridge::set_disconnected(&ui));
                    continue;
                };
                match fetch_state(&client, Request::GetState) {
                    Some(state) => {
                        let _ = weak.upgrade_in_event_loop(move |ui| {
                            bridge::apply_state(&ui, &state);
                        });
                    }
                    None => {
                        let _ = weak.upgrade_in_event_loop(|ui| bridge::set_disconnected(&ui));
                    }
                }
            }
        })
        .expect("spawn UI poller");

    if let Err(error) = window.run() {
        eprintln!("FLighter UI failed: {error}");
    }
    stop.store(true, Ordering::Relaxed);
}

fn mode_from_i32(index: i32) -> Mode {
    match index {
        1 => Mode::Screen,
        2 => Mode::Audio,
        3 => Mode::Static,
        _ => Mode::Off,
    }
}
