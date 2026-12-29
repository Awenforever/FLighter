//! Colour types and the pure LED colour pipeline.
//!
//! All spatial averaging and temporal smoothing happens in linear light. The
//! sRGB transfer function is applied once at the output, followed by an optional
//! gamma tweak and the default per-LED power limiter.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// Maximum number of LEDs supported by one controller layout.
pub const MAX_LEDS: usize = 128;

/// Packed 8-bit sRGB colour.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

/// Error returned when parsing a colour string.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RgbParseError;

impl fmt::Display for RgbParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("expected a colour in #RRGGBB form")
    }
}

impl std::error::Error for RgbParseError {}

impl Rgb {
    pub const BLACK: Self = Self { r: 0, g: 0, b: 0 };
    pub const WHITE: Self = Self {
        r: 255,
        g: 255,
        b: 255,
    };

    #[must_use]
    pub const fn new(r: u8, g: u8, b: u8) -> Self {
        Self { r, g, b }
    }

    /// Parse a colour in #RRGGBB or RRGGBB form. The leading hash is optional.
    pub fn from_hex(input: &str) -> Result<Self, RgbParseError> {
        let text = input.trim();
        let hex = text.strip_prefix('#').unwrap_or(text);
        if hex.len() != 6 || !hex.is_ascii() {
            return Err(RgbParseError);
        }
        let r = u8::from_str_radix(&hex[0..2], 16).map_err(|_| RgbParseError)?;
        let g = u8::from_str_radix(&hex[2..4], 16).map_err(|_| RgbParseError)?;
        let b = u8::from_str_radix(&hex[4..6], 16).map_err(|_| RgbParseError)?;
        Ok(Self { r, g, b })
    }

    #[must_use]
    pub fn to_hex(self) -> String {
        format!("#{:02X}{:02X}{:02X}", self.r, self.g, self.b)
    }

    #[must_use]
    pub fn to_linear(self) -> LinearRgb {
        LinearRgb::new(
            srgb_to_linear(f32::from(self.r) / 255.0),
            srgb_to_linear(f32::from(self.g) / 255.0),
            srgb_to_linear(f32::from(self.b) / 255.0),
        )
    }

    #[must_use]
    pub fn from_linear(linear: LinearRgb) -> Self {
        Self::from_linear_with_gamma(linear, 1.0)
    }

    #[must_use]
    pub fn from_linear_with_gamma(linear: LinearRgb, gamma: f32) -> Self {
        Self {
            r: encode_u8(linear.r, gamma),
            g: encode_u8(linear.g, gamma),
            b: encode_u8(linear.b, gamma),
        }
    }
}

impl fmt::Display for Rgb {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_hex())
    }
}

impl FromStr for Rgb {
    type Err = RgbParseError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::from_hex(s)
    }
}

impl Serialize for Rgb {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_hex())
    }
}

impl<'de> Deserialize<'de> for Rgb {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let text = String::deserialize(deserializer)?;
        Self::from_hex(&text).map_err(|_| serde::de::Error::custom("expected a #RRGGBB colour"))
    }
}

/// Linear-light RGB with nominal 0.0..=1.0 SDR range (HDR input is tone-mapped
/// before it reaches the pipeline).
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct LinearRgb {
    pub r: f32,
    pub g: f32,
    pub b: f32,
}

impl LinearRgb {
    pub const BLACK: Self = Self {
        r: 0.0,
        g: 0.0,
        b: 0.0,
    };

    #[must_use]
    pub const fn new(r: f32, g: f32, b: f32) -> Self {
        Self { r, g, b }
    }

    #[must_use]
    pub fn luminance(self) -> f32 {
        0.2126 * self.r + 0.7152 * self.g + 0.0722 * self.b
    }

    #[must_use]
    pub fn clamped(self) -> Self {
        Self::new(
            self.r.clamp(0.0, 1.0),
            self.g.clamp(0.0, 1.0),
            self.b.clamp(0.0, 1.0),
        )
    }

    /// Area-weighted linear-light average of samples.
    #[must_use]
    pub fn average(samples: &[Self]) -> Self {
        if samples.is_empty() {
            return Self::BLACK;
        }
        let mut sum = Self::BLACK;
        for sample in samples {
            sum.r += sample.r;
            sum.g += sample.g;
            sum.b += sample.b;
        }
        let count = samples.len() as f32;
        Self::new(sum.r / count, sum.g / count, sum.b / count)
    }
}

/// Decode an sRGB-encoded component (0..=1) to linear light.
#[must_use]
pub fn srgb_to_linear(component: f32) -> f32 {
    let c = component.clamp(0.0, 1.0);
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}

