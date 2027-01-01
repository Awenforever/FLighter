#![windows_subsystem = "windows"]

//! FLighter background daemon.

mod engine;

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread;
use std::time::Duration;

use crossbeam_channel::bounded;
use engine::{Engine, EngineEvent};
use flighter_win::ipc::{PipeError, PipeServer, acquire_single_instance};

fn usage() -> ! {
    eprintln!(
        "FLighter daemon {}\n\nUSAGE:\n    flighter-daemon [--mock-device] [--data-dir <PATH>] [--background]\n\nOPTIONS:\n    --mock-device      Use the in-memory mock light instead of HID (never touches hardware)\n    --data-dir <PATH>  Override the config directory\n    --background       Accepted for autostart registration compatibility\n    --version          Print version\n    --help             Show this help",
        env!("CARGO_PKG_VERSION")
    );
    std::process::exit(0);
}

fn main() {
    let mut mock_device = false;
    let mut data_dir: Option<PathBuf> = None;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--mock-device" | "--mock" => mock_device = true,
            "--data-dir" => {
                let Some(value) = args.next() else {
                    eprintln!("--data-dir requires a path");
                    std::process::exit(2);
                };
                data_dir = Some(PathBuf::from(value));
            }
            "--background" => {}
            "--version" => {
                println!("{}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--help" | "-h" => usage(),
            other => {
                eprintln!("unknown argument: {other}");
                usage();
            }
        }
    }

    let _instance = match acquire_single_instance() {
        Ok(Some(guard)) => guard,
        Ok(None) => {
            eprintln!("FLighter daemon is already running");
            std::process::exit(0);
        }
        Err(error) => {
            eprintln!("failed to acquire single-instance lock: {error}");
            std::process::exit(1);
        }
    };

    let (tx, rx) = bounded::<EngineEvent>(64);

    // IPC accept loop. One client is served at a time; each request is sent to
    // the engine thread and its reply written back before the next read.
    let ipc_tx = tx.clone();
    let _ipc_thread = thread::Builder::new()
        .name("flighter-ipc".into())
        .spawn(move || {
            let server = match PipeServer::bind() {
                Ok(server) => server,
                Err(error) => {
                    eprintln!("failed to bind IPC pipe: {error}");
                    return;
                }
            };
            loop {
                if let Err(error) = server.wait_for_client() {
                    eprintln!("IPC accept failed: {error}");
                    break;
                }
                loop {
                    let request = match server.read_request() {
                        Ok(request) => request,
                        Err(PipeError::Disconnected) => break,
                        Err(error) => {
                            eprintln!("IPC read failed: {error}");
                            break;
                        }
                    };
                    let (reply_tx, reply_rx) = bounded(1);
                    if ipc_tx
                        .send(EngineEvent::Command {
                            request,
                            reply: reply_tx,
                        })
                        .is_err()
                    {
                        break;
                    }
                    let Ok(response) = reply_rx.recv() else {
                        break;
                    };
                    if let Err(error) = server.write_response(&response) {
                        eprintln!("IPC write failed: {error}");
                        break;
                    }
                }
                server.disconnect();
            }
        })
        .expect("spawn IPC thread");

    // One tick per second for schedules and reconnect checks.
    let timer_tx = tx.clone();
    let timer_stop = Arc::new(AtomicBool::new(false));
    let timer_stop_thread = Arc::clone(&timer_stop);
    let _timer_thread = thread::Builder::new()
        .name("flighter-timer".into())
        .spawn(move || {
            while !timer_stop_thread.load(Ordering::Relaxed) {
                thread::sleep(Duration::from_secs(1));
                if timer_tx.send(EngineEvent::Timer).is_err() {
                    break;
                }
            }
        })
        .expect("spawn timer thread");

    // Tray icon, session lock/unlock and suspend/resume notifications.
    let platform_tx = tx.clone();
    let _platform_thread = match flighter_win::platform::spawn_platform_worker(move |event| {
        let _ = platform_tx.send(EngineEvent::Platform(event));
    }) {
        Ok(handle) => Some(handle),
        Err(error) => {
            eprintln!("tray/platform worker unavailable: {error}");
            None
        }
    };

    eprintln!(
        "FLighter daemon {} starting ({})",
        env!("CARGO_PKG_VERSION"),
        if mock_device {
            "mock device"
        } else {
            "hardware device"
        }
    );
    match Engine::new(tx, mock_device, data_dir) {
        Ok(engine) => engine.run(rx),
        Err(error) => {
            eprintln!("engine initialization failed: {error}");
            std::process::exit(1);
        }
    }
    timer_stop.store(true, Ordering::Relaxed);
}
