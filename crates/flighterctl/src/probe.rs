//! Explicit, bounded hardware probe for the target LED controller.
//!
//! Every subcommand requires the literal `--allow-hardware` flag. The probe is
//! single-owner, refuses to run while a competing lighting application is
//! running, caps brightness at `PROBE_MAX_BRIGHTNESS`, caps hold/stream time,
//! and sends the off sequence before exiting.

use std::thread;
use std::time::{Duration, Instant};

use flighter_core::color::Rgb;
use flighter_core::protocol::{self, DeviceInfo, MessageIds};
use flighter_device::Transport;
use flighter_win::hid::WindowsHidTransport;

/// Hard brightness ceiling for every probe (percent).
pub const PROBE_MAX_BRIGHTNESS: u8 = 10;
/// Default probe brightness (percent).
pub const PROBE_DEFAULT_BRIGHTNESS: u8 = 5;
/// Maximum static hold duration in milliseconds.
pub const PROBE_MAX_HOLD_MS: u64 = 15_000;
/// Maximum stream duration in milliseconds.
pub const PROBE_MAX_STREAM_MS: u64 = 30_000;
/// Maximum stream frame rate while probing.
pub const PROBE_MAX_FPS: u32 = 60;
/// Maximum listen window in milliseconds.
pub const PROBE_MAX_LISTEN_MS: u64 = 10_000;

fn help() -> &'static str {
    "flighterctl probe <command> --allow-hardware [options]\n\n\
Commands (real HID; exclusive, low-brightness, bounded, auto-off):\n\
  info                                   readDeviceInfo and print raw response\n\
  off                                    send 0x97 x4 + black sections frame\n\
  brightness <0..10>                     set brightness only (probe cap 10)\n\
  static <#RRGGBB> [--brightness N] [--hold-ms N]\n\
                                         set low brightness, static colour, hold, off\n\
  stream <rb-rgb|sc-rgb|sc-sections> [--brightness N] [--seconds N] [--fps N] [--handshake none|0d]\n\
                                         cycle red/green/blue stream frames, then off\n\
  sections <count> [--brightness N] [--hold-ms N]\n\
                                         alternating red/blue SC section pattern (1..=49), hold, off\n\
  sync-once <#RRGGBB> [--brightness N] [--hold-ms N]\n                                         send one RB action-0x80 frame, hold, off\n  listen [--ms N]                        read input reports without writing\n\n\
Safety: refuses without --allow-hardware; refuses while DX Light/Quiklight runs;\n\
brightness <= 10, hold <= 15 s, stream <= 30 s, fps <= 60; always ends off.\n"
}

pub fn run(args: &[String]) -> Result<(), String> {
    let Some(command) = args.first().map(String::as_str) else {
        print!("{}", help());
        return Ok(());
    };
    if matches!(command, "--help" | "-h" | "help") {
        print!("{}", help());
        return Ok(());
    }
    if !args.iter().any(|arg| arg == "--allow-hardware") {
        return Err(
            "refusing to open HID without --allow-hardware (low-brightness bounded probe only)"
                .into(),
        );
    }
    let competing = flighter_win::conflict::detect_competing_processes();
    if !competing.is_empty() {
        return Err(format!(
            "competing lighting application is running ({}); exit it first - the probe never stops it",
            competing.join(", ")
        ));
    }
    let mut transport = WindowsHidTransport::open_first()
        .map_err(|error| format!("open target HID interface: {error}"))?;
    let (input_len, output_len) = transport.report_lengths();
    println!(
        "opened target HID interface (vendor usage page validated; input={input_len} output={output_len})"
    );
    let mut ids = MessageIds::starting_at(2);
    match command {
        "info" => cmd_info(&mut transport, &mut ids),
        "off" => cmd_off(&mut transport, &mut ids),
        "brightness" => cmd_brightness(&mut transport, &mut ids, args),
        "static" => cmd_static(&mut transport, &mut ids, args),
        "sync-once" => cmd_sync_once(&mut transport, &mut ids, args),
        "stream" => cmd_stream(&mut transport, &mut ids, args),
        "sections" => cmd_sections(&mut transport, &mut ids, args),
        "listen" => cmd_listen(&mut transport, args),
        other => Err(format!("unknown probe command: {other}\n{}", help())),
    }
}

fn option(args: &[String], name: &str) -> Option<String> {
    let index = args.iter().position(|arg| arg == name)?;
    args.get(index + 1).cloned()
}

