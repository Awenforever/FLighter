//! Windows app-theme detection (light / dark) for the UI.

use windows::Win32::Foundation::ERROR_SUCCESS;
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE, REG_DWORD, REG_VALUE_TYPE, RegCloseKey,
    RegOpenKeyExW, RegQueryValueExW,
};
use windows::core::PCWSTR;

const PERSONALIZE_SUBKEY: &str =
    "Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize";
const APPS_USE_LIGHT_THEME: &str = "AppsUseLightTheme";

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

fn read_personalize_dword(name: &str) -> Option<u32> {
    let subkey = wide(PERSONALIZE_SUBKEY);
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
    if open != ERROR_SUCCESS {
        return None;
    }
    let key = raw;
    let value_name = wide(name);
    let mut kind = REG_VALUE_TYPE::default();
    let mut data = 0_u32;
    let mut size = u32::try_from(std::mem::size_of::<u32>()).ok()?;
    // SAFETY: key is open; value_name is NUL-terminated; data/size are valid out pointers.
    let query = unsafe {
        RegQueryValueExW(
            key,
            PCWSTR(value_name.as_ptr()),
            None,
            Some(&mut kind),
            Some((&mut data as *mut u32).cast::<u8>()),
            Some(&mut size),
        )
    };
    // SAFETY: key was returned by a successful RegOpenKeyExW call.
    unsafe {
        let _ = RegCloseKey(key);
    }
    if query == ERROR_SUCCESS && kind == REG_DWORD && size == 4 {
        Some(data)
    } else {
        None
    }
}

/// True when Windows is configured to use the light app theme.
///
/// Reads `HKCU\\...\\Themes\\Personalize\\AppsUseLightTheme` (0 = dark,
/// non-zero = light). Missing or unreadable values default to light, matching
/// the Windows default.
#[must_use]
pub fn system_prefers_light_theme() -> bool {
    read_personalize_dword(APPS_USE_LIGHT_THEME).is_none_or(|value| value != 0)
}

#[cfg(test)]
mod tests {
    #[test]
    fn theme_query_never_panics() {
        let _ = super::system_prefers_light_theme();
    }
}
