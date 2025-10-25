//! Synchronization coordinator
//!
//! Manages synchronization of multiple PTP devices to a master clock.

pub mod master;
pub mod device;
pub mod coordinator;

pub use coordinator::SyncCoordinator;
pub use master::MasterClock;
pub use device::{DeviceSync, SyncMetrics};
