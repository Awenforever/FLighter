#![forbid(unsafe_code)]
//! HID transport, capabilities, reconnection and mock devices for FLighter.
//!
//! Hardware access is not implemented in the scaffold. All automated tests must
//! use the mock transport until live-light testing is explicitly authorized.

/// Re-export the pure protocol crate for callers that only need the device API.
pub use flighter_core as core;
