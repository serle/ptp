//! DPDK timesync operations for PTP

use super::ffi;
use libptp::{Error, Result};
use std::mem::MaybeUninit;
use std::time::Duration;
use tracing::debug;

/// DPDK timesync operations for a specific port
#[allow(dead_code)]
pub struct DpdkTimesync {
    port_id: u16,
}

#[allow(dead_code)]
impl DpdkTimesync {
    /// Create a new DpdkTimesync for the given port
    ///
    /// Note: Port must already be initialized by vfiod (DPDK primary).
    /// ptpsyncd runs as secondary and only uses the timesync APIs.
    pub fn new(port_id: u16) -> Self {
        Self { port_id }
    }

    /// Enable timesync/PTP on this port
    ///
    /// Note: This is typically already enabled by vfiod, but calling
    /// it again is idempotent.
    pub fn enable(&self) -> Result<()> {
        debug!("Enabling timesync on DPDK port {}", self.port_id);

        let ret = unsafe { ffi::rte_eth_timesync_enable(self.port_id) };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to enable timesync on port {}: error code {}",
                self.port_id, ret
            )));
        }

        Ok(())
    }

    /// Disable timesync/PTP on this port
    pub fn disable(&self) -> Result<()> {
        debug!("Disabling timesync on DPDK port {}", self.port_id);

        let ret = unsafe { ffi::rte_eth_timesync_disable(self.port_id) };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to disable timesync on port {}: error code {}",
                self.port_id, ret
            )));
        }

        Ok(())
    }

    /// Read the current hardware time
    ///
    /// Returns time in nanoseconds since epoch
    pub fn read_time(&self) -> Result<i64> {
        let mut ts = MaybeUninit::<ffi::timespec>::uninit();

        let ret = unsafe { ffi::rte_eth_timesync_read_time(self.port_id, ts.as_mut_ptr()) };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to read time on port {}: error code {}",
                self.port_id, ret
            )));
        }

        let ts = unsafe { ts.assume_init() };

        // Convert timespec to nanoseconds
        let nanos = ts.tv_sec as i64 * 1_000_000_000 + ts.tv_nsec as i64;

        Ok(nanos)
    }

    /// Write/set the hardware time
    ///
    /// time_ns: Time in nanoseconds since epoch
    pub fn write_time(&self, time_ns: i64) -> Result<()> {
        let ts = ffi::timespec {
            tv_sec: (time_ns / 1_000_000_000) as i64,
            tv_nsec: (time_ns % 1_000_000_000) as i64,
        };

        let ret = unsafe { ffi::rte_eth_timesync_write_time(self.port_id, &ts) };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to write time on port {}: error code {}",
                self.port_id, ret
            )));
        }

        Ok(())
    }

    /// Adjust the hardware time by a delta
    ///
    /// delta_ns: Time adjustment in nanoseconds (positive or negative)
    pub fn adjust_time(&self, delta_ns: i64) -> Result<()> {
        let ret = unsafe { ffi::rte_eth_timesync_adjust_time(self.port_id, delta_ns) };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to adjust time on port {}: error code {}",
                self.port_id, ret
            )));
        }

        Ok(())
    }

    /// Adjust the hardware clock frequency
    ///
    /// freq_ppb: Frequency adjustment in parts per billion (ppb)
    ///          Positive values speed up the clock, negative values slow it down
    pub fn adjust_freq(&self, freq_ppb: i64) -> Result<()> {
        let ret = unsafe { ffi::rte_eth_timesync_adjust_freq(self.port_id, freq_ppb) };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to adjust frequency on port {}: error code {}",
                self.port_id, ret
            )));
        }

        Ok(())
    }

    /// Read RX timestamp (from last received PTP packet)
    pub fn read_rx_timestamp(&self) -> Result<Duration> {
        let mut ts = MaybeUninit::<ffi::timespec>::uninit();

        let ret = unsafe {
            ffi::rte_eth_timesync_read_rx_timestamp(self.port_id, ts.as_mut_ptr(), 0)
        };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to read RX timestamp on port {}: error code {}",
                self.port_id, ret
            )));
        }

        let ts = unsafe { ts.assume_init() };

        Ok(Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32))
    }

    /// Read TX timestamp (from last transmitted PTP packet)
    pub fn read_tx_timestamp(&self) -> Result<Duration> {
        let mut ts = MaybeUninit::<ffi::timespec>::uninit();

        let ret = unsafe { ffi::rte_eth_timesync_read_tx_timestamp(self.port_id, ts.as_mut_ptr()) };

        if ret < 0 {
            return Err(Error::Dpdk(format!(
                "Failed to read TX timestamp on port {}: error code {}",
                self.port_id, ret
            )));
        }

        let ts = unsafe { ts.assume_init() };

        Ok(Duration::new(ts.tv_sec as u64, ts.tv_nsec as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // Only run with DPDK installed and device available
    fn test_dpdk_timesync() {
        let ts = DpdkTimesync::new(0);

        // Try to enable timesync
        if let Ok(()) = ts.enable() {
            // Try to read time
            match ts.read_time() {
                Ok(time) => println!("Current time: {} ns", time),
                Err(e) => println!("Failed to read time: {}", e),
            }

            ts.disable().ok();
        }
    }
}
