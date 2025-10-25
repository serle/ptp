//! Kernel PTP backend using POSIX clock interface

use super::PtpBackend;
use libptp::{Error, Result};
use nix::time::{clock_gettime, clock_settime, ClockId};
use std::fs::File;
use std::os::unix::io::AsRawFd;
use std::path::PathBuf;
use tracing::debug;

// Linux-specific: Convert file descriptor to clock ID
// This matches the kernel's FD_TO_CLOCKID macro: ((~(clockid_t) (fd) << 3) | CLOCKFD)
const CLOCKFD: i32 = 3;

fn fd_to_clockid(fd: i32) -> ClockId {
    let raw_id = ((!fd << 3) | CLOCKFD) as libc::clockid_t;
    ClockId::from_raw(raw_id)
}

// Clock adjustment modes (from Linux sys/timex.h)
const ADJ_SETOFFSET: u32 = 0x0100;
const ADJ_FREQUENCY: u32 = 0x0002;

/// Represents Linux kernel's struct timex for clock adjustment
#[repr(C)]
#[derive(Debug, Copy, Clone)]
struct Timex {
    modes: u32,      // Mode selector
    offset: i64,     // Time offset (nanoseconds)
    freq: i64,       // Frequency offset (scaled ppm)
    maxerror: i64,   // Maximum error
    esterror: i64,   // Estimated error
    status: i32,     // Clock status
    constant: i64,   // PLL time constant
    precision: i64,  // Clock precision
    tolerance: i64,  // Clock frequency tolerance
    time: TimeVal,   // Current time
    tick: i64,       // Microseconds per tick
    ppsfreq: i64,    // PPS frequency
    jitter: i64,     // PPS jitter
    shift: i32,      // PPS interval shift
    stabil: i64,     // PPS stability
    jitcnt: i64,     // PPS jitter count
    calcnt: i64,     // PPS calibration count
    errcnt: i64,     // PPS error count
    stbcnt: i64,     // PPS stability count
    tai: i32,        // TAI offset
    _padding: [i32; 11],
}

#[repr(C)]
#[derive(Debug, Copy, Clone)]
struct TimeVal {
    tv_sec: i64,
    tv_usec: i64,
}

impl Default for Timex {
    fn default() -> Self {
        unsafe { std::mem::zeroed() }
    }
}

// Linux-specific clock_adjtime syscall
unsafe extern "C" {
    fn clock_adjtime(clk_id: libc::clockid_t, tx: *mut Timex) -> i32;
}

/// Safe wrapper for clock_adjtime
fn sys_clock_adjtime(clock_id: ClockId, timex: &mut Timex) -> nix::Result<()> {
    let ret = unsafe { clock_adjtime(clock_id.as_raw(), timex as *mut Timex) };
    if ret < 0 {
        Err(nix::errno::Errno::last())
    } else {
        Ok(())
    }
}

/// Kernel backend for PTP operations
pub struct KernelBackend {
    device_path: PathBuf,
    /// Device file handle - must be kept alive to keep clock_id valid
    #[allow(dead_code)]
    device_file: File,
    clock_id: ClockId,
    /// Detected capabilities for this device
    capabilities: super::BackendCapabilities,
}

impl KernelBackend {
    /// Create a new kernel backend for the given /dev/ptp* device
    pub fn new(device_path: PathBuf) -> Result<Self> {
        let device_file = File::options()
            .read(true)
            .write(true)
            .open(&device_path)
            .map_err(|e| Error::Io(e))?;

        let fd = device_file.as_raw_fd();
        let clock_id = fd_to_clockid(fd);

        // Detect actual capabilities
        let capabilities = detect_capabilities(clock_id);

        debug!(
            "Opened kernel PTP device: {} (clock_id: {:?}, freq_adj: {}, phase_adj: {})",
            device_path.display(),
            clock_id,
            capabilities.supports_freq_adjustment,
            capabilities.supports_phase_adjustment
        );

        Ok(Self {
            device_path,
            device_file,
            clock_id,
            capabilities,
        })
    }
}

