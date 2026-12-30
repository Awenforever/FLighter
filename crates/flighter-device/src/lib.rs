#![forbid(unsafe_code)]
//! Device transport layer: frame encoding, command/response handling, and a
//! deterministic mock transport for automated tests.
//!
//! Hardware HID access is intentionally absent from this crate in the M1
//! milestone. All tests run against MockTransport; live access is added behind
//! the same Transport trait and remains gated by explicit authorization.

use std::collections::VecDeque;
use std::fmt;
use std::time::Duration;

use flighter_core::color::Rgb;
use flighter_core::config::SyncEncoding;
use flighter_core::protocol::{self, DeviceInfo, MessageIds, ProtocolError, SectionError};

pub const VENDOR_ID: u16 = 0x1A86;
pub const PRODUCT_ID: u16 = 0xFE07;
pub const HID_INTERFACE_NUMBER: i32 = 0;
pub const TURN_OFF_REPEATS: usize = 4;
pub const TURN_OFF_INTERVAL: Duration = Duration::from_millis(20);

/// Low-level transport error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TransportError {
    Disconnected,
    Timeout,
    Io(String),
}

impl fmt::Display for TransportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Disconnected => f.write_str("device transport disconnected"),
            Self::Timeout => f.write_str("device transport timeout"),
            Self::Io(message) => write!(f, "device transport I/O error: {message}"),
        }
    }
}

impl std::error::Error for TransportError {}

/// Minimal HID transport. Implementations exchange one 64-byte report at a
/// time; ordering of reports in a frame is enforced by DeviceSession.
pub trait Transport {
    fn write_report(&mut self, report: &[u8; protocol::REPORT_LEN]) -> Result<(), TransportError>;
    fn read_report(
        &mut self,
        timeout_ms: u64,
    ) -> Result<Option<[u8; protocol::REPORT_LEN]>, TransportError>;
}

/// High-level device error.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum DeviceError {
    Protocol(ProtocolError),
    Section(SectionError),
    Transport(TransportError),
    Timeout,
    BadResponse,
    EmptyInput,
}

impl fmt::Display for DeviceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Protocol(error) => write!(f, "{error}"),
            Self::Section(error) => write!(f, "{error}"),
            Self::Transport(error) => write!(f, "{error}"),
            Self::Timeout => f.write_str("timed out waiting for device response"),
            Self::BadResponse => f.write_str("device returned an unexpected or corrupt response"),
            Self::EmptyInput => f.write_str("input report did not contain a complete RB frame"),
        }
    }
}

impl std::error::Error for DeviceError {}

impl From<ProtocolError> for DeviceError {
    fn from(error: ProtocolError) -> Self {
        Self::Protocol(error)
    }
}

impl From<SectionError> for DeviceError {
    fn from(error: SectionError) -> Self {
        Self::Section(error)
    }
}

impl From<TransportError> for DeviceError {
    fn from(error: TransportError) -> Self {
        Self::Transport(error)
    }
}

/// Deterministic in-memory HID transport for tests and mock engines.
#[derive(Debug, Default)]
pub struct MockTransport {
    reports: Vec<[u8; protocol::REPORT_LEN]>,
    read_queue: VecDeque<[u8; protocol::REPORT_LEN]>,
    fail_after_reports: Option<usize>,
    connected: bool,
    write_attempts: usize,
}

impl MockTransport {
    #[must_use]
    pub fn new() -> Self {
        Self {
            connected: true,
            ..Self::default()
        }
    }

    /// Succeed for the given number of reports, then fail every write.
    #[must_use]
    pub fn with_fail_after(reports: usize) -> Self {
        Self {
            connected: true,
            fail_after_reports: Some(reports),
            ..Self::default()
        }
    }

    pub fn disconnect(&mut self) {
        self.connected = false;
    }

    pub fn reconnect(&mut self) {
        self.connected = true;
    }

    pub fn push_input(&mut self, report: [u8; protocol::REPORT_LEN]) {
        self.read_queue.push_back(report);
    }

    #[must_use]
    pub fn reports(&self) -> &[[u8; protocol::REPORT_LEN]] {
        &self.reports
    }

    #[must_use]
    pub fn write_attempts(&self) -> usize {
        self.write_attempts
    }

    pub fn take_reports(&mut self) -> Vec<[u8; protocol::REPORT_LEN]> {
        std::mem::take(&mut self.reports)
    }
}

