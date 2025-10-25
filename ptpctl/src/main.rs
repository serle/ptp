//! ptpctl - Command-line tool for PTP device management and ptpsyncd control
//!
//! This tool provides discovery, status checking, and configuration management
//! for PTP hardware clocks on both kernel and DPDK backends.

use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(name = "ptpctl")]
#[command(about = "PTP device management and ptpsyncd control", long_about = None)]
struct Cli {
    #[command(subcommand)]
    command: Commands,

    /// Enable verbose output
    #[arg(short, long, global = true)]
    verbose: bool,
}

#[derive(Subcommand)]
enum Commands {
    /// List all PTP devices and their capabilities
    List {
        /// Show only DPDK devices
        #[arg(long)]
        dpdk: bool,

        /// Show only kernel devices
        #[arg(long)]
        kernel: bool,

        /// Show detailed information
        #[arg(short, long)]
        detailed: bool,
    },

    /// Show ptpsyncd daemon status
    Status,

    /// Reload daemon configuration
    Reload,

    /// Show version information
    Version,
}

fn main() {
    let cli = Cli::parse();

    // Initialize logging
    let log_level = if cli.verbose {
        tracing::Level::DEBUG
    } else {
        tracing::Level::INFO
    };

    tracing_subscriber::fmt()
        .with_max_level(log_level)
        .with_target(false)
        .without_time()
        .init();

    let result = match cli.command {
        Commands::List { dpdk, kernel, detailed } => cmd_list(dpdk, kernel, detailed),
        Commands::Status => cmd_status(),
        Commands::Reload => cmd_reload(),
        Commands::Version => cmd_version(),
    };

    if let Err(e) = result {
        eprintln!("Error: {}", e);
        std::process::exit(1);
    }
}

fn cmd_list(only_dpdk: bool, only_kernel: bool, detailed: bool) -> anyhow::Result<()> {
    // Try to connect to daemon
    match libptp::IpcClient::connect() {
        Ok(mut client) => {
            // Query daemon for device list
            let response = client.request(libptp::IpcRequest::List)?;

            match response {
                libptp::IpcResponse::List(devices) => {
                    if devices.is_empty() {
                        println!("╔════════════════════════════════════════════════════════════╗");
                        println!("║                     No Devices Found                       ║");
                        println!("╚════════════════════════════════════════════════════════════╝");
                        println!("\nDaemon is running but has no managed devices.");
                        return Ok(());
                    }

                    // Filter by backend if requested
                    let filtered_devices: Vec<_> = devices
                        .into_iter()
                        .filter(|d| {
                            if only_dpdk {
                                d.backend == libptp::BackendType::Dpdk
                            } else if only_kernel {
                                d.backend == libptp::BackendType::Kernel
                            } else {
                                true
                            }
                        })
                        .collect();

                    if filtered_devices.is_empty() {
                        println!("No devices match the specified filter.");
                        return Ok(());
                    }

                    // Get status for each device (need new connection per request)
                    let mut status_client = libptp::IpcClient::connect()?;
                    let status_response = status_client.request(libptp::IpcRequest::Status)?;
                    let statuses = match status_response {
                        libptp::IpcResponse::Status(s) => s,
                        _ => Vec::new(),
                    };

                    print_device_table_from_daemon(&filtered_devices, &statuses, detailed);
                }
                libptp::IpcResponse::Error { message } => {
                    eprintln!("Daemon error: {}", message);
                    return Err(anyhow::anyhow!("Daemon returned error"));
                }
                _ => {
                    eprintln!("Unexpected response from daemon");
                    return Err(anyhow::anyhow!("Unexpected response"));
                }
            }
        }
        Err(e) => {
            eprintln!("Failed to connect to daemon: {}", e);
            eprintln!("\nDaemon is not running or not accessible.");
            eprintln!("Start the daemon with: sudo systemctl start ptpsyncd");
            return Err(anyhow::anyhow!("Cannot connect to daemon"));
        }
    }

    Ok(())
}

fn print_device_table_from_daemon(
    devices: &[libptp::PtpDevice],
    statuses: &[libptp::DeviceStatus],
    detailed: bool,
) {
    println!("╔═════════╦════════════╦═════════════╦════════╦═════════╦═══════════╗");
    println!("║ Device  ║  Backend   ║   Driver    ║ Status ║ Offset  ║   Freq    ║");
    println!("╠═════════╬════════════╬═════════════╬════════╬═════════╬═══════════╣");

    for device in devices {
        let device_display = device
            .device_path
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("unknown");

        // Find matching status
        let status = statuses.iter().find(|s| s.device_path == device.device_path);

        let status_symbol = if status.is_some() { "✓" } else { "?" };

        let (offset, freq) = if let Some(s) = status {
            (
                format!("{:+}ns", s.offset_ns.unwrap_or(0)),
                format!("{:+}ppb", s.frequency_ppb.unwrap_or(0)),
            )
        } else {
            ("-".to_string(), "-".to_string())
        };

        let driver = device.driver.as_deref().unwrap_or("unknown");

        println!(
            "║ {:7} ║ {:10} ║ {:11} ║   {}    ║ {:7} ║ {:9} ║",
            truncate_string(device_display, 7),
            truncate_string(&device.backend.to_string(), 10),
            truncate_string(driver, 11),
            status_symbol,
            truncate_string(&offset, 7),
            truncate_string(&freq, 9)
        );
    }

    println!("╚═════════╩════════════╩═════════════╩════════╩═════════╩═══════════╝");

    if detailed {
        println!("\n╔════════════════════════════════════════════════════════════════════════════╗");
        println!("║                            Detailed Information                            ║");
        println!("╚════════════════════════════════════════════════════════════════════════════╝");

        for device in devices {
            println!("\nDevice: {}", device.device_path.display());
            println!("  Backend: {}", device.backend);
            println!("  Driver: {}", device.driver.as_deref().unwrap_or("unknown"));

            if let Some(status) = statuses.iter().find(|s| s.device_path == device.device_path) {
                println!("  Syncing: {}", if status.syncing { "yes" } else { "no" });
                println!("  Offset: {:?}ns", status.offset_ns);
                println!("  Frequency: {:?}ppb", status.frequency_ppb);
                println!("  Sync cycles: {}", status.statistics.sync_count);
            }

            println!("  Capabilities:");
            println!("    Max freq adjustment: {}ppb", device.capabilities.max_freq_adj);
        }
    }
}

