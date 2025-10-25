//! DPDK PTP backend wrapper

use super::PtpBackend;
use crate::dpdk::DpdkTimesync;
use libptp::{Error, Result};
use std::path::PathBuf;
use tracing::warn;

/// DPDK backend for PTP operations
pub struct DpdkBackend {
    device_path: PathBuf,
    timesync: DpdkTimesync,
    capabilities: super::BackendCapabilities,
}

impl DpdkBackend {
    /// Create a new DPDK backend from port ID
    ///
    /// This is used when vfiod (DPDK primary) has already initialized the port.
    /// ptpsyncd attaches as secondary and only uses timesync APIs.
    pub fn new_from_port_id(port_id: u16) -> Result<Self> {
        let device_path = PathBuf::from(format!("/dev/dpdk-port-{}", port_id));
        let timesync = DpdkTimesync::new(port_id);

        // Port is already initialized by vfiod, timesync already enabled
        // Just verify we can read the clock

        // Check if clock needs initialization (DPDK clocks start at 0)
        let current_time = timesync.read_time()?;
        if current_time == 0 {
            // Initialize clock with current system time
            use std::time::SystemTime;
            let sys_time = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .map_err(|e| Error::Dpdk(format!("Failed to get system time: {}", e)))?;

            let sys_time_ns = sys_time.as_secs() as i64 * 1_000_000_000
                            + sys_time.subsec_nanos() as i64;

            timesync.write_time(sys_time_ns)?;
        }

        // Detect capabilities by testing operations
        let capabilities = Self::detect_capabilities(&timesync, port_id);

        Ok(Self {
            device_path,
            timesync,
            capabilities,
        })
    }

    /// Detect what capabilities this PMD actually supports
    fn detect_capabilities(timesync: &DpdkTimesync, port_id: u16) -> super::BackendCapabilities {
        // Test frequency adjustment support (0 ppb should be safe)
        let supports_freq_adjustment = match timesync.adjust_freq(0) {
            Ok(()) => {
                tracing::debug!("Port {} supports frequency adjustment", port_id);
                true
            }
            Err(ref e) if e.to_string().contains("-95") => {
                // -95 = EOPNOTSUPP - expected for many PMDs
                tracing::debug!("Port {} does not support frequency adjustment (EOPNOTSUPP)", port_id);
                false
            }
            Err(e) => {
                // Unexpected error - log warning but assume not supported
                warn!("Port {} frequency adjustment test failed unexpectedly: {}", port_id, e);
                false
            }
        };

        // All DPDK PMDs support phase adjustment and write_time
        // (if they don't, initialization would have failed earlier)
        super::BackendCapabilities {
            supports_freq_adjustment,
            supports_phase_adjustment: true,
            supports_write_time: true,
        }
    }
}

impl PtpBackend for DpdkBackend {
    fn capabilities(&self) -> super::BackendCapabilities {
        // Return runtime-detected capabilities
        self.capabilities
    }

    fn read_time(&self) -> Result<i64> {
        self.timesync.read_time()
    }

    fn write_time(&self, time_ns: i64) -> Result<()> {
        self.timesync.write_time(time_ns)
    }

    fn adjust_time(&self, delta_ns: i64) -> Result<()> {
        self.timesync.adjust_time(delta_ns)
    }

    fn adjust_freq(&self, freq_ppb: i64) -> Result<()> {
        self.timesync.adjust_freq(freq_ppb)
    }

    fn device_path(&self) -> &PathBuf {
        &self.device_path
    }

    fn backend_name(&self) -> &str {
        "dpdk"
    }
}