impl Transport for MockTransport {
    fn write_report(&mut self, report: &[u8; protocol::REPORT_LEN]) -> Result<(), TransportError> {
        self.write_attempts += 1;
        if !self.connected {
            return Err(TransportError::Disconnected);
        }
        if let Some(limit) = self.fail_after_reports
            && self.reports.len() >= limit
        {
            return Err(TransportError::Io("injected write failure".into()));
        }
        self.reports.push(*report);
        Ok(())
    }

    fn read_report(
        &mut self,
        _timeout_ms: u64,
    ) -> Result<Option<[u8; protocol::REPORT_LEN]>, TransportError> {
        if !self.connected {
            return Err(TransportError::Disconnected);
        }
        Ok(self.read_queue.pop_front())
    }
}

/// Build the off sequence: four legacy turn-off frames followed by a black
/// section frame for older firmware. The caller spaces the commands.
pub fn off_frame_sequence(ids: &mut MessageIds) -> Result<Vec<Vec<u8>>, ProtocolError> {
    let mut frames = Vec::with_capacity(TURN_OFF_REPEATS + 1);
    for _ in 0..TURN_OFF_REPEATS {
        frames.push(protocol::turn_off_frame(ids.take_next())?);
    }
    frames.push(protocol::all_black_frame(ids.take_next())?);
    Ok(frames)
}

/// Extract a complete RB frame from one input report, accepting either a
/// leading report ID 0 or a raw frame starting directly with the marker.
impl<T: Transport + ?Sized> Transport for Box<T> {
    fn write_report(&mut self, report: &[u8; protocol::REPORT_LEN]) -> Result<(), TransportError> {
        (**self).write_report(report)
    }

    fn read_report(
        &mut self,
        timeout_ms: u64,
    ) -> Result<Option<[u8; protocol::REPORT_LEN]>, TransportError> {
        (**self).read_report(timeout_ms)
    }
}

fn extract_rb_frame(raw: &[u8]) -> Option<Vec<u8>> {
    let data = if raw.len() >= 6 && raw[0] == 0 && raw.get(1..3) == Some(b"RB") {
        &raw[1..]
    } else {
        raw
    };
    if data.len() < 6 || &data[..2] != b"RB" {
        return None;
    }
    let length = usize::from(data[2]);
    if length < 6 || length > data.len() {
        return None;
    }
    Some(data[..length].to_vec())
}

/// High-level serialized session over a Transport.
#[derive(Debug)]
pub struct DeviceSession<T: Transport> {
    transport: T,
    ids: MessageIds,
}

impl<T: Transport> DeviceSession<T> {
    pub fn new(transport: T) -> Self {
        Self {
            transport,
            ids: MessageIds::starting_at(2),
        }
    }

    #[must_use]
    pub fn transport(&self) -> &T {
        &self.transport
    }

    pub fn transport_mut(&mut self) -> &mut T {
        &mut self.transport
    }

    /// Write one logical frame as consecutive HID reports; returns report count.
    pub fn send_frame(&mut self, frame: &[u8]) -> Result<usize, DeviceError> {
        let reports = protocol::hid_reports(frame)?;
        let count = reports.len();
        for report in &reports {
            self.transport.write_report(report)?;
        }
        Ok(count)
    }

    /// Encode and send one screen-sync frame using the selected payload strategy.
    pub fn send_colors(
        &mut self,
        colors: &[Rgb],
        encoding: SyncEncoding,
        max_sections: u8,
    ) -> Result<usize, DeviceError> {
        let id = self.ids.take_next();
        let frame = match encoding {
            SyncEncoding::PerLedRgb => protocol::sc_rgb_frame(id, colors)?,
            SyncEncoding::Sections => {
                let sections = protocol::compress_sections(colors, usize::from(max_sections))?;
                protocol::sc_sections_frame(id, &sections)?
            }
        };
        self.send_frame(&frame)
    }

    /// Send the off sequence, spacing commands with the supplied sleep function.
    pub fn send_off(&mut self, mut pause: impl FnMut(Duration)) -> Result<(), DeviceError> {
        let frames = off_frame_sequence(&mut self.ids)?;
        let last = frames.len().saturating_sub(1);
        let mut first_error = None;
        for (index, frame) in frames.iter().enumerate() {
            if let Err(error) = self.send_frame(frame)
                && first_error.is_none()
            {
                first_error = Some(error);
            }
            if index != last {
                pause(TURN_OFF_INTERVAL);
            }
        }
        first_error.map_or(Ok(()), Err)
    }