fn truncate_string(s: &str, max_len: usize) -> String {
    if s.len() <= max_len {
        format!("{:width$}", s, width = max_len)
    } else {
        format!("{}…", &s[..max_len - 1])
    }
}

fn cmd_status() -> anyhow::Result<()> {
    println!("╔════════════════════════════════════════════════════════════╗");
    println!("║                  ptpsyncd Daemon Status                    ║");
    println!("╚════════════════════════════════════════════════════════════╝");

    // Connect to daemon
    let mut client = libptp::IpcClient::connect().map_err(|e| {
        eprintln!("\nFailed to connect to daemon: {}", e);
        eprintln!("Daemon is not running or not accessible.");
        eprintln!("Start the daemon with: sudo systemctl start ptpsyncd");
        e
    })?;

    // Ping daemon to check it's alive
    let ping_response = client.request(libptp::IpcRequest::Ping)?;
    match ping_response {
        libptp::IpcResponse::Pong => {
            println!("\n✓ Daemon is running");
        }
        _ => {
            println!("\n⚠ Daemon responded but with unexpected message");
        }
    }

    // Get version
    let version_response = client.request(libptp::IpcRequest::Version)?;
    match version_response {
        libptp::IpcResponse::Version { version, features, .. } => {
            println!("  Version: {}", version);
            if !features.is_empty() {
                println!("  Features: {}", features.join(", "));
            }
        }
        _ => {}
    }

    // Get device statuses
    let status_response = client.request(libptp::IpcRequest::Status)?;
    match status_response {
        libptp::IpcResponse::Status(statuses) => {
            println!("\n  Managed Devices: {}", statuses.len());

            if !statuses.is_empty() {
                println!("\n╔════════════════════════════════════════════════════════════════════════════╗");
                println!("║                            Device Status                                   ║");
                println!("╚════════════════════════════════════════════════════════════════════════════╝\n");

                for status in statuses {
                    let device_name = status.device_path.display();
                    let offset = status.offset_ns.unwrap_or(0);
                    let freq = status.frequency_ppb.unwrap_or(0);
                    let syncing = if status.syncing { "✓" } else { "✗" };

                    println!("  {} - {}", device_name, status.backend);
                    println!("    Syncing: {}  |  Offset: {:+}ns  |  Freq: {:+}ppb", syncing, offset, freq);
                    println!("    Method: {}  |  Cycles: {}", status.sync_method, status.statistics.sync_count);

                    if let Some(last_error) = &status.last_error {
                        println!("    ⚠ Last error: {}", last_error);
                    }

                    println!();
                }
            }
        }
        libptp::IpcResponse::Error { message } => {
            eprintln!("\nDaemon error: {}", message);
            return Err(anyhow::anyhow!("Daemon returned error"));
        }
        _ => {
            eprintln!("\nUnexpected response from daemon");
            return Err(anyhow::anyhow!("Unexpected response"));
        }
    }

    Ok(())
}

fn cmd_reload() -> anyhow::Result<()> {
    println!("╔════════════════════════════════════════════════════════════╗");
    println!("║              Reloading Daemon Configuration                ║");
    println!("╚════════════════════════════════════════════════════════════╝");

    // Connect to daemon
    let mut client = libptp::IpcClient::connect().map_err(|e| {
        eprintln!("\nFailed to connect to daemon: {}", e);
        eprintln!("Daemon is not running or not accessible.");
        e
    })?;

    // Send reload request
    let response = client.request(libptp::IpcRequest::ReloadConfig)?;

    match response {
        libptp::IpcResponse::ConfigReloaded => {
            println!("\n✓ Configuration reloaded successfully");
            println!("\nNote: Changes to some settings may require a daemon restart.");
        }
        libptp::IpcResponse::Error { message } => {
            eprintln!("\n✗ Failed to reload configuration: {}", message);
            return Err(anyhow::anyhow!("Reload failed"));
        }
        _ => {
            eprintln!("\n⚠ Unexpected response from daemon");
            return Err(anyhow::anyhow!("Unexpected response"));
        }
    }

    Ok(())
}

fn cmd_version() -> anyhow::Result<()> {
    println!("ptpctl version {}", env!("CARGO_PKG_VERSION"));
    println!("PTP clock synchronization control tool");
    println!("\nNote: Use 'ptpctl status' to see daemon version and features.");

    Ok(())
}
