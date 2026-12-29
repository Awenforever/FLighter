//! Wire format for the Robobloq / DX-Light USB HID controller.
//!
//! Status: **draft pending hardware verification**. The byte layouts below are
//! drawn from published independent reverse-engineering notes and local static
//! analysis; see docs/PROTOCOL.md for sources and unresolved conflicts.

/// HID report ID used by the vendor-defined interface 0.
pub const REPORT_ID: u8 = 0x00;
/// Every HID output report is exactly 64 bytes including the report ID.
pub const REPORT_LEN: usize = 64;
/// Number of frame bytes that fit into one HID report.
pub const MAX_REPORT_PAYLOAD: usize = REPORT_LEN - 1;

/// Action/command byte values. Names follow the protocol tables in
/// docs/PROTOCOL.md; not every command is needed by FLighter.
pub mod action {
    /// Vendor bundle action 13. Meaning and framing still need hardware verification.
    pub const SET_SYNC_STATUS: u8 = 0x0D;
    /// Screen-sync stream frame (SC framing).
    pub const SET_SYNC_SCREEN: u8 = 0x80;
    /// Read model, LED count, UUID and firmware.
    pub const READ_DEVICE_INFO: u8 = 0x82;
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
    /// External audio command path (0x91).
    pub const SET_EXTERNAL_AUDIO: u8 = 0x91;
    /// Legacy off command.
    pub const TURN_OFF: u8 = 0x97;
    /// PC audio rhythm command path (0x98).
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
}

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::RbTooLong { length } => write!(f, "RB frame is {length} bytes (max 255)"),
            Self::ScTooLong { length } => write!(f, "SC frame is {length} bytes (max 65535)"),
            Self::EmptyFrame => f.write_str("cannot split an empty frame"),
        }
    }
}

impl std::error::Error for ProtocolError {}

/// Checksum used by both RB and SC frames: wrapping sum of all preceding bytes.
#[must_use]
pub fn checksum(bytes: &[u8]) -> u8 {
    bytes.iter().fold(0_u8, |sum, byte| sum.wrapping_add(*byte))
}

/// Build an RB frame: `R B size id action payload checksum`.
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

/// Build an SC frame: `S C size_be16 id action payload checksum`.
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

/// Split one logical frame into 64-byte HID output reports.
///
/// The first byte of every report is report ID 0; each report carries up to 63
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
    }

    #[test]
    fn turn_off_vector() {
        let frame = rb_frame(2, TURN_OFF, &[]).unwrap();
        assert_eq!(hex(&frame), "52 42 06 02 97 33");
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
    }

    #[test]
    fn read_info_vector() {
        let frame = rb_frame(2, READ_DEVICE_INFO, &[]).unwrap();
        assert_eq!(hex(&frame), "52 42 06 02 82 1E");
    }

    #[test]
    fn sc_frame_vector() {
        let frame = sc_frame(2, SET_SYNC_SCREEN, &[1; 10]).unwrap();
        assert_eq!(
            hex(&frame),
            "53 43 00 11 02 80 01 01 01 01 01 01 01 01 01 01 33"
        );
    }

    #[test]
    fn rejects_too_long_rb_frame() {
        let result = rb_frame(1, SET_SECTIONS, &[0; 250]);
        assert_eq!(result, Err(ProtocolError::RbTooLong { length: 256 }));
    }

    #[test]
    fn splits_frame_at_63_bytes_and_zero_pads() {
        let mut frame = vec![0xA5; 70];
        frame[0] = 0x52;
        let reports = hid_reports(&frame).unwrap();
        assert_eq!(reports.len(), 2);
        assert_eq!(reports[0][0], 0);
        assert_eq!(&reports[0][1..], &frame[..63]);
        assert_eq!(reports[1][0], 0);
        assert_eq!(&reports[1][1..8], &frame[63..]);
        assert!(reports[1][8..].iter().all(|byte| *byte == 0));
    }

    #[test]
    fn rejects_empty_frame() {
        assert_eq!(hid_reports(&[]), Err(ProtocolError::EmptyFrame));
    }

    #[test]
    fn message_ids_wrap_without_zero() {
        let mut ids = MessageIds::starting_at(254);
        assert_eq!(ids.take_next(), 254);
        assert_eq!(ids.take_next(), 1);
        assert_eq!(ids.take_next(), 2);
    }
}
