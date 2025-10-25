//! Configuration management for ptpsyncd
//!
//! Loads and validates configuration from /etc/ptpsyncd/config.toml

use libptp::Result;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::Path;
use tracing::{debug, info, warn};

/// Default configuration file path
pub const DEFAULT_CONFIG_PATH: &str = "/etc/ptpsyncd/config.toml";

/// Complete ptpsyncd configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Config {
    /// Synchronization settings
    #[serde(default)]
    pub sync: SyncConfig,

    /// Servo controller settings
    #[serde(default)]
    pub servo: ServoConfig,

    /// Device discovery settings
    #[serde(default)]
    pub discovery: DiscoveryConfig,

    /// Backend preferences
    #[serde(default)]
    pub backend: BackendConfig,

    /// DPDK configuration
    #[serde(default)]
    pub dpdk: DpdkConfig,

    /// Logging configuration
    #[serde(default)]
    pub logging: LoggingConfig,
}

/// Synchronization configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncConfig {
    /// Sync method: "local" (to CLOCK_REALTIME) or "network" (PTP from network)
    #[serde(default = "default_sync_method")]
    pub method: String,

    /// Sync interval in milliseconds
    #[serde(default = "default_sync_interval_ms")]
    pub interval_ms: u64,

    /// Sync threshold in nanoseconds (accuracy target)
    #[serde(default = "default_sync_threshold_ns")]
    pub sync_threshold_ns: i64,

    /// Network mode: master device path (e.g., "/dev/ptp0")
    /// This device should be synced to network grandmaster (via ptp4l or hardware PTP)
    /// All other devices will sync to this master device
    #[serde(default)]
    pub network_master_device: Option<String>,
}

/// Servo controller configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ServoConfig {
    /// Proportional gain
    #[serde(default = "default_kp")]
    pub kp: f64,

    /// Integral gain
    #[serde(default = "default_ki")]
    pub ki: f64,

    /// Maximum frequency adjustment (ppb)
    #[serde(default = "default_max_freq_adj")]
    pub max_freq_adj: i64,

    /// Maximum phase adjustment (ns) for phase-only servos
    #[serde(default = "default_max_phase_adj")]
    pub max_phase_adj: i64,
}

/// Device discovery configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryConfig {
    /// Auto-discover all PTP devices
    #[serde(default = "default_auto_discover")]
    pub auto_discover: bool,

    /// Specific devices to include (if not auto-discovering)
    #[serde(default)]
    pub include: Vec<String>,

    /// Devices to exclude (by name, driver, or PCI address)
    #[serde(default)]
    pub exclude: Vec<String>,
}

/// Backend preference configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendConfig {
    /// Preferred backend: "kernel", "dpdk", or "auto"
    #[serde(default = "default_preferred_backend")]
    pub preferred: String,

    /// Specific DPDK devices (PCI addresses)
    #[serde(default)]
    pub dpdk_devices: Vec<String>,
}

/// DPDK configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DpdkConfig {
    /// Number of 2MB hugepages to allocate
    #[serde(default = "default_hugepages_2mb")]
    pub hugepages_2mb: usize,
}

/// Logging configuration
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LoggingConfig {
    /// Log level: "trace", "debug", "info", "warn", "error"
    #[serde(default = "default_log_level")]
    pub level: String,
}

// Default value functions
fn default_sync_method() -> String {
    "local".to_string()
}

fn default_sync_interval_ms() -> u64 {
    1000
}

fn default_sync_threshold_ns() -> i64 {
    100
}

fn default_kp() -> f64 {
    0.7
}

fn default_ki() -> f64 {
    0.3
}

fn default_max_freq_adj() -> i64 {
    500_000 // 500 ppm (typical for good oscillators)
}

fn default_max_phase_adj() -> i64 {
    100_000_000 // 100ms maximum phase step
}

fn default_auto_discover() -> bool {
    true
}

fn default_preferred_backend() -> String {
    "auto".to_string()
}

fn default_hugepages_2mb() -> usize {
    256
}

fn default_log_level() -> String {
    "info".to_string()
}

// Default implementations
impl Default for Config {
    fn default() -> Self {
        Self {
            sync: SyncConfig::default(),
            servo: ServoConfig::default(),
            discovery: DiscoveryConfig::default(),
            backend: BackendConfig::default(),
            dpdk: DpdkConfig::default(),
            logging: LoggingConfig::default(),
        }
    }
}

impl Default for SyncConfig {
    fn default() -> Self {
        Self {
            method: default_sync_method(),
            interval_ms: default_sync_interval_ms(),
            sync_threshold_ns: default_sync_threshold_ns(),
            network_master_device: None,
        }
    }
}

impl Default for ServoConfig {
    fn default() -> Self {
        Self {
            kp: default_kp(),
            ki: default_ki(),
            max_freq_adj: default_max_freq_adj(),
            max_phase_adj: default_max_phase_adj(),
        }
    }
}

impl Default for DiscoveryConfig {
    fn default() -> Self {
        Self {
            auto_discover: default_auto_discover(),
            include: Vec::new(),
            exclude: Vec::new(),
        }
    }
}

impl Default for BackendConfig {
    fn default() -> Self {
        Self {
            preferred: default_preferred_backend(),
            dpdk_devices: Vec::new(),
        }
    }
}

impl Default for DpdkConfig {
    fn default() -> Self {
        Self {
            hugepages_2mb: default_hugepages_2mb(),
        }
    }
}

impl Default for LoggingConfig {
    fn default() -> Self {
        Self {
            level: default_log_level(),
        }
    }
}

