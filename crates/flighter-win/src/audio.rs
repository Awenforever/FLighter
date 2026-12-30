//! WASAPI audio capture and FFT feature extraction.
//!
//! The analyzer is pure DSP over interleaved f32 samples and is covered by unit
//! tests with synthetic signals. The worker opens the selected WASAPI endpoint
//! (render loopback for system sound, capture endpoint for microphone) and sends
//! compact AudioFeatures to the engine. It never calls the LED device.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use flighter_core::audio::{AudioFeatures, BAND_COUNT};
use flighter_core::ipc::AudioDeviceOption;
use flighter_core::model::AudioSourceKind;
use realfft::num_complex::Complex32;
use realfft::{RealFftPlanner, RealToComplex};
use wasapi::{DeviceEnumerator, Direction, SampleType, StreamMode, WaveFormat};

pub const SAMPLE_RATE: u32 = 48_000;
pub const CHANNELS: usize = 2;
pub const FFT_SIZE: usize = 1024;
pub const HOP_SIZE: usize = 512;
const MIN_FREQ: f32 = 40.0;
const MAX_FREQ: f32 = 16_000.0;
const DB_FLOOR: f32 = -60.0;

/// Event sent from the audio worker to the engine.
#[derive(Debug, Clone)]
pub enum AudioEvent {
    Ready { device: String },
    Features(AudioFeatures),
    Error(String),
}

/// Pure FFT analyzer converting interleaved stereo samples to AudioFeatures.
pub struct AudioAnalyzer {
    fft: Arc<dyn RealToComplex<f32>>,
    window: Vec<f32>,
    window_sum: f32,
    pending: VecDeque<f32>,
    input: Vec<f32>,
    spectrum: Vec<Complex32>,
    prev_magnitudes: Vec<f32>,
    bin_count: [u32; BAND_COUNT],
    bin_to_band: Vec<Option<usize>>,
    bin_centroid_position: Vec<f32>,
    flux_average: f32,
    has_previous: bool,
    last_balance: f32,
}

impl AudioAnalyzer {
    /// Create the analyzer and precompute its FFT plan, window and band map.
    pub fn new() -> Result<Self, String> {
        let mut planner = RealFftPlanner::<f32>::new();
        let fft = planner.plan_fft_forward(FFT_SIZE);
        let window: Vec<f32> = (0..FFT_SIZE)
            .map(|index| {
                let phase = 2.0 * std::f32::consts::PI * index as f32 / (FFT_SIZE - 1) as f32;
                0.5 - 0.5 * phase.cos()
            })
            .collect();
        let window_sum: f32 = window.iter().sum();
        let half = FFT_SIZE / 2;
        let mut bin_count = [0_u32; BAND_COUNT];
        let mut bin_to_band = vec![None; half + 1];
        let mut bin_centroid_position = vec![0.0_f32; half + 1];
        let log_span = (MAX_FREQ / MIN_FREQ).ln();
        for bin in 1..=half {
            let frequency = bin as f32 * SAMPLE_RATE as f32 / FFT_SIZE as f32;
            if !(MIN_FREQ..=MAX_FREQ).contains(&frequency) {
                continue;
            }
            let position = (frequency / MIN_FREQ).ln() / log_span;
            bin_centroid_position[bin] = position.clamp(0.0, 1.0);
            let band = ((position * BAND_COUNT as f32).floor() as usize).min(BAND_COUNT - 1);
            bin_to_band[bin] = Some(band);
            bin_count[band] += 1;
        }
        let input = fft.make_input_vec();
        let spectrum = fft.make_output_vec();
        let prev_magnitudes = vec![0.0; spectrum.len()];
        Ok(Self {
            fft,
            window,
            window_sum,
            pending: VecDeque::with_capacity(FFT_SIZE * 2),
            input,
            spectrum,
            prev_magnitudes,
            bin_count,
            bin_to_band,
            bin_centroid_position,
            flux_average: 0.0,
            has_previous: false,
            last_balance: 0.0,
        })
    }

    /// Forget history so a restarted stream starts clean.
    pub fn reset(&mut self) {
        self.pending.clear();
        self.prev_magnitudes.fill(0.0);
        self.flux_average = 0.0;
        self.has_previous = false;
        self.last_balance = 0.0;
    }

