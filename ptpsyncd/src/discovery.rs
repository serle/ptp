//! PTP device discovery
//!
//! This module discovers all PTP devices on the system by scanning:
//! - /dev/ptp* character devices
//! - /sys/class/ptp/* sysfs entries
//! - Network interface mappings
//! - PCI device information
//!
//! It detects both physical PTP devices and virtual PHC devices
//! created by vfio-tool for VFIO-bound NICs.

use libptp::{BackendType, Error, PtpCapabilities, PtpDevice, PtpDeviceType, Result};
use std::fs;
use std::path::{Path, PathBuf};
use tracing::{debug, info, warn};

/// Discover all PTP devices on the system
pub fn discover_devices() -> Result<Vec<PtpDevice>> {
    info!("Starting PTP device discovery");

    let mut devices = Vec::new();

    // Scan /sys/class/ptp for all PTP devices
    let ptp_class_dir = Path::new("/sys/class/ptp");
    if !ptp_class_dir.exists() {
        warn!("PTP support not available (/sys/class/ptp does not exist)");
        return Ok(devices);
    }

    let entries = fs::read_dir(ptp_class_dir)
        .map_err(|e| Error::Io(e))?;

    for entry in entries {
        let entry = entry.map_err(|e| Error::Io(e))?;
        let name = entry.file_name();
        let name_str = name.to_string_lossy();

        // Only process ptpN entries
        if !name_str.starts_with("ptp") {
            continue;
        }

        // Extract device number
        let device_num = match name_str.strip_prefix("ptp").and_then(|s| s.parse::<u32>().ok()) {
            Some(num) => num,
            None => {
                warn!("Invalid PTP device name: {}", name_str);
                continue;
            }
        };

        let sysfs_path = entry.path();
        let device_path = PathBuf::from(format!("/dev/{}", name_str));

        // Check if device file exists
        if !device_path.exists() {
            debug!("Skipping {} - device file does not exist", device_path.display());
            continue;
        }

        match discover_single_device(device_num, &sysfs_path, &device_path) {
            Ok(device) => {
                // Skip devices bound to vfio-pci - they require DPDK backend
                if let Some(ref driver) = device.driver {
                    if driver == "vfio-pci" {
                        info!(
                            "Skipping {} - bound to vfio-pci (requires DPDK backend)",
                            device_path.display()
                        );
                        continue;
                    }
                }

                info!(
                    "Discovered {} - Type: {}, Backend: {}, Interface: {:?}",
                    device_path.display(),
                    device.device_type,
                    device.backend,
                    device.interface
                );
                devices.push(device);
            }
            Err(e) => {
                warn!("Failed to discover {}: {}", device_path.display(), e);
            }
        }
    }

    info!("Discovered {} PTP device(s)", devices.len());
    Ok(devices)
}

/// Discover information about a single PTP device
fn discover_single_device(
    device_num: u32,
    sysfs_path: &Path,
    device_path: &Path,
) -> Result<PtpDevice> {
    // Determine device type (physical, virtual, or system)
    let device_type = determine_device_type(sysfs_path)?;

    // Get parent device for virtual PHC
    let parent_device = if device_type == PtpDeviceType::Virtual {
        read_parent_device(sysfs_path)?
    } else {
        None
    };

    // Read capabilities
    let capabilities = read_capabilities(sysfs_path)?;

    // Get PCI address and network interface
    let (pci_address, interface, driver) = get_device_info(sysfs_path)?;

    // Determine backend type
    let backend = determine_backend(&driver, device_type);

    Ok(PtpDevice {
        device_path: device_path.to_path_buf(),
        device_number: device_num,
        device_type,
        backend,
        pci_address,
        interface,
        driver,
        parent_device,
        capabilities,
    })
}

/// Determine device type (physical, virtual, or system)
fn determine_device_type(sysfs_path: &Path) -> Result<PtpDeviceType> {
    // Check if this is a virtual clock (has ptp_parent attribute)
    let parent_path = sysfs_path.join("ptp_parent");
    if parent_path.exists() {
        debug!("Device has ptp_parent - this is a virtual PHC");
        return Ok(PtpDeviceType::Virtual);
    }

    // Check clock name to detect system clock
    let clock_name_path = sysfs_path.join("clock_name");
    if let Ok(clock_name) = fs::read_to_string(&clock_name_path) {
        let name = clock_name.trim();
        if name.contains("CLOCK_REALTIME") || name.contains("posix") {
            debug!("Device is system clock: {}", name);
            return Ok(PtpDeviceType::System);
        }
    }

    // Default to physical device
    Ok(PtpDeviceType::Physical)
}

/// Read parent device number for virtual PHC
fn read_parent_device(sysfs_path: &Path) -> Result<Option<u32>> {
    let parent_path = sysfs_path.join("ptp_parent");
    if !parent_path.exists() {
        return Ok(None);
    }

    let parent_str = fs::read_to_string(&parent_path)
        .map_err(|e| Error::DeviceAccess(format!("Failed to read ptp_parent: {}", e)))?;

    // Parent is in format "ptpN"
    let parent_num = parent_str
        .trim()
        .strip_prefix("ptp")
        .and_then(|s| s.parse::<u32>().ok())
        .ok_or_else(|| Error::Parse(format!("Invalid parent format: {}", parent_str)))?;

    Ok(Some(parent_num))
}

