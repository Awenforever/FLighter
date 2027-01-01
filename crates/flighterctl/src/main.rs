//! Command-line control and diagnostics for a running FLighter daemon.

mod probe;

use std::process::ExitCode;

use flighter_core::color::Rgb;
use flighter_core::config::Config;
use flighter_core::ipc::{IPC_PROTOCOL_VERSION, Request, Response, StateSnapshot};
use flighter_core::model::Mode;
use flighter_win::ipc::PipeClient;

fn usage_text() -> String {
    format!(
        "flighterctl {}\n\nUSAGE:\n    flighterctl state [--json]\n    flighterctl config\n    flighterctl apply-config <file.json>\n    flighterctl mode <screen|audio|static|off>\n    flighterctl power <on|off>\n    flighterctl brightness <0-100>\n    flighterctl color <#RRGGBB>\n    flighterctl doctor          (read-only local diagnostics, no daemon needed)\n    flighterctl probe <info|off|brightness|static|sync-once|stream|sections|listen> --allow-hardware [options]\n                                (exclusive real HID probe: low brightness, bounded, auto-off; see probe --help)\n    flighterctl autostart <on|off>  (per-user HKCU Run logon entry for the sibling flighter-daemon.exe)",
        env!("CARGO_PKG_VERSION")
    )
}

fn usage() -> ! {
    eprintln!("{}", usage_text());
    std::process::exit(2);
}

fn print_state(state: &StateSnapshot, json: bool) {
    if json {
        match serde_json::to_string_pretty(state) {
            Ok(text) => println!("{text}"),
            Err(error) => eprintln!("failed to serialize state: {error}"),
        }
        return;
    }
    println!(
        "FLighter {} (protocol {}, revision {})",
        state.app_version, state.protocol, state.revision
    );
    let device = if state.device.connected {
        format!(
            "{} {} fw {} ({} LEDs{})",
            state.device.label,
            state.device.model,
            state.device.firmware,
            state.device.led_count,
            if state.device.mock { ", mock" } else { "" }
        )
    } else {
        "disconnected".to_string()
    };
    println!("device: {device}");
    println!(
        "desired: power={} mode={:?} brightness={} requested={:?}",
        state.config.power,
        state.config.mode,
        state.config.brightness,
        state.runtime.requested_mode
    );
    println!(
        "actual: power={} mode={:?} fps={:.1} frames={} dropped={}",
        state.runtime.actual_power,
        state.runtime.actual_mode,
        state.runtime.stream_fps,
        state.runtime.frames_sent,
        state.runtime.dropped_frames
    );
    println!(
        "capture: active={} backend={:?}",
        state.runtime.capture_active, state.runtime.capture_backend
    );
    println!(
        "audio: active={} device={:?} no_signal={}",
        state.runtime.audio_active, state.runtime.audio_device, state.runtime.audio_no_signal
    );
    println!(
        "lifecycle: locked={} suspended={} autostart_enabled={} active_schedule={:?} next_schedule_minutes={:?}",
        state.runtime.locked,
        state.runtime.suspended,
        state.autostart_enabled,
        state.runtime.active_schedule_rule,
        state.runtime.schedule_next_minutes
    );
    if let Some(notice) = state.config_notice.as_deref() {
        println!("notice: {notice}");
    }
    if let Some(error) = state.runtime.last_error.as_deref() {
        println!("last_error: {error}");
    }
    if !state.live_leds.is_empty() {
        let preview: Vec<String> = state
            .live_leds
            .iter()
            .step_by((state.live_leds.len() / 8).max(1))
            .map(|color| color.to_hex())
            .collect();
        println!(
            "live_leds: {} [{}]",
            state.live_leds.len(),
            preview.join(" ")
        );
    }
    println!(
        "displays: {}  audio_devices: {}",
        state.displays.len(),
        state.audio_devices.len()
    );
}

