//! libptp - Shared library for PTP synchronization
//!
//! This library provides common types, error handling, and IPC protocol
//! definitions for ptpsyncd (daemon) and ptpctl (CLI tool).
//!
//! # Architecture
//!
//! - **types**: Core data structures (PtpDevice, SyncStatus, etc.)
//! - **ipc**: IPC protocol for daemon-CLI communication
//! - **ipc_client**: IPC client for connecting to daemon
//! - **error**: Common error types

pub mod error;
pub mod ipc;
pub mod ipc_client;
pub mod types;

// Re-export commonly used types
pub use error::{Error, Result};
pub use ipc::{IpcRequest, IpcResponse};
pub use ipc_client::IpcClient;
pub use types::{
    BackendType, DeviceStatus, PtpCapabilities, PtpDevice, PtpDeviceType, ServoState, SyncMethod,
    SyncStatistics,
};