fn u64_option(args: &[String], name: &str, default: u64) -> Result<u64, String> {
    match option(args, name) {
        Some(value) => value
            .parse::<u64>()
            .map_err(|error| format!("invalid {name}: {error}")),
        None => Ok(default),
    }
}

fn probe_brightness(args: &[String]) -> Result<u8, String> {
    let value = match option(args, "--brightness") {
        Some(text) => text
            .parse::<u8>()
            .map_err(|error| format!("invalid --brightness: {error}"))?,
        None => PROBE_DEFAULT_BRIGHTNESS,
    };
    if value > PROBE_MAX_BRIGHTNESS {
        return Err(format!(
            "probe brightness cap is {PROBE_MAX_BRIGHTNESS}; refusing {value}"
        ));
    }
    Ok(value)
}

fn hex(bytes: &[u8]) -> String {
    bytes
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(" ")
}

fn write_reports(transport: &mut WindowsHidTransport, frame: &[u8]) -> Result<(), String> {
    let reports = protocol::hid_reports(frame).map_err(|error| error.to_string())?;
    for report in &reports {
        transport
            .write_report(report)
            .map_err(|error| format!("write HID report: {error}"))?;
    }
    Ok(())
}

/// Extract a complete, checksum-valid RB frame from one 64-byte input report.
fn extract_rb(report: &[u8; protocol::REPORT_LEN]) -> Option<Vec<u8>> {
    let data: &[u8] = if report[0] == b'R' && report[1] == b'B' {
        &report[..]
    } else if report[0] == 0 && report[1] == b'R' && report[2] == b'B' {
        &report[1..]
    } else {
        return None;
    };
    let length = usize::from(data[2]);
    if !(6..=data.len()).contains(&length) {
        return None;
    }
    Some(data[..length].to_vec())
}

fn log_rx(raw: &[u8; protocol::REPORT_LEN]) -> Option<Vec<u8>> {
    let end = raw
        .iter()
        .rposition(|byte| *byte != 0)
        .map_or(0, |index| index + 1);
    if end == 0 {
        println!("RX all-zero report");
        return None;
    }
    println!("RX raw[{}..{}]: {}", end, raw.len(), hex(&raw[..32]));
    let frame = extract_rb(raw);
    if let Some(rb) = &frame {
        println!("    -> checksum_valid={}", protocol::verify_checksum(rb));
        if rb.len() >= 7 && rb[4] == 0xF1 {
            println!(
                "    -> RB status action=0xF1 id={} payload={} sync_status_byte6={}",
                rb[3],
                hex(&rb[5..rb.len() - 1]),
                rb[6] != 0
            );
        } else {
            println!(
                "    -> RB frame action=0x{:02X} id={} len={}",
                rb[4],
                rb[3],
                rb.len()
            );
        }
    }
    frame
}

fn read_until(
    transport: &mut WindowsHidTransport,
    id: u8,
    action: u8,
    timeout_ms: u64,
) -> Result<Vec<u8>, String> {
    let deadline = Instant::now() + Duration::from_millis(timeout_ms);
    loop {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let wait = u64::try_from(remaining.as_millis()).unwrap_or(900).max(1);
        match transport.read_report(wait) {
            Ok(Some(raw)) => {
                if let Some(frame) = log_rx(&raw)
                    && frame.len() >= 6
                    && frame[3] == id
                    && frame[4] == action
                {
                    return Ok(frame);
                }
            }
            Ok(None) => {}
            Err(error) => return Err(format!("read HID report: {error}")),
        }
    }
    Err(format!(
        "timed out waiting for response id={id} action=0x{action:02X}"
    ))
}

fn drain_brief(transport: &mut WindowsHidTransport, ms: u64) {
    let deadline = Instant::now() + Duration::from_millis(ms);
    while Instant::now() < deadline {
        match transport.read_report(40) {
            Ok(Some(raw)) => {
                let _ = log_rx(&raw);
            }
            Ok(None) => {}
            Err(error) => {
                println!("RX error: {error}");
                break;
            }
        }
    }
}