fn send(client: &PipeClient, request: Request) -> Result<StateSnapshot, String> {
    match client
        .request(&request)
        .map_err(|error| error.to_string())?
    {
        Response::State { state, notice } => {
            if let Some(notice) = notice {
                eprintln!("notice: {notice}");
            }
            Ok(*state)
        }
        Response::Error { message } => Err(message),
    }
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let Some(command) = args.first().map(String::as_str) else {
        usage();
    };
    match command {
        "--help" | "-h" | "help" => {
            println!("{}", usage_text());
            return ExitCode::SUCCESS;
        }
        "--version" | "-V" => {
            println!("flighterctl {}", env!("CARGO_PKG_VERSION"));
            return ExitCode::SUCCESS;
        }
        _ => {}
    }
    if command == "autostart" {
        let Some(value) = args.get(1).map(String::as_str) else {
            usage();
        };
        let enabled = match value {
            "on" => true,
            "off" => false,
            _ => usage(),
        };
        let daemon = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|dir| dir.join("flighter-daemon.exe")));
        let Some(daemon) = daemon else {
            eprintln!("cannot locate sibling flighter-daemon.exe");
            return ExitCode::from(1);
        };
        return match flighter_win::autostart::set_enabled(enabled, &daemon) {
            Ok(()) => {
                match flighter_win::autostart::is_enabled() {
                    Ok(actual) => println!("autostart on={enabled} actual={actual}"),
                    Err(error) => println!("autostart on={enabled} (query failed: {error})"),
                }
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::from(1)
            }
        };
    }
    if command == "probe" {
        return match probe::run(&args[1..]) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("error: {error}");
                ExitCode::from(1)
            }
        };
    }
    if command == "doctor" {
        // Read-only local check: no daemon required, nothing is opened or changed.
        let competing = flighter_win::conflict::detect_competing_processes();
        if competing.is_empty() {
            println!("doctor: no known competing lighting application is running");
        } else {
            println!(
                "doctor: competing lighting application(s) running: {}",
                competing.join(", ")
            );
            println!(
                "        live connection will refuse until these exit; FLighter never stops them for you"
            );
        }
        return ExitCode::SUCCESS;
    }
    let client = match PipeClient::connect() {
        Ok(client) => client,
        Err(error) => {
            eprintln!("cannot reach FLighter daemon: {error}");
            return ExitCode::from(1);
        }
    };
    let result: Result<(), String> = match command {
        "state" => send(&client, Request::GetState).map(|state| {
            print_state(&state, args.iter().any(|arg| arg == "--json"));
        }),
        "config" => send(&client, Request::GetState).and_then(|state| {
            serde_json::to_string_pretty(&state.config)
                .map(|text| println!("{text}"))
                .map_err(|error| error.to_string())
        }),
        "apply-config" => {
            let Some(path) = args.get(1) else {
                usage();
            };
            std::fs::read_to_string(path)
                .map_err(|error| format!("read {path}: {error}"))
                .and_then(|text| Config::from_json(&text).map_err(|error| error.to_string()))
                .and_then(|config| {
                    send(&client, Request::UpdateConfig { config }).map(|state| {
                        print_state(&state, false);
                    })
                })
        }
        "mode" => {
            let Some(value) = args.get(1) else {
                usage();
            };
            let mode = match value.as_str() {
                "screen" => Ok(Mode::Screen),
                "audio" => Ok(Mode::Audio),
                "static" => Ok(Mode::Static),
                "off" => Ok(Mode::Off),
                other => Err(format!("unknown mode: {other}")),
            };
            mode.and_then(|mode| {
                send(&client, Request::SetMode { mode }).map(|state| {
                    print_state(&state, false);
                })
            })
        }
        "power" => {
            let Some(value) = args.get(1) else {
                usage();
            };
            match value.as_str() {
                "on" | "off" => {
                    send(&client, Request::SetPower { on: value == "on" }).map(|state| {
                        print_state(&state, false);
                    })
                }
                other => Err(format!("unknown power value: {other}")),
            }
        }
        "brightness" => {
            let Some(value) = args.get(1) else {
                usage();
            };
            value
                .parse::<u8>()
                .map_err(|error| format!("invalid brightness: {error}"))
                .and_then(|brightness| {
                    send(&client, Request::SetBrightness { brightness }).map(|state| {
                        print_state(&state, false);
                    })
                })
        }
        "color" => {
            let Some(value) = args.get(1) else {
                usage();
            };
            Rgb::from_hex(value)
                .map_err(|error| format!("invalid color: {error}"))
                .and_then(|color| {
                    send(&client, Request::SetStaticColor { color }).map(|state| {
                        print_state(&state, false);
                    })
                })
        }
        "hello" => send(
            &client,
            Request::Hello {
                protocol: IPC_PROTOCOL_VERSION,
            },
        )
        .map(|state| print_state(&state, false)),
        _ => usage(),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("error: {error}");
            ExitCode::from(1)
        }
    }
}
