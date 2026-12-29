//! Physical LED layout and screen sampling zones.
//!
//! The default three-edge proportions (17/29/17 for 63 LEDs) match the target
//! hardware. Wire order is the order used by the controller:
//! left bottom-to-top, top left-to-right, right top-to-bottom, bottom right-to-left.
//! Set reverse to mirror the whole sequence when the strip is installed or wired
//! the other way.

use serde::{Deserialize, Serialize};

use crate::color::MAX_LEDS;

pub const DEFAULT_DEPTH_PERCENT: f32 = 12.0;

/// Number of LEDs on each physical screen edge.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EdgeCounts {
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
}

impl EdgeCounts {
    #[must_use]
    pub fn total(&self) -> usize {
        usize::from(self.left)
            + usize::from(self.top)
            + usize::from(self.right)
            + usize::from(self.bottom)
    }

    /// Distribute a reported LED count across the three edges using the
    /// reference 17/29/17 proportions and largest-remainder rounding.
    #[must_use]
    pub fn default_for(led_count: usize) -> Self {
        let count = led_count.min(MAX_LEDS) as u32;
        if count == 0 {
            return Self::default();
        }
        const WEIGHTS: [u32; 3] = [17, 29, 17];
        const TOTAL_WEIGHT: u32 = 63;
        let mut values = [0_u32; 3];
        let mut remainders = [0_u32; 3];
        for (index, weight) in WEIGHTS.iter().enumerate() {
            let numerator = count * weight;
            values[index] = numerator / TOTAL_WEIGHT;
            remainders[index] = numerator % TOTAL_WEIGHT;
        }
        let mut leftover = count - values.iter().sum::<u32>();
        let mut bumped = [false; 3];
        while leftover > 0 {
            let mut best: Option<usize> = None;
            for index in 0..3 {
                if bumped[index] {
                    continue;
                }
                if best.is_none_or(|current| remainders[index] > remainders[current]) {
                    best = Some(index);
                }
            }
            let Some(index) = best else { break };
            values[index] += 1;
            bumped[index] = true;
            leftover -= 1;
        }
        Self {
            left: values[0] as u16,
            top: values[1] as u16,
            right: values[2] as u16,
            bottom: 0,
        }
    }
}

/// Persisted layout settings. With auto enabled, the edge counts follow the
/// LED count reported by the device; manually edited counts are used only when
/// their total still matches the device.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct LayoutConfig {
    pub auto: bool,
    pub left: u16,
    pub top: u16,
    pub right: u16,
    pub bottom: u16,
    pub depth_percent: f32,
    pub reverse: bool,
}

impl Default for LayoutConfig {
    fn default() -> Self {
        let counts = EdgeCounts::default_for(63);
        Self {
            auto: true,
            left: counts.left,
            top: counts.top,
            right: counts.right,
            bottom: counts.bottom,
            depth_percent: DEFAULT_DEPTH_PERCENT,
            reverse: false,
        }
    }
}

impl LayoutConfig {
    pub fn normalize(&mut self) {
        if !self.depth_percent.is_finite() {
            self.depth_percent = DEFAULT_DEPTH_PERCENT;
        }
        self.depth_percent = self.depth_percent.clamp(1.0, 45.0);
        if !self.auto && self.counts().total() == 0 {
            self.auto = true;
        }
    }

    #[must_use]
    pub fn counts(&self) -> EdgeCounts {
        EdgeCounts {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }

    /// Resolve the layout for a device-reported LED count.
    #[must_use]
    pub fn resolve(&self, led_count: usize) -> EdgeCounts {
        if !self.auto && self.counts().total() == led_count && led_count > 0 {
            self.counts()
        } else {
            EdgeCounts::default_for(led_count)
        }
    }
}

/// Normalised screen-space rectangle sampled for one LED.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct LedZone {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl LedZone {
    #[must_use]
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    #[must_use]
    pub fn center(&self) -> (f32, f32) {
        (self.x + self.w * 0.5, self.y + self.h * 0.5)
    }
}

