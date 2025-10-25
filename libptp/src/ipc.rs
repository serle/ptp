//! IPC protocol for daemon-CLI communication
//!
//! This module defines the request/response protocol used between
//! ptpctl (CLI) and ptpsyncd (daemon) over a Unix domain socket.

use crate::types::{DeviceStatus, PtpDevice};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// IPC socket path
pub const IPC_SOCKET_PATH: &str = "/run/ptpsyncd/ptpsyncd.sock";

/// Request from ptpctl to ptpsyncd
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcRequest {
    /// Get status of all devices
    Status,

    /// List all discovered PTP devices
    List,

    /// Show detailed information for a specific device
    Show { device_path: PathBuf },

    /// Force immediate high-accuracy synchronization
    ForceSync {
        /// Optional device path (if None, sync all devices)
        device_path: Option<PathBuf>,
        /// Timeout in milliseconds
        timeout_ms: u64,
        /// Target accuracy in nanoseconds
        target_accuracy_ns: i64,
    },

    /// Reload configuration
    ReloadConfig,

    /// Enable sync for a specific device
    EnableDevice { device_path: PathBuf },

    /// Disable sync for a specific device
    DisableDevice { device_path: PathBuf },

    /// Get daemon version
    Version,

    /// Ping (health check)
    Ping,

    /// Shutdown daemon (for testing/debugging)
    Shutdown,
}

/// Response from ptpsyncd to ptpctl
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum IpcResponse {
    /// Status response with all device statuses
    Status(Vec<DeviceStatus>),

    /// List response with all discovered devices
    List(Vec<PtpDevice>),

    /// Show response with detailed device info
    Show(Box<DeviceDetail>),

    /// Force sync response
    ForceSync(ForceSyncResult),

    /// Configuration reloaded successfully
    ConfigReloaded,

    /// Device enabled/disabled successfully
    DeviceUpdated { device_path: PathBuf },

    /// Version information
    Version {
        version: String,
        build_date: String,
        features: Vec<String>,
    },

    /// Pong (health check response)
    Pong,

    /// Shutdown acknowledged
    Shutdown,

    /// Error response
    Error { message: String },
}

/// Detailed device information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceDetail {
    /// Basic device information
    pub device: PtpDevice,

    /// Current status
    pub status: DeviceStatus,

    /// Hardware information
    pub hardware_info: HardwareInfo,

    /// Sync history (last N measurements)
    pub sync_history: Vec<SyncMeasurement>,
}

/// Hardware-specific information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HardwareInfo {
    /// Vendor name
    pub vendor: Option<String>,

    /// Device model
    pub model: Option<String>,

    /// Firmware version
    pub firmware_version: Option<String>,

    /// Hardware timestamp support
    pub hw_timestamp_support: bool,

    /// DPDK EAL parameters (if using DPDK backend)
    pub dpdk_info: Option<DpdkInfo>,
}

/// DPDK-specific information
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpdkInfo {
    /// DPDK port ID
    pub port_id: u16,

    /// DPDK version
    pub dpdk_version: String,

    /// Number of RX queues
    pub rx_queues: u16,

    /// Number of TX queues
    pub tx_queues: u16,

    /// Link status
    pub link_up: bool,

    /// Link speed (Mbps)
    pub link_speed_mbps: u32,
}

/// Single sync measurement
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncMeasurement {
    /// Timestamp of measurement
    pub timestamp: std::time::SystemTime,

    /// Clock offset in nanoseconds
    pub offset_ns: i64,

    /// Frequency adjustment in ppb
    pub frequency_ppb: i64,

    /// Path delay in nanoseconds
    pub path_delay_ns: i64,

    /// Servo state at this measurement
    pub servo_state: String,
}

/// Result of force sync operation
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForceSyncResult {
    /// Whether sync was successful
    pub success: bool,

    /// Final accuracy achieved (ns)
    pub final_accuracy_ns: Option<i64>,

    /// Time taken (milliseconds)
    pub duration_ms: u64,

    /// Number of iterations
    pub iterations: u32,

    /// Per-device results
    pub device_results: Vec<DeviceSyncResult>,

    /// Error message (if failed)
    pub error: Option<String>,
}

/// Sync result for individual device
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceSyncResult {
    /// Device path
    pub device_path: PathBuf,

    /// Whether this device synced successfully
    pub success: bool,

    /// Final offset (ns)
    pub final_offset_ns: Option<i64>,

    /// Error (if failed)
    pub error: Option<String>,
}

impl IpcRequest {
    /// Serialize to JSON bytes
    pub fn to_bytes(&self) -> crate::Result<Vec<u8>> {
        let json = serde_json::to_vec(self)?;
        Ok(json)
    }

    /// Deserialize from JSON bytes
    pub fn from_bytes(bytes: &[u8]) -> crate::Result<Self> {
        let request = serde_json::from_slice(bytes)?;
        Ok(request)
    }
}

impl IpcResponse {
    /// Serialize to JSON bytes
    pub fn to_bytes(&self) -> crate::Result<Vec<u8>> {
        let json = serde_json::to_vec(self)?;
        Ok(json)
    }

    /// Deserialize from JSON bytes
    pub fn from_bytes(bytes: &[u8]) -> crate::Result<Self> {
        let response = serde_json::from_slice(bytes)?;
        Ok(response)
    }

    /// Create an error response
    pub fn error(message: impl Into<String>) -> Self {
        IpcResponse::Error {
            message: message.into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_request_serialization() {
        let request = IpcRequest::Status;
        let bytes = request.to_bytes().unwrap();
        let deserialized = IpcRequest::from_bytes(&bytes).unwrap();
        assert!(matches!(deserialized, IpcRequest::Status));
    }

    #[test]
    fn test_response_serialization() {
        let response = IpcResponse::Pong;
        let bytes = response.to_bytes().unwrap();
        let deserialized = IpcResponse::from_bytes(&bytes).unwrap();
        assert!(matches!(deserialized, IpcResponse::Pong));
    }

    #[test]
    fn test_error_response() {
        let response = IpcResponse::error("Test error");
        match response {
            IpcResponse::Error { message } => assert_eq!(message, "Test error"),
            _ => panic!("Expected error response"),
        }
    }
}