/// Encode a linear-light component (0..=1) with the sRGB transfer function.
#[must_use]
pub fn linear_to_srgb(component: f32) -> f32 {
    let c = component.clamp(0.0, 1.0);
    if c <= 0.003_130_8 {
        c * 12.92
    } else {
        1.055 * c.powf(1.0 / 2.4) - 0.055
    }
}

fn encode_u8(linear: f32, gamma: f32) -> u8 {
    let mut encoded = linear_to_srgb(linear);
    if gamma.is_finite() && gamma > 0.0 && (gamma - 1.0).abs() > f32::EPSILON {
        encoded = encoded.powf(1.0 / gamma);
    }
    (encoded.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn lerp(from: LinearRgb, to: LinearRgb, alpha: f32) -> LinearRgb {
    let a = alpha.clamp(0.0, 1.0);
    LinearRgb::new(
        from.r + (to.r - from.r) * a,
        from.g + (to.g - from.g) * a,
        from.b + (to.b - from.b) * a,
    )
}

fn apply_saturation(color: LinearRgb, saturation: f32) -> LinearRgb {
    let lum = color.luminance();
    let s = saturation.clamp(0.0, 2.0);
    LinearRgb::new(
        (lum + (color.r - lum) * s).max(0.0),
        (lum + (color.g - lum) * s).max(0.0),
        (lum + (color.b - lum) * s).max(0.0),
    )
}

/// Owned fixed-capacity LED frame; avoids per-frame allocation on the hot path.
#[derive(Clone, PartialEq, Eq)]
pub struct LedFrame {
    len: u8,
    pixels: [Rgb; MAX_LEDS],
}

impl Default for LedFrame {
    fn default() -> Self {
        Self::black(0)
    }
}

impl fmt::Debug for LedFrame {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LedFrame")
            .field("len", &self.len)
            .field("pixels", &self.as_slice())
            .finish()
    }
}

impl LedFrame {
    #[must_use]
    pub fn black(len: usize) -> Self {
        let len = len.min(MAX_LEDS);
        Self {
            len: len as u8,
            pixels: [Rgb::BLACK; MAX_LEDS],
        }
    }

    #[must_use]
    pub fn from_slice(pixels: &[Rgb]) -> Self {
        let mut frame = Self::black(pixels.len());
        for (slot, pixel) in frame.pixels.iter_mut().zip(pixels.iter()) {
            *slot = *pixel;
        }
        frame
    }

    #[must_use]
    pub fn len(&self) -> usize {
        usize::from(self.len)
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    #[must_use]
    pub fn as_slice(&self) -> &[Rgb] {
        &self.pixels[..usize::from(self.len)]
    }

    #[must_use]
    pub fn as_mut_slice(&mut self) -> &mut [Rgb] {
        &mut self.pixels[..usize::from(self.len)]
    }

    pub fn iter(&self) -> std::slice::Iter<'_, Rgb> {
        self.as_slice().iter()
    }

    pub fn set(&mut self, index: usize, color: Rgb) {
        if index < usize::from(self.len) {
            self.pixels[index] = color;
        }
    }
}

/// User-facing colour processing settings (persisted).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct ColorConfig {
    pub smoothing_tau_ms: f32,
    pub saturation: f32,
    pub gamma: f32,
    pub black_point: f32,
    pub white_balance: [f32; 3],
    pub power_limit: bool,
}

impl Default for ColorConfig {
    fn default() -> Self {
        Self {
            smoothing_tau_ms: 0.0,
            saturation: 1.0,
            gamma: 1.0,
            black_point: 0.0,
            white_balance: [1.0, 1.0, 1.0],
            power_limit: true,
        }
    }
}

impl ColorConfig {
    /// Clamp every field into a safe, finite range.
    pub fn normalize(&mut self) {
        let defaults = Self::default();
        self.smoothing_tau_ms = finite_clamp(
            self.smoothing_tau_ms,
            defaults.smoothing_tau_ms,
            0.0,
            2000.0,
        );
        self.saturation = finite_clamp(self.saturation, defaults.saturation, 0.0, 2.0);
        self.gamma = finite_clamp(self.gamma, defaults.gamma, 0.5, 3.0);
        self.black_point = finite_clamp(self.black_point, defaults.black_point, 0.0, 1.0);
        for (slot, default) in self.white_balance.iter_mut().zip(defaults.white_balance) {
            *slot = finite_clamp(*slot, default, 0.25, 4.0);
        }
    }
}

