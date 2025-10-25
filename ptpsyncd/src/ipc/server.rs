//! IPC server implementation
//!
//! Listens on Unix domain socket and handles requests from ptpctl.

use crate::sync::SyncCoordinator;
use libptp::ipc::{IpcRequest, IPC_SOCKET_PATH};
use libptp::Result;
use std::path::Path;
use std::sync::{Arc, Mutex};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{UnixListener, UnixStream};
use tracing::{debug, error, info, warn};

/// IPC server
pub struct IpcServer {
    coordinator: Arc<Mutex<SyncCoordinator>>,
    listener: UnixListener,
}

impl IpcServer {
    /// Create a new IPC server
    pub async fn new(coordinator: Arc<Mutex<SyncCoordinator>>) -> Result<Self> {
        // Remove old socket if it exists
        if Path::new(IPC_SOCKET_PATH).exists() {
            std::fs::remove_file(IPC_SOCKET_PATH).map_err(|e| {
                libptp::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!("Failed to remove old socket: {}", e),
                ))
            })?;
        }

        // Create Unix socket listener
        let listener = UnixListener::bind(IPC_SOCKET_PATH).map_err(|e| {
            libptp::Error::Io(std::io::Error::new(
                std::io::ErrorKind::Other,
                format!("Failed to bind to {}: {}", IPC_SOCKET_PATH, e),
            ))
        })?;

        // Set permissions to allow user access
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let perms = std::fs::Permissions::from_mode(0o666);
            std::fs::set_permissions(IPC_SOCKET_PATH, perms).map_err(|e| {
                libptp::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::Other,
                    format!("Failed to set socket permissions: {}", e),
                ))
            })?;
        }

        info!("IPC server listening on {}", IPC_SOCKET_PATH);

        Ok(Self {
            coordinator,
            listener,
        })
    }

    /// Run the IPC server
    ///
    /// Accepts connections and handles requests until shutdown.
    pub async fn run(self, mut shutdown: tokio::sync::watch::Receiver<bool>) {
        loop {
            tokio::select! {
                result = self.listener.accept() => {
                    match result {
                        Ok((stream, _addr)) => {
                            let coordinator = Arc::clone(&self.coordinator);
                            tokio::spawn(async move {
                                if let Err(e) = Self::handle_client(stream, coordinator).await {
                                    error!("Client handler error: {}", e);
                                }
                            });
                        }
                        Err(e) => {
                            error!("Accept error: {}", e);
                        }
                    }
                }
                _ = shutdown.changed() => {
                    info!("IPC server shutting down");
                    break;
                }
            }
        }

        // Clean up socket
        if let Err(e) = std::fs::remove_file(IPC_SOCKET_PATH) {
            warn!("Failed to remove socket on shutdown: {}", e);
        }
    }

    /// Handle a single client connection
    async fn handle_client(
        mut stream: UnixStream,
        coordinator: Arc<Mutex<SyncCoordinator>>,
    ) -> Result<()> {
        // Read request (length-prefixed, big-endian to match client)
        let mut len_bytes = [0u8; 4];
        stream.read_exact(&mut len_bytes).await?;
        let len = u32::from_be_bytes(len_bytes) as usize;

        if len > 1_000_000 {
            // 1MB limit
            return Err(libptp::Error::Ipc(
                "Request too large".to_string(),
            ));
        }

        let mut buffer = vec![0u8; len];
        stream.read_exact(&mut buffer).await?;

        // Deserialize request
        let request = IpcRequest::from_bytes(&buffer)?;

        debug!("Received request: {:?}", request);

        // Handle request
        let response = crate::ipc::handlers::handle_request(request, coordinator).await;

        debug!("Response generated: {:?}", response);

        // Serialize response
        let response_bytes = match response.to_bytes() {
            Ok(bytes) => {
                debug!("Serialized response: {} bytes", bytes.len());
                bytes
            }
            Err(e) => {
                error!("Failed to serialize response: {}", e);
                return Err(e);
            }
        };

        // Send response (length-prefixed, big-endian to match client)
        let len_bytes = (response_bytes.len() as u32).to_be_bytes();
        match stream.write_all(&len_bytes).await {
            Ok(_) => debug!("Sent length: {}", response_bytes.len()),
            Err(e) => {
                error!("Failed to write length: {}", e);
                return Err(e.into());
            }
        }

        match stream.write_all(&response_bytes).await {
            Ok(_) => debug!("Sent response bytes"),
            Err(e) => {
                error!("Failed to write response: {}", e);
                return Err(e.into());
            }
        }

        match stream.flush().await {
            Ok(_) => debug!("Flushed stream"),
            Err(e) => {
                error!("Failed to flush: {}", e);
                return Err(e.into());
            }
        }

        debug!("Sent response successfully");

        Ok(())
    }
}
