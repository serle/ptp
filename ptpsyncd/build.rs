//! Build script for ptpsyncd
//!
//! Generates minimal DPDK FFI bindings for secondary process mode.
//! ptpsyncd only needs timesync APIs - vfiod handles EAL init and port config.

use std::env;
use std::path::PathBuf;

fn main() {
    // Check if DPDK is available
    let dpdk_available = pkg_config::probe_library("libdpdk").is_ok();

    if dpdk_available {
        println!("cargo:rustc-cfg=feature=\"dpdk\"");
        println!("cargo:rerun-if-changed=src/dpdk/wrapper.h");

        // Get DPDK include paths from pkg-config
        let dpdk = pkg_config::probe_library("libdpdk").unwrap();

        // Generate DPDK bindings
        let mut builder = bindgen::Builder::default()
            .header("src/dpdk/wrapper.h");

        // Add include paths from pkg-config
        for include_path in &dpdk.include_paths {
            builder = builder.clang_arg(format!("-I{}", include_path.display()));
        }

        let bindings = builder
            // Secondary process needs minimal bindings
            // EAL functions (secondary attach)
            .allowlist_function("rte_eal_init")
            .allowlist_function("rte_eal_cleanup")
            .allowlist_function("rte_eth_dev_count_avail")
            // PTP timesync functions (clock operations)
            .allowlist_function("rte_eth_timesync_enable")
            .allowlist_function("rte_eth_timesync_disable")
            .allowlist_function("rte_eth_timesync_read_time")
            .allowlist_function("rte_eth_timesync_write_time")
            .allowlist_function("rte_eth_timesync_adjust_time")
            .allowlist_function("rte_eth_timesync_adjust_freq")
            .allowlist_function("rte_eth_timesync_read_rx_timestamp")
            .allowlist_function("rte_eth_timesync_read_tx_timestamp")
            // Types
            .allowlist_type("timespec")
            // Derive traits
            .derive_debug(true)
            .derive_default(true)
            // Use core instead of std for no_std compatibility
            .use_core()
            .parse_callbacks(Box::new(bindgen::CargoCallbacks::new()))
            .generate()
            .expect("Unable to generate DPDK bindings");

        let out_path = PathBuf::from(env::var("OUT_DIR").unwrap());
        bindings
            .write_to_file(out_path.join("dpdk_bindings.rs"))
            .expect("Couldn't write DPDK bindings");

        // Note: pkg-config already adds all necessary DPDK link libraries above
        // No need to add -ldpdk manually
    } else {
        println!("cargo:warning=DPDK not found - building without DPDK support");
    }
}
