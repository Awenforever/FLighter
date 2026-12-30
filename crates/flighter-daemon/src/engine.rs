//! FLighter daemon engine: owns desired/actual state, workers and the device.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::thread;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, TrySendError};
use flighter_core::audio::{AudioRenderParams, AudioRenderer};
use flighter_core::color::{ColorPipeline, LedFrame, LinearRgb, MAX_LEDS, Rgb};
use flighter_core::config::{Config, UiLanguage};
use flighter_core::ipc::{
    AudioDeviceOption, DeviceSnapshot, DisplayOption, IPC_PROTOCOL_VERSION, Request, Response,
    RuntimeSnapshot, StateSnapshot,
};
use flighter_core::layout::{LedZone, led_zones};
use flighter_core::model::{
    AudioSourceKind, Mode, RequestedOutput, RuntimeConstraints, resolve_requested_output,
};
use flighter_core::protocol::action;
use flighter_core::schedule::{apply_action, resolve};
use flighter_device::{DeviceSession, MockTransport, Transport};
use flighter_win::audio::{self, AudioEvent};
use flighter_win::autostart;
use flighter_win::capture::{self, CaptureEvent};
use flighter_win::hid::WindowsHidTransport;
use flighter_win::platform::PlatformEvent;
use flighter_win::storage::ConfigStore;
use flighter_win::time::local_weekly_instant;

/// Pick a user-facing message in the configured UI language.
fn localized(config: &Config, zh: impl FnOnce() -> String, en: impl FnOnce() -> String) -> String {
    let english = match config.ui.language {
        UiLanguage::EnUs => true,
        UiLanguage::ZhCn => false,
        UiLanguage::System => flighter_win::system_language_is_english(),
    };
    if english { en() } else { zh() }
}

/// Events serialized into the engine loop. Command/worker payloads are
/// transient and bounded by the small channel capacity.
#[allow(clippy::large_enum_variant)]
#[derive(Debug)]
pub enum EngineEvent {
    Command {
        request: Request,
        reply: Sender<Response>,
    },
    Platform(PlatformEvent),
    Timer,
    Capture {
        generation: u64,
        event: CaptureEvent,
    },
    Audio {
        generation: u64,
        event: AudioEvent,
    },
}

#[derive(Debug, Clone, PartialEq)]
struct CaptureSpec {
    display_id: Option<String>,
    zones: Vec<LedZone>,
}

type Link = DeviceSession<Box<dyn Transport>>;

/// Central engine state. Only this type mutates desired state or writes to the
/// device; UI/IPC and worker threads communicate through EngineEvent.
pub struct Engine {
    store: ConfigStore,
    config: Config,
    constraints: RuntimeConstraints,
    revision: u64,
    session: Option<Link>,
    device: DeviceSnapshot,
    runtime: RuntimeSnapshot,
    displays: Vec<DisplayOption>,
    audio_devices: Vec<AudioDeviceOption>,
    autostart_enabled: bool,
    mock_device: bool,
    config_notice: Option<String>,
    live_leds: Vec<Rgb>,
    pipeline: ColorPipeline,
    audio_renderer: AudioRenderer,
    audio_samples: [LinearRgb; MAX_LEDS],
    last_linear_samples: [LinearRgb; MAX_LEDS],
    last_linear_len: usize,
    active_output: RequestedOutput,
    capture_stop: Option<Arc<AtomicBool>>,
    capture_generation: u64,
    capture_spec: Option<CaptureSpec>,
    audio_stop: Option<Arc<AtomicBool>>,
    audio_generation: u64,
    audio_spec: Option<(AudioSourceKind, Option<String>)>,
    pending_stream: Option<LedFrame>,
    next_send_at: Instant,
    last_stream_at: Option<Instant>,
    last_audio_at: Option<Instant>,
    fps_window_start: Instant,
    fps_frames: u32,
    dirty_since: Option<Instant>,
    save_retry_after: Option<Instant>,
    last_device_attempt: Option<Instant>,
    last_connect_error: Option<String>,
    dropped_frames: Arc<AtomicU64>,
    event_tx: Sender<EngineEvent>,
    last_schedule_mow: Option<u32>,
}

impl Engine {
    /// Create the engine, load config and start the desired output state.
    pub fn new(
        event_tx: Sender<EngineEvent>,
        mock_device: bool,
        data_dir: Option<PathBuf>,
    ) -> Result<Self, String> {
        let store = match data_dir {
            Some(dir) => ConfigStore::new(dir),
            None => ConfigStore::default_location().map_err(|error| error.to_string())?,
        };
        let loaded = store.load_or_recover();
        let mut config = loaded.config;
        config.normalize();
        let mut engine = Self {
            store,
            config,
            constraints: RuntimeConstraints::default(),
            revision: 1,
            session: None,
            device: DeviceSnapshot {
                mock: mock_device,
                ..DeviceSnapshot::default()
            },
            runtime: RuntimeSnapshot::default(),
            displays: Vec::new(),
            audio_devices: Vec::new(),
            autostart_enabled: false,
            mock_device,
            config_notice: loaded.notice,
            live_leds: Vec::new(),
            pipeline: ColorPipeline::new(),
            audio_renderer: AudioRenderer::new(),
            audio_samples: [LinearRgb::BLACK; MAX_LEDS],
            last_linear_samples: [LinearRgb::BLACK; MAX_LEDS],
            last_linear_len: 0,
            active_output: RequestedOutput::Off,
            capture_stop: None,
            capture_generation: 0,
            capture_spec: None,
            audio_stop: None,
            audio_generation: 0,
            audio_spec: None,
            pending_stream: None,
            next_send_at: Instant::now(),
            last_stream_at: None,
            last_audio_at: None,
            fps_window_start: Instant::now(),
            fps_frames: 0,
            dirty_since: None,
            save_retry_after: None,
            last_device_attempt: None,
            last_connect_error: None,
            dropped_frames: Arc::new(AtomicU64::new(0)),
            event_tx,
            last_schedule_mow: None,
        };
        engine.startup();
        Ok(engine)
    }

    fn msg(&self, zh: impl FnOnce() -> String, en: impl FnOnce() -> String) -> String {
        localized(&self.config, zh, en)
    }