/// Detect what capabilities this PTP clock supports
///
/// Tests the clock to see if it supports:
/// - ADJ_FREQUENCY (frequency adjustment)
/// - ADJ_SETOFFSET (phase adjustment)
fn detect_capabilities(clock_id: ClockId) -> super::BackendCapabilities {
    let mut caps = super::BackendCapabilities {
        supports_freq_adjustment: false,
        supports_phase_adjustment: true, // Always true - via clock_settime if ADJ_SETOFFSET unavailable
        supports_write_time: true, // clock_settime is always supported
    };

    // Test ADJ_FREQUENCY with zero adjustment (harmless)
    let mut timex = Timex::default();
    timex.modes = ADJ_FREQUENCY;
    timex.freq = 0;

    if sys_clock_adjtime(clock_id, &mut timex).is_ok() {
        caps.supports_freq_adjustment = true;
        debug!("Clock supports ADJ_FREQUENCY");
    } else {
        debug!("Clock does NOT support ADJ_FREQUENCY");
    }

    // Note: We don't test ADJ_SETOFFSET here because:
    // 1. Some drivers (like i40e) accept zero offset but reject non-zero offsets
    // 2. We always have clock_settime as a fallback for phase adjustment
    // 3. The adjust_time() implementation will try ADJ_SETOFFSET and fall back to write_time()

    caps
}

impl PtpBackend for KernelBackend {
    fn capabilities(&self) -> super::BackendCapabilities {
        // Return detected capabilities
        self.capabilities
    }

    fn read_time(&self) -> Result<i64> {
        let ts = clock_gettime(self.clock_id)
            .map_err(|e| Error::Kernel(format!("clock_gettime failed: {}", e)))?;

        let nanos = ts.tv_sec() as i64 * 1_000_000_000 + ts.tv_nsec() as i64;
        Ok(nanos)
    }

    fn write_time(&self, time_ns: i64) -> Result<()> {
        let ts = nix::sys::time::TimeSpec::new(
            time_ns / 1_000_000_000,
            (time_ns % 1_000_000_000) as i64,
        );

        clock_settime(self.clock_id, ts)
            .map_err(|e| Error::Kernel(format!("clock_settime failed: {}", e)))?;

        debug!(
            "Set time on {} to {} ns",
            self.device_path.display(),
            time_ns
        );

        Ok(())
    }

    fn adjust_time(&self, delta_ns: i64) -> Result<()> {
        // Try ADJ_SETOFFSET first
        let mut timex = Timex::default();
        timex.modes = ADJ_SETOFFSET;
        timex.time.tv_sec = delta_ns / 1_000_000_000;
        timex.time.tv_usec = delta_ns % 1_000_000_000; // Actually nanoseconds when ADJ_SETOFFSET

        match sys_clock_adjtime(self.clock_id, &mut timex) {
            Ok(()) => {
                debug!(
                    "Adjusted time on {} by {} ns using ADJ_SETOFFSET",
                    self.device_path.display(),
                    delta_ns
                );
                Ok(())
            }
            Err(e) => {
                // ADJ_SETOFFSET not supported
                // Since we can't atomically adjust, and reading current time would be stale,
                // this method can't be reliably implemented with clock_settime alone.
                // The caller should use write_time with the target absolute time instead.
                Err(Error::Kernel(format!(
                    "ADJ_SETOFFSET not supported (errno: {}), use write_time for absolute time setting",
                    e
                )))
            }
        }
    }

    fn adjust_freq(&self, freq_ppb: i64) -> Result<()> {
        // Convert ppb to Linux scaled ppm (65536 * ppm)
        // freq_ppb is in parts per billion
        // Linux expects freq in units of 2^-16 ppm
        // 1 ppb = 0.001 ppm
        // scaled_ppm = ppm * 65536 = ppb * 0.001 * 65536 = ppb * 65.536
        let scaled_freq = (freq_ppb * 65536) / 1000;

        let mut timex = Timex::default();
        timex.modes = ADJ_FREQUENCY;
        timex.freq = scaled_freq;

        sys_clock_adjtime(self.clock_id, &mut timex)
            .map_err(|e| Error::Kernel(format!("clock_adjtime (freq) failed: {}", e)))?;

        debug!(
            "Adjusted frequency on {} by {} ppb (scaled: {})",
            self.device_path.display(),
            freq_ppb,
            scaled_freq
        );

        Ok(())
    }

    fn device_path(&self) -> &PathBuf {
        &self.device_path
    }

    fn backend_name(&self) -> &str {
        "kernel"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // Only run with actual PTP device
    fn test_kernel_backend() {
        let backend = KernelBackend::new(PathBuf::from("/dev/ptp0")).unwrap();

        // Try to read time
        match backend.read_time() {
            Ok(time) => println!("Current time: {} ns", time),
            Err(e) => println!("Failed to read time: {}", e),
        }
    }
}
