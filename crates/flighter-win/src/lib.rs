#![forbid(unsafe_code)]
//! Windows-specific capture, audio, lifecycle and IPC integration for FLighter.
//!
//! This crate is a scaffold. Implementations must keep the hot path allocation
//! free and may only write to HID from the device owner in flighter-daemon.
