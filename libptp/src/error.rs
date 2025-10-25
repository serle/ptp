//! Error types for libptp

use thiserror::Error;

/// Result type for libptp operations
pub type Result<T> = std::result::Result<T, Error>;

/// Error types for PTP operations
#[derive(Error, Debug)]
pub enum Error {
    /// I/O error
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    /// Device not found
    #[error("PTP device not found: {0}")]
    DeviceNotFound(String),

    /// Device access error
    #[error("Device access error: {0}")]
    DeviceAccess(String),

    /// Backend error
    #[error("Backend error: {0}")]
    Backend(String),

    /// Configuration error
    #[error("Configuration error: {0}")]
    Config(String),

    /// IPC error
    #[error("IPC error: {0}")]
    Ipc(String),

    /// Serialization error
    #[error("Serialization error: {0}")]
    Serialization(#[from] serde_json::Error),

    /// Parse error
    #[error("Parse error: {0}")]
    Parse(String),

    /// Invalid operation
    #[error("Invalid operation: {0}")]
    InvalidOperation(String),

    /// Timeout
    #[error("Operation timed out")]
    Timeout,

    /// DPDK error
    #[error("DPDK error: {0}")]
    Dpdk(String),

    /// Kernel error (ioctl, sysfs, etc.)
    #[error("Kernel error: {0}")]
    Kernel(String),

    /// Other error
    #[error("Error: {0}")]
    Other(String),
}

/// Convert anyhow::Error to Error
impl From<anyhow::Error> for Error {
    fn from(err: anyhow::Error) -> Self {
        Error::Other(err.to_string())
    }
}
