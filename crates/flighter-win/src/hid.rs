//! Native Windows HID transport for the DX-Light / Quiklight controller.
//!
//! Uses SetupAPI to enumerate HID interfaces and only considers the vendor
//! composite interface MI_00 for VID 1A86 / PID FE07. The opened handle is
//! verified to have vendor usage page 0xFF00. The keyboard-capable interface is
//! never opened. Reads and writes are serialized and use overlapped I/O with
//! bounded timeouts.

use std::mem::size_of;

use flighter_core::protocol::REPORT_LEN;
use flighter_device::{Transport, TransportError};
use windows::Win32::Devices::DeviceAndDriverInstallation::{
    DIGCF_DEVICEINTERFACE, DIGCF_PRESENT, SP_DEVICE_INTERFACE_DATA,
    SP_DEVICE_INTERFACE_DETAIL_DATA_W, SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInterfaces,
    SetupDiGetClassDevsW, SetupDiGetDeviceInterfaceDetailW,
};
use windows::Win32::Devices::HumanInterfaceDevice::{
    HIDD_ATTRIBUTES, HIDP_CAPS, HIDP_STATUS_SUCCESS, HidD_FreePreparsedData, HidD_GetAttributes,
    HidD_GetPreparsedData, HidP_GetCaps,
};
use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_EVENT};
use windows::Win32::Storage::FileSystem::{
    CreateFileW, FILE_FLAG_OVERLAPPED, FILE_GENERIC_READ, FILE_GENERIC_WRITE, FILE_SHARE_READ,
    FILE_SHARE_WRITE, OPEN_EXISTING, ReadFile, WriteFile,
};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};
use windows::Win32::System::Threading::{CreateEventW, ResetEvent, WaitForSingleObject};
use windows::core::{GUID, PCWSTR};

const EXPECTED_VID: u16 = 0x1A86;
const EXPECTED_PID: u16 = 0xFE07;
const VENDOR_USAGE_PAGE: u16 = 0xFF00;
const HRESULT_IO_PENDING: i32 = 0x8007_03E5_u32 as i32;
const HRESULT_BROKEN_PIPE: i32 = 0x8007_006D_u32 as i32;

const GUID_DEVINTERFACE_HID: GUID = GUID::from_u128(0x4d1e_55b2_f16f_11cf_88cb_0011_1100_0030);

struct HidHandle {
    handle: HANDLE,
    event: HANDLE,
}

// SAFETY: the HID handle and its event are owned by one transport and may be
// moved to the worker thread that uses it. No Sync implementation is exposed.
unsafe impl Send for HidHandle {}

impl Drop for HidHandle {
    fn drop(&mut self) {
        // SAFETY: both handles are owned by this wrapper.
        unsafe {
            let _ = CloseHandle(self.handle);
            let _ = CloseHandle(self.event);
        }
    }
}

/// Native HID transport for the target controller.
pub struct WindowsHidTransport {
    io: HidHandle,
    input_report_length: usize,
    output_report_length: usize,
    path: String,
}

impl WindowsHidTransport {
    /// Enumerate vendor interfaces and open the MI_00 control interface.
    pub fn open_first() -> Result<Self, TransportError> {
        let paths = enumerate_hid_paths().map_err(TransportError::Io)?;
        let mut last_error = String::new();
        for path in paths.into_iter().filter(|path| is_target_path(path)) {
            match Self::open_path(&path) {
                Ok(transport) => return Ok(transport),
                Err(error) => last_error = error.to_string(),
            }
        }
        if last_error.is_empty() {
            Err(TransportError::Io(
                "DX-Light/Quiklight HID interface 0 (1A86:FE07) not found".into(),
            ))
        } else {
            Err(TransportError::Io(format!(
                "could not open target HID interface: {last_error}"
            )))
        }
    }