    /// Send readDeviceInfo and wait for the matching response frame.
    ///
    /// Input reports may include unrelated status frames; only a checksum-valid
    /// (or zero-trailing-byte firmware 1.9.4) RB frame with our request id and
    /// the readDeviceInfo action is accepted.
    pub fn read_device_info(&mut self, timeout_ms: u64) -> Result<DeviceInfo, DeviceError> {
        let id = self.ids.take_next();
        let request = protocol::read_device_info_frame(id)?;
        self.send_frame(&request)?;
        let deadline = std::time::Instant::now() + Duration::from_millis(timeout_ms);
        let mut saw_report = false;
        loop {
            let remaining = deadline.saturating_duration_since(std::time::Instant::now());
            if remaining.is_zero() {
                return Err(if saw_report {
                    DeviceError::BadResponse
                } else {
                    DeviceError::Timeout
                });
            }
            let wait = u64::try_from(remaining.as_millis())
                .unwrap_or(timeout_ms)
                .max(1);
            let Some(raw) = self.transport.read_report(wait)? else {
                if std::time::Instant::now() >= deadline {
                    return Err(if saw_report {
                        DeviceError::BadResponse
                    } else {
                        DeviceError::Timeout
                    });
                }
                continue;
            };
            saw_report = true;
            let Some(frame) = extract_rb_frame(&raw) else {
                continue;
            };
            if frame.len() >= 5 && frame[3] == id && frame[4] == protocol::action::READ_DEVICE_INFO
            {
                return protocol::parse_device_info(&frame).ok_or(DeviceError::BadResponse);
            }
        }
    }

    /// Send a known static colour as one whole-strip section frame.
    pub fn send_static_color(&mut self, color: Rgb) -> Result<usize, DeviceError> {
        let id = self.ids.take_next();
        let section = protocol::Section {
            start: 1,
            end: protocol::LED_END,
            color,
        };
        let frame = protocol::section_frame(id, &[section])?;
        self.send_frame(&frame)
    }

