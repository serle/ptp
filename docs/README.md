# ptpsyncd Documentation

## Overview

This directory contains architectural documentation and design decisions for ptpsyncd - a PTP (Precision Time Protocol) clock synchronization daemon with support for both kernel and DPDK backends.

## Quick Links

- **[Project Roadmap](project-roadmap.md)** - Complete breakdown of remaining work, milestones, and timelines
- **[Network Driver Models](network-driver-models.md)** - Essential reading for understanding driver configurations
- **[DPDK Architecture](dpdk-architecture.md)** - Why we chose this DPDK design

## Documents

### [Network Driver Models and PTP Access](network-driver-models.md)

**Essential background reading**:
- Kernel drivers vs VFIO vs bifurcated drivers
- How each model affects PTP hardware clock access
- Why Mellanox cards must NOT be bound to vfio-pci
- Driver selection guide for different use cases
- Troubleshooting driver configuration issues

**Read this if you**:
- Are configuring network devices for ptpsyncd
- Get "No Verbs device" errors from Mellanox cards
- Want to understand DPDK vs kernel PTP access
- Need to switch devices between drivers

### [DPDK Architecture and Design Decisions](dpdk-architecture.md)

**Comprehensive guide covering**:
- Problem space: VFIO devices and PTP synchronization
- Alternative approaches considered (virtual PHC, direct register access)
- Our chosen solution: DPDK multi-process architecture
- Primary/secondary process design
- Hugepage configuration and memory sharing
- Integration guide for test applications
- Troubleshooting and trade-offs

**Read this if you**:
- Need to integrate test applications with ptpsyncd
- Want to understand why we chose this architecture
- Are debugging DPDK/VFIO issues
- Need to configure hugepages

## Quick Start for Test Applications

Your DPDK test application needs these EAL parameters:

```c
char *argv[] = {
    "my_test",
    "--proc-type=secondary",        // Attach to ptpsyncd
    "--file-prefix=vfio-primary",   // MUST match exactly
    // Your other DPDK args...
};
```

See [DPDK Architecture](dpdk-architecture.md#testing-scenarios) for complete examples.

## Key Concepts

**Primary Process (ptpsyncd)**:
- Runs at system boot
- Allocates hugepages
- Initializes DPDK ports minimally
- Continuously syncs PTP clocks
- Uses `--file-prefix=vfio-primary`

**Secondary Process (Your Test App)**:
- Starts after ptpsyncd
- Attaches to shared memory
- Configures own RX/TX queues
- Uses already-synchronized clocks
- Must use `--file-prefix=vfio-primary`

**Hugepages**:
- System-wide (not per-process)
- Configured in `/etc/ptpsyncd/config.toml`
- Default: 256 × 2MB = 512MB
- Shared between all DPDK processes

## Configuration

```toml
# /etc/ptpsyncd/config.toml
[dpdk]
hugepages_2mb = 256  # Adjust based on test app needs
```

## Troubleshooting

Common issues and solutions are documented in:
- [Failure Modes and Troubleshooting](dpdk-architecture.md#failure-modes-and-troubleshooting)

Quick checks:
```bash
# Check hugepages
cat /sys/kernel/mm/hugepages/hugepages-2048kB/nr_hugepages

# Stop daemon (releases VFIO devices)
sudo systemctl stop ptpsyncd

# Check daemon status
systemctl status ptpsyncd
```