    fn open_path(path: &str) -> Result<Self, TransportError> {
        let wide: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
        // SAFETY: path is a valid NUL-terminated UTF-16 string.
        let handle = unsafe {
            CreateFileW(
                PCWSTR::from_raw(wide.as_ptr()),
                FILE_GENERIC_READ.0 | FILE_GENERIC_WRITE.0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAG_OVERLAPPED,
                None,
            )
        }
        .map_err(|error| TransportError::Io(format!("open HID interface: {error}")))?;

        let valid = (|| -> Result<(usize, usize), TransportError> {
            let mut attributes = HIDD_ATTRIBUTES {
                Size: size_of::<HIDD_ATTRIBUTES>() as u32,
                ..HIDD_ATTRIBUTES::default()
            };
            // SAFETY: handle is open and attributes is a valid out pointer.
            if !unsafe { HidD_GetAttributes(handle, &mut attributes) } {
                return Err(TransportError::Io("HidD_GetAttributes failed".into()));
            }
            if attributes.VendorID != EXPECTED_VID || attributes.ProductID != EXPECTED_PID {
                return Err(TransportError::Io(format!(
                    "unexpected HID identity: {:04X}:{:04X}",
                    attributes.VendorID, attributes.ProductID
                )));
            }
            let mut preparsed =
                windows::Win32::Devices::HumanInterfaceDevice::PHIDP_PREPARSED_DATA::default();
            // SAFETY: handle is open and preparsed is a valid out pointer.
            if !unsafe { HidD_GetPreparsedData(handle, &mut preparsed) } {
                return Err(TransportError::Io("HidD_GetPreparsedData failed".into()));
            }
            let mut caps = HIDP_CAPS::default();
            // SAFETY: preparsed data is valid until freed below.
            let status = unsafe { HidP_GetCaps(preparsed, &mut caps) };
            // SAFETY: preparsed data was returned by HidD_GetPreparsedData.
            let _ = unsafe { HidD_FreePreparsedData(preparsed) };
            if status != HIDP_STATUS_SUCCESS {
                return Err(TransportError::Io(format!(
                    "HidP_GetCaps failed: {status:?}"
                )));
            }
            if caps.UsagePage != VENDOR_USAGE_PAGE {
                return Err(TransportError::Io(format!(
                    "unexpected HID usage page 0x{:04X}",
                    caps.UsagePage
                )));
            }
            if caps.OutputReportByteLength == 0 || caps.InputReportByteLength == 0 {
                return Err(TransportError::Io("HID interface has no reports".into()));
            }
            Ok((
                usize::from(caps.InputReportByteLength),
                usize::from(caps.OutputReportByteLength),
            ))
        })();

        let (input_report_length, output_report_length) = match valid {
            Ok(lengths) => lengths,
            Err(error) => {
                // SAFETY: handle was opened above and is not owned elsewhere.
                unsafe {
                    let _ = CloseHandle(handle);
                }
                return Err(error);
            }
        };

        // SAFETY: CreateEventW creates an unowned manual event with no name.
        let event = unsafe { CreateEventW(None, false, false, None) }
            .map_err(|error| TransportError::Io(format!("create HID I/O event: {error}")))?;
        if output_report_length != REPORT_LEN || input_report_length < REPORT_LEN {
            // The protocol requires 65-byte reports (report ID 0 + 64 data);
            // Windows WriteFile rejects a buffer shorter than OutputReportByteLength.
            // SAFETY: both handles are owned locally here.
            unsafe {
                let _ = CloseHandle(event);
                let _ = CloseHandle(handle);
            }
            return Err(TransportError::Io(format!(
                "unexpected HID report lengths: input {input_report_length}, output {output_report_length} (expected {REPORT_LEN})"
            )));
        }
        Ok(Self {
            io: HidHandle { handle, event },
            input_report_length,
            output_report_length,
            path: path.to_string(),
        })
    }

    #[must_use]
    pub fn path(&self) -> &str {
        &self.path
    }

