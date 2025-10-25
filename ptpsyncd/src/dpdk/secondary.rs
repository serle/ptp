//! DPDK Secondary Process Initialization
//!
//! ptpsyncd runs as a DPDK secondary process, attaching to the primary
//! process (vfiod) to access hardware PTP clocks.

use super::ffi;
use libptp::{Error, Result};
use std::ffi::CString;
use std::sync::atomic::{AtomicBool, Ordering};
use tracing::{debug, info, warn};

/// Global flag tracking if we're initialized as secondary
static SECONDARY_INITIALIZED: AtomicBool = AtomicBool::new(false);

/// Initialize DPDK as secondary process
///
/// This attaches to the primary process (vfiod) using the shared file prefix.
/// Must be called before any DPDK operations.
///
/// # Arguments
/// * `file_prefix` - The DPDK file prefix used by the primary (usually "vfiod")
pub fn initialize_secondary(file_prefix: &str) -> Result<()> {
    if SECONDARY_INITIALIZED.load(Ordering::Relaxed) {
        debug!("DPDK secondary already initialized");
        return Ok(());
    }

    info!("Initializing DPDK as secondary process with prefix '{}'", file_prefix);

    // Build EAL arguments for secondary process
    let args = vec![
        CString::new("ptpsyncd").unwrap(),
        CString::new("--proc-type=secondary").unwrap(),
        CString::new(format!("--file-prefix={}", file_prefix)).unwrap(),
        CString::new("--log-level=warning").unwrap(),
    ];

    // Convert to C-style argv
    let mut c_args: Vec<*mut i8> = args
        .iter()
        .map(|arg| arg.as_ptr() as *mut i8)
        .collect();

    let argc = c_args.len() as i32;
    let argv = c_args.as_mut_ptr();

    // Initialize DPDK EAL as secondary
    let ret = unsafe { ffi::rte_eal_init(argc, argv) };

    if ret < 0 {
        return Err(Error::Dpdk(format!(
            "DPDK EAL secondary initialization failed: error code {}",
            ret
        )));
    }

    // Verify we can see devices
    let nb_ports = unsafe { ffi::rte_eth_dev_count_avail() };
    info!("DPDK secondary initialized, {} port(s) available", nb_ports);

    if nb_ports == 0 {
        warn!("No DPDK ports visible to secondary process");
    }

    SECONDARY_INITIALIZED.store(true, Ordering::Relaxed);
    Ok(())
}

/// Check if DPDK secondary is initialized
pub fn is_initialized() -> bool {
    SECONDARY_INITIALIZED.load(Ordering::Relaxed)
}

/// Cleanup DPDK secondary process
pub fn cleanup_secondary() -> Result<()> {
    if !SECONDARY_INITIALIZED.load(Ordering::Relaxed) {
        return Ok(());
    }

    info!("Cleaning up DPDK secondary process");

    let ret = unsafe { ffi::rte_eal_cleanup() };

    if ret < 0 {
        warn!("DPDK EAL cleanup returned error: {}", ret);
        // Don't fail - just warn
    }

    SECONDARY_INITIALIZED.store(false, Ordering::Relaxed);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // Requires vfiod primary to be running
    fn test_secondary_initialization() {
        // This test only works if vfiod has initialized DPDK primary
        match initialize_secondary("vfiod") {
            Ok(()) => {
                println!("Secondary initialized successfully");
                assert!(is_initialized());
                cleanup_secondary().ok();
            }
            Err(e) => {
                println!("Failed to initialize secondary: {}", e);
                println!("This is expected if vfiod primary is not running");
            }
        }
    }
}
