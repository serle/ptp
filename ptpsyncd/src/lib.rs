//! ptpsyncd library
//!
//! This library provides PTP synchronization functionality for both
//! kernel-mode and DPDK (VFIO) network devices.

pub mod backend;
pub mod config;
pub mod discovery;
pub mod dpdk;
pub mod ipc;
pub mod servo;
pub mod sync;