    /// HID input/output report byte lengths including the report ID.
    #[must_use]
    pub fn report_lengths(&self) -> (usize, usize) {
        (self.input_report_length, self.output_report_length)
    }

    fn overlapped_write(&self, report: &[u8; REPORT_LEN]) -> Result<(), TransportError> {
        // SAFETY: event is a valid auto-reset event owned by this transport.
        let _ = unsafe { ResetEvent(self.io.event) };
        let mut overlapped = OVERLAPPED {
            hEvent: self.io.event,
            ..OVERLAPPED::default()
        };
        let mut written = 0_u32;
        // SAFETY: handle/event are valid; report and overlapped live for the call.
        match unsafe {
            WriteFile(
                self.io.handle,
                Some(report.as_slice()),
                Some(&mut written),
                Some(&mut overlapped),
            )
        } {
            Ok(()) => {}
            Err(error) if error.code().0 == HRESULT_IO_PENDING => {
                // SAFETY: overlapped belongs to this outstanding write.
                let wait = unsafe { WaitForSingleObject(self.io.event, 500) };
                if wait == WAIT_EVENT(0) {
                    // SAFETY: overlapped I/O completed and is retrieved here.
                    unsafe {
                        GetOverlappedResult(self.io.handle, &overlapped, &mut written, false)
                    }
                    .map_err(map_io_error)?;
                } else {
                    // SAFETY: cancel only this transport's outstanding request.
                    unsafe {
                        let _ = CancelIoEx(self.io.handle, Some(&overlapped));
                    }
                    return Err(TransportError::Timeout);
                }
            }
            Err(error) => return Err(map_io_error(error)),
        }
        if written as usize != report.len() {
            return Err(TransportError::Io(format!(
                "short HID write: {written} of {} bytes",
                report.len()
            )));
        }
        Ok(())
    }
}

impl Transport for WindowsHidTransport {
    fn write_report(&mut self, report: &[u8; REPORT_LEN]) -> Result<(), TransportError> {
        self.overlapped_write(report)
    }

    fn read_report(&mut self, timeout_ms: u64) -> Result<Option<[u8; REPORT_LEN]>, TransportError> {
        // SAFETY: event is a valid event owned by this transport.
        let _ = unsafe { ResetEvent(self.io.event) };
        let buffer_length = self.input_report_length.max(REPORT_LEN);
        let mut buffer = vec![0_u8; buffer_length];
        let mut overlapped = OVERLAPPED {
            hEvent: self.io.event,
            ..OVERLAPPED::default()
        };
        let mut read = 0_u32;
        // SAFETY: handle/event/buffer/overlapped are valid for the duration.
        match unsafe {
            ReadFile(
                self.io.handle,
                Some(buffer.as_mut_slice()),
                Some(&mut read),
                Some(&mut overlapped),
            )
        } {
            Ok(()) => {}
            Err(error) if error.code().0 == HRESULT_IO_PENDING => {
                let timeout = timeout_ms.min(u64::from(u32::MAX)) as u32;
                // SAFETY: overlapped belongs to this outstanding read.
                let wait = unsafe { WaitForSingleObject(self.io.event, timeout) };
                if wait == WAIT_EVENT(0) {
                    // SAFETY: overlapped I/O completed and is retrieved here.
                    unsafe { GetOverlappedResult(self.io.handle, &overlapped, &mut read, false) }
                        .map_err(map_io_error)?;
                } else {
                    // SAFETY: cancel only this transport's outstanding request.
                    unsafe {
                        let _ = CancelIoEx(self.io.handle, Some(&overlapped));
                        let _ = WaitForSingleObject(self.io.event, 100);
                        let _ = ResetEvent(self.io.event);
                    }
                    return Ok(None);
                }
            }
            Err(error) => return Err(map_io_error(error)),
        }
        if read == 0 {
            return Ok(None);
        }
        let copy_length = (read as usize).min(REPORT_LEN).min(buffer.len());
        let mut report = [0_u8; REPORT_LEN];
        report[..copy_length].copy_from_slice(&buffer[..copy_length]);
        Ok(Some(report))
    }
}

