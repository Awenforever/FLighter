//! Read-only detection of competing lighting applications.
//!
//! The vendor DX Light app keeps its own HID handle and state machine. FLighter
//! must never silently fight it for the strip, so before opening the hardware
//! interface in live mode the engine asks this module for a process snapshot
//! and refuses to connect while a known vendor executable is running. Nothing
//! here opens, signals, suspends or modifies another process.

use std::mem::size_of;

use windows::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};

/// Executable names known to compete for the same USB HID strip.
const COMPETING_EXECUTABLES: &[&str] = &[
    "dx light.exe",
    "dx-light.exe",
    "dxlight.exe",
    "quiklight.exe",
];

/// Whether an executable file name belongs to a known competing controller.
#[must_use]
pub fn is_competing_executable(name: &str) -> bool {
    let lower = name.trim().to_ascii_lowercase();
    COMPETING_EXECUTABLES.contains(&lower.as_str())
}

/// Names of currently running competing executables (deduplicated, sorted).
///
/// Returns an empty list when the snapshot cannot be taken; callers treat the
/// check as advisory and still perform their own HID validation.
#[must_use]
pub fn detect_competing_processes() -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    // SAFETY: CreateToolhelp32Snapshot only reads the system process list and
    // returns an owned handle that is closed at the end of this function.
    let snapshot = match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) } {
        Ok(handle) => handle,
        Err(_) => return found,
    };
    if snapshot == INVALID_HANDLE_VALUE || snapshot.0.is_null() {
        return found;
    }
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: entry is a valid, correctly sized PROCESSENTRY32W for the
    // duration of the iteration; the handle stays open until CloseHandle.
    let mut has_entry = unsafe { Process32FirstW(snapshot, &mut entry).is_ok() };
    while has_entry {
        let end = entry
            .szExeFile
            .iter()
            .position(|unit| *unit == 0)
            .unwrap_or(entry.szExeFile.len());
        let name = String::from_utf16_lossy(&entry.szExeFile[..end]);
        if is_competing_executable(&name)
            && !found
                .iter()
                .any(|existing| existing.eq_ignore_ascii_case(&name))
        {
            found.push(name);
        }
        // SAFETY: same valid handle and entry as above.
        has_entry = unsafe { Process32NextW(snapshot, &mut entry).is_ok() };
    }
    // SAFETY: snapshot is an owned handle obtained from CreateToolhelp32Snapshot.
    let _ = unsafe { CloseHandle(snapshot) };
    found.sort();
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn known_vendor_names_match_case_insensitively() {
        assert!(is_competing_executable("DX Light.exe"));
        assert!(is_competing_executable("dx light.exe"));
        assert!(is_competing_executable("QUIKLIGHT.EXE"));
        assert!(is_competing_executable("dxlight.exe"));
    }

    #[test]
    fn unrelated_processes_are_not_competing() {
        assert!(!is_competing_executable("electron.exe"));
        assert!(!is_competing_executable("LightPeek.exe"));
        assert!(!is_competing_executable("flighter-daemon.exe"));
        assert!(!is_competing_executable(""));
    }

    #[test]
    fn snapshot_returns_a_well_formed_sorted_list() {
        let first = detect_competing_processes();
        let mut sorted = first.clone();
        sorted.sort();
        sorted.dedup_by(|a, b| a.eq_ignore_ascii_case(b));
        assert_eq!(first, sorted);
        // The check must never return this process itself.
        assert!(
            !first
                .iter()
                .any(|name| name.eq_ignore_ascii_case("flighter-win.exe"))
        );
    }
}
