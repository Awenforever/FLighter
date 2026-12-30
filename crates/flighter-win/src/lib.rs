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
pub mod time;