    /// Push interleaved PCM (f32, confirming to the requested stereo 48 kHz
    /// format) and return the latest analysis frame when a hop is complete.
    pub fn push_interleaved(&mut self, samples: &[f32], channels: usize) -> Option<AudioFeatures> {
        if channels == 0 || samples.is_empty() {
            return None;
        }
        let frames = samples.len() / channels;
        if frames == 0 {
            return None;
        }
        let tail_start = frames * channels;
        let mut left_energy = 0.0_f64;
        let mut right_energy = 0.0_f64;
        for frame in samples[..tail_start].chunks_exact(channels) {
            let mono = frame.iter().copied().sum::<f32>() / channels as f32;
            self.pending.push_back(mono);
            if channels >= 2 {
                left_energy += f64::from(frame[0]) * f64::from(frame[0]);
                right_energy += f64::from(frame[1]) * f64::from(frame[1]);
            }
        }
        if channels >= 2 {
            let left = left_energy.sqrt();
            let right = right_energy.sqrt();
            self.last_balance = if left + right > 1e-9 {
                ((right - left) / (right + left)) as f32
            } else {
                0.0
            };
        } else {
            self.last_balance = 0.0;
        }

        let mut latest = None;
        while self.pending.len() >= FFT_SIZE {
            latest = Some(self.analyze_hop());
            self.pending.drain(..HOP_SIZE);
        }
        latest
    }

    fn analyze_hop(&mut self) -> AudioFeatures {
        let mut raw_energy = 0.0_f64;
        for (index, slot) in self.input.iter_mut().enumerate() {
            let raw = self.pending[index];
            raw_energy += f64::from(raw) * f64::from(raw);
            *slot = raw * self.window[index];
        }
        if self
            .fft
            .process(&mut self.input, &mut self.spectrum)
            .is_err()
        {
            return AudioFeatures::default();
        }

        let scale = 2.0 / self.window_sum.max(1.0);
        let mut band_power = [0.0_f32; BAND_COUNT];
        let mut flux = 0.0_f32;
        let mut centroid_weight = 0.0_f32;
        let mut centroid_sum = 0.0_f32;
        for bin in 1..self.spectrum.len() {
            let magnitude = self.spectrum[bin].norm() * scale;
            let power = magnitude * magnitude;
            if let Some(band) = self.bin_to_band[bin] {
                band_power[band] += power;
                centroid_weight += power;
                centroid_sum += power * self.bin_centroid_position[bin];
            }
            let delta = magnitude - self.prev_magnitudes[bin];
            if delta > 0.0 {
                flux += delta;
            }
            self.prev_magnitudes[bin] = magnitude;
        }

        let mut bands = [0.0_f32; BAND_COUNT];
        for (index, band) in bands.iter_mut().enumerate() {
            let divisor = self.bin_count[index].max(1) as f32;
            let amplitude = (band_power[index] / divisor).sqrt();
            *band = normalized_db(amplitude);
        }

        let rms = ((raw_energy / FFT_SIZE as f64).sqrt()) as f32;
        let rms_normalized = normalized_db(rms);
        let centroid = if centroid_weight > 1e-12 {
            (centroid_sum / centroid_weight).clamp(0.0, 1.0)
        } else {
            0.0
        };

        let onset = if !self.has_previous {
            self.flux_average = flux;
            self.has_previous = true;
            0.0
        } else {
            let ratio = flux / (self.flux_average + 1e-6);
            let value = ((ratio - 0.8) / 2.2).clamp(0.0, 1.0);
            self.flux_average = self.flux_average * 0.94 + flux * 0.06;
            value
        };

        AudioFeatures {
            bands,
            rms: rms_normalized,
            centroid,
            onset,
            stereo_balance: self.last_balance.clamp(-1.0, 1.0),
        }
    }
}

fn normalized_db(amplitude: f32) -> f32 {
    let db = 20.0 * (amplitude.max(1e-9)).log10();
    ((db - DB_FLOOR) / -DB_FLOOR).clamp(0.0, 1.0)
}

/// List available capture sources. Render devices are shown as system-output
/// loopback sources; capture devices are microphone/line inputs.
pub fn list_audio_devices() -> Vec<AudioDeviceOption> {
    let _ = windows_core::init_mta();
    let mut out = Vec::new();
    let Ok(enumerator) = DeviceEnumerator::new() else {
        return out;
    };
    for (kind, direction) in [
        (AudioSourceKind::SystemOutput, Direction::Render),
        (AudioSourceKind::Microphone, Direction::Capture),
    ] {
        let default_id = enumerator
            .get_default_device(direction)
            .ok()
            .and_then(|device| device.get_id().ok());
        let Ok(collection) = enumerator.get_device_collection(direction) else {
            continue;
        };
        for device in &collection {
            let Ok(device) = device else { continue };
            let Ok(id) = device.get_id() else { continue };
            let name = device
                .get_friendlyname()
                .unwrap_or_else(|_| "Audio device".into());
            out.push(AudioDeviceOption {
                id: id.clone(),
                name,
                kind,
                is_default: default_id.as_deref() == Some(id.as_str()),
            });
        }
    }
    out
}

