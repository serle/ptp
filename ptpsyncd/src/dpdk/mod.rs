//! DPDK Secondary Process for PTP Clock Synchronization
//!
//! This module provides DPDK secondary process support for ptpsyncd.
//! The primary process (vfiod) initializes DPDK and configures ports,
//! while ptpsyncd attaches as secondary to access PTP hardware clocks.
//!
//! Architecture:
//! - vfiod: DPDK primary, port configuration, lifecycle management
//! - ptpsyncd: DPDK secondary, clock synchronization only
//! - Communication: Notifications (push) + Query API (pull)

#[cfg(feature = "dpdk")]
pub mod ffi;

#[cfg(feature = "dpdk")]
mod secondary;

#[cfg(feature = "dpdk")]
mod timesync;

#[cfg(feature = "dpdk")]
pub mod vfiod_client;

#[cfg(feature = "dpdk")]
pub use secondary::{cleanup_secondary, initialize_secondary, is_initialized};

#[cfg(feature = "dpdk")]
pub use timesync::DpdkTimesync;

#[cfg(feature = "dpdk")]
pub use vfiod_client::{query_dpdk_clocks, DpdkClockNotification, DpdkClockResponse};

#[cfg(feature = "dpdk")]
pub use libvfio::DpdkClockInfo;

// Stub implementations when DPDK is not available
#[cfg(not(feature = "dpdk"))]
pub fn initialize_secondary(_file_prefix: &str) -> libptp::Result<()> {
    Ok(())
}

#[cfg(not(feature = "dpdk"))]
pub fn cleanup_secondary() -> libptp::Result<()> {
    Ok(())
}

#[cfg(not(feature = "dpdk"))]
pub fn is_initialized() -> bool {
    false
}

#[cfg(not(feature = "dpdk"))]
pub fn query_dpdk_clocks() -> libptp::Result<Vec<libvfio::DpdkClockInfo>> {
    Ok(Vec::new())
}
