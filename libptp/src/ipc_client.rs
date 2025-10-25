//! IPC client for connecting to ptpsyncd daemon
//!
//! Provides a simple client for sending requests to the daemon via Unix socket.

use crate::ipc::{IpcRequest, IpcResponse, IPC_SOCKET_PATH};
use crate::Result;
use std::io::{Read, Write};
use std::os::unix::net::UnixStream;
use std::time::Duration;

/// IPC client for communicating with ptpsyncd
pub struct IpcClient {
    stream: UnixStream,
}

impl IpcClient {
    /// Connect to the daemon
    pub fn connect() -> Result<Self> {
        let stream = UnixStream::connect(IPC_SOCKET_PATH).map_err(|e| {
            crate::Error::Ipc(format!("Failed to connect to daemon at {}: {}", IPC_SOCKET_PATH, e))
        })?;

        // Set timeout to avoid hanging
        stream
            .set_read_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| crate::Error::Io(e))?;
        stream
            .set_write_timeout(Some(Duration::from_secs(5)))
            .map_err(|e| crate::Error::Io(e))?;

        Ok(Self { stream })
    }

    /// Send a request and receive a response
    pub fn request(&mut self, request: IpcRequest) -> Result<IpcResponse> {
        // Serialize request
        let request_bytes = request.to_bytes()?;

        // Send length prefix (4 bytes, big-endian)
        let len = request_bytes.len() as u32;
        self.stream.write_all(&len.to_be_bytes()).map_err(|e| crate::Error::Io(e))?;

        // Send request data
        self.stream.write_all(&request_bytes).map_err(|e| crate::Error::Io(e))?;
        self.stream.flush().map_err(|e| crate::Error::Io(e))?;

        // Read length prefix
        let mut len_bytes = [0u8; 4];
        self.stream.read_exact(&mut len_bytes).map_err(|e| crate::Error::Io(e))?;
        let len = u32::from_be_bytes(len_bytes) as usize;

        if len > 10_000_000 {
            // 10MB limit
            return Err(crate::Error::Ipc("Response too large".to_string()));
        }

        // Read response data
        let mut response_bytes = vec![0u8; len];
        self.stream.read_exact(&mut response_bytes).map_err(|e| crate::Error::Io(e))?;

        // Deserialize response
        let response = IpcResponse::from_bytes(&response_bytes)?;

        Ok(response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore] // Requires daemon to be running
    fn test_client_connect() {
        let result = IpcClient::connect();
        if let Ok(mut client) = result {
            // Try a ping
            let response = client.request(IpcRequest::Ping).unwrap();
            assert!(matches!(response, IpcResponse::Pong));
        }
    }
}
