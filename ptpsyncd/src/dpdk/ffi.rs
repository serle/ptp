//! Minimal DPDK FFI bindings for secondary process mode
//!
//! ptpsyncd runs as a DPDK secondary process and only needs:
//! - EAL init/cleanup (secondary attach)
//! - Port count query
//! - Timesync operations (clock read/write/adjust)
//!
//! All port configuration is handled by vfiod (DPDK primary).

#![allow(non_upper_case_globals)]
#![allow(non_camel_case_types)]
#![allow(non_snake_case)]
#![allow(dead_code)]
#![allow(unsafe_op_in_unsafe_fn)]

// Include the generated bindings from bindgen
// This provides all the timesync functions we need
include!(concat!(env!("OUT_DIR"), "/dpdk_bindings.rs"));
