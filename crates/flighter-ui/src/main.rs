#![windows_subsystem = "windows"]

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

use bridge::{UiState, UpdateController};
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
fn poll_once(weak: &Weak<MainWindow>, updates: &UpdateController) {
    let Some(ui) = weak.upgrade() else { return };
    let Some(client) = connect_retry(12, 25) else {
        bridge::set_disconnected(&ui);
        updates.publish(&ui);
        return;
    };
    match fetch_state(&client, Request::GetState) {
        Some(state) => {
            let auto_check = state.snapshot.config.update.auto_check;
            bridge::apply_state(&ui, &state);
            updates.auto_check(auto_check);
        }
        None => bridge::set_disconnected(&ui),
    }
    updates.publish(&ui);
}

/// A normal launch of flighter-ui.exe (Start menu, desktop shortcut, or the
/// installer's post-install checkbox) starts the sibling background daemon
/// when the single-instance pipe is not available yet. An already running
/// daemon is left alone; the poll loop then picks up its state.
fn ensure_daemon_started() -> bool {
    let Ok(exe) = std::env::current_exe() else {
        return false;
    };
    let Some(dir) = exe.parent() else {
        return false;
    };
    let daemon = dir.join("flighter-daemon.exe");
    if !daemon.is_file() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        match std::process::Command::new(&daemon)
            .arg("--background")
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
        {
            Ok(_) => true,
            Err(error) => {
                eprintln!("FLighter UI: could not start flighter-daemon: {error}");
                false
            }
        }
    }
    #[cfg(not(windows))]
    {
        false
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
    bridge::apply_theme_for(&window, flighter_core::config::UiTheme::System);
    window.set_uninstall_available(flighter_win::update::installed_uninstaller().is_some());
    let updates = UpdateController::new();
    bridge::wire_callbacks(&window, send_and_apply, &updates);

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
            if ensure_daemon_started() {
                eprintln!(
                    "FLighter daemon was not running; started flighter-daemon in the background"
                );
            } else {
                eprintln!("FLighter daemon is not running and could not be started");
            }
        }
    }

    // Poll at 8 Hz on the UI thread so polling and command callbacks never
    // contend for the daemon's single-client pipe.
    let poll_timer = Timer::default();
    let weak = window.as_weak();
    let updates_poll = updates.clone();
    poll_timer.start(TimerMode::Repeated, Duration::from_millis(125), move || {
        poll_once(&weak, &updates_poll);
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

#[cfg(test)]
mod tests {
    /// Extract every `@tr("...")` message id from the Slint source, unescaping
    /// backslash escapes the same way the .po file stores them.
    fn slint_msgids(source: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = source;
        while let Some(start) = rest.find("@tr(\"") {
            let mut chars = rest[start + 5..].chars();
            let mut raw = String::new();
            let mut escaped = false;
            for ch in chars.by_ref() {
                if escaped {
                    raw.push('\\');
                    raw.push(ch);
                    escaped = false;
                } else if ch == '\\' {
                    escaped = true;
                } else if ch == '"' {
                    break;
                } else {
                    raw.push(ch);
                }
            }
            out.push(raw);
            rest = &rest[start + 5..];
        }
        out
    }

    fn unescape(value: &str) -> String {
        let mut out = String::new();
        let mut chars = value.chars();
        while let Some(ch) = chars.next() {
            if ch == '\\' {
                if let Some(next) = chars.next() {
                    out.push(next);
                }
            } else {
                out.push(ch);
            }
        }
        out
    }

    fn po_pairs(po: &str) -> Vec<(String, String)> {
        let mut pairs = Vec::new();
        let mut current: Option<String> = None;
        for line in po.lines() {
            let line = line.trim();
            if let Some(rest) = line.strip_prefix("msgid \"") {
                if let Some(value) = rest.strip_suffix('"') {
                    current = if value.is_empty() {
                        None
                    } else {
                        Some(unescape(value))
                    };
                }
            } else if let Some(rest) = line.strip_prefix("msgstr \"")
                && let Some(value) = rest.strip_suffix('"')
                && let Some(id) = current.take()
            {
                pairs.push((id, unescape(value)));
            }
        }
        pairs
    }

    fn placeholders(text: &str) -> Vec<String> {
        let mut out = Vec::new();
        let mut rest = text;
        while let Some(start) = rest.find('{') {
            let after = &rest[start + 1..];
            if let Some(end) = after.find('}') {
                out.push(after[..end].to_string());
                rest = &after[end + 1..];
            } else {
                break;
            }
        }
        out.sort();
        out
    }

    #[test]
    fn every_slint_tr_message_has_an_english_translation() {
        let slint = include_str!("../ui/app.slint");
        let po = include_str!("../translations/en_US/LC_MESSAGES/flighter-ui.po");
        let msgids = slint_msgids(slint);
        assert!(!msgids.is_empty(), "no @tr strings found in app.slint");
        let pairs = po_pairs(po);
        assert!(
            !pairs.is_empty(),
            "no translations parsed from the en_US catalog"
        );
        let mut missing = Vec::new();
        let mut bad_placeholders = Vec::new();
        for id in &msgids {
            match pairs.iter().find(|(source, _)| source == id) {
                Some((_, translated)) => {
                    if placeholders(id) != placeholders(translated) {
                        bad_placeholders.push(format!("{id} -> {translated}"));
                    }
                }
                None => missing.push(id.clone()),
            }
        }
        missing.sort();
        missing.dedup();
        assert!(
            missing.is_empty(),
            "@tr messages without en_US translations: {missing:?}"
        );
        assert!(
            bad_placeholders.is_empty(),
            "English translations changed the format placeholders: {bad_placeholders:?}"
        );
    }
}