fn read_info(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
) -> Result<DeviceInfo, String> {
    let id = ids.take_next();
    let frame = protocol::read_device_info_frame(id).map_err(|error| error.to_string())?;
    println!("TX readDeviceInfo id={id}: {}", hex(&frame));
    write_reports(transport, &frame)?;
    let response = read_until(transport, id, protocol::action::READ_DEVICE_INFO, 900)?;
    let info = protocol::parse_device_info(&response)
        .or_else(|| parse_device_info_lenient(&response))
        .ok_or_else(|| format!("unparseable device info: {}", hex(&response)))?;
    println!(
        "device: id={:02X}{:02X}{:02X} leds={} screen_size={} firmware={} uuid={}",
        info.device_id[0],
        info.device_id[1],
        info.device_id[2],
        info.led_count,
        info.screen_size,
        info.firmware_string(),
        info.uuid_hex()
    );
    Ok(info)
}

/// Parse readDeviceInfo fields without requiring a valid trailing checksum.
/// Some firmware builds appear to return a zero checksum byte on input
/// reports; the probe reports checksum validity separately.
fn parse_device_info_lenient(frame: &[u8]) -> Option<DeviceInfo> {
    if frame.len() < 24
        || !frame.starts_with(b"RB")
        || usize::from(frame[2]) != frame.len()
        || frame[4] != protocol::action::READ_DEVICE_INFO
    {
        return None;
    }
    let led_count = frame[11];
    if led_count == 0 {
        return None;
    }
    let mut uuid = [0_u8; 8];
    uuid.copy_from_slice(&frame[12..20]);
    Some(DeviceInfo {
        device_id: [frame[5], frame[6], frame[7]],
        screen_size: frame[8],
        led_count,
        uuid,
        firmware: [frame[21], frame[22], frame[23]],
    })
}

fn cmd_info(transport: &mut WindowsHidTransport, ids: &mut MessageIds) -> Result<(), String> {
    let _ = read_info(transport, ids)?;
    drain_brief(transport, 150);
    Ok(())
}

fn send_off_sequence(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
) -> Result<(), String> {
    for index in 0..4 {
        let id = ids.take_next();
        let frame = protocol::turn_off_frame(id).map_err(|error| error.to_string())?;
        println!("TX turnOff {}/4 id={id}: {}", index + 1, hex(&frame));
        write_reports(transport, &frame)?;
        thread::sleep(Duration::from_millis(20));
    }
    let id = ids.take_next();
    let frame = protocol::all_black_frame(id).map_err(|error| error.to_string())?;
    println!("TX black sections id={id}: {}", hex(&frame));
    write_reports(transport, &frame)?;
    thread::sleep(Duration::from_millis(60));
    Ok(())
}

fn cmd_off(transport: &mut WindowsHidTransport, ids: &mut MessageIds) -> Result<(), String> {
    send_off_sequence(transport, ids)?;
    drain_brief(transport, 250);
    println!("off probe finished");
    Ok(())
}

fn send_brightness(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
    brightness: u8,
) -> Result<(), String> {
    if brightness > PROBE_MAX_BRIGHTNESS {
        return Err(format!(
            "probe brightness cap is {PROBE_MAX_BRIGHTNESS}; refusing {brightness}"
        ));
    }
    let id = ids.take_next();
    let frame = protocol::brightness_frame(id, brightness).map_err(|error| error.to_string())?;
    println!("TX brightness {brightness}% id={id}: {}", hex(&frame));
    write_reports(transport, &frame)?;
    match read_until(transport, id, protocol::action::SET_BRIGHTNESS, 500) {
        Ok(frame) => println!("brightness ack: {}", hex(&frame)),
        Err(error) => println!("brightness ack note: {error}"),
    }
    Ok(())
}

fn cmd_brightness(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
    args: &[String],
) -> Result<(), String> {
    let Some(value) = args.get(1) else {
        return Err("probe brightness needs a value 0..10".into());
    };
    let brightness = value
        .parse::<u8>()
        .map_err(|error| format!("invalid brightness: {error}"))?;
    send_brightness(transport, ids, brightness)?;
    println!("brightness probe finished");
    Ok(())
}

