#![forbid(unsafe_code)]
//! Pure domain logic for FLighter.
//!
//! This crate must stay free of OS and hardware dependencies so that protocol,
//! colour, scheduling, state transitions and audio feature math can be tested
//! everywhere without touching a device.

pub mod audio;
pub mod color;
pub mod config;
pub mod ipc;
pub mod layout;
pub mod model;
pub mod protocol;
pub mod schedule;
pub mod update;

/// Crate version, reused by the binaries for diagnostics.
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[cfg(test)]
mod tests {
    #[test]
    fn exposes_package_version() {
        assert!(!super::VERSION.is_empty());
    }
}
