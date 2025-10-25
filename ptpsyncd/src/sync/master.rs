//! Master clock abstraction
//!
//! Provides a reference time source for synchronizing slave clocks.
//! Supports "local" mode (CLOCK_REALTIME) and "network" mode (PTP device
//! that is synced to network grandmaster by ptp4l or hardware).

use crate::backend::PtpBackend;
use libptp::Result;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use tokio::sync::RwLock;
use tracing::{trace, warn};

/// Master clock modes
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MasterClockMode {
    /// Sync to local CLOCK_REALTIME
    Local,

    /// Sync to PTP device that is synced to network grandmaster
    Network,
}

impl MasterClockMode {
    pub fn from_str(s: &str) -> Option<Self> {
        match s {
            "local" => Some(Self::Local),
            "network" => Some(Self::Network),
            _ => None,
        }
    }
}

/// Master clock - source of reference time
pub struct MasterClock {
    mode: MasterClockMode,
    network_device: Option<Arc<RwLock<Box<dyn PtpBackend>>>>,
}

impl MasterClock {
    /// Create a new master clock in local mode
    pub fn new(mode: MasterClockMode) -> Self {
        Self {
            mode,
            network_device: None,
        }
    }

    /// Create a new master clock in network mode with specific device
    pub fn new_network(device: Box<dyn PtpBackend>) -> Self {
        Self {
            mode: MasterClockMode::Network,
            network_device: Some(Arc::new(RwLock::new(device))),
        }
    }

    /// Read the current master time in nanoseconds since UNIX epoch
    pub fn read_time(&self) -> Result<i64> {
        match self.mode {
            MasterClockMode::Local => self.read_local_time(),
            MasterClockMode::Network => self.read_network_time(),
        }
    }

    /// Read local system time (CLOCK_REALTIME)
    fn read_local_time(&self) -> Result<i64> {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| libptp::Error::Kernel(format!("System time error: {}", e)))?;

        let time_ns = now.as_secs() as i64 * 1_000_000_000 + now.subsec_nanos() as i64;

        trace!("Master clock (local): {}ns", time_ns);
        Ok(time_ns)
    }

    /// Read time from network-synced PTP device
    fn read_network_time(&self) -> Result<i64> {
        if let Some(device) = &self.network_device {
            // We need to block on the async lock in a sync context
            // This is safe because read_time is typically called from async context
            // and the lock is held very briefly
            match tokio::runtime::Handle::try_current() {
                Ok(handle) => {
                    let device = handle.block_on(device.read());
                    let time_ns = device.read_time()?;
                    trace!("Master clock (network from {}): {}ns", device.device_path().display(), time_ns);
                    Ok(time_ns)
                }
                Err(_) => {
                    warn!("Cannot read network device outside async context, falling back to local time");
                    self.read_local_time()
                }
            }
        } else {
            warn!("Network mode master clock has no device, falling back to local time");
            self.read_local_time()
        }
    }

    /// Get the master clock mode
    pub fn mode(&self) -> MasterClockMode {
        self.mode
    }

    /// Get the master device path (for network mode)
    pub fn master_device_path(&self) -> Option<String> {
        if let Some(device) = &self.network_device {
            // Try to get the path without async
            match tokio::runtime::Handle::try_current() {
                Ok(handle) => {
                    let device = handle.block_on(device.read());
                    Some(device.device_path().display().to_string())
                }
                Err(_) => None,
            }
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_master_clock_local() {
        let master = MasterClock::new(MasterClockMode::Local);

        let time1 = master.read_time().unwrap();
        assert!(time1 > 0);

        // Wait a bit
        std::thread::sleep(std::time::Duration::from_millis(10));

        let time2 = master.read_time().unwrap();
        assert!(time2 > time1);

        // Should be roughly 10ms apart (allow some tolerance)
        let diff_ms = (time2 - time1) / 1_000_000;
        assert!(diff_ms >= 9 && diff_ms <= 15);
    }

    #[test]
    fn test_master_clock_mode() {
        let master = MasterClock::new(MasterClockMode::Local);
        assert_eq!(master.mode(), MasterClockMode::Local);
    }

    #[test]
    fn test_master_clock_mode_from_str() {
        assert_eq!(MasterClockMode::from_str("local"), Some(MasterClockMode::Local));
        assert_eq!(MasterClockMode::from_str("network"), Some(MasterClockMode::Network));
        assert_eq!(MasterClockMode::from_str("invalid"), None);
    }
}
