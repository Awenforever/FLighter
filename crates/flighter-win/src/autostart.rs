//! Per-user logon autostart through the HKCU Run key.
//!
//! A dedicated value named `FLighter` is registered under
//! `HKCU\\Software\\Microsoft\\Windows\\CurrentVersion\\Run` with the daemon
//! executable and `--background`. This needs no administrator rights, works in
//! every interactive logon and matches how the vendor application registers
//! its own startup entry (a separate value is never touched by FLighter).

use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    REG_VALUE_TYPE, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW,
    RegSetValueExW,
};
use windows::core::PCWSTR;

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
/// Value name under the HKCU Run key.
pub const RUN_VALUE_NAME: &str = "FLighter";

/// Command line stored in the Run value (including quotes around the exe).
#[must_use]
pub fn task_command_line(exe: &Path) -> String {
    format!("\"{}\" --background", exe.display())
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn status_error(context: &str, status: u32) -> String {
    format!(
        "{context}: {}",
        std::io::Error::from_raw_os_error(status as i32)
    )
}

struct RegKey(HKEY);

impl Drop for RegKey {
    fn drop(&mut self) {
        // SAFETY: this handle was returned by a successful registry open/create call.
        unsafe {
            let _ = RegCloseKey(self.0);
        }
    }
}

/// Query whether the FLighter Run value currently exists.
pub fn is_enabled() -> Result<bool, String> {
    let subkey = wide(RUN_SUBKEY);
    let mut raw = HKEY::default();
    // SAFETY: pointers are valid NUL-terminated UTF-16 buffers and raw is an out pointer.
    let open = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            None,
            KEY_QUERY_VALUE,
            &mut raw,
        )
    };
    if open == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if open != ERROR_SUCCESS {
        return Err(status_error("open HKCU Run key", open.0));
    }
    let key = RegKey(raw);
    let name = wide(RUN_VALUE_NAME);
    let mut kind = REG_VALUE_TYPE::default();
    let mut bytes = 0_u32;
    // SAFETY: key is open; name is NUL-terminated; optional out pointers are valid.
    let query = unsafe {
        RegQueryValueExW(
            key.0,
            PCWSTR(name.as_ptr()),
            None,
            Some(&mut kind),
            None,
            Some(&mut bytes),
        )
    };
    if query == ERROR_FILE_NOT_FOUND {
        return Ok(false);
    }
    if query != ERROR_SUCCESS {
        return Err(status_error("query FLighter Run value", query.0));
    }
    Ok(bytes > 0)
}

/// Enable or disable FLighter's per-user logon entry.
///
/// The caller is the daemon; enabling registers the current executable path.
pub fn set_enabled(enabled: bool, daemon_exe: &Path) -> Result<(), String> {
    let subkey = wide(RUN_SUBKEY);
    if enabled {
        let mut raw = HKEY::default();
        // SAFETY: subkey is NUL-terminated, key is an out pointer; optional args are None.
        let open = unsafe {
            RegCreateKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                PCWSTR::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE,
                None,
                &mut raw,
                None,
            )
        };
        if open != ERROR_SUCCESS {
            return Err(status_error("open HKCU Run key for writing", open.0));
        }
        let key = RegKey(raw);
        let command = task_command_line(daemon_exe);
        let data = wide(&command);
        // SAFETY: key is open; name is NUL-terminated; data is a valid UTF-16 byte slice.
        let bytes = unsafe {
            std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * size_of::<u16>())
        };
        let name = wide(RUN_VALUE_NAME);
        // SAFETY: key is open; name and value data live for the call.
        let set =
            unsafe { RegSetValueExW(key.0, PCWSTR(name.as_ptr()), None, REG_SZ, Some(bytes)) };
        if set != ERROR_SUCCESS {
            return Err(status_error("write FLighter Run value", set.0));
        }
        Ok(())
    } else {
        let mut raw = HKEY::default();
        // SAFETY: subkey is NUL-terminated and raw is a valid out pointer.
        let open = unsafe {
            RegOpenKeyExW(
                HKEY_CURRENT_USER,
                PCWSTR(subkey.as_ptr()),
                None,
                KEY_SET_VALUE,
                &mut raw,
            )
        };
        if open == ERROR_FILE_NOT_FOUND {
            return Ok(());
        }
        if open != ERROR_SUCCESS {
            return Err(status_error("open HKCU Run key", open.0));
        }
        let key = RegKey(raw);
        let name = wide(RUN_VALUE_NAME);
        // SAFETY: key is open and name is NUL-terminated.
        let delete = unsafe { RegDeleteValueW(key.0, PCWSTR(name.as_ptr())) };
        if delete == ERROR_SUCCESS || delete == ERROR_FILE_NOT_FOUND {
            Ok(())
        } else {
            Err(status_error("delete FLighter Run value", delete.0))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn run_command_quotes_executable_and_uses_background_flag() {
        let command =
            task_command_line(Path::new(r"C:\Program Files\FLighter\flighter-daemon.exe"));
        assert_eq!(
            command,
            r#""C:\Program Files\FLighter\flighter-daemon.exe" --background"#
        );
    }

    #[test]
    fn wide_strings_are_nul_terminated() {
        let value = wide("FLighter");
        assert_eq!(value.last(), Some(&0));
        assert_eq!(value.len(), 9);
    }
}
