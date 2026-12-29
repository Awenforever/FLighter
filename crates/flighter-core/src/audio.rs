//! Audio-reactive rendering math.
//!
//! The OS audio backend (WASAPI) feeds AudioFeatures; this module owns the
//! deterministic envelopes and the four LED styles. Output is linear-light
//! samples so the shared colour pipeline still applies brightness, calibration
//! and the power limiter.

use crate::color::{LinearRgb, MAX_LEDS, Rgb};
use crate::model::AudioMode;

pub const BAND_COUNT: usize = 16;

/// Normalized audio analysis frame. All values are clamped before use.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioFeatures {
    /// Log-spaced bands from bass to treble, each 0..=1.
    pub bands: [f32; BAND_COUNT],
    pub rms: f32,
    pub centroid: f32,
    pub onset: f32,
    pub stereo_balance: f32,
}

impl Default for AudioFeatures {
    fn default() -> Self {
        Self {
            bands: [0.0; BAND_COUNT],
            rms: 0.0,
            centroid: 0.0,
            onset: 0.0,
            stereo_balance: 0.0,
        }
    }
}

/// Three-stop gradient in encoded sRGB; interpolation uses linear light.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub name: &'static str,
    pub stops: [Rgb; 3],
}

/// Curated palettes. Index is persisted in config and normalized modulo 4.
pub const PALETTES: [Palette; 4] = [
    Palette {
        name: "Ember",
        stops: [
            Rgb::new(0xFF, 0x5A, 0x1F),
            Rgb::new(0xFF, 0xB3, 0x47),
            Rgb::new(0xFF, 0xF1, 0xC9),
        ],
    },
    Palette {
        name: "Aurora",
        stops: [
            Rgb::new(0x14, 0xB8, 0xA6),
            Rgb::new(0x63, 0x66, 0xF1),
            Rgb::new(0xF4, 0x72, 0xB6),
        ],
    },
    Palette {
        name: "Ocean",
        stops: [
            Rgb::new(0x0E, 0xA5, 0xE9),
            Rgb::new(0x38, 0xBD, 0xF8),
            Rgb::new(0xA5, 0xF3, 0xFC),
        ],
    },
    Palette {
        name: "Candle",
        stops: [
            Rgb::new(0x6B, 0x3A, 0x1E),
            Rgb::new(0xE7, 0xB0, 0x6A),
            Rgb::new(0xFF, 0xF4, 0xE0),
        ],
    },
];

/// Pick a palette by index, wrapping modulo the palette count.
#[must_use]
pub fn palette(index: usize) -> Palette {
    PALETTES[index % PALETTES.len()]
}

/// Sample a palette gradient at t in 0..=1 in linear light.
#[must_use]
pub fn sample_gradient(palette: &Palette, t: f32) -> LinearRgb {
    let t = if t.is_finite() {
        t.clamp(0.0, 1.0)
    } else {
        0.0
    };
    let scaled = t * 2.0;
    let (a, b, local) = if scaled <= 1.0 {
        (palette.stops[0], palette.stops[1], scaled)
    } else {
        (palette.stops[1], palette.stops[2], scaled - 1.0)
    };
    let start = a.to_linear();
    let end = b.to_linear();
    LinearRgb::new(
        start.r + (end.r - start.r) * local,
        start.g + (end.g - start.g) * local,
        start.b + (end.b - start.b) * local,
    )
}

/// Parameters needed to render an audio frame.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AudioRenderParams {
    pub mode: AudioMode,
    pub palette: u8,
    pub sensitivity: f32,
    pub response_ms: u32,
    pub mirrored: bool,
}

impl Default for AudioRenderParams {
    fn default() -> Self {
        Self {
            mode: AudioMode::Spectrum,
            palette: 0,
            sensitivity: 1.0,
            response_ms: 120,
            mirrored: true,
        }
    }
}