    /// Send one raw command with the next message id.
    pub fn send_command(&mut self, action_code: u8, payload: &[u8]) -> Result<usize, DeviceError> {
        let id = self.ids.take_next();
        let frame = protocol::rb_frame(id, action_code, payload)?;
        self.send_frame(&frame)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use flighter_core::protocol::action;

    fn flat_reports(reports: &[[u8; protocol::REPORT_LEN]]) -> Vec<u8> {
        reports
            .iter()
            .flat_map(|report| report[1..].iter().copied())
            .collect()
    }

    fn parse_sc(reports: &[[u8; protocol::REPORT_LEN]]) -> (u8, u8, Vec<u8>) {
        let flat = flat_reports(reports);
        assert!(flat.len() >= 7);
        assert_eq!(&flat[..2], b"SC");
        let length = usize::from(u16::from_be_bytes([flat[2], flat[3]]));
        assert!(flat.len() >= length);
        let frame = &flat[..length];
        assert!(protocol::verify_checksum(frame));
        (frame[4], frame[5], frame.to_vec())
    }

    #[test]
    fn mock_transport_failure_and_reconnect_are_observable() {
        let mut session = DeviceSession::new(MockTransport::with_fail_after(1));
        let colors = vec![Rgb::new(10, 20, 30); 63];
        let error = session
            .send_colors(&colors, SyncEncoding::PerLedRgb, 32)
            .unwrap_err();
        assert!(matches!(
            error,
            DeviceError::Transport(TransportError::Io(_))
        ));
        assert_eq!(session.transport().write_attempts(), 2);
        assert_eq!(session.transport().reports().len(), 1);
        // The mock can be reset to a clean disconnected state.
        let mut transport = MockTransport::new();
        transport.disconnect();
        let mut session = DeviceSession::new(transport);
        let error = session.send_static_color(Rgb::WHITE).unwrap_err();
        assert_eq!(error, DeviceError::Transport(TransportError::Disconnected));
    }

    #[test]
    fn per_led_stream_sends_a_valid_chunked_sc_frame() {
        let mut session = DeviceSession::new(MockTransport::new());
        let colors = vec![Rgb::new(255, 0, 0); 63];
        let reports = session
            .send_colors(&colors, SyncEncoding::PerLedRgb, 32)
            .unwrap();
        assert_eq!(reports, 4);
        let stored = session.transport_mut().take_reports();
        assert_eq!(stored.len(), 4);
        let (id, action, frame) = parse_sc(&stored);
        assert_eq!(id, 2);
        assert_eq!(action, action::SET_SYNC_SCREEN);
        assert_eq!(frame.len(), 7 + 63 * 3);
        assert_eq!(frame[6..9], [255, 0, 0]);
        assert_eq!(stored[0][0], 0);
        assert_eq!(&stored[0][1..3], b"SC");
        assert!(
            stored
                .iter()
                .all(|report| report.len() == protocol::REPORT_LEN)
        );
    }

    #[test]
    fn sections_stream_compresses_and_stays_within_budget() {
        let mut session = DeviceSession::new(MockTransport::new());
        let colors: Vec<Rgb> = (0..63)
            .map(|index| {
                if index % 2 == 0 {
                    Rgb::new(255, 0, 0)
                } else {
                    Rgb::new(0, 0, 255)
                }
            })
            .collect();
        let report_count = session
            .send_colors(&colors, SyncEncoding::Sections, 16)
            .unwrap();
        assert!(report_count <= 2);
        let stored = session.transport_mut().take_reports();
        let (_, action, frame) = parse_sc(&stored);
        assert_eq!(action, action::SET_SYNC_SCREEN);
        let payload_len = frame.len() - 7;
        assert!(payload_len > 0 && payload_len % 5 == 0);
        assert!(payload_len / 5 <= 16);
    }

    #[test]
    fn static_colour_reaches_the_wire_as_a_section_frame() {
        let mut session = DeviceSession::new(MockTransport::new());
        let reports = session.send_static_color(Rgb::new(255, 0, 0)).unwrap();
        assert_eq!(reports, 1);
        let stored = session.transport_mut().take_reports();
        let frame = &stored[0][1..];
        let expected = protocol::rb_frame(2, action::SET_SECTIONS, &[1, 255, 0, 0, 254]).unwrap();
        assert_eq!(&frame[..expected.len()], expected.as_slice());
    }

    #[test]
    fn ids_increment_across_commands() {
        let mut session = DeviceSession::new(MockTransport::new());
        session.send_static_color(Rgb::BLACK).unwrap();
        session.send_command(action::SET_BRIGHTNESS, &[50]).unwrap();
        let stored = session.transport_mut().take_reports();
        assert_eq!(stored[0][4], 2);
        assert_eq!(stored[1][4], 3);
        assert_eq!(stored[1][5], action::SET_BRIGHTNESS);
    }

    #[test]
    fn off_sequence_contains_four_legacy_commands_and_black_fallback() {
        let mut session = DeviceSession::new(MockTransport::new());
        let mut pauses = Vec::new();
        session.send_off(|duration| pauses.push(duration)).unwrap();
        let stored = session.transport_mut().take_reports();
        assert_eq!(stored.len(), 5);
        assert_eq!(pauses, vec![TURN_OFF_INTERVAL; 4]);
        assert_eq!(stored[0][5], action::TURN_OFF);
        assert_eq!(stored[3][5], action::TURN_OFF);
        assert_eq!(stored[4][5], action::SET_SECTIONS);
        assert_eq!(&stored[4][6..11], &[1, 0, 0, 0, 254]);
    }

    #[test]
    fn device_info_is_parsed_from_an_input_report() {
        let mut payload = vec![0_u8; 19];
        payload[0..3].copy_from_slice(&[0, 6, 3]);
        payload[3] = 27;
        payload[6] = 63;
        payload[7..15].copy_from_slice(&[1, 2, 3, 4, 5, 6, 7, 8]);
        payload[16..19].copy_from_slice(&[1, 9, 4]);
        let response = protocol::rb_frame(2, action::READ_DEVICE_INFO, &payload).unwrap();
        let mut report = [0_u8; protocol::REPORT_LEN];
        report[0] = 0;
        report[1..1 + response.len()].copy_from_slice(&response);
        let mut transport = MockTransport::new();
        transport.push_input(report);
        let mut session = DeviceSession::new(transport);
        let info = session.read_device_info(50).unwrap();
        assert_eq!(info.led_count, 63);
        assert_eq!(info.firmware_string(), "1.9.4");
        assert_eq!(&session.transport().reports()[0][1..3], b"RB");
        assert_eq!(
            session.transport().reports()[0][5],
            action::READ_DEVICE_INFO
        );
    }

    #[test]
    fn read_device_info_reports_timeout_and_bad_payload() {
        let mut session = DeviceSession::new(MockTransport::new());
        assert_eq!(
            session.read_device_info(1).unwrap_err(),
            DeviceError::Timeout
        );

        let mut transport = MockTransport::new();
        transport.push_input([0x11; protocol::REPORT_LEN]);
        let mut session = DeviceSession::new(transport);
        assert!(matches!(
            session.read_device_info(1),
            Err(DeviceError::EmptyInput) | Err(DeviceError::BadResponse)
        ));
    }
}