fn cmd_static(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
    args: &[String],
) -> Result<(), String> {
    let Some(value) = args.get(1) else {
        return Err("probe static needs a colour like #FF0000".into());
    };
    if value.starts_with("--") {
        return Err("probe static needs a colour before the options".into());
    }
    let color = Rgb::from_hex(value).map_err(|error| format!("invalid colour: {error}"))?;
    let brightness = probe_brightness(args)?;
    let hold_ms = u64_option(args, "--hold-ms", 4_000)?;
    if hold_ms == 0 || hold_ms > PROBE_MAX_HOLD_MS {
        return Err(format!(
            "hold duration must be 1..={PROBE_MAX_HOLD_MS} ms, got {hold_ms}"
        ));
    }
    let _ = read_info(transport, ids)?;
    send_brightness(transport, ids, brightness)?;
    let result = (|| -> Result<(), String> {
        let id = ids.take_next();
        let section = protocol::Section {
            start: 1,
            end: protocol::LED_END,
            color,
        };
        let frame = protocol::section_frame(id, &[section]).map_err(|error| error.to_string())?;
        println!(
            "TX static {} at brightness {brightness}% (hold {hold_ms} ms) id={id}: {}",
            color.to_hex(),
            hex(&frame)
        );
        write_reports(transport, &frame)?;
        thread::sleep(Duration::from_millis(hold_ms));
        Ok(())
    })();
    let off = send_off_sequence(transport, ids);
    drain_brief(transport, 250);
    result?;
    off?;
    println!("static probe finished; lights off");
    Ok(())
}

fn cmd_sync_once(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
    args: &[String],
) -> Result<(), String> {
    let Some(value) = args.get(1) else {
        return Err("probe sync-once needs a colour like #00FF00".into());
    };
    if value.starts_with("--") {
        return Err("probe sync-once needs a colour before the options".into());
    }
    let color = Rgb::from_hex(value).map_err(|error| format!("invalid colour: {error}"))?;
    let brightness = probe_brightness(args)?;
    let hold_ms = u64_option(args, "--hold-ms", 4_000)?;
    if hold_ms == 0 || hold_ms > PROBE_MAX_HOLD_MS {
        return Err(format!(
            "hold duration must be 1..={PROBE_MAX_HOLD_MS} ms, got {hold_ms}"
        ));
    }
    let info = read_info(transport, ids)?;
    let led_count = usize::from(info.led_count).clamp(1, 81);
    send_brightness(transport, ids, brightness)?;
    let result = (|| -> Result<(), String> {
        let id = ids.take_next();
        let colors = vec![color; led_count];
        let frame = build_stream_frame("rb-rgb", id, &colors)?;
        println!(
            "TX sync-once rb-rgb {} at brightness {brightness}% (hold {hold_ms} ms) id={id}: {}",
            color.to_hex(),
            hex(&frame)
        );
        write_reports(transport, &frame)?;
        thread::sleep(Duration::from_millis(hold_ms));
        Ok(())
    })();
    let off = send_off_sequence(transport, ids);
    drain_brief(transport, 250);
    result?;
    off?;
    println!("sync-once probe finished; lights off");
    Ok(())
}

fn build_stream_frame(mode: &str, id: u8, colors: &[Rgb]) -> Result<Vec<u8>, String> {
    match mode {
        "rb-rgb" => {
            let mut payload = Vec::with_capacity(4 + colors.len() * 3);
            payload.extend_from_slice(&[0, 0, 0, 0]);
            for color in colors {
                payload.extend_from_slice(&[color.r, color.g, color.b]);
            }
            protocol::rb_frame(id, protocol::action::SET_SYNC_SCREEN, &payload)
                .map_err(|error| error.to_string())
        }
        "sc-rgb" => protocol::sc_rgb_frame(id, colors).map_err(|error| error.to_string()),
        "sc-sections" => {
            let Some(first) = colors.first().copied() else {
                return Err("empty colour frame".into());
            };
            let sections = if colors.iter().all(|color| *color == first) {
                vec![protocol::Section {
                    start: 1,
                    end: protocol::LED_END,
                    color: first,
                }]
            } else {
                colors
                    .iter()
                    .enumerate()
                    .map(|(index, color)| protocol::Section {
                        start: (index + 1) as u8,
                        end: (index + 1) as u8,
                        color: *color,
                    })
                    .collect()
            };
            protocol::sc_sections_frame(id, &sections).map_err(|error| error.to_string())
        }
        other => Err(format!("unknown stream mode: {other}")),
    }
}

fn frame_interval(fps: u32) -> Duration {
    Duration::from_nanos((1_000_000_000_u64 / u64::from(fps)).max(1))
}