/// Stateful audio envelopes and spatial flow phase.
#[derive(Debug, Clone)]
pub struct AudioRenderer {
    levels: [f32; BAND_COUNT],
    pulse: f32,
    level: f32,
    peak: f32,
    centroid: f32,
    stereo: f32,
    flow_phase: f32,
    last_dt_ms: f32,
    initialized: bool,
}

impl Default for AudioRenderer {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioRenderer {
    #[must_use]
    pub fn new() -> Self {
        Self {
            levels: [0.0; BAND_COUNT],
            pulse: 0.0,
            level: 0.0,
            peak: 0.0,
            centroid: 0.0,
            stereo: 0.0,
            flow_phase: 0.0,
            last_dt_ms: 0.0,
            initialized: false,
        }
    }

    /// Forget envelopes and phase; the next frame initializes immediately.
    pub fn reset(&mut self) {
        *self = Self::new();
    }

    fn update_envelopes(
        &mut self,
        features: &AudioFeatures,
        params: &AudioRenderParams,
        dt_ms: f32,
    ) {
        let sensitivity = if params.sensitivity.is_finite() {
            params.sensitivity.clamp(0.25, 4.0)
        } else {
            1.0
        };
        let decay_tau = params.response_ms.clamp(16, 2000) as f32;
        let dt = if dt_ms.is_finite() {
            dt_ms.clamp(0.0, 1000.0)
        } else {
            0.0
        };
        self.last_dt_ms = dt;
        let mut targets = [0.0_f32; BAND_COUNT];
        for (target, value) in targets.iter_mut().zip(features.bands.iter()) {
            *target = if value.is_finite() {
                (*value * sensitivity).clamp(0.0, 1.0)
            } else {
                0.0
            };
        }
        let rms_target = if features.rms.is_finite() {
            (features.rms * sensitivity).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let onset_target = if features.onset.is_finite() {
            (features.onset * sensitivity).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let centroid_target = if features.centroid.is_finite() {
            features.centroid.clamp(0.0, 1.0)
        } else {
            0.0
        };
        let stereo_target = if features.stereo_balance.is_finite() {
            features.stereo_balance.clamp(-1.0, 1.0)
        } else {
            0.0
        };

        if !self.initialized {
            self.levels = targets;
            self.pulse = onset_target;
            self.level = rms_target;
            self.peak = rms_target;
            self.centroid = centroid_target;
            self.stereo = stereo_target;
            self.initialized = true;
            return;
        }

        for (current, target) in self.levels.iter_mut().zip(targets) {
            *current = approach(*current, target, dt, 20.0, decay_tau);
        }
        self.pulse = if onset_target > self.pulse {
            onset_target
        } else {
            approach(self.pulse, 0.0, dt, 20.0, decay_tau.max(60.0))
        };
        self.level = approach(self.level, rms_target, dt, 25.0, decay_tau);
        self.peak = if self.level > self.peak {
            self.level
        } else {
            approach(self.peak, self.level, dt, 20.0, 1800.0)
        };
        self.centroid = approach(self.centroid, centroid_target, dt, 40.0, decay_tau * 1.5);
        self.stereo = approach(self.stereo, stereo_target, dt, 40.0, decay_tau * 1.5);
    }

    /// Render linear samples into out and return the number of LEDs written.
    ///
    /// out is completely overwritten (up to MAX_LEDS). Pass dt_ms since the
    /// previous call so envelope timing is independent of frame rate.
    pub fn render(
        &mut self,
        features: &AudioFeatures,
        params: &AudioRenderParams,
        dt_ms: f32,
        out: &mut [LinearRgb],
    ) -> usize {
        let count = out.len().min(MAX_LEDS);
        out.fill(LinearRgb::BLACK);
        if count == 0 {
            return 0;
        }
        self.update_envelopes(features, params, dt_ms);
        let faded_palette = palette(usize::from(params.palette));
        match params.mode {
            AudioMode::Spectrum => {
                self.render_spectrum(&faded_palette, params.mirrored, count, out)
            }
            AudioMode::Pulse => self.render_pulse(&faded_palette, params.mirrored, count, out),
            AudioMode::Flow => self.render_flow(&faded_palette, count, out),
            AudioMode::Meter => self.render_meter(&faded_palette, params.mirrored, count, out),
        }
        count
    }

    fn render_spectrum(
        &self,
        palette: &Palette,
        mirrored: bool,
        count: usize,
        out: &mut [LinearRgb],
    ) {
        for (index, slot) in out.iter_mut().take(count).enumerate() {
            let position = led_position(index, count, mirrored);
            let energy = self.sample_band(position);
            let gain = energy.powf(1.2);
            if gain <= 0.002 {
                continue;
            }
            let tone = 0.15 + 0.75 * position;
            *slot = scale(sample_gradient(palette, tone), gain);
        }
    }

    fn render_pulse(&self, palette: &Palette, mirrored: bool, count: usize, out: &mut [LinearRgb]) {
        let low = self.levels[..4].iter().sum::<f32>() / 4.0;
        let intensity = (0.25 * low + 0.75 * self.pulse).clamp(0.0, 1.0);
        if intensity <= 0.002 {
            return;
        }
        let tone = 0.15 + 0.70 * self.centroid;
        let base = sample_gradient(palette, tone);
        for (index, slot) in out.iter_mut().take(count).enumerate() {
            let position = led_position(index, count, mirrored);
            let band = self.sample_band(position);
            let wave = 0.80 + 0.20 * band;
            *slot = scale(base, intensity * wave);
        }
    }

    fn render_flow(&mut self, palette: &Palette, count: usize, out: &mut [LinearRgb]) {
        let intensity = self.level.clamp(0.0, 1.0);
        if intensity > 0.002 {
            for (index, slot) in out.iter_mut().take(count).enumerate() {
                let position = (index as f32 + 0.5) / count as f32;
                let tone = (position + self.flow_phase + 0.35 * self.centroid).rem_euclid(1.0);
                let band_position =
                    (0.5 + 0.5 * (tone * std::f32::consts::TAU).cos()).clamp(0.0, 1.0);
                let band = self.sample_band(band_position);
                let gain = (intensity * (0.35 + 0.65 * band)).clamp(0.0, 1.0);
                *slot = scale(sample_gradient(palette, tone), gain);
            }
        }
        // Advance the phase after drawing the frame. The stereo balance nudges
        // brightness along the strip so left/right material reads spatially.
        let speed = 0.035 + 0.22 * intensity + 0.10 * self.centroid;
        self.flow_phase = (self.flow_phase + self.last_dt_seconds() * speed).rem_euclid(1.0);
        if self.stereo.abs() > 0.05 && intensity > 0.01 {
            let bias = self.stereo.clamp(-1.0, 1.0);
            for (index, slot) in out.iter_mut().take(count).enumerate() {
                let position = (index as f32 + 0.5) / count as f32;
                let weight = 1.0 + 0.35 * bias * (position - 0.5) * 2.0;
                *slot = scale(*slot, weight.clamp(0.5, 1.5));
            }
        }
    }

    fn render_meter(&self, palette: &Palette, mirrored: bool, count: usize, out: &mut [LinearRgb]) {
        let level = self.level.clamp(0.0, 1.0);
        let peak = self.peak.clamp(0.0, 1.0);
        let half_led = 0.5 / count as f32;
        for (index, slot) in out.iter_mut().take(count).enumerate() {
            let position = led_position(index, count, mirrored);
            if position <= level {
                let gain = 0.45 + 0.55 * position;
                *slot = scale(sample_gradient(palette, 0.15 + 0.7 * position), gain);
            } else if (position - peak).abs() <= half_led && peak > 0.002 {
                *slot = scale(sample_gradient(palette, 0.85), 0.6);
            }
        }
    }

    fn sample_band(&self, position: f32) -> f32 {
        let scaled = position.clamp(0.0, 1.0) * (BAND_COUNT - 1) as f32;
        let low = scaled.floor() as usize;
        let high = (low + 1).min(BAND_COUNT - 1);
        let fraction = scaled - low as f32;
        let a = self.levels[low];
        let b = self.levels[high];
        a + (b - a) * fraction
    }

    fn last_dt_seconds(&self) -> f32 {
        self.last_dt_ms / 1000.0
    }

    pub fn seed_flow_phase(&mut self, phase: f32) {
        self.flow_phase = if phase.is_finite() {
            phase.rem_euclid(1.0)
        } else {
            0.0
        };
    }
}

fn approach(current: f32, target: f32, dt_ms: f32, attack_ms: f32, release_ms: f32) -> f32 {
    let tau = if target > current {
        attack_ms
    } else {
        release_ms
    };
    let alpha = 1.0 - (-dt_ms / tau.max(0.001)).exp();
    current + (target - current) * alpha
}

fn led_position(index: usize, count: usize, mirrored: bool) -> f32 {
    let raw = (index as f32 + 0.5) / count as f32;
    if mirrored {
        1.0 - (2.0 * raw - 1.0).abs()
    } else {
        raw
    }
}

fn scale(color: LinearRgb, gain: f32) -> LinearRgb {
    let gain = if gain.is_finite() {
        gain.clamp(0.0, 1.5)
    } else {
        0.0
    };
    LinearRgb::new(color.r * gain, color.g * gain, color.b * gain)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loud_features() -> AudioFeatures {
        let mut bands = [0.0_f32; BAND_COUNT];
        for (index, band) in bands.iter_mut().enumerate() {
            *band = 0.25 + 0.7 * (index as f32 / (BAND_COUNT - 1) as f32);
        }
        AudioFeatures {
            bands,
            rms: 0.8,
            centroid: 0.55,
            onset: 0.9,
            stereo_balance: 0.2,
        }
    }

    fn render(
        renderer: &mut AudioRenderer,
        params: AudioRenderParams,
        features: AudioFeatures,
        dt: f32,
    ) -> Vec<LinearRgb> {
        let mut out = vec![LinearRgb::BLACK; 63];
        renderer.render(&features, &params, dt, &mut out);
        out
    }

    #[test]
    fn palette_endpoints_are_exact_in_linear_light() {
        for p in &PALETTES {
            let low = sample_gradient(p, 0.0);
            let high = sample_gradient(p, 1.0);
            assert!((low.r - p.stops[0].to_linear().r).abs() < 1e-6);
            assert!((high.b - p.stops[2].to_linear().b).abs() < 1e-6);
            let mid = sample_gradient(p, 0.5);
            assert!((mid.r - p.stops[1].to_linear().r).abs() < 1e-6);
        }
    }

    #[test]
    fn silent_input_is_dark_for_all_modes() {
        for mode in [
            AudioMode::Spectrum,
            AudioMode::Pulse,
            AudioMode::Flow,
            AudioMode::Meter,
        ] {
            let mut renderer = AudioRenderer::new();
            let params = AudioRenderParams {
                mode,
                ..AudioRenderParams::default()
            };
            let out = render(&mut renderer, params, AudioFeatures::default(), 16.0);
            assert!(
                out.iter().all(|c| c.r == 0.0 && c.g == 0.0 && c.b == 0.0),
                "{mode:?}"
            );
        }
    }

    #[test]
    fn spectrum_mirrors_when_requested_and_tracks_bands() {
        let features = loud_features();
        let params = AudioRenderParams {
            mode: AudioMode::Spectrum,
            mirrored: true,
            ..AudioRenderParams::default()
        };
        let out = render(&mut AudioRenderer::new(), params, features, 16.0);
        for index in 0..out.len() / 2 {
            let a = out[index];
            let b = out[out.len() - 1 - index];
            assert!((a.r - b.r).abs() < 1e-5);
            assert!((a.g - b.g).abs() < 1e-5);
            assert!((a.b - b.b).abs() < 1e-5);
        }
        assert!(out.iter().any(|c| c.r + c.g + c.b > 0.05));
        let direct_params = AudioRenderParams {
            mode: AudioMode::Spectrum,
            mirrored: false,
            ..AudioRenderParams::default()
        };
        let direct = render(&mut AudioRenderer::new(), direct_params, features, 16.0);
        assert!(
            direct[0].r != direct[direct.len() - 1].r || direct[0].g != direct[direct.len() - 1].g
        );
    }

    #[test]
    fn pulse_reacts_to_onset_and_decays_after_silence() {
        let params = AudioRenderParams {
            mode: AudioMode::Pulse,
            ..AudioRenderParams::default()
        };
        let mut renderer = AudioRenderer::new();
        let first = render(&mut renderer, params, loud_features(), 16.0);
        let energy: f32 = first.iter().map(|c| c.r + c.g + c.b).sum();
        assert!(energy > 0.5);
        let second = render(&mut renderer, params, AudioFeatures::default(), 200.0);
        let second_energy: f32 = second.iter().map(|c| c.r + c.g + c.b).sum();
        assert!(second_energy < energy * 0.2);
    }

    #[test]
    fn flow_advances_phase_and_changes_output() {
        let params = AudioRenderParams {
            mode: AudioMode::Flow,
            ..AudioRenderParams::default()
        };
        let mut renderer = AudioRenderer::new();
        let first = render(&mut renderer, params, loud_features(), 16.0);
        let phase_after_first = renderer.flow_phase;
        let second = render(&mut renderer, params, loud_features(), 200.0);
        assert!(renderer.flow_phase != phase_after_first);
        assert!(first != second);
        assert!(second.iter().all(|c| c.r.is_finite()
            && c.g.is_finite()
            && c.b.is_finite()
            && c.r >= 0.0
            && c.g >= 0.0
            && c.b >= 0.0));
    }

    #[test]
    fn meter_lights_part_of_the_strip_and_holds_peak_marker() {
        let params = AudioRenderParams {
            mode: AudioMode::Meter,
            ..AudioRenderParams::default()
        };
        let mut renderer = AudioRenderer::new();
        let mut features = loud_features();
        features.rms = 0.5;
        let lit = render(&mut renderer, params, features, 16.0);
        let count = lit.iter().filter(|c| c.r + c.g + c.b > 0.01).count();
        assert!(count > 10 && count < 63, "lit={count}");
        // Lowering the level leaves a peak marker beyond the bar for a while.
        let mut quieter = features;
        quieter.rms = 0.2;
        quieter.onset = 0.0;
        let decayed = render(&mut renderer, params, quieter, 100.0);
        assert!(decayed.iter().filter(|c| c.r + c.g + c.b > 0.01).count() > 0);
    }

    #[test]
    fn sensitivity_scales_energy_and_nan_is_ignored() {
        let features = AudioFeatures {
            bands: [f32::NAN; BAND_COUNT],
            rms: f32::NAN,
            centroid: f32::NAN,
            onset: f32::NAN,
            stereo_balance: f32::NAN,
        };
        let params = AudioRenderParams {
            mode: AudioMode::Spectrum,
            sensitivity: f32::NAN,
            ..AudioRenderParams::default()
        };
        let out = render(&mut AudioRenderer::new(), params, features, 16.0);
        assert!(out.iter().all(|c| c.r == 0.0 && c.g == 0.0 && c.b == 0.0));

        let dim = AudioRenderParams {
            sensitivity: 0.25,
            ..AudioRenderParams::default()
        };
        let bright = AudioRenderParams {
            sensitivity: 4.0,
            ..AudioRenderParams::default()
        };
        let low_energy: f32 = render(&mut AudioRenderer::new(), dim, loud_features(), 16.0)
            .iter()
            .map(|c| c.r + c.g + c.b)
            .sum();
        let high_energy: f32 = render(&mut AudioRenderer::new(), bright, loud_features(), 16.0)
            .iter()
            .map(|c| c.r + c.g + c.b)
            .sum();
        assert!(high_energy > low_energy);
    }
}
