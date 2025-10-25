//! ptpsyncd - PTP synchronization daemon
//!
//! This daemon synchronizes PTP hardware clocks for both kernel-mode
//! and VFIO-bound (DPDK) network devices.

use ptpsyncd::backend::{kernel::KernelBackend, PtpBackend};
use ptpsyncd::config::Config;
use ptpsyncd::discovery;
use ptpsyncd::dpdk;
use ptpsyncd::ipc::IpcServer;
use ptpsyncd::servo::ServoConfig;
use ptpsyncd::sync::SyncCoordinator;

use anyhow::Result;
use std::sync::{Arc, Mutex};
use tokio::signal;
use tokio::sync::watch;
use tracing::{debug, error, info, warn};

#[tokio::main]
async fn main() -> Result<()> {
    // Load configuration
    let config = Config::load_or_default()?;

    // Initialize logging based on config
    let log_level = match config.logging.level.as_str() {
        "trace" => tracing::Level::TRACE,
        "debug" => tracing::Level::DEBUG,
        "info" => tracing::Level::INFO,
        "warn" => tracing::Level::WARN,
        "error" => tracing::Level::ERROR,
        _ => tracing::Level::INFO,
    };

    tracing_subscriber::fmt()
        .with_max_level(log_level)
        .init();

    info!("ptpsyncd v{} starting...", env!("CARGO_PKG_VERSION"));
    info!("Configuration loaded: sync method = {}, interval = {}ms",
          config.sync.method, config.sync.interval_ms);

    // Create shutdown channel
    let (shutdown_tx, shutdown_rx) = watch::channel(false);

    // Query vfiod for DPDK clocks and initialize secondary if needed
    #[cfg(feature = "dpdk")]
    let dpdk_clocks = if config.backend.preferred == "dpdk" || config.backend.preferred == "auto" {
        info!("Querying vfiod for DPDK clocks...");
        match dpdk::query_dpdk_clocks() {
            Ok(clocks) if !clocks.is_empty() => {
                info!("Found {} DPDK clock(s) from vfiod", clocks.len());

                // Initialize as secondary using the file prefix from first clock
                let file_prefix = &clocks[0].dpdk_file_prefix;
                match dpdk::initialize_secondary(file_prefix) {
                    Ok(()) => {
                        info!("DPDK secondary initialized successfully");
                        clocks
                    }
                    Err(e) => {
                        warn!("Failed to initialize DPDK secondary: {}", e);
                        info!("Continuing with kernel backend only");
                        Vec::new()
                    }
                }
            }
            Ok(_) => {
                debug!("No DPDK clocks available from vfiod");
                Vec::new()
            }
            Err(e) => {
                warn!("Failed to query vfiod for DPDK clocks: {}", e);
                info!("Is vfiod running? Continuing with kernel backend only");
                Vec::new()
            }
        }
    } else {
        Vec::new()
    };

    #[cfg(not(feature = "dpdk"))]
    let dpdk_clocks = Vec::new();

    // Create sync coordinator (local or network mode)
    let mut coordinator = if config.sync.method == "network" {
        // Network mode: create master device backend
        let master_device_path = config.sync.network_master_device.as_ref()
            .ok_or_else(|| anyhow::anyhow!("Network mode requires network_master_device in config"))?;

        info!("Network mode: using {} as master device", master_device_path);

        // Try to create backend for master device
        let master_backend: Box<dyn PtpBackend> = if master_device_path.starts_with("/dev/ptp") {
            // Kernel backend
            Box::new(KernelBackend::new(master_device_path.into())?)
        } else {
            return Err(anyhow::anyhow!("Master device must be a /dev/ptp* device path"));
        };

        SyncCoordinator::new_network(master_backend)?
    } else {
        // Local mode
        SyncCoordinator::new(&config)?
    };

    info!("Sync coordinator created");

    // Discover and add devices
    let servo_config = ServoConfig::from(&config.servo);
    let added_count = discover_and_add_devices(&mut coordinator, &config, servo_config, dpdk_clocks)?;

    if added_count == 0 {
        warn!("No PTP devices found or added - daemon will run but not sync anything");
    } else {
        info!("Sync tasks started for {} device(s)", added_count);
    }

    // Wrap coordinator in Arc<Mutex> for IPC server
    let coordinator = Arc::new(Mutex::new(coordinator));

    // Start IPC server
    let ipc_server = IpcServer::new(Arc::clone(&coordinator)).await?;
    let ipc_shutdown = shutdown_rx.clone();
    let ipc_task = tokio::spawn(async move {
        ipc_server.run(ipc_shutdown).await;
    });

    info!("IPC server started");

    // Notify systemd that we're ready
    info!("Daemon initialization complete");
    if let Err(e) = sd_notify::notify(true, &[sd_notify::NotifyState::Ready]) {
        warn!("Failed to notify systemd: {}", e);
    }

    // Wait for shutdown signal or reload
    loop {
        tokio::select! {
            _ = signal::ctrl_c() => {
                info!("Received SIGINT, shutting down...");
                break;
            }
            _ = wait_for_sigterm() => {
                info!("Received SIGTERM, shutting down...");
                break;
            }
            _ = wait_for_sighup() => {
                info!("Received SIGHUP, reloading configuration...");
                // TODO: Implement actual config reload
                warn!("Config reload not yet fully implemented");
            }
        }
    }

    // Initiate shutdown
    info!("Shutting down...");
    shutdown_tx.send(true)?;

    // Wait for IPC server to stop
    if let Err(e) = ipc_task.await {
        warn!("IPC task error: {}", e);
    }

    // Shutdown coordinator (stops all sync tasks)
    // Note: We need to move coordinator out of Arc to call shutdown
    // If there are still references, this will block until they're dropped
    match Arc::try_unwrap(coordinator) {
        Ok(coordinator) => {
            coordinator.into_inner().unwrap().shutdown();
        }
        Err(_) => {
            warn!("Coordinator still has references, cannot perform clean shutdown");
            // In production, we'd want to wait for references to drop
            // For now, we'll just exit and let the OS clean up
        }
    }

    // Notify systemd that we're stopping
    if let Err(e) = sd_notify::notify(false, &[sd_notify::NotifyState::Stopping]) {
        warn!("Failed to notify systemd: {}", e);
    }

    info!("ptpsyncd stopped");
    Ok(())
}