/// Partition the strip into `count` contiguous sections, alternating red/blue.
/// Count 1 keeps the known-good whole-strip LED_END marker.
fn build_section_pattern(led_count: usize, count: usize) -> Result<Vec<protocol::Section>, String> {
    if led_count == 0 {
        return Err("device reported zero LEDs".into());
    }
    if count == 0 || count > protocol::MAX_SECTIONS {
        return Err(format!(
            "section count must be 1..={}, got {count}",
            protocol::MAX_SECTIONS
        ));
    }
    if count > led_count {
        return Err(format!(
            "section count {count} exceeds device LED count {led_count}"
        ));
    }
    let red = Rgb::new(255, 0, 0);
    let blue = Rgb::new(0, 0, 255);
    if count == 1 {
        return Ok(vec![protocol::Section {
            start: 1,
            end: protocol::LED_END,
            color: red,
        }]);
    }
    let mut sections = Vec::with_capacity(count);
    for index in 0..count {
        let start = 1 + index * led_count / count;
        let end = (index + 1) * led_count / count;
        let start = u8::try_from(start).map_err(|_| "section start exceeds 255".to_string())?;
        let end = u8::try_from(end).map_err(|_| "section end exceeds 255".to_string())?;
        sections.push(protocol::Section {
            start,
            end,
            color: if index % 2 == 0 { red } else { blue },
        });
    }
    Ok(sections)
}