    fn startup(&mut self) {
        if let Err(error) = self.store.ensure_dirs() {
            self.runtime.last_error = Some(self.msg(
                || format!("无法创建数据目录: {error}"),
                || format!("Cannot create data directory: {error}"),
            ));
        }
        self.displays = capture::list_displays().unwrap_or_default();
        self.audio_devices = audio::list_audio_devices();
        self.configure_autostart_on_startup();
        if let Err(error) = self.try_connect() {
            self.device.connected = false;
            self.last_connect_error = Some(self.msg(
                || format!("灯带未连接: {error}"),
                || format!("Strip disconnected: {error}"),
            ));
            self.runtime.last_error = self.last_connect_error.clone();
        }
        self.live_leds = vec![Rgb::BLACK; self.led_count()];
        let _ = self.apply_schedule(true);
        self.reconcile_output(true);
        self.revision = self.revision.wrapping_add(1);
    }

    fn configure_autostart_on_startup(&mut self) {
        let desired = self.config.behavior.autostart;
        if self.mock_device {
            self.autostart_enabled = desired;
            return;
        }
        let Some(exe) = std::env::current_exe().ok() else {
            self.autostart_enabled = desired;
            return;
        };
        match autostart::is_enabled() {
            Ok(actual) => {
                if actual != desired
                    && let Err(error) = autostart::set_enabled(desired, &exe)
                {
                    self.runtime.last_error = Some(self.msg(
                        || format!("同步自启设置失败: {error}"),
                        || format!("Failed to sync autostart setting: {error}"),
                    ));
                }
                self.autostart_enabled = autostart::is_enabled().unwrap_or(desired);
            }
            Err(error) => {
                self.autostart_enabled = desired;
                self.runtime.last_error = Some(self.msg(
                    || format!("查询自启任务失败: {error}"),
                    || format!("Failed to query autostart setting: {error}"),
                ));
            }
        }
    }

    fn led_count(&self) -> usize {
        usize::from(self.device.led_count).clamp(1, MAX_LEDS)
    }

    fn try_connect(&mut self) -> Result<(), String> {
        self.last_device_attempt = Some(Instant::now());
        let (mut session, snapshot): (Link, DeviceSnapshot) = if self.mock_device {
            let session = DeviceSession::new(Box::new(MockTransport::new()) as Box<dyn Transport>);
            (
                session,
                DeviceSnapshot {
                    connected: true,
                    mock: true,
                    model: "000603".into(),
                    firmware: "1.9.4-mock".into(),
                    led_count: 63,
                    label: "电脑同屏灯条（模拟设备）".into(),
                },
            )
        } else {
            // Never fight the vendor app for the HID strip. Detection is a
            // read-only process-name snapshot; we refuse, explain and retry.
            let competing = flighter_win::conflict::detect_competing_processes();
            if !competing.is_empty() {
                return Err(self.msg(
                    || {
                        format!(
                            "检测到厂商灯控应用正在运行（{}）；请先退出它，FLighter 不会与它同时控制灯带",
                            competing.join("、")
                        )
                    },
                    || {
                        format!(
                            "Vendor lighting application is running ({}); exit it first - FLighter will not control the strip alongside it",
                            competing.join(", ")
                        )
                    },
                ));
            }
            let hid = WindowsHidTransport::open_first().map_err(|error| error.to_string())?;
            let mut session = DeviceSession::new(Box::new(hid) as Box<dyn Transport>);
            let info = session.read_device_info(700).map_err(|error| {
                self.msg(
                    || format!("读取设备信息失败: {error}"),
                    || format!("Failed to read device info: {error}"),
                )
            })?;
            let snapshot = DeviceSnapshot {
                connected: true,
                mock: false,
                model: format!(
                    "{:02X}{:02X}{:02X}",
                    info.device_id[0], info.device_id[1], info.device_id[2]
                ),
                firmware: info.firmware_string(),
                led_count: u16::from(info.led_count),
                label: "电脑同屏灯条".into(),
            };
            (session, snapshot)
        };
        // Establish a dark baseline before setting the hardware brightness so a
        // previously lit effect cannot flash at full brightness on connect.
        session.send_off(thread::sleep).map_err(|error| {
            self.msg(
                || format!("初始化灯带熄灭失败: {error}"),
                || format!("Failed to turn the strip off during init: {error}"),
            )
        })?;
        session
            .send_command(action::SET_BRIGHTNESS, &[100])
            .map_err(|error| {
                self.msg(
                    || format!("初始化灯带亮度失败: {error}"),
                    || format!("Failed to set initial brightness: {error}"),
                )
            })?;
        self.session = Some(session);
        self.device = snapshot;
        self.runtime.last_error = None;
        self.last_connect_error = None;
        Ok(())
    }

    fn handle_device_lost(&mut self, reason: String) {
        self.session = None;
        self.device.connected = false;
        self.last_device_attempt = Some(Instant::now());
        self.stop_capture();
        self.stop_audio();
        self.pending_stream = None;
        self.active_output = RequestedOutput::Off;
        self.runtime.actual_power = false;
        self.runtime.actual_mode = Mode::Off;
        self.runtime.capture_active = false;
        self.runtime.audio_active = false;
        self.runtime.stream_fps = 0.0;
        self.runtime.audio_device = None;
        self.runtime.last_error = Some(self.msg(
            || format!("灯带连接中断: {reason}"),
            || format!("Strip connection lost: {reason}"),
        ));
        self.revision = self.revision.wrapping_add(1);
        self.update_requested_runtime();
    }

    fn update_requested_runtime(&mut self) {
        let requested = resolve_requested_output(
            self.config.power,
            self.config.mode,
            self.config.static_color,
            self.config.behavior.off_when_locked,
            self.constraints,
        );
        self.runtime.requested_mode = match requested {
            RequestedOutput::Off => Mode::Off,
            RequestedOutput::Static(_) => Mode::Static,
            RequestedOutput::Screen => Mode::Screen,
            RequestedOutput::Audio => Mode::Audio,
        };
    }