/// Discover devices and add them to the sync coordinator
fn discover_and_add_devices(
    coordinator: &mut SyncCoordinator,
    config: &Config,
    servo_config: ServoConfig,
    #[allow(unused_variables)]
    dpdk_clocks: Vec<dpdk::DpdkClockInfo>,
) -> Result<usize> {
    let mut added_count = 0;

    // Get master device path to skip it (in network mode)
    let master_device_path = if config.sync.method == "network" {
        config.sync.network_master_device.as_ref().map(|s| s.as_str())
    } else {
        None
    };

    // Discover kernel devices
    if config.backend.preferred == "kernel" || config.backend.preferred == "auto" {
        match discovery::discover_devices() {
            Ok(devices) => {
                info!("Found {} kernel PTP device(s)", devices.len());

                for device in devices {
                    let device_path = device.device_path.clone();
                    let device_path_str = device_path.display().to_string();
                    let driver = device.driver.clone().unwrap_or_else(|| "unknown".to_string());

                    // Skip master device in network mode
                    if let Some(master_path) = master_device_path {
                        if device_path_str == master_path {
                            info!("Skipping master device (network mode): {}", device_path_str);
                            continue;
                        }
                    }

                    // Check if excluded
                    if config.is_device_excluded(
                        &device_path_str,
                        device.driver.as_deref(),
                        None,
                    ) {
                        info!("Skipping excluded device: {}", device_path_str);
                        continue;
                    }

                    // Create kernel backend
                    match KernelBackend::new(device_path.clone()) {
                        Ok(backend) => {
                            info!("Adding device {} (kernel)", device_path.display());
                            if let Err(e) = coordinator
                                .add_device(
                                    Box::new(backend),
                                    driver,
                                    servo_config,
                                    config.sync.interval_ms,
                                )
                            {
                                error!("Failed to add device {}: {}", device_path.display(), e);
                            } else {
                                added_count += 1;
                            }
                        }
                        Err(e) => {
                            warn!("Failed to create kernel backend for {}: {}", device_path.display(), e);
                        }
                    }
                }
            }
            Err(e) => {
                error!("Failed to discover kernel PTP devices: {}", e);
            }
        }
    }

    // Add DPDK devices from vfiod
    #[cfg(feature = "dpdk")]
    if !dpdk_clocks.is_empty() && dpdk::is_initialized() {
        info!("Adding {} DPDK device(s) from vfiod", dpdk_clocks.len());

        for clock in dpdk_clocks {
            let device_identifier = format!("dpdk-port-{}", clock.port_id);
            let device_name = clock
                .device_name
                .as_deref()
                .unwrap_or(&clock.pci_address);

            // Check if excluded (by PCI address or device name)
            if config.is_device_excluded(&clock.pci_address, None, None)
                || clock
                    .device_name
                    .as_ref()
                    .map(|name| config.is_device_excluded(name, None, None))
                    .unwrap_or(false)
            {
                info!("Skipping excluded device: {} ({})", clock.pci_address, device_name);
                continue;
            }

            // Create DPDK backend for this port
            match ptpsyncd::backend::dpdk_backend::DpdkBackend::new_from_port_id(clock.port_id) {
                Ok(backend) => {
                    info!(
                        "Adding DPDK device: {} (port {}, {})",
                        device_name, clock.port_id, clock.pci_address
                    );
                    if let Err(e) = coordinator
                        .add_device(
                            Box::new(backend),
                            device_identifier,
                            servo_config,
                            config.sync.interval_ms,
                        )
                    {
                        error!(
                            "Failed to add DPDK device {} port {}: {}",
                            device_name, clock.port_id, e
                        );
                    } else {
                        added_count += 1;
                    }
                }
                Err(e) => {
                    warn!(
                        "Failed to create DPDK backend for {} port {}: {}",
                        device_name, clock.port_id, e
                    );
                }
            }
        }
    }

    Ok(added_count)
}

/// Wait for SIGTERM signal
async fn wait_for_sigterm() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sigterm = signal(SignalKind::terminate()).expect("Failed to setup SIGTERM handler");
        sigterm.recv().await;
    }

    #[cfg(not(unix))]
    {
        // On non-Unix platforms, just wait forever
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    }
}

/// Wait for SIGHUP signal (config reload)
async fn wait_for_sighup() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{signal, SignalKind};
        let mut sighup = signal(SignalKind::hangup()).expect("Failed to setup SIGHUP handler");
        sighup.recv().await;
    }

    #[cfg(not(unix))]
    {
        // On non-Unix platforms, just wait forever
        loop {
            tokio::time::sleep(std::time::Duration::from_secs(3600)).await;
        }
    }
}