fn cmd_sections(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
    args: &[String],
) -> Result<(), String> {
    let Some(value) = args.get(1) else {
        return Err(format!(
            "probe sections needs a section count 1..={}",
            protocol::MAX_SECTIONS
        ));
    };
    if value.starts_with("--") {
        return Err("probe sections needs a count before the options".into());
    }
    let count = value
        .parse::<usize>()
        .map_err(|error| format!("invalid section count: {error}"))?;
    let brightness = probe_brightness(args)?;
    let hold_ms = u64_option(args, "--hold-ms", 3_000)?;
    if hold_ms == 0 || hold_ms > PROBE_MAX_HOLD_MS {
        return Err(format!(
            "hold duration must be 1..={PROBE_MAX_HOLD_MS} ms, got {hold_ms}"
        ));
    }
    let info = read_info(transport, ids)?;
    let led_count = usize::from(info.led_count).clamp(1, 100);
    let sections = build_section_pattern(led_count, count)?;
    send_brightness(transport, ids, brightness)?;
    let result = (|| -> Result<(), String> {
        let id = ids.take_next();
        let frame =
            protocol::sc_sections_frame(id, &sections).map_err(|error| error.to_string())?;
        println!(
            "TX sections count={count} leds={led_count} at brightness {brightness}% (hold {hold_ms} ms) id={id} ({} bytes): {}",
            frame.len(),
            hex(&frame)
        );
        write_reports(transport, &frame)?;
        thread::sleep(Duration::from_millis(hold_ms));
        Ok(())
    })();
    let off = send_off_sequence(transport, ids);
    drain_brief(transport, 250);
    result?;
    off?;
    println!("sections probe finished; lights off");
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn stream_loop(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
    mode: &str,
    led_count: usize,
    duration_ms: u64,
    fps: u32,
    phase_ms: u64,
    start_phase: u32,
) -> Result<(), String> {
    let start = Instant::now();
    let total = Duration::from_millis(duration_ms);
    let interval = frame_interval(fps);
    let mut frames = 0_u32;
    let mut first = true;
    while start.elapsed() < total {
        let phase =
            (u128::from(start_phase) + start.elapsed().as_millis() / u128::from(phase_ms)) % 3;
        let color = match phase {
            0 => Rgb::new(255, 0, 0),
            1 => Rgb::new(0, 255, 0),
            _ => Rgb::new(0, 0, 255),
        };
        let colors = vec![color; led_count];
        let id = ids.take_next();
        let frame = build_stream_frame(mode, id, &colors)?;
        if first {
            println!(
                "TX stream mode={mode} leds={led_count} fps={fps} phase_ms={phase_ms} first frame id={id} ({} bytes): {}",
                frame.len(),
                hex(&frame)
            );
            first = false;
        }
        write_reports(transport, &frame)?;
        frames += 1;
        let next_at = start + interval * frames;
        let now = Instant::now();
        if next_at > now {
            let wait = (next_at - now).min(total.saturating_sub(start.elapsed()));
            if !wait.is_zero() {
                thread::sleep(wait);
            }
        }
    }
    let elapsed = start.elapsed();
    let elapsed_ms = elapsed.as_millis();
    let achieved = if elapsed_ms == 0 {
        0.0
    } else {
        f64::from(frames) * 1_000.0 / elapsed_ms as f64
    };
    println!(
        "stream sent {frames} frames in {elapsed_ms} ms (target <= {fps} fps, achieved {achieved:.1} fps); input polling=off (use listen)"
    );
    Ok(())
}

fn cmd_stream(
    transport: &mut WindowsHidTransport,
    ids: &mut MessageIds,
    args: &[String],
) -> Result<(), String> {
    let Some(mode) = args.get(1).map(String::as_str) else {
        return Err("probe stream needs a mode: rb-rgb | sc-rgb | sc-sections".into());
    };
    if !matches!(mode, "rb-rgb" | "sc-rgb" | "sc-sections") {
        return Err(format!("unknown stream mode: {mode}"));
    }
    let brightness = probe_brightness(args)?;
    let seconds = u64_option(args, "--seconds", 4)?;
    let duration_ms = seconds.saturating_mul(1_000);
    if duration_ms == 0 || duration_ms > PROBE_MAX_STREAM_MS {
        return Err(format!(
            "stream duration must be 1..={} s, got {seconds}",
            PROBE_MAX_STREAM_MS / 1_000
        ));
    }
    let fps_raw = u64_option(args, "--fps", 8)?;
    let fps = u32::try_from(fps_raw).map_err(|_| "invalid --fps".to_string())?;
    if fps == 0 || fps > PROBE_MAX_FPS {
        return Err(format!("stream fps must be 1..={PROBE_MAX_FPS}, got {fps}"));
    }
    let phase_ms = u64_option(args, "--phase-ms", 3_000)?;
    if !(500..=10_000).contains(&phase_ms) {
        return Err(format!(
            "phase duration must be 500..=10000 ms, got {phase_ms}"
        ));
    }
    let start_phase = u64_option(args, "--start-phase", 0)?;
    if start_phase > 2 {
        return Err(format!("--start-phase must be 0..=2, got {start_phase}"));
    }
    let start_phase =
        u32::try_from(start_phase).map_err(|_| "invalid --start-phase".to_string())?;
    let handshake = option(args, "--handshake").unwrap_or_else(|| "none".into());
    if !matches!(handshake.as_str(), "none" | "0d") {
        return Err(format!("unknown handshake: {handshake} (use none or 0d)"));
    }
    let info = read_info(transport, ids)?;
    let led_count = usize::from(info.led_count).clamp(1, 100);
    if mode == "rb-rgb" && 6 + 4 + led_count * 3 > 255 {
        return Err(format!(
            "rb-rgb stream does not fit an RB frame with {led_count} LEDs"
        ));
    }
    send_brightness(transport, ids, brightness)?;
    if handshake == "0d" {
        let id = ids.take_next();
        let frame = protocol::rb_frame(id, protocol::action::SET_SYNC_STATUS, &[1])
            .map_err(|error| error.to_string())?;
        println!(
            "TX handshake action=0x0D payload=[1] id={id}: {}",
            hex(&frame)
        );
        write_reports(transport, &frame)?;
        thread::sleep(Duration::from_millis(80));
    }
    let result = stream_loop(
        transport,
        ids,
        mode,
        led_count,
        duration_ms,
        fps,
        phase_ms,
        start_phase,
    );
    let off = send_off_sequence(transport, ids);
    drain_brief(transport, 250);
    result?;
    off?;
    println!("stream probe finished; lights off");
    Ok(())
}

fn cmd_listen(transport: &mut WindowsHidTransport, args: &[String]) -> Result<(), String> {
    let ms = u64_option(args, "--ms", 2_000)?;
    if ms == 0 || ms > PROBE_MAX_LISTEN_MS {
        return Err(format!(
            "listen window must be 1..={PROBE_MAX_LISTEN_MS} ms, got {ms}"
        ));
    }
    println!("listening for input reports for {ms} ms (no writes)");
    let deadline = Instant::now() + Duration::from_millis(ms);
    let mut reports = 0_u32;
    let mut status_frames = 0_u32;
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        if remaining.is_zero() {
            break;
        }
        let wait = u64::try_from(remaining.min(Duration::from_millis(150)).as_millis())
            .unwrap_or(150)
            .max(1);
        match transport.read_report(wait) {
            Ok(Some(raw)) => {
                reports += 1;
                if let Some(rb) = log_rx(&raw)
                    && rb.len() >= 7
                    && rb[4] == 0xF1
                {
                    status_frames += 1;
                }
            }
            Ok(None) => {}
            Err(error) => return Err(format!("read HID report: {error}")),
        }
    }
    println!("listen: reports={reports}, status_0xF1_frames={status_frames}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|item| (*item).to_string()).collect()
    }

    #[test]
    fn probe_brightness_is_capped() {
        assert_eq!(probe_brightness(&strings(&[])).unwrap(), 5);
        assert_eq!(
            probe_brightness(&strings(&["--brightness", "10"])).unwrap(),
            10
        );
        assert!(probe_brightness(&strings(&["--brightness", "11"])).is_err());
    }

    #[test]
    fn rb_stream_frame_matches_vendor_layout() {
        let colors = vec![Rgb::new(255, 0, 0); 2];
        let frame = build_stream_frame("rb-rgb", 7, &colors).unwrap();
        assert_eq!(&frame[..2], b"RB");
        assert_eq!(usize::from(frame[2]), frame.len());
        assert_eq!(frame[3], 7);
        assert_eq!(frame[4], protocol::action::SET_SYNC_SCREEN);
        assert_eq!(&frame[5..9], &[0, 0, 0, 0]);
        assert_eq!(&frame[9..15], &[255, 0, 0, 255, 0, 0]);
        assert!(protocol::verify_checksum(&frame));
    }

    #[test]
    fn sc_stream_frames_use_sc_header() {
        let colors = vec![Rgb::new(0, 255, 0); 63];
        let rgb = build_stream_frame("sc-rgb", 2, &colors).unwrap();
        assert_eq!(&rgb[..2], b"SC");
        assert_eq!(usize::from(u16::from_be_bytes([rgb[2], rgb[3]])), rgb.len());
        assert_eq!(rgb[4], 2);
        assert_eq!(rgb[5], protocol::action::SET_SYNC_SCREEN);
        assert!(protocol::verify_checksum(&rgb));
        let sections = build_stream_frame("sc-sections", 3, &colors).unwrap();
        assert_eq!(&sections[..2], b"SC");
        assert_eq!(&sections[6..11], &[1, 0, 255, 0, 254]);
        assert!(protocol::verify_checksum(&sections));
    }

    #[test]
    fn status_report_parses_sync_byte() {
        let mut frame = vec![b'R', b'B', 8, 9, 0xF1, 0, 1];
        let sum = protocol::checksum(&frame);
        frame.push(sum);
        let mut raw = [0_u8; protocol::REPORT_LEN];
        raw[..frame.len()].copy_from_slice(&frame);
        let parsed = extract_rb(&raw).expect("RB status frame");
        assert_eq!(parsed.len(), 8);
        assert_eq!(parsed[4], 0xF1);
        assert_eq!(parsed[6], 1);
    }

    #[test]
    fn frame_interval_keeps_fractional_milliseconds() {
        assert_eq!(frame_interval(60), Duration::from_nanos(16_666_666));
        assert_eq!(frame_interval(30), Duration::from_nanos(33_333_333));
        let frames_per_second = 1_000_000_000_u64 / frame_interval(60).as_nanos() as u64;
        assert_eq!(frames_per_second, 60);
    }

    #[test]
    fn section_pattern_covers_strip_and_validates() {
        let sections = build_section_pattern(63, 49).unwrap();
        assert_eq!(sections.len(), 49);
        assert_eq!(sections[0].start, 1);
        assert_eq!(sections.last().unwrap().end, 63);
        for pair in sections.windows(2) {
            assert_eq!(pair[0].end + 1, pair[1].start);
        }
        assert!(sections.iter().all(|section| section.start <= section.end));
        assert_eq!(sections[0].color, Rgb::new(255, 0, 0));
        assert_eq!(sections[1].color, Rgb::new(0, 0, 255));
        let frame = protocol::sc_sections_frame(9, &sections).unwrap();
        assert_eq!(&frame[..2], b"SC");
        assert_eq!(frame[5], protocol::action::SET_SYNC_SCREEN);
        assert!(protocol::verify_checksum(&frame));
        let whole = build_section_pattern(63, 1).unwrap();
        assert_eq!(whole.len(), 1);
        assert_eq!(whole[0].end, protocol::LED_END);
        assert!(build_section_pattern(63, 0).is_err());
        assert!(build_section_pattern(63, 50).is_err());
        assert!(build_section_pattern(10, 11).is_err());
        assert!(build_section_pattern(0, 1).is_err());
    }
}
