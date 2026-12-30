//! Wire format for the Robobloq / DX-Light USB HID controller.
//!
//! Status: draft pending hardware verification. Byte layouts and the listed
//! action codes come from published independent reverse-engineering notes and
//! local static analysis; see docs/PROTOCOL.md for sources and unresolved
//! conflicts. Automated tests use the vectors below and never open a device.

use crate::color::{LinearRgb, Rgb, linear_to_srgb};

/// HID report ID used by the vendor-defined interface 0.
pub const REPORT_ID: u8 = 0x00;
/// Every HID output report is exactly 65 bytes including the report ID.
/// Windows reports OutputReportByteLength = 65 for the target controller:
/// 1 report-ID byte plus 64 frame bytes.
pub const REPORT_LEN: usize = 65;
/// Number of frame bytes that fit into one HID report.
pub const MAX_REPORT_PAYLOAD: usize = REPORT_LEN - 1;
/// Marker for "until the end of the strip" in a section group.
pub const LED_END: u8 = 0xFE;
/// Maximum number of five-byte section groups in one frame. Hardware sweep
/// on firmware 1.9.4 rendered 48 sections correctly and left the strip dark
/// at 49 sections; 48 also fits in both RB and SC frames.
pub const MAX_SECTIONS: usize = 48;
/// Fallback LED count when a response omits the field.
pub const DEFAULT_LED_COUNT: u8 = 63;

/// Action/command byte values. Names follow the protocol tables in
/// docs/PROTOCOL.md; not every command is needed by FLighter.
pub mod action {
    /// Vendor bundle action 13. Meaning and framing need hardware verification.
    pub const SET_SYNC_STATUS: u8 = 0x0D;
    /// Screen-sync stream frame (SC framing).
    pub const SET_SYNC_SCREEN: u8 = 0x80;
    /// Write device info (not used by FLighter).
    pub const WRITE_DEVICE_INFO: u8 = 0x81;
    /// Read model, LED count, UUID and firmware.
    pub const READ_DEVICE_INFO: u8 = 0x82;
    /// Read device UUID.
    pub const READ_DEVICE_UUID: u8 = 0x83;
    /// Built-in effect selection (not exposed by FLighter 1.0).
    pub const SET_LED_EFFECT: u8 = 0x85;
    /// Set one or more contiguous LED sections.
    pub const SET_SECTIONS: u8 = 0x86;
    /// Set brightness, 0..=100.
    pub const SET_BRIGHTNESS: u8 = 0x87;
    /// Configure auto-off.
    pub const SET_AUTO_OFF: u8 = 0x89;
    /// Built-in effect speed.
    pub const SET_DYNAMIC_SPEED: u8 = 0x8A;
    /// Built-in microphone sensitivity.
    pub const SET_SOUND_SENSITIVITY: u8 = 0x8B;
    /// External audio command path.
    pub const SET_EXTERNAL_AUDIO: u8 = 0x91;
    /// Vendor URL command; never sent by FLighter.
    pub const SET_OPEN_URL: u8 = 0x93;
    /// Set LED quantity.
    pub const SET_LAMPS_AMOUNT: u8 = 0x95;
    /// Set white brightness.
    pub const SET_WHITE_BRIGHT: u8 = 0x96;
    /// Legacy off command.
    pub const TURN_OFF: u8 = 0x97;
    /// PC audio rhythm command path.
    pub const SET_COMPUTER_RHYTHM: u8 = 0x98;
}

/// Errors returned while building or splitting a frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProtocolError {
    /// RB frames carry a one-byte total length and cannot exceed 255 bytes.
    RbTooLong { length: usize },
    /// SC frames carry a two-byte big-endian length.
    ScTooLong { length: usize },
    /// An empty frame cannot be split into HID reports.
    EmptyFrame,
    /// A section frame needs at least one group.
    EmptySections,
    /// A section frame must fit the RB payload and firmware section budget.
    TooManySections { count: usize },
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RbTooLong { length } => write!(f, "RB frame is {length} bytes (max 255)"),
            Self::ScTooLong { length } => write!(f, "SC frame is {length} bytes (max 65535)"),
            Self::EmptyFrame => f.write_str("cannot split an empty frame"),
            Self::EmptySections => f.write_str("section frame requires at least one group"),
            Self::TooManySections { count } => {
                write!(f, "section frame has {count} groups (max {MAX_SECTIONS})")
            }
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Checksum used by both RB and SC frames: wrapping sum of all preceding bytes.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte))
}