impl Config {
    /// Load configuration from a file
    pub fn load<P: AsRef<Path>>(path: P) -> Result<Self> {
        let path = path.as_ref();
        info!("Loading configuration from {}", path.display());

        let contents = fs::read_to_string(path)
            .map_err(|e| libptp::Error::Io(e))?;

        let config: Config = toml::from_str(&contents)
            .map_err(|e| libptp::Error::Config(format!("Failed to parse config: {}", e)))?;

        config.validate()?;

        debug!("Configuration loaded successfully");
        Ok(config)
    }

    /// Load configuration from default path, or use defaults if file doesn't exist
    pub fn load_or_default() -> Result<Self> {
        match Self::load(DEFAULT_CONFIG_PATH) {
            Ok(config) => Ok(config),
            Err(libptp::Error::Io(ref e)) if e.kind() == std::io::ErrorKind::NotFound => {
                warn!("Configuration file not found at {}, using defaults", DEFAULT_CONFIG_PATH);
                Ok(Self::default())
            }
            Err(e) => Err(e),
        }
    }

    /// Validate configuration values
    pub fn validate(&self) -> Result<()> {
        // Validate sync method
        match self.sync.method.as_str() {
            "local" | "network" => {}
            other => {
                return Err(libptp::Error::Config(format!(
                    "Invalid sync method '{}', must be 'local' or 'network'",
                    other
                )));
            }
        }

        // Validate network mode configuration
        if self.sync.method == "network" && self.sync.network_master_device.is_none() {
            return Err(libptp::Error::Config(
                "Network sync mode requires 'network_master_device' to be set".to_string()
            ));
        }

        // Validate sync interval
        if self.sync.interval_ms < 10 {
            return Err(libptp::Error::Config(
                "Sync interval must be at least 10ms".to_string()
            ));
        }
        if self.sync.interval_ms > 60_000 {
            return Err(libptp::Error::Config(
                "Sync interval must not exceed 60 seconds".to_string()
            ));
        }

        // Validate servo gains
        if self.servo.kp < 0.0 || self.servo.kp > 10.0 {
            return Err(libptp::Error::Config(
                "Proportional gain (kp) must be between 0.0 and 10.0".to_string()
            ));
        }
        if self.servo.ki < 0.0 || self.servo.ki > 10.0 {
            return Err(libptp::Error::Config(
                "Integral gain (ki) must be between 0.0 and 10.0".to_string()
            ));
        }

        // Validate backend preference
        match self.backend.preferred.as_str() {
            "kernel" | "dpdk" | "auto" => {}
            other => {
                return Err(libptp::Error::Config(format!(
                    "Invalid backend preference '{}', must be 'kernel', 'dpdk', or 'auto'",
                    other
                )));
            }
        }

        // Validate log level
        match self.logging.level.as_str() {
            "trace" | "debug" | "info" | "warn" | "error" => {}
            other => {
                return Err(libptp::Error::Config(format!(
                    "Invalid log level '{}', must be one of: trace, debug, info, warn, error",
                    other
                )));
            }
        }

        Ok(())
    }

    /// Save configuration to a file
    pub fn save<P: AsRef<Path>>(&self, path: P) -> Result<()> {
        let path = path.as_ref();
        info!("Saving configuration to {}", path.display());

        let contents = toml::to_string_pretty(self)
            .map_err(|e| libptp::Error::Config(format!("Failed to serialize config: {}", e)))?;

        fs::write(path, contents)
            .map_err(|e| libptp::Error::Io(e))?;

        Ok(())
    }

    /// Check if a device should be excluded
    pub fn is_device_excluded(&self, device_name: &str, driver: Option<&str>, pci_addr: Option<&str>) -> bool {
        for pattern in &self.discovery.exclude {
            // Check device name
            if device_name.contains(pattern) {
                return true;
            }

            // Check driver
            if let Some(drv) = driver {
                if drv.contains(pattern) {
                    return true;
                }
            }

            // Check PCI address
            if let Some(addr) = pci_addr {
                if addr.contains(pattern) {
                    return true;
                }
            }
        }

        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_default_config() {
        let config = Config::default();
        assert!(config.validate().is_ok());
        assert_eq!(config.sync.method, "local");
        assert_eq!(config.sync.interval_ms, 1000);
        assert_eq!(config.servo.kp, 0.7);
    }

    #[test]
    fn test_config_validation() {
        let mut config = Config::default();

        // Invalid sync method
        config.sync.method = "invalid".to_string();
        assert!(config.validate().is_err());
        config.sync.method = "local".to_string();

        // Invalid sync interval (too small)
        config.sync.interval_ms = 5;
        assert!(config.validate().is_err());
        config.sync.interval_ms = 1000;

        // Invalid kp
        config.servo.kp = 15.0;
        assert!(config.validate().is_err());
        config.servo.kp = 0.7;

        // Valid config
        assert!(config.validate().is_ok());
    }

    #[test]
    fn test_device_exclusion() {
        let mut config = Config::default();
        config.discovery.exclude = vec!["ptp1".to_string(), "mlx5".to_string()];

        assert!(config.is_device_excluded("ptp1", None, None));
        assert!(config.is_device_excluded("ptp0", Some("mlx5_core"), None));
        assert!(!config.is_device_excluded("ptp0", Some("i40e"), None));
    }

    #[test]
    fn test_toml_serialization() {
        let config = Config::default();
        let toml_str = toml::to_string_pretty(&config).unwrap();

        // Deserialize back
        let parsed: Config = toml::from_str(&toml_str).unwrap();
        assert!(parsed.validate().is_ok());
    }
}