fn finite_clamp(value: f32, fallback: f32, min: f32, max: f32) -> f32 {
    if value.is_finite() {
        value.clamp(min, max)
    } else {
        fallback
    }
}

/// Stateful temporal smoothing + final per-pixel transform.
#[derive(Debug, Clone)]
pub struct ColorPipeline {
    previous: [LinearRgb; MAX_LEDS],
    primed: bool,
}

impl Default for ColorPipeline {
    fn default() -> Self {
        Self::new()
    }
}

impl ColorPipeline {
    #[must_use]
    pub fn new() -> Self {
        Self {
            previous: [LinearRgb::BLACK; MAX_LEDS],
            primed: false,
        }
    }

    /// Forget the previous frame so the next frame is applied immediately.
    pub fn reset(&mut self) {
        self.previous = [LinearRgb::BLACK; MAX_LEDS];
        self.primed = false;
    }

    /// Process one frame of linear samples into encoded LED values.
    ///
    /// Brightness is 0..=100 and scales linear light. With a zero smoothing
    /// time constant the output is immediate; otherwise smoothing uses a
    /// time-constant filter based on dt_ms, so the feel does not change with
    /// frame rate.
    pub fn process(
        &mut self,
        samples: &[LinearRgb],
        config: &ColorConfig,
        brightness: u8,
        dt_ms: f32,
    ) -> LedFrame {
        let count = samples.len().min(MAX_LEDS);
        let brightness = f32::from(brightness.min(100)) / 100.0;
        let tau = if config.smoothing_tau_ms.is_finite() {
            config.smoothing_tau_ms.max(0.0)
        } else {
            0.0
        };
        let alpha = if tau <= 0.0 || !self.primed {
            1.0
        } else {
            1.0 - (-dt_ms.max(0.0) / tau).exp()
        };

        let mut frame = LedFrame::black(count);
        for (index, sample) in samples.iter().take(count).enumerate() {
            let target = sample.clamped();
            let current = if self.primed && alpha < 1.0 {
                lerp(self.previous[index], target, alpha)
            } else {
                target
            };
            self.previous[index] = current;

            let mut linear = apply_saturation(current, config.saturation);
            linear = LinearRgb::new(
                linear.r * config.white_balance[0],
                linear.g * config.white_balance[1],
                linear.b * config.white_balance[2],
            );
            linear = LinearRgb::new(
                linear.r * brightness,
                linear.g * brightness,
                linear.b * brightness,
            );
            if linear.luminance() < config.black_point {
                linear = LinearRgb::BLACK;
            }
            frame.set(index, Rgb::from_linear_with_gamma(linear, config.gamma));
        }
        self.primed = true;

        if config.power_limit {
            limit_power(frame.as_mut_slice());
        }
        frame
    }
}

