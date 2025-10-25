//! vfiod Client for DPDK Clock Management
//!
//! This module communicates with vfiod to:
//! 1. Query current DPDK clocks (pull model)
//! 2. Listen for clock availability notifications (push model)

use libptp::{Error, Result};
use libvfio::{VfioCommand, VfioResponse, DpdkClockInfo};
use serde::{Deserialize, Serialize};
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;
use tracing::{debug, info};

/// Socket path for vfiod main IPC (queries)
const VFIOD_SOCKET: &str = "/var/run/vfiod.sock";

/// Socket path for vfiod notifications
pub const VFIOD_NOTIFY_SOCKET: &str = "/var/run/vfiod-ptp-notify.sock";

/// Timeout for socket operations
const SOCKET_TIMEOUT: Duration = Duration::from_secs(5);

/// Maximum message size
const MAX_MESSAGE_SIZE: usize = 10_000_000;

// Using DpdkClockInfo from libvfio

/// Notification from vfiod about DPDK clock changes
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DpdkClockNotification {
    /// DPDK clocks are now available
    ClocksAvailable { clocks: Vec<DpdkClockInfo> },

    /// DPDK clocks are no longer available
    ClocksUnavailable { pci_addresses: Vec<String> },

    /// Ping request
    Ping,
}

/// Response to vfiod notification
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum DpdkClockResponse {
    /// Acknowledgment
    Acknowledged,

    /// Pong response
    Pong,

    /// Error
    Error { message: String },
}

impl DpdkClockResponse {
    /// Create an acknowledgment response
    pub fn ack() -> Self {
        Self::Acknowledged
    }

    /// Create an error response
    pub fn error(message: impl Into<String>) -> Self {
        Self::Error {
            message: message.into(),
        }
    }
}

/// Query vfiod for currently available DPDK clocks
///
/// This is the "pull" model - we ask vfiod for current state.
/// Used on startup to recover state.
pub fn query_dpdk_clocks() -> Result<Vec<DpdkClockInfo>> {
    debug!("Querying vfiod for DPDK clocks");

    // Connect to vfiod
    let mut stream = UnixStream::connect(VFIOD_SOCKET).map_err(|e| {
        Error::Dpdk(format!("Failed to connect to vfiod: {}. Is vfiod running?", e))
    })?;

    stream
        .set_read_timeout(Some(SOCKET_TIMEOUT))
        .map_err(|e| Error::Io(e))?;

    stream
        .set_write_timeout(Some(SOCKET_TIMEOUT))
        .map_err(|e| Error::Io(e))?;

    // Build QueryDpdkClocks request
    let request = VfioCommand::QueryDpdkClocks;

    let request_bytes = request.to_bytes()
        .map_err(|e| Error::Dpdk(format!("Failed to serialize request: {}", e)))?;

    // Send length prefix (4 bytes, big-endian)
    let len = (request_bytes.len() as u32).to_be_bytes();
    stream.write_all(&len).map_err(|e| Error::Io(e))?;
    stream.write_all(&request_bytes).map_err(|e| Error::Io(e))?;
    stream.flush().map_err(|e| Error::Io(e))?;

    // Read response length
    let mut len_bytes = [0u8; 4];
    stream.read_exact(&mut len_bytes).map_err(|e| Error::Io(e))?;
    let response_len = u32::from_be_bytes(len_bytes) as usize;

    if response_len > MAX_MESSAGE_SIZE {
        return Err(Error::Dpdk(format!(
            "Response too large: {} bytes",
            response_len
        )));
    }

    // Read response data
    let mut response_bytes = vec![0u8; response_len];
    stream
        .read_exact(&mut response_bytes)
        .map_err(|e| Error::Io(e))?;

    // Parse response
    let response: VfioResponse = VfioResponse::from_bytes(&response_bytes)
        .map_err(|e| Error::Dpdk(format!("Failed to parse response: {}", e)))?;

    match response {
        VfioResponse::DpdkClocks(clocks) => {
            info!("Queried vfiod: {} DPDK clock(s) available", clocks.len());
            Ok(clocks)
        }
        VfioResponse::Error { message, .. } => {
            Err(Error::Dpdk(format!("vfiod returned error: {}", message)))
        }
        _ => {
            Err(Error::Dpdk("Unexpected response from vfiod".to_string()))
        }
    }
}

/// Send a response to a vfiod notification
pub fn send_notification_response(
    stream: &mut UnixStream,
    response: DpdkClockResponse,
) -> Result<()> {
    let response_bytes = serde_json::to_vec(&response)
        .map_err(|e| Error::Dpdk(format!("Failed to serialize response: {}", e)))?;

    // Send length prefix
    let len = (response_bytes.len() as u32).to_be_bytes();
    stream.write_all(&len).map_err(|e| Error::Io(e))?;
    stream.write_all(&response_bytes).map_err(|e| Error::Io(e))?;
    stream.flush().map_err(|e| Error::Io(e))?;

    Ok(())
}

/// Read a notification from vfiod
pub fn read_notification(stream: &mut UnixStream) -> Result<DpdkClockNotification> {
    // Read length prefix
    let mut len_bytes = [0u8; 4];
    stream.read_exact(&mut len_bytes).map_err(|e| Error::Io(e))?;
    let notification_len = u32::from_be_bytes(len_bytes) as usize;

    if notification_len > MAX_MESSAGE_SIZE {
        return Err(Error::Dpdk(format!(
            "Notification too large: {} bytes",
            notification_len
        )));
    }

    // Read notification data
    let mut notification_bytes = vec![0u8; notification_len];
    stream
        .read_exact(&mut notification_bytes)
        .map_err(|e| Error::Io(e))?;

    // Parse notification
    let notification: DpdkClockNotification = serde_json::from_slice(&notification_bytes)
        .map_err(|e| Error::Dpdk(format!("Failed to parse notification: {}", e)))?;

    Ok(notification)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // Requires vfiod to be running
    fn test_query_dpdk_clocks() {
        match query_dpdk_clocks() {
            Ok(clocks) => {
                println!("Found {} DPDK clock(s)", clocks.len());
                for clock in clocks {
                    println!(
                        "  Port {}: {} ({})",
                        clock.port_id,
                        clock.pci_address,
                        clock.device_name.as_deref().unwrap_or("unknown")
                    );
                }
            }
            Err(e) => {
                println!("Failed to query clocks: {}", e);
                println!("This is expected if vfiod is not running or has no DPDK allocations");
            }
        }
    }
}