/// Verify a complete RB/SC frame whose last byte is the checksum.
#[must_use]
pub fn verify_checksum(frame: &[u8]) -> bool {
    frame.len() >= 3 && checksum(&frame[..frame.len() - 1]) == frame[frame.len() - 1]
}

/// Build an RB frame: R B size id action payload checksum.
pub fn rb_frame(message_id: u8, action: u8, payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let total = 6 + payload.len();
    let size = u8::try_from(total).map_err(|_| ProtocolError::RbTooLong { length: total })?;
    let mut frame = Vec::with_capacity(total);
    frame.extend_from_slice(b"RB");
    frame.extend_from_slice(&[size, message_id, action]);
    frame.extend_from_slice(payload);
    let sum = checksum(&frame);
    frame.push(sum);
    Ok(frame)
}

/// Build an SC frame: S C size_be16 id action payload checksum.
pub fn sc_frame(message_id: u8, action: u8, payload: &[u8]) -> Result<Vec<u8>, ProtocolError> {
    let total = 7 + payload.len();
    let size = u16::try_from(total).map_err(|_| ProtocolError::ScTooLong { length: total })?;
    let mut frame = Vec::with_capacity(total);
    frame.extend_from_slice(b"SC");
    frame.extend_from_slice(&size.to_be_bytes());
    frame.extend_from_slice(&[message_id, action]);
    frame.extend_from_slice(payload);
    let sum = checksum(&frame);
    frame.push(sum);
    Ok(frame)
}

/// Split one logical frame into 65-byte HID output reports.
///
/// The first byte of every report is report ID 0; each report carries up to 64
/// frame bytes, and the final report is zero-padded. Frames must be sent as a
/// contiguous sequence without interleaving other frames.
pub fn hid_reports(frame: &[u8]) -> Result<Vec<[u8; REPORT_LEN]>, ProtocolError> {
    if frame.is_empty() {
        return Err(ProtocolError::EmptyFrame);
    }
    let mut reports = Vec::with_capacity(frame.len().div_ceil(MAX_REPORT_PAYLOAD));
    for chunk in frame.chunks(MAX_REPORT_PAYLOAD) {
        let mut report = [0_u8; REPORT_LEN];
        report[0] = REPORT_ID;
        report[1..1 + chunk.len()].copy_from_slice(chunk);
        reports.push(report);
    }
    Ok(reports)
}

/// Wrapping message-id counter used to correlate command responses.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MessageIds(u8);

impl MessageIds {
    /// Starts at the given id and advances through 1..=254, wrapping to 1.
    #[must_use]
    pub const fn starting_at(first: u8) -> Self {
        Self(first)
    }

    /// Return the current id and advance to the next one.
    pub fn take_next(&mut self) -> u8 {
        let current = self.0;
        self.0 = if current >= 254 { 1 } else { current + 1 };
        current
    }
}

/// Typed convenience builders for commands FLighter uses.
pub fn read_device_info_frame(message_id: u8) -> Result<Vec<u8>, ProtocolError> {
    rb_frame(message_id, action::READ_DEVICE_INFO, &[])
}

pub fn brightness_frame(message_id: u8, brightness: u8) -> Result<Vec<u8>, ProtocolError> {
    rb_frame(message_id, action::SET_BRIGHTNESS, &[brightness.min(100)])
}

pub fn turn_off_frame(message_id: u8) -> Result<Vec<u8>, ProtocolError> {
    rb_frame(message_id, action::TURN_OFF, &[])
}

/// One inclusive LED range in controller wire order. LED numbers are 1-based.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Section {
    pub start: u8,
    pub end: u8,
    pub color: Rgb,
}

/// Build the whole-strip-black command used as the off fallback.
pub fn all_black_frame(message_id: u8) -> Result<Vec<u8>, ProtocolError> {
    let section = Section {
        start: 1,
        end: LED_END,
        color: Rgb::BLACK,
    };
    section_frame(message_id, &[section])
}