/// Build one sampling zone per LED in controller wire order.
#[must_use]
pub fn led_zones(counts: EdgeCounts, depth_fraction: f32, reverse: bool) -> Vec<LedZone> {
    let depth = if depth_fraction.is_finite() {
        depth_fraction.clamp(0.0, 0.45)
    } else {
        0.0
    };
    let mut zones = Vec::with_capacity(counts.total());

    if counts.left > 0 {
        let count = f32::from(counts.left);
        for index in 0..counts.left {
            let i = f32::from(index);
            zones.push(LedZone::new(
                0.0,
                1.0 - (i + 1.0) / count,
                depth,
                1.0 / count,
            ));
        }
    }
    if counts.top > 0 {
        let count = f32::from(counts.top);
        for index in 0..counts.top {
            let i = f32::from(index);
            zones.push(LedZone::new(i / count, 0.0, 1.0 / count, depth));
        }
    }
    if counts.right > 0 {
        let count = f32::from(counts.right);
        for index in 0..counts.right {
            let i = f32::from(index);
            zones.push(LedZone::new(1.0 - depth, i / count, depth, 1.0 / count));
        }
    }
    if counts.bottom > 0 {
        let count = f32::from(counts.bottom);
        for index in 0..counts.bottom {
            let i = f32::from(index);
            zones.push(LedZone::new(
                1.0 - (i + 1.0) / count,
                1.0 - depth,
                1.0 / count,
                depth,
            ));
        }
    }

    if reverse {
        zones.reverse();
    }
    zones
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_close(actual: f32, expected: f32) {
        assert!((actual - expected).abs() < 1e-6, "{actual} vs {expected}");
    }

    #[test]
    fn reference_layout_is_17_29_17_for_63_leds() {
        let counts = EdgeCounts::default_for(63);
        assert_eq!(
            counts,
            EdgeCounts {
                left: 17,
                top: 29,
                right: 17,
                bottom: 0
            }
        );
    }

    #[test]
    fn default_distribution_always_sums_to_requested_count() {
        for count in 0..=MAX_LEDS {
            let counts = EdgeCounts::default_for(count);
            assert_eq!(counts.total(), count, "count={count}");
            assert_eq!(counts.bottom, 0);
        }
    }

    #[test]
    fn custom_layout_is_only_used_when_total_matches() {
        let layout = LayoutConfig {
            auto: false,
            left: 10,
            top: 10,
            right: 10,
            bottom: 0,
            ..LayoutConfig::default()
        };
        assert_eq!(layout.resolve(30).left, 10);
        let fallback = layout.resolve(63);
        assert_eq!(fallback.total(), 63);
        assert_eq!(fallback, EdgeCounts::default_for(63));
    }

    #[test]
    fn zones_cover_the_strip_in_wire_order() {
        let counts = EdgeCounts {
            left: 2,
            top: 3,
            right: 2,
            bottom: 2,
        };
        let zones = led_zones(counts, 0.1, false);
        assert_eq!(zones.len(), 9);
        // Left edge starts at the bottom.
        assert_close(zones[0].x, 0.0);
        assert_close(zones[0].y, 0.5);
        assert_close(zones[0].w, 0.1);
        assert_close(zones[0].h, 0.5);
        // Top edge starts at the left.
        assert_close(zones[2].x, 0.0);
        assert_close(zones[2].y, 0.0);
        assert_close(zones[2].w, 1.0 / 3.0);
        assert_close(zones[2].h, 0.1);
        // Right edge starts at the top.
        assert_close(zones[5].x, 0.9);
        assert_close(zones[5].y, 0.0);
        // Bottom edge starts at the right.
        assert_close(zones[7].x, 0.5);
        assert_close(zones[7].y, 0.9);
        assert_close(zones[7].w, 0.5);
        assert_close(zones[8].x, 0.0);
    }

    #[test]
    fn reverse_flips_the_wire_order() {
        let counts = EdgeCounts::default_for(63);
        let forward = led_zones(counts, 0.12, false);
        let mut backward = led_zones(counts, 0.12, true);
        backward.reverse();
        assert_eq!(forward, backward);
        let (cx, cy) = led_zones(counts, 0.12, false)[0].center();
        assert_close(cx, 0.06);
        assert_close(cy, 1.0 - 0.5 / 17.0);
    }

    #[test]
    fn zones_are_zero_when_no_leds() {
        assert!(led_zones(EdgeCounts::default(), 0.12, false).is_empty());
    }
}