fn map_io_error(error: windows::core::Error) -> TransportError {
    if error.code().0 == HRESULT_BROKEN_PIPE {
        TransportError::Disconnected
    } else {
        TransportError::Io(error.to_string())
    }
}

fn enumerate_hid_paths() -> Result<Vec<String>, String> {
    // SAFETY: requests a present-device interface list for the HID class GUID.
    let devices = unsafe {
        SetupDiGetClassDevsW(
            Some(&GUID_DEVINTERFACE_HID),
            PCWSTR::null(),
            None,
            DIGCF_PRESENT | DIGCF_DEVICEINTERFACE,
        )
    }
    .map_err(|error| format!("enumerate HID class devices: {error}"))?;

    let mut paths = Vec::new();
    for index in 0.. {
        let mut interface = SP_DEVICE_INTERFACE_DATA {
            cbSize: size_of::<SP_DEVICE_INTERFACE_DATA>() as u32,
            ..SP_DEVICE_INTERFACE_DATA::default()
        };
        // SAFETY: devices is a valid device info set and interface is writable.
        let result = unsafe {
            SetupDiEnumDeviceInterfaces(
                devices,
                None,
                &GUID_DEVINTERFACE_HID,
                index,
                &mut interface,
            )
        };
        if result.is_err() {
            break;
        }
        let mut required = 0_u32;
        // SAFETY: first call obtains the required detail buffer size.
        let _ = unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                devices,
                &interface,
                None,
                0,
                Some(&mut required),
                None,
            )
        };
        if required == 0 {
            continue;
        }
        let mut buffer = vec![0_u32; (required as usize).div_ceil(4)];
        let detail_pointer = buffer
            .as_mut_ptr()
            .cast::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>();
        // SAFETY: buffer has alignment 4 and at least required bytes.
        unsafe {
            (*detail_pointer).cbSize = size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
        }
        // SAFETY: buffer is sufficiently large and detail pointer is aligned.
        if unsafe {
            SetupDiGetDeviceInterfaceDetailW(
                devices,
                &interface,
                Some(detail_pointer),
                required,
                None,
                None,
            )
        }
        .is_err()
        {
            continue;
        }
        let bytes = buffer.as_slice();
        let byte_length = std::mem::size_of_val(bytes);
        // SAFETY: reading within the allocated buffer, starting after cbSize.
        let wide = unsafe {
            let base = (buffer.as_ptr() as *const u8).add(4);
            let units = (byte_length - 4) / 2;
            let data = std::slice::from_raw_parts(base.cast::<u16>(), units);
            let end = data
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(data.len());
            String::from_utf16_lossy(&data[..end])
        };
        if !wide.is_empty() {
            paths.push(wide);
        }
    }
    // SAFETY: devices was returned by SetupDiGetClassDevsW and is no longer needed.
    let _ = unsafe { SetupDiDestroyDeviceInfoList(devices) };
    Ok(paths)
}

fn is_target_path(path: &str) -> bool {
    let lower = path.to_ascii_lowercase();
    lower.contains("vid_1a86&pid_fe07") && lower.contains("mi_00")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_path_filter_accepts_only_vendor_control_interface() {
        assert!(is_target_path(
            r"\?\HID#VID_1A86&PID_FE07&MI_00#8&b1edf3a&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        ));
        assert!(is_target_path(
            r"\?\hid#vid_1a86&pid_fe07&mi_00#8&abc&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        ));
        assert!(!is_target_path(
            r"\?\HID#VID_1A86&PID_FE07&MI_01#8&b1edf3a&0&0001#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        ));
        assert!(!is_target_path(
            r"\?\HID#VID_046D&PID_C53F&MI_00#8&b1edf3a&0&0000#{4d1e55b2-f16f-11cf-88cb-001111000030}"
        ));
    }
}