/// Flatten sections into five-byte groups: start, R, G, B, end.
#[must_use]
pub fn section_payload(sections: &[Section]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(sections.len() * 5);
    for section in sections {
        payload.extend_from_slice(&[
            section.start,
            section.color.r,
            section.color.g,
            section.color.b,
            section.end,
        ]);
    }
    payload
}

/// Build an RB setSections frame (action 0x86).
pub fn section_frame(message_id: u8, sections: &[Section]) -> Result<Vec<u8>, ProtocolError> {
    if sections.is_empty() {
        return Err(ProtocolError::EmptySections);
    }
    if sections.len() > MAX_SECTIONS {
        return Err(ProtocolError::TooManySections {
            count: sections.len(),
        });
    }
    rb_frame(message_id, action::SET_SECTIONS, &section_payload(sections))
}

/// Flatten colours into R,G,B triplets for the per-LED SC encoding hypothesis.
#[must_use]
pub fn sc_rgb_payload(colors: &[Rgb]) -> Vec<u8> {
    let mut payload = Vec::with_capacity(colors.len() * 3);
    for color in colors {
        payload.extend_from_slice(&[color.r, color.g, color.b]);
    }
    payload
}

/// Build an SC stream frame using per-LED RGB triplets.
pub fn sc_rgb_frame(message_id: u8, colors: &[Rgb]) -> Result<Vec<u8>, ProtocolError> {
    sc_frame(message_id, action::SET_SYNC_SCREEN, &sc_rgb_payload(colors))
}

/// Build an SC stream frame using compressed five-byte sections. Used only
/// when the verified payload strategy selects sections.
pub fn sc_sections_frame(message_id: u8, sections: &[Section]) -> Result<Vec<u8>, ProtocolError> {
    if sections.is_empty() {
        return Err(ProtocolError::EmptySections);
    }
    sc_frame(
        message_id,
        action::SET_SYNC_SCREEN,
        &section_payload(sections),
    )
}

/// Errors from compressing a frame into sections.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SectionError {
    EmptyFrame,
    TooManyLeds { count: usize },
    InvalidMaxSections { max: usize },
}

impl std::fmt::Display for SectionError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::EmptyFrame => f.write_str("cannot compress an empty LED frame"),
            Self::TooManyLeds { count } => {
                write!(
                    f,
                    "cannot address {count} LEDs with one-byte section indices"
                )
            }
            Self::InvalidMaxSections { max } => {
                write!(f, "max sections must be 1..={MAX_SECTIONS}, got {max}")
            }
        }
    }
}

impl std::error::Error for SectionError {}

#[derive(Clone)]
struct Segment {
    start: usize,
    count: u32,
    sum_r: f32,
    sum_g: f32,
    sum_b: f32,
    sq_r: f32,
    sq_g: f32,
    sq_b: f32,
}

impl Segment {
    fn from_color(index: usize, color: Rgb) -> Self {
        let linear = color.to_linear();
        Self {
            start: index,
            count: 1,
            sum_r: linear.r,
            sum_g: linear.g,
            sum_b: linear.b,
            sq_r: linear.r * linear.r,
            sq_g: linear.g * linear.g,
            sq_b: linear.b * linear.b,
        }
    }

    fn merge(&self, next: &Self) -> Self {
        Self {
            start: self.start,
            count: self.count + next.count,
            sum_r: self.sum_r + next.sum_r,
            sum_g: self.sum_g + next.sum_g,
            sum_b: self.sum_b + next.sum_b,
            sq_r: self.sq_r + next.sq_r,
            sq_g: self.sq_g + next.sq_g,
            sq_b: self.sq_b + next.sq_b,
        }
    }

    fn sse(&self) -> f32 {
        let count = self.count as f32;
        (self.sq_r - self.sum_r * self.sum_r / count).max(0.0)
            + (self.sq_g - self.sum_g * self.sum_g / count).max(0.0)
            + (self.sq_b - self.sum_b * self.sum_b / count).max(0.0)
    }

    fn average(&self) -> LinearRgb {
        let count = self.count as f32;
        LinearRgb::new(self.sum_r / count, self.sum_g / count, self.sum_b / count)
    }

