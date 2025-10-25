//! IPC server for daemon-CLI communication
//!
//! Provides a Unix domain socket server for ptpctl to query daemon state.

pub mod server;
pub mod handlers;

pub use server::IpcServer;