/// Default per-LED power protection: keep R+G+B at or below 255.
pub fn limit_power(pixels: &mut [Rgb]) {
    for pixel in pixels {
        let sum = u16::from(pixel.r) + u16::from(pixel.g) + u16::from(pixel.b);
        if sum <= 255 {
            continue;
        }
        let scale = 255.0 / f32::from(sum);
        let mut channels = [
            (f32::from(pixel.r) * scale).round() as u16,
            (f32::from(pixel.g) * scale).round() as u16,
            (f32::from(pixel.b) * scale).round() as u16,
        ];
        while channels[0] + channels[1] + channels[2] > 255 {
            let mut largest = 0;
            for index in 1..3 {
                if channels[index] > channels[largest] {
                    largest = index;
                }
            }
            if channels[largest] == 0 {
                break;
            }
            channels[largest] -= 1;
        }
        *pixel = Rgb::new(channels[0] as u8, channels[1] as u8, channels[2] as u8);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32, tolerance: f32) {
        assert!(
            (actual - expected).abs() <= tolerance,
            "{actual} vs {expected}"
        );
    }

    #[test]
    fn parses_and_formats_hex_colours() {
        assert_eq!(Rgb::from_hex("#ff6a00").unwrap(), Rgb::new(255, 106, 0));
        assert_eq!(Rgb::from_hex("00FF10").unwrap(), Rgb::new(0, 255, 16));
        assert_eq!(Rgb::new(1, 2, 3).to_hex(), "#010203");
        assert!(Rgb::from_hex("#12345").is_err());
        assert!(Rgb::from_hex("#GGGGGG").is_err());
    }

    #[test]
    fn rgb_roundtrips_through_json_as_hex() {
        let value = Rgb::new(255, 180, 110);
        let json = serde_json::to_string(&value).unwrap();
        assert_eq!(json, "\"#FFB46E\"");
        let parsed: Rgb = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed, value);
    }

    #[test]
    fn srgb_roundtrips_for_all_8bit_values() {
        for value in 0..=255_u8 {
            let decoded = srgb_to_linear(f32::from(value) / 255.0);
            let encoded = (linear_to_srgb(decoded) * 255.0).round() as u8;
            assert_eq!(encoded, value);
        }
    }

    #[test]
    fn mixes_red_and_green_in_linear_light_not_encoded_space() {
        let red = Rgb::new(255, 0, 0).to_linear();
        let green = Rgb::new(0, 255, 0).to_linear();
        let mixed = LinearRgb::average(&[red, green]);
        let out = Rgb::from_linear(mixed);
        assert!(
            out.r >= 185 && out.g >= 185,
            "expected bright yellow, got {out:?}"
        );
        assert_eq!(out.b, 0);
        assert!(out.r > 128 && out.g > 128);
    }

    #[test]
    fn power_limiter_caps_every_pixel() {
        let mut pixels = vec![
            Rgb::WHITE,
            Rgb::new(255, 200, 100),
            Rgb::new(100, 100, 100),
            Rgb::BLACK,
        ];
        limit_power(&mut pixels);
        for pixel in &pixels {
            let sum = u16::from(pixel.r) + u16::from(pixel.g) + u16::from(pixel.b);
            assert!(sum <= 255, "{pixel:?} sums to {sum}");
        }
        assert_eq!(pixels[0], Rgb::new(85, 85, 85));
        assert_eq!(pixels[2], Rgb::new(85, 85, 85));
    }

    #[test]
    fn zero_tau_is_immediate_and_positive_tau_smooths() {
        let white = [LinearRgb::new(1.0, 1.0, 1.0)];
        let config = ColorConfig {
            power_limit: false,
            ..ColorConfig::default()
        };
        let mut immediate = ColorPipeline::new();
        let first = immediate.process(&white, &config, 100, 16.0);
        assert_eq!(first.as_slice(), &[Rgb::WHITE]);

        let mut smooth_config = config.clone();
        smooth_config.smoothing_tau_ms = 100.0;
        let mut smooth = ColorPipeline::new();
        // The first frame primes the filter immediately (no fade-in from black).
        let primed = smooth.process(&[LinearRgb::BLACK], &smooth_config, 100, 20.0);
        assert_eq!(primed.as_slice(), &[Rgb::BLACK]);
        let first_step = smooth.process(&white, &smooth_config, 100, 20.0);
        assert!(first_step.as_slice()[0].r > 100 && first_step.as_slice()[0].r < 255);
        let second_step = smooth.process(&white, &smooth_config, 100, 20.0);
        assert!(second_step.as_slice()[0].r > first_step.as_slice()[0].r);
        smooth.reset();
        assert_eq!(
            smooth.process(&white, &smooth_config, 100, 20.0).as_slice(),
            &[Rgb::WHITE]
        );
    }

    #[test]
    fn saturation_and_black_point_are_applied() {
        let red = Rgb::new(255, 0, 0).to_linear();
        let mut config = ColorConfig {
            saturation: 0.0,
            ..ColorConfig::default()
        };
        let mut pipeline = ColorPipeline::new();
        let grey = pipeline.process(&[red], &config, 100, 16.0);
        let p = grey.as_slice()[0];
        assert_eq!(p.r, p.g);
        assert_eq!(p.g, p.b);

        config.saturation = 1.0;
        config.black_point = 0.1;
        let dim = Rgb::new(10, 10, 10).to_linear();
        let dark = pipeline.process(&[dim], &config, 100, 16.0);
        assert_eq!(dark.as_slice()[0], Rgb::BLACK);
    }

    #[test]
    fn brightness_scales_linear_light() {
        let white = [LinearRgb::new(1.0, 1.0, 1.0)];
        let mut pipeline = ColorPipeline::new();
        let config = ColorConfig {
            power_limit: false,
            ..ColorConfig::default()
        };
        let half = pipeline.process(&white, &config, 50, 16.0);
        let expected = (linear_to_srgb(0.5) * 255.0).round() as u8;
        assert_eq!(half.as_slice()[0], Rgb::new(expected, expected, expected));
        assert!(expected > 128);
    }

    #[test]
    fn linear_average_handles_empty_input() {
        assert_eq!(LinearRgb::average(&[]), LinearRgb::BLACK);
        assert_close(linear_to_srgb(0.5), 0.735, 0.01);
    }
}