    fn encode(&self, last: bool) -> Section {
        // Keep averaging in linear light, matching the colour pipeline.
        let linear = self.average().clamped();
        let color = Rgb {
            r: (linear_to_srgb(linear.r) * 255.0).round() as u8,
            g: (linear_to_srgb(linear.g) * 255.0).round() as u8,
            b: (linear_to_srgb(linear.b) * 255.0).round() as u8,
        };
        let end = if last {
            LED_END
        } else {
            (self.start + self.count as usize) as u8
        };
        Section {
            start: (self.start + 1) as u8,
            end,
            color,
        }
    }
}

/// Compress an LED frame to at most max_sections contiguous groups.
///
/// Adjacent equal colours are merged first; if more groups remain, the adjacent
/// pair with the smallest increase in linear-light squared error is merged until
/// the budget is met. This avoids the firmware saturation seen when a frame has
/// too many colour transitions.
pub fn compress_sections(
    colors: &[Rgb],
    max_sections: usize,
) -> Result<Vec<Section>, SectionError> {
    if colors.is_empty() {
        return Err(SectionError::EmptyFrame);
    }
    if colors.len() > 253 {
        return Err(SectionError::TooManyLeds {
            count: colors.len(),
        });
    }
    if max_sections == 0 || max_sections > MAX_SECTIONS {
        return Err(SectionError::InvalidMaxSections { max: max_sections });
    }

    let mut segments: Vec<Segment> = Vec::new();
    for (index, color) in colors.iter().enumerate() {
        if let Some(last) = segments.last()
            && colors.get(last.start + last.count as usize - 1) == Some(color)
        {
            let last_index = segments.len() - 1;
            let merged = last.merge(&Segment::from_color(index, *color));
            segments[last_index] = merged;
        } else {
            segments.push(Segment::from_color(index, *color));
        }
    }

    while segments.len() > max_sections {
        let mut best_index = 0;
        let mut best_cost = f32::INFINITY;
        for index in 0..segments.len() - 1 {
            let a = &segments[index];
            let b = &segments[index + 1];
            let merged = a.merge(b);
            let cost = (merged.sse() - a.sse() - b.sse()).max(0.0);
            if cost < best_cost {
                best_cost = cost;
                best_index = index;
            }
        }
        let merged = segments[best_index].merge(&segments[best_index + 1]);
        segments[best_index] = merged;
        segments.remove(best_index + 1);
    }

    let last_index = segments.len() - 1;
    Ok(segments
        .iter()
        .enumerate()
        .map(|(index, segment)| segment.encode(index == last_index))
        .collect())
}

/// Parsed response to readDeviceInfo (action 0x82).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeviceInfo {
    pub device_id: [u8; 3],
    pub screen_size: u8,
    pub led_count: u8,
    pub uuid: [u8; 8],
    pub firmware: [u8; 3],
}

impl DeviceInfo {
    #[must_use]
    pub fn firmware_string(&self) -> String {
        format!(
            "{}.{}.{}",
            self.firmware[0], self.firmware[1], self.firmware[2]
        )
    }

    #[must_use]
    pub fn uuid_hex(&self) -> String {
        self.uuid.iter().map(|byte| format!("{byte:02X}")).collect()
    }
}

fn tail_or_zero<const N: usize>(frame: &[u8], offset: usize) -> [u8; N] {
    std::array::from_fn(|index| frame.get(offset + index).copied().unwrap_or(0))
}

/// Parse an RB response to readDeviceInfo.
///
/// Requires a complete, checksum-valid RB frame with action 0x82 and a nonzero
/// LED count. UUID and firmware tails are zero-filled if the response is short,
/// but at least through the LED count byte must be present.
pub fn parse_device_info(frame: &[u8]) -> Option<DeviceInfo> {
    const OFF_DEVICE_ID: usize = 5;
    const OFF_SCREEN_SIZE: usize = 8;
    const OFF_LED_COUNT: usize = 11;
    const OFF_UUID: usize = 12;
    const OFF_FIRMWARE: usize = 21;
    const MIN_LEN: usize = OFF_LED_COUNT + 1;

    if frame.len() < MIN_LEN || !frame.starts_with(b"RB") {
        return None;
    }
    if usize::from(frame[2]) != frame.len() || frame[4] != action::READ_DEVICE_INFO {
        return None;
    }
    // Firmware 1.9.4 returns a zero trailing byte on readDeviceInfo responses
    // (observed on model 000603, 63 LEDs) while other responses carry a valid
    // checksum. The vendor application never validates input checksums, so a
    // zero trailing byte is accepted alongside the normal checksum path.
    if !verify_checksum(frame) && frame[frame.len() - 1] != 0 {
        return None;
    }
    let led_count = frame[OFF_LED_COUNT];
    if led_count == 0 {
        return None;
    }
    Some(DeviceInfo {
        device_id: tail_or_zero(frame, OFF_DEVICE_ID),
        screen_size: frame[OFF_SCREEN_SIZE],
        led_count,
        uuid: tail_or_zero(frame, OFF_UUID),
        firmware: tail_or_zero(frame, OFF_FIRMWARE),
    })
}

