//! Synchronization coordinator
//!
//! Manages multiple PTP device synchronization tasks.

use crate::backend::{BackendCapabilities, PtpBackend};
use crate::config::Config;
use crate::servo::ServoConfig;
use crate::sync::device::{create_servo_for_backend, DeviceSync, SyncMetrics};
use crate::sync::master::{MasterClock, MasterClockMode};
use libptp::Result;
use std::collections::HashMap;
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use std::thread::JoinHandle;
use tracing::{debug, info, warn};

/// Device information for IPC queries
#[derive(Debug, Clone)]
pub struct DeviceInfo {
    pub path: String,
    pub backend: String,
    pub driver: String,
    pub capabilities: BackendCapabilities,
}

/// Synchronization coordinator
///
/// Manages synchronization of multiple PTP devices to a master clock.
pub struct SyncCoordinator {
    /// Master clock reference
    master: Arc<MasterClock>,

    /// Device information (for IPC queries)
    devices: Arc<Mutex<HashMap<String, DeviceInfo>>>,

    /// Metrics per device (shared with sync tasks)
    metrics: Arc<Mutex<HashMap<String, Arc<Mutex<SyncMetrics>>>>>,

    /// Sync task handles
    tasks: Vec<JoinHandle<()>>,

    /// Shutdown signal (shared with all tasks)
    shutdown: Arc<AtomicBool>,
}

impl SyncCoordinator {
    /// Create a new sync coordinator
    ///
    /// For network mode, the master device backend must be provided separately
    /// via `new_network()`. This constructor creates local mode only.
    pub fn new(config: &Config) -> Result<Self> {
        // Create master clock based on config
        let master_mode = MasterClockMode::from_str(&config.sync.method)
            .ok_or_else(|| libptp::Error::Config(format!(
                "Invalid sync method: {}", config.sync.method
            )))?;

        if master_mode == MasterClockMode::Network {
            return Err(libptp::Error::Config(
                "Use new_network() for network mode coordinator".to_string()
            ));
        }

        let master = Arc::new(MasterClock::new(master_mode));

        info!("Sync coordinator created with master clock mode: {:?}", master_mode);

        Ok(Self {
            master,
            devices: Arc::new(Mutex::new(HashMap::new())),
            metrics: Arc::new(Mutex::new(HashMap::new())),
            tasks: Vec::new(),
            shutdown: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Create a new sync coordinator in network mode
    ///
    /// The master_device is the PTP device that is synced to network grandmaster
    /// (typically by ptp4l or hardware PTP). All other devices will sync to this device.
    pub fn new_network(master_device: Box<dyn PtpBackend>) -> Result<Self> {
        let master = Arc::new(MasterClock::new_network(master_device));

        info!("Sync coordinator created in network mode");
        if let Some(device_path) = master.master_device_path() {
            info!("  Master device: {}", device_path);
        }

        Ok(Self {
            master,
            devices: Arc::new(Mutex::new(HashMap::new())),
            metrics: Arc::new(Mutex::new(HashMap::new())),
            tasks: Vec::new(),
            shutdown: Arc::new(AtomicBool::new(false)),
        })
    }

    /// Add a device for synchronization
    ///
    /// Creates a servo based on backend capabilities and starts a sync task.
    pub fn add_device(
        &mut self,
        backend: Box<dyn PtpBackend>,
        driver: String,
        servo_config: ServoConfig,
        interval_ms: u64,
    ) -> Result<()> {
        let device_path = backend.device_path().display().to_string();
        let backend_name = backend.backend_name().to_string();
        let capabilities = backend.capabilities();

        info!(
            "Adding device {} (backend: {}, driver: {})",
            device_path, backend_name, driver
        );

        // Create appropriate servo for backend capabilities
        let servo = create_servo_for_backend(&capabilities, servo_config);

        // Create device sync
        let device_sync = DeviceSync::new(backend, servo, interval_ms);

        // Store device info
        let device_info = DeviceInfo {
            path: device_path.clone(),
            backend: backend_name,
            driver,
            capabilities,
        };

        self.devices.lock().unwrap().insert(device_path.clone(), device_info);

        // Get reference to metrics and store it
        let metrics_arc = device_sync.metrics_ref();
        self.metrics.lock().unwrap().insert(device_path.clone(), metrics_arc);

        // Start sync thread
        let master = Arc::clone(&self.master);
        let shutdown = Arc::clone(&self.shutdown);
        let task = std::thread::spawn(move || {
            device_sync.run_sync_loop(master, shutdown);
        });

        self.tasks.push(task);

        info!("Sync task started for {}", device_path);

        Ok(())
    }

    /// Get list of all managed devices
    pub fn list_devices(&self) -> Vec<DeviceInfo> {
        self.devices.lock().unwrap().values().cloned().collect()
    }

    /// Get metrics for a specific device
    pub fn get_device_metrics(&self, device_path: &str) -> Option<SyncMetrics> {
        let metrics = self.metrics.lock().unwrap();
        if let Some(device_metrics) = metrics.get(device_path) {
            Some(device_metrics.lock().unwrap().clone())
        } else {
            None
        }
    }

    /// Get metrics for all devices
    pub fn get_all_metrics(&self) -> HashMap<String, SyncMetrics> {
        let mut result = HashMap::new();
        let metrics = self.metrics.lock().unwrap();

        for (path, device_metrics) in metrics.iter() {
            result.insert(path.clone(), device_metrics.lock().unwrap().clone());
        }

        result
    }

    /// Graceful shutdown
    ///
    /// Signals all sync tasks to stop and waits for them to finish.
    pub fn shutdown(self) {
        info!("Shutting down sync coordinator...");

        // Signal all tasks to stop
        self.shutdown.store(true, std::sync::atomic::Ordering::Relaxed);

        // Wait for all tasks to finish
        for (idx, task) in self.tasks.into_iter().enumerate() {
            match task.join() {
                Ok(()) => debug!("Task {} completed", idx),
                Err(e) => warn!("Task {} panicked: {:?}", idx, e),
            }
        }

        info!("Sync coordinator shutdown complete");
    }

    /// Get master clock mode
    pub fn master_mode(&self) -> MasterClockMode {
        self.master.mode()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_coordinator_creation() {
        let config = Config::default();
        let coordinator = SyncCoordinator::new(&config).unwrap();

        assert_eq!(coordinator.master_mode(), MasterClockMode::Local);
        assert_eq!(coordinator.list_devices().len(), 0);
    }

    #[test]
    fn test_coordinator_shutdown() {
        let config = Config::default();
        let coordinator = SyncCoordinator::new(&config).unwrap();

        // Should complete without hanging
        coordinator.shutdown();
    }
}
