//! PTP backend abstraction
//!
//! This module provides a unified interface for interacting with PTP clocks
//! through different backends (kernel ioctl or DPDK).

use libptp::Result;
use std::path::PathBuf;

pub mod kernel;

#[cfg(feature = "dpdk")]
pub mod dpdk_backend;

/// Backend capabilities - what clock adjustment methods are supported
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BackendCapabilities {
    /// Can adjust clock frequency (for drift correction)
    pub supports_freq_adjustment: bool,

    /// Can adjust clock phase (for immediate offset correction)
    pub supports_phase_adjustment: bool,

    /// Can write absolute time to clock
    pub supports_write_time: bool,
}

impl BackendCapabilities {
    /// Full capabilities - supports all adjustment methods
    ///
    /// Typical for kernel backends which support all POSIX clock operations
    pub const FULL: Self = Self {
        supports_freq_adjustment: true,
        supports_phase_adjustment: true,
        supports_write_time: true,
    };

    /// Phase-only capabilities - only supports phase adjustment
    ///
    /// This is a convenience constant, but DPDK backends should detect
    /// capabilities at runtime rather than using this hardcoded value.
    pub const PHASE_ONLY: Self = Self {
        supports_freq_adjustment: false,
        supports_phase_adjustment: true,
        supports_write_time: true,
    };
}

/// Unified interface for PTP clock operations
pub trait PtpBackend: Send + Sync {
    /// Get backend capabilities
    ///
    /// Check this before calling adjust_freq or adjust_time to ensure
    /// the backend supports the desired operation.
    fn capabilities(&self) -> BackendCapabilities;

    /// Read the current hardware time
    ///
    /// Returns time in nanoseconds since epoch
    fn read_time(&self) -> Result<i64>;

    /// Write/set the hardware time
    ///
    /// time_ns: Time in nanoseconds since epoch
    ///
    /// Only call if capabilities().supports_write_time is true
    fn write_time(&self, time_ns: i64) -> Result<()>;

    /// Adjust the hardware time by a delta (phase adjustment)
    ///
    /// delta_ns: Time adjustment in nanoseconds (positive or negative)
    ///
    /// Only call if capabilities().supports_phase_adjustment is true
    fn adjust_time(&self, delta_ns: i64) -> Result<()>;

    /// Adjust the hardware clock frequency (for drift correction)
    ///
    /// freq_ppb: Frequency adjustment in parts per billion (ppb)
    ///          Positive values speed up the clock, negative values slow it down
    ///
    /// Only call if capabilities().supports_freq_adjustment is true
    fn adjust_freq(&self, freq_ppb: i64) -> Result<()>;

    /// Get the device path for this backend
    fn device_path(&self) -> &PathBuf;

    /// Get a human-readable name for this backend
    fn backend_name(&self) -> &str;
}