/// Read PTP device capabilities from sysfs
fn read_capabilities(sysfs_path: &Path) -> Result<PtpCapabilities> {
    let max_adj = read_sysfs_i64(sysfs_path, "max_adjustment").unwrap_or(0);
    let n_ext_ts = read_sysfs_u32(sysfs_path, "n_external_timestamps").unwrap_or(0);
    let n_alarm = read_sysfs_u32(sysfs_path, "n_alarms").unwrap_or(0);
    let n_per_out = read_sysfs_u32(sysfs_path, "n_periodic_outputs").unwrap_or(0);
    let pps = read_sysfs_u32(sysfs_path, "pps_available").unwrap_or(0) != 0;
    let n_vclocks = read_sysfs_u32(sysfs_path, "n_vclocks").unwrap_or(0);

    // Cross timestamping is harder to detect - would need ioctl
    let cross_timestamp = false;

    Ok(PtpCapabilities {
        max_freq_adj: max_adj,
        n_ext_ts,
        n_alarm,
        n_per_out,
        pps_available: pps,
        n_vclocks,
        cross_timestamp,
    })
}

/// Get PCI address, network interface, and driver for a PTP device
fn get_device_info(sysfs_path: &Path) -> Result<(Option<String>, Option<String>, Option<String>)> {
    // Follow the device symlink to get to the physical device
    let device_link = sysfs_path.join("device");
    if !device_link.exists() {
        return Ok((None, None, None));
    }

    let device_target = fs::read_link(&device_link)
        .map_err(|e| Error::DeviceAccess(format!("Failed to read device link: {}", e)))?;

    // Extract PCI address from path (e.g., ../../devices/pci0000:00/0000:00:01.0/0000:01:00.0)
    let pci_address = device_target
        .file_name()
        .and_then(|n| n.to_str())
        .filter(|s| s.contains(':'))
        .map(|s| s.to_string());

    debug!("PCI address: {:?}", pci_address);

    // Get driver name
    let driver = if let Some(pci) = &pci_address {
        get_driver_name(pci)?
    } else {
        None
    };

    // Get network interface name
    let interface = if let Some(pci) = &pci_address {
        find_interface_for_pci(pci)?
    } else {
        None
    };

    Ok((pci_address, interface, driver))
}

/// Get driver name for a PCI device
fn get_driver_name(pci_address: &str) -> Result<Option<String>> {
    let driver_path = PathBuf::from(format!("/sys/bus/pci/devices/{}/driver", pci_address));
    if !driver_path.exists() {
        return Ok(None);
    }

    let driver_target = fs::read_link(&driver_path)
        .map_err(|e| Error::DeviceAccess(format!("Failed to read driver link: {}", e)))?;

    let driver_name = driver_target
        .file_name()
        .and_then(|n| n.to_str())
        .map(|s| s.to_string());

    Ok(driver_name)
}

/// Find network interface for a PCI device
fn find_interface_for_pci(pci_address: &str) -> Result<Option<String>> {
    let net_dir = Path::new("/sys/class/net");
    if !net_dir.exists() {
        return Ok(None);
    }

    let entries = fs::read_dir(net_dir)
        .map_err(|e| Error::Io(e))?;

    for entry in entries {
        let entry = entry.map_err(|e| Error::Io(e))?;
        let interface_name = entry.file_name().to_string_lossy().to_string();

        // Read the device link for this interface
        let device_link = entry.path().join("device");
        if !device_link.exists() {
            continue;
        }

        if let Ok(target) = fs::read_link(&device_link) {
            if let Some(name) = target.file_name() {
                if name == pci_address {
                    return Ok(Some(interface_name));
                }
            }
        }
    }

    Ok(None)
}

/// Determine which backend to use for this device
fn determine_backend(driver: &Option<String>, device_type: PtpDeviceType) -> BackendType {
    // Virtual PHC always uses kernel backend (ioctl)
    if device_type == PtpDeviceType::Virtual {
        return BackendType::Kernel;
    }

    // System clock always uses kernel backend
    if device_type == PtpDeviceType::System {
        return BackendType::Kernel;
    }

    // For physical devices, check driver
    match driver.as_deref() {
        Some("vfio-pci") => {
            // VFIO-bound device without virtual PHC
            // Could use DPDK backend, but default to kernel for now
            // (Will be configurable later)
            BackendType::Kernel
        }
        Some(_) | None => {
            // Regular kernel driver
            BackendType::Kernel
        }
    }
}

/// Helper: Read i64 from sysfs file
fn read_sysfs_i64(sysfs_path: &Path, filename: &str) -> Option<i64> {
    let path = sysfs_path.join(filename);
    fs::read_to_string(&path)
        .ok()?
        .trim()
        .parse::<i64>()
        .ok()
}

/// Helper: Read u32 from sysfs file
fn read_sysfs_u32(sysfs_path: &Path, filename: &str) -> Option<u32> {
    let path = sysfs_path.join(filename);
    fs::read_to_string(&path)
        .ok()?
        .trim()
        .parse::<u32>()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_discover_devices() {
        // This will only work on systems with PTP support
        match discover_devices() {
            Ok(devices) => {
                println!("Found {} PTP devices", devices.len());
                for dev in devices {
                    println!(
                        "  {} - Type: {}, Backend: {}",
                        dev.device_path.display(),
                        dev.device_type,
                        dev.backend
                    );
                }
            }
            Err(e) => {
                println!("Discovery failed: {}", e);
            }
        }
    }
}