/// Spawn the audio capture worker. It retries on device changes/errors until
/// the stop flag is set. The thread initializes COM itself.
pub fn spawn_audio_worker(
    source: AudioSourceKind,
    device_id: Option<String>,
    emit: impl Fn(AudioEvent) + Send + 'static,
    stop: Arc<AtomicBool>,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("flighter-audio".into())
        .spawn(move || audio_thread(source, device_id, emit, stop))
        .expect("spawn audio worker")
}

fn audio_thread(
    source: AudioSourceKind,
    device_id: Option<String>,
    emit: impl Fn(AudioEvent),
    stop: Arc<AtomicBool>,
) {
    let _ = windows_core::init_mta();
    let mut analyzer = match AudioAnalyzer::new() {
        Ok(analyzer) => analyzer,
        Err(error) => {
            emit(AudioEvent::Error(error));
            return;
        }
    };
    while !stop.load(Ordering::Relaxed) {
        if let Err(error) =
            run_capture_session(source, device_id.as_deref(), &mut analyzer, &emit, &stop)
        {
            emit(AudioEvent::Error(error));
        }
        analyzer.reset();
        for _ in 0..8 {
            if stop.load(Ordering::Relaxed) {
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
}

fn werr<T>(result: Result<T, wasapi::WasapiError>, context: &str) -> Result<T, String> {
    result.map_err(|error| format!("{context}: {error}"))
}

fn open_device(
    enumerator: &DeviceEnumerator,
    source: AudioSourceKind,
    device_id: Option<&str>,
) -> Result<wasapi::Device, String> {
    let direction = match source {
        AudioSourceKind::SystemOutput => Direction::Render,
        AudioSourceKind::Microphone => Direction::Capture,
    };
    if let Some(wanted) = device_id {
        let collection = werr(
            enumerator.get_device_collection(direction),
            "enumerate audio devices",
        )?;
        for device in &collection {
            let Ok(device) = device else { continue };
            let Ok(id) = device.get_id() else { continue };
            if id == wanted {
                return Ok(device);
            }
        }
        if let Ok(device) = enumerator.get_default_device(direction)
            && device.get_id().ok().as_deref() == Some(wanted)
        {
            return Ok(device);
        }
        // Chosen device disappeared: fall through to the current default.
    }
    werr(
        enumerator.get_default_device(direction),
        "open default audio device",
    )
}

fn run_capture_session(
    source: AudioSourceKind,
    device_id: Option<&str>,
    analyzer: &mut AudioAnalyzer,
    emit: &impl Fn(AudioEvent),
    stop: &AtomicBool,
) -> Result<(), String> {
    let enumerator = werr(DeviceEnumerator::new(), "create audio device enumerator")?;
    let device = open_device(&enumerator, source, device_id)?;
    let name = device
        .get_friendlyname()
        .unwrap_or_else(|_| "Audio device".into());
    let mut audio_client = werr(device.get_iaudioclient(), "get audio client")?;
    let desired = WaveFormat::new(
        32,
        32,
        SampleType::Float,
        SAMPLE_RATE as usize,
        CHANNELS,
        None,
    );
    let (_, min_time) = werr(audio_client.get_device_period(), "get audio device period")?;
    let mode = StreamMode::EventsShared {
        autoconvert: true,
        buffer_duration_hns: min_time,
    };
    // For a render endpoint, Direction::Capture is the loopback path.
    werr(
        audio_client.initialize_client(&desired, Direction::Capture, mode, None),
        "initialize audio stream",
    )?;
    let event = werr(audio_client.set_get_eventhandle(), "get audio event handle")?;
    let capture = werr(audio_client.get_audiocaptureclient(), "get capture client")?;
    werr(audio_client.start_stream(), "start audio stream")?;
    emit(AudioEvent::Ready { device: name });

    let mut byte_buffer = vec![0_u8; 16_384 * CHANNELS * 4];
    let mut sample_buffer = Vec::<f32>::new();
    let result = (|| -> Result<(), String> {
        loop {
            if stop.load(Ordering::Relaxed) {
                return Ok(());
            }
            match event.wait_for_event(80) {
                Ok(()) => {}
                Err(wasapi::WasapiError::EventTimeout) => {
                    // Loopback endpoints stop delivering packets while the
                    // system is silent. Feed silence so envelopes and the
                    // onset baseline keep advancing instead of freezing.
                    sample_buffer.clear();
                    sample_buffer.resize(HOP_SIZE * CHANNELS, 0.0);
                    if let Some(features) = analyzer.push_interleaved(&sample_buffer, CHANNELS) {
                        emit(AudioEvent::Features(features));
                    }
                    continue;
                }
                Err(error) => return Err(format!("wait for audio event: {error}")),
            }
            loop {
                match capture.read_from_device(&mut byte_buffer) {
                    Ok((frames, info)) => {
                        if frames == 0 {
                            break;
                        }
                        let frames = frames as usize;
                        if info.flags.silent {
                            sample_buffer.clear();
                            sample_buffer.resize(frames * CHANNELS, 0.0);
                        } else {
                            sample_buffer.clear();
                            sample_buffer.extend(
                                byte_buffer[..frames * CHANNELS * 4]
                                    .as_chunks::<4>()
                                    .0
                                    .iter()
                                    .map(|bytes| f32::from_le_bytes(*bytes)),
                            );
                        }
                        if let Some(features) = analyzer.push_interleaved(&sample_buffer, CHANNELS)
                        {
                            emit(AudioEvent::Features(features));
                        }
                    }
                    Err(wasapi::WasapiError::DataLengthTooShort { expected, .. }) => {
                        byte_buffer.resize(expected.max(1) * CHANNELS * 4, 0);
                        sample_buffer.reserve(expected * CHANNELS);
                        continue;
                    }
                    Err(error) => return Err(format!("read audio data: {error}")),
                }
                // One packet per event in shared mode.
                break;
            }
        }
    })();
    let _ = audio_client.stop_stream();
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stereo_sine(frames: usize, amplitude: f32, frequency: f32, left_only: bool) -> Vec<f32> {
        let mut out = Vec::with_capacity(frames * 2);
        let mut phase = 0.0_f32;
        for _ in 0..frames {
            let value = amplitude * phase.sin();
            phase += 2.0 * std::f32::consts::PI * frequency / SAMPLE_RATE as f32;
            if phase > std::f32::consts::TAU {
                phase -= std::f32::consts::TAU;
            }
            out.push(value);
            out.push(if left_only { 0.0 } else { value });
        }
        out
    }

    fn feed(
        analyzer: &mut AudioAnalyzer,
        frames: usize,
        signal: &[f32],
        block_frames: usize,
    ) -> Vec<AudioFeatures> {
        let mut features = Vec::new();
        for block in signal.chunks(block_frames * 2) {
            let _ = frames;
            if let Some(frame) = analyzer.push_interleaved(block, 2) {
                features.push(frame);
            }
        }
        features
    }

    #[test]
    #[ignore]
    fn diagnose_capture_mix_formats() {
        let _ = windows_core::init_mta();
        let enumerator = DeviceEnumerator::new().unwrap();
        let default = enumerator.get_default_device(Direction::Capture).unwrap();
        for device in [default] {
            let name = device.get_friendlyname().unwrap_or_default();
            println!("DEFAULT CAPTURE: {name}");
            let client = device.get_iaudioclient().unwrap();
            let period = client.get_device_period();
            println!("   device_period: {period:?}");
            let (def_time, min_time) = period.unwrap_or((100000, 30000));
            let mix = client.get_mixformat().unwrap();
            println!(
                "   mix: rate={} ch={} bits={} block={}",
                mix.get_samplespersec(),
                mix.get_nchannels(),
                mix.get_bitspersample(),
                mix.get_blockalign()
            );
            let desired = WaveFormat::new(32, 32, SampleType::Float, SAMPLE_RATE as usize, CHANNELS, None);
            let attempts: Vec<(&str, WaveFormat, StreamMode)> = vec![
                ("events 48k2 auto min", desired.clone(), StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: min_time }),
                ("events 48k2 auto def", desired.clone(), StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: def_time }),
                ("events 48k2 auto 0", desired.clone(), StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: 0 }),
                ("events 48k2 auto 2def", desired.clone(), StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: def_time * 2 }),
                ("events 44100/2 auto min", WaveFormat::new(32, 32, SampleType::Float, 44100, 2, None), StreamMode::EventsShared { autoconvert: true, buffer_duration_hns: min_time }),
                ("events mix auto=false def", mix.clone(), StreamMode::EventsShared { autoconvert: false, buffer_duration_hns: def_time }),
                ("events mix auto=false 0", mix.clone(), StreamMode::EventsShared { autoconvert: false, buffer_duration_hns: 0 }),
                ("polling mix auto=false def", mix.clone(), StreamMode::PollingShared { autoconvert: false, buffer_duration_hns: def_time }),
                ("polling 48k2 auto def", desired.clone(), StreamMode::PollingShared { autoconvert: true, buffer_duration_hns: def_time }),
            ];
            for (label, fmt, mode) in attempts {
                let mut c = device.get_iaudioclient().unwrap();
                let r = c.initialize_client(&fmt, Direction::Capture, mode, None);
                println!("   {label}: {:?}", r.as_ref().map(|()| "OK").map_err(|e| e.to_string()));
                if r.is_ok() {
                    let _ = c.stop_stream();
                }
            }
        }
    }

    #[test]
    fn silence_has_no_energy_and_no_onset() {
        let mut analyzer = AudioAnalyzer::new().unwrap();
        let silence = vec![0.0_f32; 4800 * 2];
        let features = feed(&mut analyzer, 4800, &silence, 480);
        assert!(!features.is_empty());
        let last = features.last().unwrap();
        assert!(last.rms < 0.01);
        assert!(last.onset <= 0.01);
        assert!(last.bands.iter().all(|band| *band < 0.01));
        assert_eq!(last.centroid, 0.0);
    }

    #[test]
    fn one_khz_sine_produces_expected_band_energy_and_centroid() {
        let mut analyzer = AudioAnalyzer::new().unwrap();
        let signal = stereo_sine(24_000, 0.5, 1000.0, false);
        let features = feed(&mut analyzer, 24_000, &signal, 480);
        assert!(features.len() > 30);
        let steady = &features[features.len() / 2];
        assert!(steady.rms > 0.5, "rms={}", steady.rms);
        let (max_band, _) = steady
            .bands
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.partial_cmp(b.1).unwrap())
            .unwrap();
        assert!((7..=10).contains(&max_band), "max_band={max_band}");
        assert!(
            (0.35..0.75).contains(&steady.centroid),
            "centroid={}",
            steady.centroid
        );
    }

    #[test]
    fn onset_rises_at_a_burst_and_stereo_balance_follows_left_channel() {
        let mut analyzer = AudioAnalyzer::new().unwrap();
        let silence = vec![0.0_f32; 480 * 2 * 8];
        let _ = feed(&mut analyzer, 3840, &silence, 480);
        let burst = stereo_sine(480 * 8, 0.6, 1000.0, true);
        let features = feed(&mut analyzer, 3840, &burst, 480);
        assert!(features.iter().any(|frame| frame.onset > 0.1));
        let with_signal = features.iter().find(|frame| frame.rms > 0.2).unwrap();
        assert!(
            with_signal.stereo_balance < -0.5,
            "balance={}",
            with_signal.stereo_balance
        );
    }

    #[test]
    fn energy_falls_after_signal_stops() {
        let mut analyzer = AudioAnalyzer::new().unwrap();
        let signal = stereo_sine(24_000, 0.5, 1000.0, false);
        let _ = feed(&mut analyzer, 24_000, &signal, 480);
        let silence = vec![0.0_f32; 480 * 2 * 20];
        let tail = feed(&mut analyzer, 9600, &silence, 480);
        let last = tail.last().unwrap();
        assert!(last.rms < 0.1, "rms={}", last.rms);
        assert!(last.bands.iter().all(|band| *band < 0.1));
    }

    #[test]
    fn handles_empty_and_odd_buffers_without_panicking() {
        let mut analyzer = AudioAnalyzer::new().unwrap();
        assert!(analyzer.push_interleaved(&[], 2).is_none());
        assert!(analyzer.push_interleaved(&[0.0; 3], 2).is_none());
        let mut analyzer = AudioAnalyzer::new().unwrap();
        let mut features = Vec::new();
        for _ in 0..80 {
            if let Some(frame) = analyzer.push_interleaved(&[0.1, -0.1], 2) {
                features.push(frame);
            }
        }
        assert!(
            features.is_empty()
                || features
                    .iter()
                    .all(|frame| frame.bands.iter().all(|b| b.is_finite()))
        );
    }
}