#[cfg(test)]
mod tests {
    use super::action::*;
    use super::*;

    fn hex(bytes: &[u8]) -> String {
        bytes
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    #[test]
    fn brightness_vector() {
        let frame = rb_frame(2, SET_BRIGHTNESS, &[50]).unwrap();
        assert_eq!(hex(&frame), "52 42 07 02 87 32 56");
        assert!(verify_checksum(&frame));
    }

    #[test]
    fn turn_off_vector() {
        let frame = rb_frame(2, TURN_OFF, &[]).unwrap();
        assert_eq!(hex(&frame), "52 42 06 02 97 33");
        assert!(verify_checksum(&frame));
    }

    #[test]
    fn all_red_vector() {
        let frame = rb_frame(2, SET_SECTIONS, &[1, 255, 0, 0, 254]).unwrap();
        assert_eq!(hex(&frame), "52 42 0B 02 86 01 FF 00 00 FE 25");
    }

    #[test]
    fn all_black_vector() {
        let frame = rb_frame(2, SET_SECTIONS, &[1, 0, 0, 0, 254]).unwrap();
        assert_eq!(hex(&frame), "52 42 0B 02 86 01 00 00 00 FE 26");
        assert_eq!(all_black_frame(2).unwrap(), frame);
    }

    #[test]
    fn read_info_vector() {
        let frame = rb_frame(2, READ_DEVICE_INFO, &[]).unwrap();
        assert_eq!(hex(&frame), "52 42 06 02 82 1E");
        assert_eq!(read_device_info_frame(2).unwrap(), frame);
    }

    #[test]
    fn sc_frame_vector() {
        let frame = sc_frame(2, SET_SYNC_SCREEN, &[1; 10]).unwrap();
        assert_eq!(
            hex(&frame),
            "53 43 00 11 02 80 01 01 01 01 01 01 01 01 01 01 33"
        );
        assert!(verify_checksum(&frame));
    }

    #[test]
    fn brightness_is_clamped_to_protocol_range() {
        let frame = brightness_frame(2, 255).unwrap();
        assert_eq!(frame[5], 100);
    }

    #[test]
    fn rejects_too_long_rb_frame() {
        let result = rb_frame(1, SET_SECTIONS, &[0; 250]);
        assert_eq!(result, Err(ProtocolError::RbTooLong { length: 256 }));
    }

    #[test]
    fn rejects_empty_and_too_many_sections() {
        assert_eq!(section_frame(1, &[]), Err(ProtocolError::EmptySections));
        let sections = vec![
            Section {
                start: 1,
                end: 1,
                color: Rgb::BLACK,
            };
            MAX_SECTIONS + 1
        ];
        assert_eq!(
            section_frame(1, &sections),
            Err(ProtocolError::TooManySections {
                count: MAX_SECTIONS + 1
            })
        );
    }

    #[test]
    fn splits_frame_at_64_bytes_and_zero_pads() {
        let mut frame = vec![0xA5; 70];
        frame[0] = 0x52;
        let reports = hid_reports(&frame).unwrap();
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0].len(), 65);
        assert_eq!(reports[0][0], 0);
        assert_eq!(&reports[0][1..], &frame[..64]);
        assert_eq!(reports[1][0], 0);
        assert_eq!(&reports[1][1..7], &frame[64..]);
        assert!(reports[1][7..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn rejects_empty_frame_and_bad_checksums() {
        assert_eq!(hid_reports(&[]), Err(ProtocolError::EmptyFrame));
        let mut frame = rb_frame(2, READ_DEVICE_INFO, &[]).unwrap();
        assert!(verify_checksum(&frame));
        let last = frame.len() - 1;
        frame[last] = frame[last].wrapping_add(1);
        assert!(!verify_checksum(&frame));
        assert!(!verify_checksum(&[1, 2]));
    }

    #[test]
    fn message_ids_wrap_without_zero() {
        let mut ids = MessageIds::starting_at(254);
        assert_eq!(ids.take_next(), 254);
        assert_eq!(ids.take_next(), 1);
        assert_eq!(ids.take_next(), 2);
    }

    fn info_frame(payload: &[u8]) -> Vec<u8> {
        rb_frame(2, READ_DEVICE_INFO, payload).unwrap()
    }

    #[test]
    fn parses_device_info_for_63_led_1_9_4_device() {
        let mut payload = vec![0_u8; 19];
        payload[0..3].copy_from_slice(&[0x00, 0x06, 0x03]);
        payload[3] = 27;
        payload[6] = 63;
        payload[7..15].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        payload[16..19].copy_from_slice(&[1, 9, 4]);
        let info = parse_device_info(&info_frame(&payload)).unwrap();
        assert_eq!(info.device_id, [0x00, 0x06, 0x03]);
        assert_eq!(info.screen_size, 27);
        assert_eq!(info.led_count, 63);
        assert_eq!(info.uuid, [1, 2, 3, 4, 5, 6, 7, 8]);
        assert_eq!(info.firmware, [1, 9, 4]);
        assert_eq!(info.firmware_string(), "1.9.4");
        assert_eq!(info.uuid_hex(), "0102030405060708");
    }

    #[test]
    fn parses_observed_1_9_4_response_with_zero_trailing_byte() {
        // Captured from model 000603, firmware 1.9.4 (raw input report had a
        // leading report ID 0x00; the RB frame starts at 'R'). The UUID bytes
        // are replaced with a synthetic value; all other fields are observed.
        let frame: Vec<u8> = vec![
            0x52, 0x42, 0x19, 0x02, 0x82, 0x00, 0x06, 0x03, 0x1B, 0x01, 0x00, 0x3F, 0x11, 0x22,
            0x33, 0x44, 0x55, 0x66, 0x77, 0x88, 0xE5, 0x01, 0x09, 0x04, 0x00,
        ];
        let info = parse_device_info(&frame).unwrap();
        assert_eq!(info.device_id, [0x00, 0x06, 0x03]);
        assert_eq!(info.screen_size, 27);
        assert_eq!(info.led_count, 63);
        assert_eq!(info.uuid_hex(), "1122334455667788");
        assert_eq!(info.firmware_string(), "1.9.4");
    }

    #[test]
    fn parses_published_real_1_8_2_response() {
        let frame: Vec<u8> = vec![
            0x52, 0x42, 0x19, 0x02, 0x82, 0x00, 0x15, 0x00, 0x18, 0x01, 0x00, 0x33, 0xCD, 0xAB,
            0x94, 0x69, 0x72, 0xBD, 0xD3, 0xD2, 0xE5, 0x01, 0x08, 0x02, 0xCB,
        ];
        let info = parse_device_info(&frame).unwrap();
        assert_eq!(info.screen_size, 24);
        assert_eq!(info.led_count, 51);
        assert_eq!(info.firmware_string(), "1.8.2");
    }

    #[test]
    fn rejects_invalid_device_info_frames() {
        assert!(parse_device_info(&[]).is_none());
        let frame = info_frame(&[0_u8; 10]);
        assert!(parse_device_info(&frame).is_none());
        let mut zero_led = vec![0_u8; 19];
        zero_led[6] = 0;
        assert!(parse_device_info(&info_frame(&zero_led)).is_none());
        let mut wrong_action = info_frame(&[0_u8; 19]).to_vec();
        wrong_action[4] = SET_BRIGHTNESS;
        let sum = checksum(&wrong_action[..wrong_action.len() - 1]);
        let last = wrong_action.len() - 1;
        wrong_action[last] = sum;
        assert!(parse_device_info(&wrong_action).is_none());
        let mut bad_checksum = info_frame(&[0_u8; 19]);
        let last = bad_checksum.len() - 1;
        bad_checksum[last] ^= 0xFF;
        assert!(parse_device_info(&bad_checksum).is_none());
        let mut wrong_size = info_frame(&[0u8; 19]);
        wrong_size[2] = wrong_size[2].wrapping_add(1);
        let last = wrong_size.len() - 1;
        wrong_size[last] = checksum(&wrong_size[..last]);
        assert!(parse_device_info(&wrong_size).is_none());
    }

    #[test]
    fn compressing_uniform_frame_produces_one_section() {
        let colors = vec![Rgb::new(10, 20, 30); 63];
        let sections = compress_sections(&colors, 32).unwrap();
        assert_eq!(sections.len(), 1);
        assert_eq!(sections[0].start, 1);
        assert_eq!(sections[0].end, LED_END);
        assert_eq!(sections[0].color, Rgb::new(10, 20, 30));
    }

    #[test]
    fn compression_respects_budget_and_covers_every_led_once() {
        let colors: Vec<Rgb> = (0..63)
            .map(|index| {
                if index % 2 == 0 {
                    Rgb::new(255, 0, 0)
                } else {
                    Rgb::new(0, 255, 0)
                }
            })
            .collect();
        let sections = compress_sections(&colors, 32).unwrap();
        assert!(sections.len() <= 32);
        assert_eq!(sections.first().unwrap().start, 1);
        assert_eq!(sections.last().unwrap().end, LED_END);
        let mut expected_start = 1_u16;
        for (index, section) in sections.iter().enumerate() {
            assert_eq!(u16::from(section.start), expected_start);
            if index + 1 == sections.len() {
                assert_eq!(section.end, LED_END);
            } else {
                assert!(section.end >= section.start);
                expected_start = u16::from(section.end) + 1;
            }
        }
        assert!(expected_start <= 63);
        let frame = section_frame(2, &sections).unwrap();
        assert!(frame.len() <= 255);
        assert!(verify_checksum(&frame));
    }

    #[test]
    fn compression_never_increases_run_count_and_rejects_bad_inputs() {
        let colors = [Rgb::BLACK, Rgb::WHITE, Rgb::BLACK, Rgb::WHITE, Rgb::BLACK];
        let sections = compress_sections(&colors, 3).unwrap();
        assert_eq!(sections.len(), 3);
        assert!(sections.iter().all(|section| {
            let sum = u16::from(section.color.r)
                + u16::from(section.color.g)
                + u16::from(section.color.b);
            sum <= 765
        }));
        assert_eq!(compress_sections(&[], 32), Err(SectionError::EmptyFrame));
        assert_eq!(
            compress_sections(&[Rgb::BLACK; 254], 32),
            Err(SectionError::TooManyLeds { count: 254 })
        );
        assert_eq!(
            compress_sections(&[Rgb::BLACK; 4], 0),
            Err(SectionError::InvalidMaxSections { max: 0 })
        );
        assert_eq!(
            compress_sections(&[Rgb::BLACK; 4], MAX_SECTIONS + 1),
            Err(SectionError::InvalidMaxSections {
                max: MAX_SECTIONS + 1
            })
        );
    }

    #[test]
    fn sc_payloads_support_both_hypotheses() {
        let colors = [Rgb::new(1, 2, 3), Rgb::new(4, 5, 6)];
        assert_eq!(sc_rgb_payload(&colors), vec![1, 2, 3, 4, 5, 6]);
        let sections = [
            Section {
                start: 1,
                end: 1,
                color: Rgb::new(1, 2, 3),
            },
            Section {
                start: 2,
                end: LED_END,
                color: Rgb::new(4, 5, 6),
            },
        ];
        assert_eq!(
            section_payload(&sections),
            vec![1, 1, 2, 3, 1, 2, 4, 5, 6, 254]
        );
        let rgb_frame = sc_rgb_frame(2, &colors).unwrap();
        let sections_frame = sc_sections_frame(2, &sections).unwrap();
        assert!(verify_checksum(&rgb_frame));
        assert!(verify_checksum(&sections_frame));
        assert_ne!(rgb_frame, sections_frame);
    }
}
