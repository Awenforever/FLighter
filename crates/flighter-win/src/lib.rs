#![deny(unsafe_op_in_unsafe_fn)]
//! Windows-specific capture, audio, lifecycle, storage and IPC integration for
//! FLighter. Pure protocol/state logic stays in flighter-core. Unsafe blocks
//! are confined to thin Win32/COM interop here and carry SAFETY comments.

pub mod audio;
pub mod autostart;
pub mod capture;
pub mod conflict;
pub mod hid;
pub mod ipc;
pub mod platform;
pub mod storage;
pub mod theme;
pub mod time;
pub mod update;

/// True when the Windows user UI language is English (primary language ID 9).
pub fn system_language_is_english() -> bool {
    // SAFETY: GetUserDefaultUILanguage has no pointers or preconditions.
    let lang_id = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    (lang_id & 0x3ff) == 0x09
}
