//! FLighter native UI process. It is stateless: it polls the daemon over the
//! current-user-only named pipe, sends explicit commands, and renders the
//! returned snapshot. Closing this window ends only this process; the tray and
//! lighting engine stay in the daemon.
//!
//! All pipe traffic (polling and commands) runs on the Slint event-loop
//! thread through a single short-lived connection at a time. The daemon's pipe
//! server accepts one client at a time, so a background polling thread would
//! race with command callbacks for the pipe and silently drop user actions.

mod bridge;
mod i18n;

use std::time::Duration;

use bridge::UiState;
use flighter_core::ipc::{IPC_PROTOCOL_VERSION, Request, Response};
use flighter_core::model::Mode;
use flighter_win::ipc::PipeClient;
use slint::{ComponentHandle, Model, Timer, TimerMode, Weak};

slint::include_modules!();

fn connect() -> Option<PipeClient> {
    connect_retry(8, 150)
}

/// Connect with bounded retries. Between two short-lived clients the daemon
/// needs a moment to re-arm its single named-pipe instance; without retries a
/// command sent right after another request could be dropped as disconnected.
pub(crate) fn connect_retry(attempts: usize, delay_ms: u64) -> Option<PipeClient> {
    for _ in 0..attempts {
        if let Ok(client) = PipeClient::connect() {
            return Some(client);
        }
        std::thread::sleep(Duration::from_millis(delay_ms));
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
    let Some(client) = connect_retry(12, 25) else {
        bridge::set_disconnected(&ui);
        return;
    };
    if let Some(state) = fetch_state(&client, request) {
        bridge::apply_state(&ui, &state);
    }
}

/// One poll tick on the UI thread: read the latest snapshot and render it.
fn poll_once(weak: &Weak<MainWindow>) {
    let Some(ui) = weak.upgrade() else { return };
    let Some(client) = connect_retry(12, 25) else {
        bridge::set_disconnected(&ui);
        return;
    };
    match fetch_state(&client, Request::GetState) {
        Some(state) => bridge::apply_state(&ui, &state),
        None => bridge::set_disconnected(&ui),
    }
}

/// Read the configured UI language from the daemon; falls back to the system
/// language when the daemon is not reachable at startup.
fn configured_language() -> flighter_core::config::UiLanguage {
    if let Ok(client) = PipeClient::connect()
        && let Ok(Response::State { state, .. }) = client.request(&Request::GetState)
    {
        return state.config.ui.language;
    }
    flighter_core::config::UiLanguage::System
}

fn main() {
    let window = MainWindow::new().expect("create FLighter window");
    window.set_app_version(env!("CARGO_PKG_VERSION").into());
    i18n::apply(configured_language());
    bridge::wire_callbacks(&window, send_and_apply);

    let args: Vec<String> = std::env::args().skip(1).collect();
    // Optional entry points used by documentation screenshots and tests.
    if args.iter().any(|arg| arg == "--settings") {
        window.set_show_settings(true);
    }
    if let Some(index) = args.iter().position(|arg| arg == "--settings-tab")
        && let Some(tab) = args
            .get(index + 1)
            .and_then(|value| value.parse::<i32>().ok())
    {
        window.set_show_settings(true);
        window.set_settings_tab(tab.clamp(0, 6));
    }
    // Scripted UI self-test: drives the same Slint callbacks a pointer would.
    if args.iter().any(|arg| arg == "--selftest") {
        let step1 = window.as_weak();
        Timer::single_shot(Duration::from_millis(900), move || {
            if let Some(ui) = step1.upgrade() {
                ui.invoke_mode_selected(3);
                ui.invoke_brightness_changed(55.0);
                eprintln!(
                    "selftest step1: mode={} brightness={}",
                    ui.get_mode(),
                    ui.get_brightness()
                );
            }
        });
        let step2 = window.as_weak();
        Timer::single_shot(Duration::from_millis(2000), move || {
            if let Some(ui) = step2.upgrade() {
                ui.invoke_set_autostart(true);
                ui.invoke_schedule_add(1);
            }
        });
        let ui = window.as_weak();
        Timer::single_shot(Duration::from_millis(3600), move || {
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

    // Poll at 8 Hz on the UI thread so polling and command callbacks never
    // contend for the daemon's single-client pipe.
    let poll_timer = Timer::default();
    let weak = window.as_weak();
    poll_timer.start(TimerMode::Repeated, Duration::from_millis(125), move || {
        poll_once(&weak);
    });

    if let Err(error) = window.run() {
        eprintln!("FLighter UI failed: {error}");
    }
    poll_timer.stop();
}

fn mode_from_i32(index: i32) -> Mode {
    match index {
        1 => Mode::Screen,
        2 => Mode::Audio,
        3 => Mode::Static,
        _ => Mode::Off,
    }
}
