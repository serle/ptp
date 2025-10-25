//! Core types for PTP synchronization

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::Duration;

/// Type of PTP device
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum PtpDeviceType {
    /// Physical PTP hardware clock (kernel-mode device)
    Physical,
    /// Virtual PHC (created by vfio-tool for VFIO-bound device)
    Virtual,
    /// System clock reference (CLOCK_REALTIME)
    System,
}

/// Backend type for PTP device access
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum BackendType {
    /// Kernel backend using ioctl on /dev/ptp*
    /// Works for both physical devices and virtual PHC
    Kernel,
    /// DPDK backend using rte_eth_timesync_* APIs
    /// Direct hardware access for VFIO-bound devices
    Dpdk,
}

/// Synchronization method
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SyncMethod {
    /// Sync to local system clock (CLOCK_REALTIME)
    Local,
    /// Sync from network using PTP protocol
    Network,
    /// Disabled (no sync)
    Disabled,
}

/// PTP device information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtpDevice {
    /// PTP device path (e.g., /dev/ptp4)
    pub device_path: PathBuf,

    /// PTP device number (e.g., 4 for /dev/ptp4)
    pub device_number: u32,

    /// Device type (physical, virtual, system)
    pub device_type: PtpDeviceType,

    /// Backend type for accessing this device
    pub backend: BackendType,

    /// PCI address (if available, e.g., "0000:01:00.0")
    pub pci_address: Option<String>,

    /// Network interface name (if available, e.g., "enp1s0f0np0")
    pub interface: Option<String>,

    /// Driver name (e.g., "i40e", "mlx5_core", "vfio-pci")
    pub driver: Option<String>,

    /// For virtual PHC: the parent physical PTP device number
    pub parent_device: Option<u32>,

    /// Device capabilities
    pub capabilities: PtpCapabilities,
}

/// PTP device capabilities
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PtpCapabilities {
    /// Maximum frequency adjustment in ppb (parts per billion)
    pub max_freq_adj: i64,

    /// Number of external timestamps
    pub n_ext_ts: u32,

    /// Number of alarm pins
    pub n_alarm: u32,

    /// Number of periodic signals
    pub n_per_out: u32,

    /// PPS (Pulse Per Second) support
    pub pps_available: bool,

    /// Number of virtual clocks supported
    pub n_vclocks: u32,

    /// Cross timestamping support
    pub cross_timestamp: bool,
}

/// Device synchronization status
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceStatus {
    /// PTP device path
    pub device_path: PathBuf,

    /// Whether device is currently being synced
    pub syncing: bool,

    /// Sync method
    pub sync_method: SyncMethod,

    /// Backend in use
    pub backend: BackendType,

    /// Current clock offset in nanoseconds
    pub offset_ns: Option<i64>,

    /// Current frequency adjustment in ppb
    pub frequency_ppb: Option<i64>,

    /// Mean path delay in nanoseconds
    pub path_delay_ns: Option<i64>,

    /// Servo state
    pub servo_state: Option<ServoState>,

    /// Statistics
    pub statistics: SyncStatistics,

    /// Uptime duration
    pub uptime: Duration,

    /// Last error (if any)
    pub last_error: Option<String>,
}

/// Servo (PI controller) state
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServoState {
    /// Proportional gain
    pub kp: f64,

    /// Integral gain
    pub ki: f64,

    /// Current state name (e.g., "s0", "s1", "s2")
    pub state_name: String,

    /// Last offset measurement
    pub last_offset: i64,

    /// Integral term accumulator
    pub integral: f64,
}

/// Synchronization statistics
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct SyncStatistics {
    /// Total number of sync cycles
    pub sync_count: u64,

    /// Number of successful syncs
    pub success_count: u64,

    /// Number of failed syncs
    pub error_count: u64,

    /// Minimum offset seen (ns)
    pub min_offset_ns: Option<i64>,

    /// Maximum offset seen (ns)
    pub max_offset_ns: Option<i64>,

    /// Mean offset (ns)
    pub mean_offset_ns: Option<i64>,

    /// Standard deviation of offset (ns)
    pub stddev_offset_ns: Option<f64>,

    /// Last successful sync timestamp
    pub last_sync: Option<std::time::SystemTime>,
}

impl PtpDevice {
    /// Get display name for this device
    pub fn display_name(&self) -> String {
        if let Some(iface) = &self.interface {
            format!("{} ({})", self.device_path.display(), iface)
        } else if let Some(pci) = &self.pci_address {
            format!("{} ({})", self.device_path.display(), pci)
        } else {
            self.device_path.display().to_string()
        }
    }

    /// Check if this is a virtual PHC device
    pub fn is_virtual(&self) -> bool {
        self.device_type == PtpDeviceType::Virtual
    }

    /// Check if this device uses DPDK backend
    pub fn uses_dpdk(&self) -> bool {
        self.backend == BackendType::Dpdk
    }

    /// Check if this device is VFIO-bound
    pub fn is_vfio_bound(&self) -> bool {
        self.driver.as_deref() == Some("vfio-pci")
    }
}

impl Default for PtpCapabilities {
    fn default() -> Self {
        Self {
            max_freq_adj: 0,
            n_ext_ts: 0,
            n_alarm: 0,
            n_per_out: 0,
            pps_available: false,
            n_vclocks: 0,
            cross_timestamp: false,
        }
    }
}

impl std::fmt::Display for PtpDeviceType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            PtpDeviceType::Physical => write!(f, "Physical"),
            PtpDeviceType::Virtual => write!(f, "Virtual"),
            PtpDeviceType::System => write!(f, "System"),
        }
    }
}

impl std::fmt::Display for BackendType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            BackendType::Kernel => write!(f, "Kernel"),
            BackendType::Dpdk => write!(f, "DPDK"),
        }
    }
}

impl std::fmt::Display for SyncMethod {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            SyncMethod::Local => write!(f, "Local"),
            SyncMethod::Network => write!(f, "Network"),
            SyncMethod::Disabled => write!(f, "Disabled"),
        }
    }
}
