//! IPC request handlers
//!
//! Processes requests from ptpctl and generates responses.

use crate::sync::coordinator::{DeviceInfo, SyncCoordinator};
use libptp::ipc::{IpcRequest, IpcResponse};
use libptp::types::{BackendType, DeviceStatus, PtpCapabilities, PtpDevice, PtpDeviceType, SyncMethod, SyncStatistics};
use std::sync::{Arc, Mutex};
use std::time::SystemTime;
use tracing::{debug, info};

/// Handle an IPC request
pub async fn handle_request(
    request: IpcRequest,
    coordinator: Arc<Mutex<SyncCoordinator>>,
) -> IpcResponse {
    match request {
        IpcRequest::Status => handle_status(coordinator).await,
        IpcRequest::List => handle_list(coordinator).await,
        IpcRequest::Version => handle_version(),
        IpcRequest::Ping => IpcResponse::Pong,
        IpcRequest::ReloadConfig => handle_reload_config().await,
        _ => IpcResponse::error("Request not yet implemented"),
    }
}

/// Handle status request
async fn handle_status(coordinator: Arc<Mutex<SyncCoordinator>>) -> IpcResponse {
    // Use spawn_blocking to call synchronous methods from async context
    tokio::task::spawn_blocking(move || {
        let coord = coordinator.lock().unwrap();

        let devices = coord.list_devices();
        let mut statuses = Vec::new();

        for device_info in devices {
            if let Some(metrics) = coord.get_device_metrics(&device_info.path) {
                let status = DeviceStatus {
                    device_path: device_info.path.clone().into(),
                    syncing: true,
                    sync_method: match coord.master_mode() {
                        crate::sync::master::MasterClockMode::Local => SyncMethod::Local,
                        crate::sync::master::MasterClockMode::Network => SyncMethod::Network,
                    },
                    backend: match device_info.backend.as_str() {
                        "kernel" => BackendType::Kernel,
                        "dpdk" => BackendType::Dpdk,
                        _ => BackendType::Kernel,
                    },
                    offset_ns: Some(metrics.offset_ns),
                    frequency_ppb: metrics.freq_ppb,
                    path_delay_ns: None,
                    servo_state: None, // We'll simplify this for now
                    statistics: SyncStatistics {
                        sync_count: metrics.sync_count,
                        success_count: metrics.sync_count - metrics.error_count,
                        error_count: metrics.error_count,
                        min_offset_ns: None,
                        max_offset_ns: None,
                        mean_offset_ns: Some(metrics.offset_ns),
                        stddev_offset_ns: None,
                        last_sync: Some(SystemTime::now()), // Approximate
                    },
                    uptime: metrics.last_sync.elapsed(),
                    last_error: None,
                };
                statuses.push(status);
            }
        }

        IpcResponse::Status(statuses)
    })
    .await
    .unwrap_or_else(|_| IpcResponse::error("Failed to get status"))
}

/// Handle list request
async fn handle_list(coordinator: Arc<Mutex<SyncCoordinator>>) -> IpcResponse {
    tokio::task::spawn_blocking(move || {
        let coord = coordinator.lock().unwrap();
        let devices = coord.list_devices();

        let ptp_devices: Vec<PtpDevice> = devices
            .into_iter()
            .map(|device_info| device_info_to_ptp_device(device_info))
            .collect();

        IpcResponse::List(ptp_devices)
    })
    .await
    .unwrap_or_else(|_| IpcResponse::error("Failed to list devices"))
}

/// Handle version request
fn handle_version() -> IpcResponse {
    let version = env!("CARGO_PKG_VERSION").to_string();
    let mut features = Vec::new();

    #[cfg(feature = "dpdk")]
    features.push("dpdk".to_string());

    IpcResponse::Version {
        version,
        build_date: "".to_string(), // Could add build timestamp
        features,
    }
}

/// Handle config reload request
async fn handle_reload_config() -> IpcResponse {
    // Load new configuration
    match crate::config::Config::load_or_default() {
        Ok(config) => {
            info!("Configuration reloaded successfully");
            // TODO: Apply new configuration to running coordinator
            // For now, just log the new settings
            debug!("New config: sync method = {}, interval = {}ms",
                  config.sync.method, config.sync.interval_ms);

            // Note: Full reload would require recreating coordinator
            // For now, we acknowledge the reload but don't apply it
            IpcResponse::ConfigReloaded
        }
        Err(e) => {
            tracing::error!("Failed to reload configuration: {}", e);
            IpcResponse::error(format!("Failed to reload config: {}", e))
        }
    }
}

/// Convert DeviceInfo to PtpDevice for IPC response
fn device_info_to_ptp_device(device_info: DeviceInfo) -> PtpDevice {
    // Parse device number from path (e.g., "/dev/ptp0" -> 0)
    let device_number = device_info
        .path
        .trim_start_matches("/dev/ptp")
        .parse::<u32>()
        .unwrap_or(0);

    PtpDevice {
        device_path: device_info.path.into(),
        device_number,
        device_type: PtpDeviceType::Physical, // Simplified for now
        backend: match device_info.backend.as_str() {
            "kernel" => BackendType::Kernel,
            "dpdk" => BackendType::Dpdk,
            _ => BackendType::Kernel,
        },
        pci_address: None,
        interface: None,
        driver: Some(device_info.driver),
        parent_device: None,
        capabilities: PtpCapabilities {
            max_freq_adj: if device_info.capabilities.supports_freq_adjustment {
                500_000
            } else {
                0
            },
            n_ext_ts: 0,
            n_alarm: 0,
            n_per_out: 0,
            pps_available: false,
            n_vclocks: 0,
            cross_timestamp: false,
        },
    }
}