    fn capture_spec(&self) -> CaptureSpec {
        let counts = self.config.layout.resolve(self.led_count());
        let zones = led_zones(
            counts,
            self.config.layout.depth_percent / 100.0,
            self.config.layout.reverse,
        );
        CaptureSpec {
            display_id: self.config.capture.display_id.clone(),
            zones,
        }
    }

    fn clear_stream_state(&mut self) {
        self.pending_stream = None;
        self.last_linear_len = 0;
        self.last_stream_at = None;
        self.runtime.stream_fps = 0.0;
        self.fps_frames = 0;
        self.fps_window_start = Instant::now();
    }

    fn stop_capture(&mut self) {
        self.capture_generation = self.capture_generation.wrapping_add(1);
        if let Some(stop) = self.capture_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.capture_spec = None;
        self.runtime.capture_active = false;
        self.runtime.capture_backend = None;
    }

    fn start_capture(&mut self, spec: CaptureSpec) {
        self.capture_generation = self.capture_generation.wrapping_add(1);
        let generation = self.capture_generation;
        let stop = Arc::new(AtomicBool::new(false));
        let tx = self.event_tx.clone();
        let dropped = Arc::clone(&self.dropped_frames);
        let emit = move |event: CaptureEvent| {
            let is_frame = matches!(event, CaptureEvent::Frame(_));
            if let Err(TrySendError::Full(_)) =
                tx.try_send(EngineEvent::Capture { generation, event })
                && is_frame
            {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
        };
        let _handle = capture::spawn_capture_worker(
            spec.display_id.clone(),
            spec.zones.clone(),
            emit,
            Arc::clone(&stop),
        );
        self.capture_stop = Some(stop);
        self.capture_spec = Some(spec);
        self.runtime.capture_active = false;
    }

    fn stop_audio(&mut self) {
        self.audio_generation = self.audio_generation.wrapping_add(1);
        if let Some(stop) = self.audio_stop.take() {
            stop.store(true, Ordering::Relaxed);
        }
        self.audio_spec = None;
        self.runtime.audio_active = false;
        self.runtime.audio_device = None;
        self.runtime.audio_no_signal = true;
    }

    fn start_audio(&mut self, spec: (AudioSourceKind, Option<String>)) {
        self.audio_generation = self.audio_generation.wrapping_add(1);
        let generation = self.audio_generation;
        let stop = Arc::new(AtomicBool::new(false));
        let tx = self.event_tx.clone();
        let dropped = Arc::clone(&self.dropped_frames);
        let emit = move |event: AudioEvent| {
            let is_frame = matches!(event, AudioEvent::Features(_));
            if let Err(TrySendError::Full(_)) =
                tx.try_send(EngineEvent::Audio { generation, event })
                && is_frame
            {
                dropped.fetch_add(1, Ordering::Relaxed);
            }
        };
        let _handle = audio::spawn_audio_worker(spec.0, spec.1.clone(), emit, Arc::clone(&stop));
        self.audio_stop = Some(stop);
        self.audio_spec = Some(spec);
        self.runtime.audio_active = false;
        self.runtime.audio_no_signal = true;
    }

    fn reconcile_output(&mut self, force: bool) {
        self.runtime.locked = self.constraints.locked;
        self.runtime.suspended = self.constraints.suspended;
        self.update_requested_runtime();

        let requested = resolve_requested_output(
            self.config.power,
            self.config.mode,
            self.config.static_color,
            self.config.behavior.off_when_locked,
            self.constraints,
        );

        if self.constraints.suspended || !self.device.connected || self.session.is_none() {
            self.stop_capture();
            self.stop_audio();
            self.clear_stream_state();
            self.active_output = RequestedOutput::Off;
            self.runtime.actual_power = false;
            self.runtime.actual_mode = Mode::Off;
            self.runtime.capture_active = false;
            self.runtime.audio_active = false;
            self.runtime.stream_fps = 0.0;
            self.runtime.audio_device = None;
            return;
        }

        match requested {
            RequestedOutput::Off => {
                self.stop_capture();
                self.stop_audio();
                self.clear_stream_state();
                if force || self.active_output != RequestedOutput::Off {
                    let result = match self.session.as_mut() {
                        Some(session) => session.send_off(thread::sleep),
                        None => Ok(()),
                    };
                    if let Err(error) = result {
                        self.handle_device_lost(error.to_string());
                        return;
                    }
                }
                self.active_output = RequestedOutput::Off;
                self.runtime.actual_power = false;
                self.runtime.actual_mode = Mode::Off;
                self.runtime.capture_active = false;
                self.runtime.audio_active = false;
                self.runtime.stream_fps = 0.0;
                self.runtime.audio_device = None;
                self.live_leds = vec![Rgb::BLACK; self.led_count()];
            }
            RequestedOutput::Static(color) => {
                self.stop_capture();
                self.stop_audio();
                self.clear_stream_state();
                let count = self.led_count();
                let samples = vec![color.to_linear(); count];
                let mut static_pipeline = ColorPipeline::new();
                let mut color_config = self.config.color.clone();
                color_config.smoothing_tau_ms = 0.0;
                let frame =
                    static_pipeline.process(&samples, &color_config, self.config.brightness, 0.0);
                let pixel = frame.as_slice().first().copied().unwrap_or(Rgb::BLACK);
                let result = match self.session.as_mut() {
                    Some(session) => session.send_static_color(pixel),
                    None => return,
                };
                if let Err(error) = result {
                    self.handle_device_lost(error.to_string());
                    return;
                }
                self.active_output = RequestedOutput::Static(color);
                self.runtime.actual_power = true;
                self.runtime.actual_mode = Mode::Static;
                self.runtime.capture_active = false;
                self.runtime.audio_active = false;
                self.runtime.stream_fps = 0.0;
                self.runtime.audio_device = None;
                self.live_leds = frame.as_slice().to_vec();
                self.runtime.frames_sent = self.runtime.frames_sent.wrapping_add(1);
            }
            RequestedOutput::Screen => {
                self.stop_audio();
                let spec = self.capture_spec();
                if force || self.capture_stop.is_none() || self.capture_spec.as_ref() != Some(&spec)
                {
                    self.stop_capture();
                    self.pipeline.reset();
                    self.clear_stream_state();
                    self.next_send_at = Instant::now();
                    self.start_capture(spec);
                }
                self.active_output = RequestedOutput::Screen;
                self.runtime.actual_power = true;
                self.runtime.actual_mode = Mode::Screen;
                self.runtime.audio_active = false;
                self.runtime.audio_device = None;
                if self.live_leds.len() != self.led_count() {
                    self.live_leds = vec![Rgb::BLACK; self.led_count()];
                }
            }
            RequestedOutput::Audio => {
                self.stop_capture();
                let spec = (
                    self.config.audio.source,
                    self.config.audio.device_id.clone(),
                );
                if force || self.audio_stop.is_none() || self.audio_spec.as_ref() != Some(&spec) {
                    self.stop_audio();
                    self.pipeline.reset();
                    self.audio_renderer.reset();
                    self.clear_stream_state();
                    self.next_send_at = Instant::now();
                    self.start_audio(spec);
                }
                self.active_output = RequestedOutput::Audio;
                self.runtime.actual_power = true;
                self.runtime.actual_mode = Mode::Audio;
                self.runtime.capture_active = false;
                self.runtime.capture_backend = None;
                if self.live_leds.len() != self.led_count() {
                    self.live_leds = vec![Rgb::BLACK; self.led_count()];
                }
            }
        }
    }

    fn next_dt_ms(&mut self) -> f32 {
        let now = Instant::now();
        let dt = self
            .last_stream_at
            .map(|previous| now.duration_since(previous).as_secs_f32() * 1000.0)
            .unwrap_or(16.0)
            .clamp(1.0, 200.0);
        self.last_stream_at = Some(now);
        dt
    }

    fn queue_stream_frame(&mut self, frame: LedFrame) {
        if !matches!(
            self.active_output,
            RequestedOutput::Screen | RequestedOutput::Audio
        ) {
            return;
        }
        self.pending_stream = Some(frame);
        self.maybe_flush_pending();
    }

    fn effective_fps(&self) -> f32 {
        let configured = f32::from(self.config.capture.target_fps.clamp(1, 60));
        let ceiling = if self.mock_device { 60.0 } else { 30.0 };
        configured.min(ceiling)
    }

    fn maybe_flush_pending(&mut self) {
        if self.pending_stream.is_none() {
            return;
        }
        if !matches!(
            self.active_output,
            RequestedOutput::Screen | RequestedOutput::Audio
        ) {
            self.pending_stream = None;
            return;
        }
        let now = Instant::now();
        if now < self.next_send_at {
            return;
        }
        let Some(frame) = self.pending_stream.take() else {
            return;
        };
        let result = match self.session.as_mut() {
            Some(session) => session.send_colors(
                frame.as_slice(),
                self.config.capture.sync_encoding,
                self.config.capture.max_sections,
            ),
            None => {
                self.pending_stream = None;
                return;
            }
        };
        match result {
            Ok(_) => {
                self.live_leds = frame.as_slice().to_vec();
                self.runtime.frames_sent = self.runtime.frames_sent.wrapping_add(1);
                self.fps_frames += 1;
                let elapsed = self.fps_window_start.elapsed();
                if elapsed >= Duration::from_secs(1) {
                    self.runtime.stream_fps = self.fps_frames as f32 / elapsed.as_secs_f32();
                    self.fps_frames = 0;
                    self.fps_window_start = now;
                }
                let fps = self.effective_fps();
                self.next_send_at = now + Duration::from_secs_f32(1.0 / fps);
            }
            Err(error) => {
                self.pending_stream = None;
                self.handle_device_lost(error.to_string());
            }
        }
    }

    fn reprocess_last_stream(&mut self) {
        if !matches!(
            self.active_output,
            RequestedOutput::Screen | RequestedOutput::Audio
        ) || self.last_linear_len == 0
        {
            return;
        }
        let dt = self.next_dt_ms();
        let frame = self.pipeline.process(
            &self.last_linear_samples[..self.last_linear_len],
            &self.config.color,
            self.config.brightness,
            dt,
        );
        self.queue_stream_frame(frame);
    }

    fn on_capture(&mut self, generation: u64, event: CaptureEvent) {
        if generation != self.capture_generation || self.active_output != RequestedOutput::Screen {
            return;
        }
        match event {
            CaptureEvent::Ready { display, backend } => {
                if let Some(existing) = self.displays.iter_mut().find(|item| item.id == display.id)
                {
                    *existing = display;
                } else {
                    self.displays.push(display);
                }
                self.runtime.capture_active = true;
                self.runtime.capture_backend = Some(backend);
                self.runtime.last_error = None;
                self.revision = self.revision.wrapping_add(1);
            }
            CaptureEvent::Fallback { active } => {
                self.runtime.capture_backend = Some(if active {
                    flighter_win::capture::GDI_FALLBACK_BACKEND.into()
                } else {
                    flighter_win::capture::DXGI_BACKEND.into()
                });
                self.revision = self.revision.wrapping_add(1);
            }
            CaptureEvent::Frame(frame) => {
                self.runtime.capture_active = true;
                let count = self.led_count().min(frame.as_slice().len());
                if count == 0 {
                    return;
                }
                let dt = self.next_dt_ms();
                self.last_linear_samples[..count].copy_from_slice(&frame.as_slice()[..count]);
                self.last_linear_len = count;
                let led_frame = self.pipeline.process(
                    &self.last_linear_samples[..count],
                    &self.config.color,
                    self.config.brightness,
                    dt,
                );
                self.queue_stream_frame(led_frame);
            }
            CaptureEvent::Error(error) => {
                self.runtime.capture_active = false;
                self.runtime.last_error = Some(self.msg(
                    || format!("同屏采集失败: {error}"),
                    || format!("Screen capture failed: {error}"),
                ));
                self.revision = self.revision.wrapping_add(1);
            }
        }
    }

    fn on_audio(&mut self, generation: u64, event: AudioEvent) {
        if generation != self.audio_generation || self.active_output != RequestedOutput::Audio {
            return;
        }
        match event {
            AudioEvent::Ready { device } => {
                self.runtime.audio_active = true;
                self.runtime.audio_device = Some(device);
                self.runtime.audio_no_signal = true;
                self.runtime.last_error = None;
                self.revision = self.revision.wrapping_add(1);
            }
            AudioEvent::Features(features) => {
                let now = Instant::now();
                self.last_audio_at = Some(now);
                let count = self.led_count();
                let params = AudioRenderParams {
                    mode: self.config.audio.mode,
                    palette: self.config.audio.palette,
                    sensitivity: self.config.audio.sensitivity,
                    response_ms: self.config.audio.response_ms,
                    mirrored: self.config.audio.mirrored,
                };
                let dt = self.next_dt_ms();
                let count = self.audio_renderer.render(
                    &features,
                    &params,
                    dt,
                    &mut self.audio_samples[..count],
                );
                self.last_linear_samples[..count].copy_from_slice(&self.audio_samples[..count]);
                self.last_linear_len = count;
                let frame = self.pipeline.process(
                    &self.audio_samples[..count],
                    &self.config.color,
                    self.config.brightness,
                    dt,
                );
                self.runtime.audio_active = true;
                self.runtime.audio_no_signal = features.rms < 0.06;
                self.queue_stream_frame(frame);
            }
            AudioEvent::Error(error) => {
                self.runtime.audio_active = false;
                self.runtime.audio_no_signal = true;
                self.runtime.last_error = Some(self.msg(
                    || format!("拾音失败: {error}"),
                    || format!("Audio capture failed: {error}"),
                ));
                self.revision = self.revision.wrapping_add(1);
            }
        }
    }

    fn apply_schedule(&mut self, force: bool) -> bool {
        let Some(now) = local_weekly_instant() else {
            return false;
        };
        let resolution = resolve(&self.config.schedules, now);
        self.runtime.active_schedule_rule = resolution
            .active_rule_label
            .as_deref()
            .filter(|label| !label.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| resolution.active_rule_id.clone());
        self.runtime.schedule_next_minutes = resolution.next_change_minutes;
        self.last_schedule_mow = Some(now.minute_of_week());
        let mut changed = false;
        if force && let Some(action) = resolution.active.as_ref() {
            let before = (self.config.power, self.config.mode, self.config.brightness);
            apply_action(
                action,
                &mut self.config.power,
                &mut self.config.mode,
                &mut self.config.brightness,
            );
            changed = before != (self.config.power, self.config.mode, self.config.brightness);
            if changed {
                self.mark_dirty();
            }
        }
        changed
    }

    fn on_tick(&mut self) {
        let Some(now) = local_weekly_instant() else {
            return;
        };
        let now_mow = now.minute_of_week();
        let minute_changed = self.last_schedule_mow != Some(now_mow);
        let boundary_due = minute_changed
            && self.config.schedules.iter().any(|rule| {
                rule.enabled
                    && rule.at_minute == now.minute_of_day()
                    && rule.days.contains(&now.weekday())
            });
        let resolution = resolve(&self.config.schedules, now);
        let new_rule = resolution
            .active_rule_label
            .as_deref()
            .filter(|label| !label.trim().is_empty())
            .map(str::to_owned)
            .or_else(|| resolution.active_rule_id.clone());
        let schedule_changed = new_rule != self.runtime.active_schedule_rule
            || resolution.next_change_minutes != self.runtime.schedule_next_minutes;
        self.runtime.active_schedule_rule = new_rule;
        self.runtime.schedule_next_minutes = resolution.next_change_minutes;
        self.last_schedule_mow = Some(now_mow);

        let mut applied = false;
        if boundary_due && let Some(action) = resolution.active.as_ref() {
            let before = (self.config.power, self.config.mode, self.config.brightness);
            apply_action(
                action,
                &mut self.config.power,
                &mut self.config.mode,
                &mut self.config.brightness,
            );
            applied = before != (self.config.power, self.config.mode, self.config.brightness);
            if applied {
                self.mark_dirty();
            }
        }
        if applied {
            self.reconcile_output(false);
            self.reprocess_last_stream();
        }
        if schedule_changed {
            self.revision = self.revision.wrapping_add(1);
        }

        // Reconnect after a lost device, with a 2 second retry cadence.
        if self.session.is_none()
            && !self.constraints.suspended
            && self
                .last_device_attempt
                .is_none_or(|attempt| attempt.elapsed() >= Duration::from_secs(2))
        {
            match self.try_connect() {
                Ok(()) => {
                    self.revision = self.revision.wrapping_add(1);
                    self.reconcile_output(true);
                }
                Err(error) => {
                    let message = self.msg(
                        || format!("灯带未连接: {error}"),
                        || format!("Strip disconnected: {error}"),
                    );
                    if self.last_connect_error.as_deref() != Some(message.as_str()) {
                        self.last_connect_error = Some(message.clone());
                        self.runtime.last_error = Some(message);
                        self.revision = self.revision.wrapping_add(1);
                    }
                }
            }
        }

        if self.active_output == RequestedOutput::Audio
            && !self.runtime.audio_no_signal
            && self
                .last_audio_at
                .is_some_and(|at| at.elapsed() > Duration::from_millis(1200))
        {
            self.runtime.audio_no_signal = true;
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn handle_platform(&mut self, event: PlatformEvent) -> bool {
        match event {
            PlatformEvent::OpenUi => {
                self.launch_ui();
                false
            }
            PlatformEvent::SetMode(mode) => {
                let _ = self.handle_request(Request::SetMode { mode });
                false
            }
            PlatformEvent::TogglePower => {
                let on = !self.config.power;
                let _ = self.handle_request(Request::SetPower { on });
                false
            }
            PlatformEvent::SetBrightness(brightness) => {
                let _ = self.handle_request(Request::SetBrightness { brightness });
                false
            }
            PlatformEvent::Quit => true,
            PlatformEvent::Locked(locked) => {
                self.constraints.locked = locked;
                self.runtime.locked = locked;
                self.reconcile_output(false);
                self.revision = self.revision.wrapping_add(1);
                false
            }
            PlatformEvent::Suspended(suspended) => {
                self.handle_suspend(suspended);
                false
            }
            PlatformEvent::DisplayChanged => {
                self.handle_display_changed();
                false
            }
        }
    }

    fn handle_suspend(&mut self, suspended: bool) {
        if suspended {
            self.constraints.suspended = true;
            self.runtime.suspended = true;
            self.stop_capture();
            self.stop_audio();
            self.clear_stream_state();
            self.pending_stream = None;
            self.session = None;
            self.device.connected = false;
            self.last_device_attempt = Some(Instant::now());
            self.active_output = RequestedOutput::Off;
            self.runtime.actual_power = false;
            self.runtime.actual_mode = Mode::Off;
            self.runtime.capture_active = false;
            self.runtime.audio_active = false;
            self.runtime.stream_fps = 0.0;
            self.runtime.audio_device = None;
            self.update_requested_runtime();
            self.revision = self.revision.wrapping_add(1);
        } else {
            self.constraints.suspended = false;
            self.runtime.suspended = false;
            self.last_device_attempt = None;
            if let Err(error) = self.try_connect() {
                self.device.connected = false;
                self.runtime.last_error = Some(self.msg(
                    || format!("唤醒后灯带未连接: {error}"),
                    || format!("Strip not connected after wake-up: {error}"),
                ));
            }
            let _ = self.apply_schedule(true);
            self.reconcile_output(true);
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn handle_display_changed(&mut self) {
        if let Ok(displays) = capture::list_displays()
            && !displays.is_empty()
        {
            self.displays = displays;
        }
        if self.active_output == RequestedOutput::Screen {
            self.stop_capture();
            self.reconcile_output(false);
        }
        self.revision = self.revision.wrapping_add(1);
    }

    fn launch_ui(&mut self) {
        let Some(ui) = std::env::current_exe()
            .ok()
            .and_then(|path| path.parent().map(|dir| dir.join("flighter-ui.exe")))
        else {
            self.runtime.last_error = Some(self.msg(
                || "无法定位 flighter-ui.exe".into(),
                || "Cannot locate flighter-ui.exe".into(),
            ));
            self.revision = self.revision.wrapping_add(1);
            return;
        };
        if !ui.exists() {
            self.runtime.last_error = Some(self.msg(
                || format!("找不到界面程序: {}", ui.display()),
                || format!("UI executable not found: {}", ui.display()),
            ));
            self.revision = self.revision.wrapping_add(1);
            return;
        }
        if let Err(error) = std::process::Command::new(&ui).spawn() {
            self.runtime.last_error = Some(self.msg(
                || format!("启动界面失败: {error}"),
                || format!("Failed to launch the UI: {error}"),
            ));
            self.revision = self.revision.wrapping_add(1);
        }
    }

    fn mark_dirty(&mut self) {
        if self.dirty_since.is_none() {
            self.dirty_since = Some(Instant::now());
        }
    }

    fn maybe_save(&mut self, force: bool) {
        let Some(since) = self.dirty_since else {
            return;
        };
        let now = Instant::now();
        if !force {
            let mut due = since + Duration::from_millis(250);
            if let Some(retry) = self.save_retry_after
                && retry > due
            {
                due = retry;
            }
            if now < due {
                return;
            }
        }
        match self.store.save(&self.config) {
            Ok(()) => {
                self.dirty_since = None;
                self.save_retry_after = None;
                if self.runtime.last_error.as_deref().is_some_and(|message| {
                    message.starts_with("配置保存失败")
                        || message.starts_with("Failed to save config")
                }) {
                    self.runtime.last_error = None;
                    self.revision = self.revision.wrapping_add(1);
                }
            }
            Err(error) => {
                self.save_retry_after = Some(now + Duration::from_secs(2));
                let message = self.msg(
                    || format!("配置保存失败: {error}"),
                    || format!("Failed to save config: {error}"),
                );
                if self.runtime.last_error.as_deref() != Some(message.as_str()) {
                    self.runtime.last_error = Some(message);
                    self.revision = self.revision.wrapping_add(1);
                }
            }
        }
    }

    fn handle_request(&mut self, request: Request) -> Response {
        match request {
            Request::Hello { protocol } => {
                if protocol != IPC_PROTOCOL_VERSION {
                    Response::error(self.msg(
                        || format!("协议版本不匹配: 界面 {protocol}, 后台 {IPC_PROTOCOL_VERSION}"),
                        || format!("Protocol version mismatch: UI {protocol}, daemon {IPC_PROTOCOL_VERSION}"),
                    ))
                } else {
                    self.state_response(None)
                }
            }
            Request::GetState => self.state_response(None),
            Request::SetPower { on } => {
                self.config.power = on;
                if on && self.config.mode == Mode::Off {
                    self.config.mode = Mode::Static;
                }
                self.after_desired_change();
                self.state_response(None)
            }
            Request::SetMode { mode } => {
                if mode == Mode::Off {
                    self.config.power = false;
                } else {
                    self.config.mode = mode;
                    self.config.power = true;
                }
                self.after_desired_change();
                self.state_response(None)
            }
            Request::SetBrightness { brightness } => {
                self.config.brightness = brightness.min(100);
                self.after_desired_change();
                self.state_response(None)
            }
            Request::SetStaticColor { color } => {
                self.config.static_color = color;
                self.after_desired_change();
                self.state_response(None)
            }
            Request::UpdateConfig { mut config } => {
                config.normalize();
                match self.apply_new_config(config) {
                    Ok(notice) => {
                        self.revision = self.revision.wrapping_add(1);
                        self.state_response(notice)
                    }
                    Err(error) => Response::error(error),
                }
            }
        }
    }

    fn after_desired_change(&mut self) {
        self.mark_dirty();
        self.reconcile_output(false);
        self.reprocess_last_stream();
        self.revision = self.revision.wrapping_add(1);
    }

    fn apply_new_config(&mut self, mut new_config: Config) -> Result<Option<String>, String> {
        new_config.normalize();
        let previous_autostart = self.config.behavior.autostart;
        let previous_autostart_enabled = self.autostart_enabled;
        let schedules_changed = new_config.schedules != self.config.schedules;
        let mut notice = None;
        if new_config.behavior.autostart != previous_autostart {
            match self.set_autostart(new_config.behavior.autostart) {
                Ok(()) => {}
                Err(error) => {
                    new_config.behavior.autostart = previous_autostart;
                    self.autostart_enabled = previous_autostart_enabled;
                    notice = Some(self.msg(
                        || format!("自启设置未生效: {error}"),
                        || format!("Autostart setting did not take effect: {error}"),
                    ));
                }
            }
        }
        self.config = new_config;
        self.mark_dirty();
        if schedules_changed {
            let _ = self.apply_schedule(true);
        }
        self.reconcile_output(false);
        self.reprocess_last_stream();
        Ok(notice)
    }

    fn set_autostart(&mut self, enabled: bool) -> Result<(), String> {
        if self.mock_device {
            self.autostart_enabled = enabled;
            return Ok(());
        }
        let exe = std::env::current_exe().map_err(|error| error.to_string())?;
        autostart::set_enabled(enabled, &exe)?;
        self.autostart_enabled = autostart::is_enabled().unwrap_or(enabled);
        Ok(())
    }

    fn state_response(&self, notice: Option<String>) -> Response {
        let state = self.snapshot();
        match notice {
            Some(notice) => Response::state_with_notice(state, notice),
            None => Response::state(state),
        }
    }

    fn snapshot(&self) -> StateSnapshot {
        let mut runtime = self.runtime.clone();
        runtime.dropped_frames = self.dropped_frames.load(Ordering::Relaxed);
        StateSnapshot {
            protocol: IPC_PROTOCOL_VERSION,
            app_version: env!("CARGO_PKG_VERSION").to_string(),
            revision: self.revision,
            config: self.config.clone(),
            device: self.device.clone(),
            runtime,
            displays: self.displays.clone(),
            audio_devices: self.audio_devices.clone(),
            autostart_enabled: self.autostart_enabled,
            config_notice: self.config_notice.clone(),
            live_leds: self.live_leds.clone(),
        }
    }

    fn wait_timeout(&self) -> Option<Duration> {
        let now = Instant::now();
        let mut timeout: Option<Duration> = None;
        if let Some(since) = self.dirty_since {
            let mut due = since + Duration::from_millis(250);
            if let Some(retry) = self.save_retry_after
                && retry > due
            {
                due = retry;
            }
            let wait = due
                .saturating_duration_since(now)
                .max(Duration::from_millis(1));
            timeout = Some(timeout.map_or(wait, |current| current.min(wait)));
        }
        if self.pending_stream.is_some() {
            let wait = self
                .next_send_at
                .saturating_duration_since(now)
                .max(Duration::from_millis(1));
            timeout = Some(timeout.map_or(wait, |current| current.min(wait)));
        }
        timeout
    }

    /// Run the event loop until an explicit Quit event arrives.
    pub fn run(mut self, receiver: Receiver<EngineEvent>) {
        loop {
            self.maybe_flush_pending();
            self.maybe_save(false);
            let quit = match self.wait_timeout() {
                Some(timeout) => match receiver.recv_timeout(timeout) {
                    Ok(event) => self.handle_event(event),
                    Err(crossbeam_channel::RecvTimeoutError::Timeout) => false,
                    Err(crossbeam_channel::RecvTimeoutError::Disconnected) => true,
                },
                None => match receiver.recv() {
                    Ok(event) => self.handle_event(event),
                    Err(_) => true,
                },
            };
            if quit {
                break;
            }
        }
        self.shutdown();
    }

    fn handle_event(&mut self, event: EngineEvent) -> bool {
        match event {
            EngineEvent::Command { request, reply } => {
                let response = self.handle_request(request);
                let _ = reply.send(response);
                false
            }
            EngineEvent::Platform(event) => self.handle_platform(event),
            EngineEvent::Timer => {
                self.on_tick();
                false
            }
            EngineEvent::Capture { generation, event } => {
                self.on_capture(generation, event);
                false
            }
            EngineEvent::Audio { generation, event } => {
                self.on_audio(generation, event);
                false
            }
        }
    }

    fn shutdown(&mut self) {
        self.stop_capture();
        self.stop_audio();
        self.pending_stream = None;
        if !self.constraints.suspended
            && self.device.connected
            && let Some(session) = self.session.as_mut()
        {
            let _ = session.send_off(thread::sleep);
        }
        if self.dirty_since.is_some() {
            self.maybe_save(true);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flighter_core::schedule::{ScheduleAction, ScheduleRule};

    fn test_engine(tag: &str) -> (Engine, Receiver<EngineEvent>, PathBuf) {
        let base = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../.scratch/test-temp");
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        let dir = base.join(format!("engine-{tag}-{}-{unique}", std::process::id()));
        std::fs::create_dir_all(&dir).expect("create test data directory");
        let (tx, rx) = crossbeam_channel::bounded(64);
        let engine = Engine::new(tx, true, Some(dir.clone())).expect("mock engine");
        (engine, rx, dir)
    }

    fn state_of(response: Response) -> StateSnapshot {
        match response {
            Response::State { state, .. } => *state,
            Response::Error { message } => panic!("unexpected error response: {message}"),
        }
    }

    #[test]
    fn localized_messages_follow_configured_language() {
        let mut config = Config::default();
        config.ui.language = UiLanguage::EnUs;
        assert_eq!(
            localized(&config, || "中文".into(), || "English".into()),
            "English"
        );
        config.ui.language = UiLanguage::ZhCn;
        assert_eq!(
            localized(&config, || "中文".into(), || "English".into()),
            "中文"
        );
    }

    #[test]
    fn mode_power_brightness_and_colour_transitions() {
        let (mut engine, _rx, dir) = test_engine("modes");
        let s = engine.snapshot();
        assert!(!s.config.power);
        assert_eq!(s.config.mode, Mode::Off);
        assert_eq!(s.runtime.actual_mode, Mode::Off);
        assert!(s.device.connected && s.device.mock);
        assert_eq!(s.device.led_count, 63);

        let s = state_of(engine.handle_request(Request::SetMode { mode: Mode::Static }));
        assert!(s.config.power);
        assert_eq!(s.config.mode, Mode::Static);
        assert_eq!(s.runtime.actual_mode, Mode::Static);
        assert!(s.runtime.actual_power);
        assert_eq!(s.live_leds.len(), 63);
        let first = s.live_leds[0];
        assert_ne!(first, Rgb::BLACK);
        assert!(s.live_leds.iter().all(|color| *color == first));

        let s = state_of(engine.handle_request(Request::SetBrightness { brightness: 250 }));
        assert_eq!(s.config.brightness, 100);
        let bright = s.live_leds[0];
        // The default power limiter caps R+G+B at 255, so brightness changes alter
        // the balanced channel ratios rather than necessarily raising the sum.
        assert_ne!(bright, first);

        let s = state_of(engine.handle_request(Request::SetStaticColor {
            color: Rgb::new(0x33, 0x66, 0xFF),
        }));
        assert_eq!(s.config.static_color, Rgb::new(0x33, 0x66, 0xFF));
        let colored = s.live_leds[0];
        assert_ne!(colored, bright);
        assert!(colored.b > colored.r);

        let s = state_of(engine.handle_request(Request::SetPower { on: false }));
        assert!(!s.config.power);
        assert_eq!(s.config.mode, Mode::Static);
        assert_eq!(s.runtime.actual_mode, Mode::Off);
        assert!(s.live_leds.iter().all(|color| *color == Rgb::BLACK));

        let s = state_of(engine.handle_request(Request::SetPower { on: true }));
        assert!(s.config.power);
        assert_eq!(s.config.mode, Mode::Static);
        assert_eq!(s.runtime.actual_mode, Mode::Static);
        assert_eq!(s.live_leds[0], colored);

        // The off request releases output but remembers the last active mode.
        let s = state_of(engine.handle_request(Request::SetMode { mode: Mode::Off }));
        assert!(!s.config.power);
        assert_eq!(s.config.mode, Mode::Static);
        assert_eq!(s.runtime.actual_mode, Mode::Off);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn lock_suppresses_output_and_restores_without_losing_desired_state() {
        let (mut engine, _rx, dir) = test_engine("lock");
        let s = state_of(engine.handle_request(Request::SetMode { mode: Mode::Static }));
        let on = s.live_leds[0];

        assert!(!engine.handle_platform(PlatformEvent::Locked(true)));
        let s = engine.snapshot();
        assert!(s.runtime.locked);
        assert_eq!(s.runtime.actual_mode, Mode::Off);
        assert!(s.live_leds.iter().all(|color| *color == Rgb::BLACK));
        assert!(s.config.power);
        assert_eq!(s.config.mode, Mode::Static);

        assert!(!engine.handle_platform(PlatformEvent::Locked(false)));
        let s = engine.snapshot();
        assert!(!s.runtime.locked);
        assert_eq!(s.runtime.actual_mode, Mode::Static);
        assert_eq!(s.live_leds[0], on);

        // With off_when_locked disabled, locking keeps the light running.
        let mut config = s.config.clone();
        config.behavior.off_when_locked = false;
        let _ = state_of(engine.handle_request(Request::UpdateConfig { config }));
        assert!(!engine.handle_platform(PlatformEvent::Locked(true)));
        let s = engine.snapshot();
        assert!(s.runtime.locked);
        assert_eq!(s.runtime.actual_mode, Mode::Static);
        assert_eq!(s.live_leds[0], on);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn suspend_drops_connection_and_resume_reconciles() {
        let (mut engine, _rx, dir) = test_engine("suspend");
        let s = state_of(engine.handle_request(Request::SetMode { mode: Mode::Static }));
        let on = s.live_leds[0];

        assert!(!engine.handle_platform(PlatformEvent::Suspended(true)));
        let s = engine.snapshot();
        assert!(s.runtime.suspended);
        assert!(!s.device.connected);
        assert_eq!(s.runtime.actual_mode, Mode::Off);
        assert!(engine.session.is_none());

        assert!(!engine.handle_platform(PlatformEvent::Suspended(false)));
        let s = engine.snapshot();
        assert!(!s.runtime.suspended);
        assert!(s.device.connected);
        assert!(s.device.mock);
        assert_eq!(s.runtime.actual_mode, Mode::Static);
        assert_eq!(s.live_leds[0], on);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn config_updates_are_normalized_and_autostart_stays_mock_only() {
        let (mut engine, _rx, dir) = test_engine("config");
        let mut config = engine.snapshot().config;
        config.brightness = 200;
        config.layout.depth_percent = 99.0;
        config.audio.sensitivity = f32::NAN;
        config.capture.target_fps = 0;
        config.behavior.autostart = true;

        let s = state_of(engine.handle_request(Request::UpdateConfig { config }));
        assert_eq!(s.config.brightness, 100);
        assert_eq!(s.config.layout.depth_percent, 45.0);
        assert_eq!(s.config.audio.sensitivity, 1.0);
        assert_eq!(s.config.capture.target_fps, 1);
        assert!(s.config.behavior.autostart);
        assert!(s.autostart_enabled);

        engine.maybe_save(true);
        let text = std::fs::read_to_string(dir.join("config.json")).expect("config saved");
        let disk = Config::from_json(&text).expect("disk config parses");
        assert_eq!(disk.brightness, 100);
        assert!(disk.behavior.autostart);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn schedule_change_applies_nearest_rule_and_manual_override_survives() {
        let (mut engine, _rx, dir) = test_engine("schedule");
        let now = local_weekly_instant().expect("local time");
        let mut config = engine.snapshot().config;
        config.schedules = vec![ScheduleRule {
            id: "night".into(),
            label: "Night".into(),
            enabled: true,
            days: vec![0, 1, 2, 3, 4, 5, 6],
            at_minute: now.minute_of_day(),
            action: ScheduleAction::Off,
        }];
        let s = state_of(engine.handle_request(Request::SetMode { mode: Mode::Static }));
        assert!(s.config.power);

        let s = state_of(engine.handle_request(Request::UpdateConfig { config }));
        assert!(!s.config.power);
        assert_eq!(s.runtime.actual_mode, Mode::Off);

        // A manual change after the boundary wins until the next boundary.
        let s = state_of(engine.handle_request(Request::SetMode { mode: Mode::Static }));
        assert!(s.config.power);
        assert_eq!(s.runtime.actual_mode, Mode::Static);
        let _ = std::fs::remove_dir_all(dir);
    }
}
