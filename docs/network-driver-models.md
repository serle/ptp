# Network Driver Models and PTP Hardware Access

## Document Purpose

This document explains the different driver models used for high-performance networking and how each affects PTP (Precision Time Protocol) hardware clock access. Understanding these models is critical for correctly configuring ptpsyncd in heterogeneous environments.

---

## Table of Contents

1. [Overview of Driver Models](#overview-of-driver-models)
2. [Kernel Drivers (Traditional Model)](#kernel-drivers-traditional-model)
3. [VFIO/UIO Drivers (Kernel Bypass)](#vfiouio-drivers-kernel-bypass)
4. [Bifurcated Drivers (Hybrid Model)](#bifurcated-drivers-hybrid-model)
5. [PTP Access Matrix](#ptp-access-matrix)
6. [Driver Selection Guide](#driver-selection-guide)
7. [Troubleshooting](#troubleshooting)

---

## Overview of Driver Models

Modern high-performance networking supports three distinct driver architectures, each with different trade-offs for packet processing, latency, and hardware feature access:

| Model | Packet Path | PTP Access | Examples |
|-------|-------------|------------|----------|
| **Kernel Driver** | Through kernel network stack | `/dev/ptp*` (ioctl) | i40e, mlx5_core, ice |
| **VFIO/UIO** | Userspace (kernel bypass) | DPDK timesync API | DPDK PMDs (when bound to vfio-pci) |
| **Bifurcated** | Both kernel AND userspace | `/dev/ptp*` + libibverbs | Mellanox mlx5 |

The choice of driver model fundamentally changes how applications interact with the NIC and its PTP hardware clock.

---

## Kernel Drivers (Traditional Model)

### Architecture

```
┌─────────────────────────────────────────────────┐
│           User Space Applications               │
│  (tcpdump, wireshark, network services)        │
└────────────────┬────────────────────────────────┘
                 │ Socket API
                 ▼
┌─────────────────────────────────────────────────┐
│              Linux Kernel                       │
│  ┌──────────────────────────────────────┐      │
│  │    Network Stack (TCP/IP)            │      │
│  └───────────────┬──────────────────────┘      │
│                  │                              │
│  ┌───────────────▼──────────────────────┐      │
│  │   Kernel NIC Driver (i40e, mlx5)     │      │
│  │   • Packet RX/TX                     │      │
│  │   • Interrupt handling               │      │
│  │   • DMA management                   │      │
│  │   • PTP clock control                │      │
│  └───────────────┬──────────────────────┘      │
│                  │                              │
│  ┌───────────────▼──────────────────────┐      │
│  │   Character Device (/dev/ptp*)       │      │
│  │   • ioctl interface for PTP          │      │
│  │   • clock_gettime/settime            │      │
│  │   • clock_adjtime (freq/phase)       │      │
│  └──────────────────────────────────────┘      │
└──────────────────┬──────────────────────────────┘
                   │ PCIe
                   ▼
┌─────────────────────────────────────────────────┐
│          Network Interface Card (NIC)           │
│  • Packet processing hardware                   │
│  • PTP Hardware Clock (PHC)                     │
│  • Timestamping engine                          │
└─────────────────────────────────────────────────┘
```

### How It Works

1. **Packet Processing**: All packets go through the kernel network stack
   - Standard socket API (send/recv, sendto/recvfrom)
   - Kernel handles protocol processing (TCP/IP, UDP, etc.)
   - Context switches between user/kernel space

2. **PTP Hardware Clock Access**:
   - Kernel driver creates `/dev/ptp*` character device
   - Applications use POSIX clock API:
     - `clock_gettime()` - read clock
     - `clock_settime()` - set clock
     - `clock_adjtime()` - adjust frequency/phase
   - **Full PTP capabilities** available via ioctl

3. **Driver Binding**:
   ```bash
   # Example: Intel i40e
   $ lspci -k -s 21:00.0
   Kernel driver in use: i40e
   Kernel modules: i40e

   # PTP device appears
   $ ls -l /dev/ptp0
   crw------- 1 root root 248, 0 /dev/ptp0
   ```

### Characteristics

**Advantages**:
- ✅ **Simple**: Standard Linux networking
- ✅ **Full PTP support**: All clock operations work (read, write, adjust_freq, adjust_time)
- ✅ **Stable**: Well-tested kernel drivers
- ✅ **Works with standard tools**: tcpdump, netstat, ip commands
- ✅ **No special privileges**: Normal network operations don't need root

**Disadvantages**:
- ❌ **Higher latency**: Packet processing through kernel stack
- ❌ **Context switches**: User↔kernel transitions add overhead
- ❌ **Lower throughput**: Kernel stack overhead limits performance
- ❌ **CPU overhead**: Interrupt handling consumes CPU

**Use Cases**:
- General-purpose networking
- Standard applications (web servers, databases)
- **PTP synchronization** (what ptpsyncd uses for kernel backends)
- Control plane traffic

---

## VFIO/UIO Drivers (Kernel Bypass)

### Architecture

```
┌─────────────────────────────────────────────────┐
│         User Space Application (DPDK)           │
│  ┌──────────────────────────────────────┐      │
│  │   DPDK Application Code              │      │
│  └───────────────┬──────────────────────┘      │
│                  │                              │
│  ┌───────────────▼──────────────────────┐      │
│  │   DPDK Poll Mode Driver (PMD)        │      │
│  │   • Packet RX/TX (poll, no IRQ)      │      │
│  │   • DMA management                   │      │
│  │   • PTP timesync API                 │      │
│  └───────────────┬──────────────────────┘      │
│                  │                              │
│                  │ Memory-mapped I/O (MMIO)     │
└──────────────────┼──────────────────────────────┘
                   │ (No kernel network stack!)
┌──────────────────┼──────────────────────────────┐
│    Linux Kernel  │                              │
│  ┌───────────────▼──────────────────────┐      │
│  │   VFIO/UIO Driver (vfio-pci)         │      │
│  │   • Device ownership to userspace    │      │
│  │   • Memory mapping (BAR regions)     │      │
│  │   • DMA isolation (IOMMU)            │      │
│  │   • NO packet processing             │      │
│  │   • NO /dev/ptp* created             │      │
│  └───────────────┬──────────────────────┘      │
└──────────────────┼──────────────────────────────┘
                   │ PCIe
                   ▼
┌─────────────────────────────────────────────────┐
│          Network Interface Card (NIC)           │
│  • DPDK app has DIRECT hardware access          │
│  • PTP Hardware Clock (PHC)                     │
│  • Timestamping engine                          │
└─────────────────────────────────────────────────┘
```

### How It Works

1. **Kernel Driver Unbound**:
   ```bash
   # Before: using kernel driver
   $ lspci -k -s 21:00.0
   Kernel driver in use: i40e

   # Unbind from kernel driver
   $ echo "0000:21:00.0" > /sys/bus/pci/drivers/i40e/unbind

   # Bind to VFIO
   $ echo "8086 1572" > /sys/bus/pci/drivers/vfio-pci/new_id
   $ echo "0000:21:00.0" > /sys/bus/pci/drivers/vfio-pci/bind

   # After: using vfio-pci
   $ lspci -k -s 21:00.0
   Kernel driver in use: vfio-pci

   # /dev/ptp* DISAPPEARS!
   $ ls /dev/ptp0
   ls: cannot access '/dev/ptp0': No such file or directory
   ```

2. **Direct Hardware Access**:
   - DPDK application maps NIC registers into its address space
   - Direct memory-mapped I/O (MMIO) to hardware
   - No kernel involvement for packet processing
   - Polling instead of interrupts (busy-wait loop)

3. **PTP Hardware Clock Access**:
   - **NOT** via `/dev/ptp*` (doesn't exist!)
   - Via DPDK timesync API:
     ```c
     rte_eth_timesync_enable(port_id);
     rte_eth_timesync_read_time(port_id, &ts);
     rte_eth_timesync_write_time(port_id, &ts);
     rte_eth_timesync_adjust_time(port_id, delta_ns);
     rte_eth_timesync_adjust_freq(port_id, ppb); // NOT supported by all PMDs!
     ```

### Characteristics

**Advantages**:
- ✅ **Ultra-low latency**: No kernel stack overhead
- ✅ **High throughput**: Direct hardware access
- ✅ **Deterministic**: Polling avoids interrupt jitter
- ✅ **CPU affinity**: Pin threads to specific cores
- ✅ **Zero-copy**: Direct DMA to/from application memory

**Disadvantages**:
- ❌ **Exclusive access**: Device cannot be used by kernel simultaneously
- ❌ **No /dev/ptp***: Standard PTP tools don't work
- ❌ **Limited PTP capabilities**: `adjust_freq` not supported by most PMDs (Intel i40e, ice)
- ❌ **Requires hugepages**: DMA memory needs large contiguous pages
- ❌ **Complex setup**: VFIO/IOMMU configuration required
- ❌ **Root privileges**: DPDK applications typically need root

**Use Cases**:
- High-frequency trading
- Network testing/measurement tools
- Software routers/switches (VPP, OVS-DPDK)
- **ptpsyncd DPDK backend** (for VFIO-bound devices)

---

## Bifurcated Drivers (Hybrid Model)

### Architecture (Mellanox ConnectX)

```
┌─────────────────────────────────────────────────┐
│              User Space                         │
│                                                  │
│  ┌────────────────┐      ┌──────────────────┐  │
│  │ DPDK App       │      │ Kernel App       │  │
│  │ (packet proc)  │      │ (control plane)  │  │
│  └───────┬────────┘      └────────┬─────────┘  │
│          │                        │             │
│  ┌───────▼────────┐      ┌────────▼─────────┐  │
│  │  libibverbs    │      │  Socket API      │  │
│  │  (RDMA/Verbs)  │      │                  │  │
│  └───────┬────────┘      └────────┬─────────┘  │
│          │                        │             │
└──────────┼────────────────────────┼─────────────┘
           │                        │
┌──────────┼────────────────────────┼─────────────┐
│  Kernel  │                        │             │
│          │                        │             │
│  ┌───────▼────────────────────────▼─────────┐  │
│  │   mlx5_core Kernel Driver                │  │
│  │   • Manages hardware                     │  │
│  │   • ALWAYS loaded (unlike VFIO!)         │  │
│  │   • Exposes /dev/ptp*                    │  │
│  │   • Exposes /dev/infiniband/uverbsX      │  │
│  │   • Handles both kernel and DPDK access  │  │
│  └───────────────────┬──────────────────────┘  │
│                      │                          │
│  ┌──────────────────▼──────────────────────┐   │
│  │   Character Devices                     │   │
│  │   • /dev/ptp*       (PTP clock)         │   │
│  │   • /dev/infiniband (RDMA/Verbs)        │   │
│  └─────────────────────────────────────────┘   │
└──────────────────┬──────────────────────────────┘
                   │ PCIe
                   ▼
┌─────────────────────────────────────────────────┐
│    Mellanox ConnectX NIC                        │
│    • Hardware can be accessed TWO ways:         │
│      1. Via kernel driver (/dev/ptp*)           │
│      2. Via Verbs (libibverbs)                  │
│    • BOTH work simultaneously!                  │
└─────────────────────────────────────────────────┘
```

### How It Works

1. **Kernel Driver Always Loaded**:
   ```bash
   # Correct configuration for Mellanox
   $ lspci -k -s 01:00.0
   Kernel driver in use: mlx5_core  # ← NOT vfio-pci!
   Kernel modules: mlx5_core

   # PTP device exists
   $ ls -l /dev/ptp0
   crw------- 1 root root 248, 0 /dev/ptp0

   # Verbs device exists
   $ ls -l /sys/class/infiniband/mlx5_0
   lrwxrwxrwx 1 root root 0 /sys/class/infiniband/mlx5_0
   ```

2. **Dual Access Paths**:
   - **Kernel applications**: Use standard sockets → kernel network stack
   - **DPDK applications**: Use libibverbs → direct hardware access
   - **PTP applications**: Use `/dev/ptp*` → full clock control
   - **All three can work simultaneously!**

3. **DPDK with Bifurcated Driver**:
   ```c
   // DPDK EAL initialization
   rte_eal_init(argc, argv);  // Does NOT require vfio-pci!

   // Mellanox PMD detects mlx5_core and uses libibverbs
   // No need to unbind from kernel driver
   ```

### The Key Insight

**Bifurcated = "Split into Two Paths"**

Traditional DPDK (VFIO) says: "Device is EITHER kernel OR userspace"
- Bind to vfio-pci → kernel loses access
- Bind to kernel driver → DPDK can't use it

Bifurcated driver says: "Device is kernel AND userspace simultaneously"
- Kernel driver stays loaded
- DPDK accesses via Verbs interface
- Both work at the same time

### Characteristics

**Advantages**:
- ✅ **Best of both worlds**: Kernel and DPDK access simultaneously
- ✅ **/dev/ptp* always available**: Full PTP support (all operations)
- ✅ **DPDK performance**: Still gets kernel bypass for packets
- ✅ **Standard tools work**: tcpdump, ethtool, etc. still function
- ✅ **No binding/unbinding**: No need to juggle drivers

**Disadvantages**:
- ⚠️ **Mellanox-specific**: Not all vendors support this
- ⚠️ **Requires Verbs libraries**: Need libibverbs, libmlx5
- ⚠️ **Different DPDK PMD**: mlx5 PMD works differently than i40e
- ⚠️ **RDMA/InfiniBand heritage**: Uses RDMA infrastructure

**Use Cases**:
- Environments needing both kernel networking and DPDK
- **PTP synchronization + DPDK testing** (perfect for ptpsyncd!)
- Gradual migration to DPDK (keep kernel working)

---

## PTP Access Matrix

How to access PTP hardware clock with each driver configuration:

| Driver Model | Driver Name | PTP Device | Access Method | Capabilities |
|--------------|-------------|------------|---------------|--------------|
| **Kernel** | i40e, ice, igb | `/dev/ptp0` | POSIX clock API | ✅ Full (freq + phase) |
| **Kernel** | mlx5_core | `/dev/ptp0` | POSIX clock API | ✅ Full (freq + phase) |
| **VFIO** | vfio-pci (Intel) | None | DPDK timesync | ⚠️ Phase only (no freq) |
| **VFIO** | vfio-pci (Mellanox) | None | ❌ **BROKEN** | ❌ Doesn't work! |
| **Bifurcated** | mlx5_core + DPDK | `/dev/ptp0` | POSIX clock API | ✅ Full (freq + phase) |

### Critical Configuration Error

**NEVER bind Mellanox cards to vfio-pci!**

```bash
# WRONG - Breaks everything
$ lspci -k -s 01:00.0
Kernel driver in use: vfio-pci  # ❌

# DPDK Error:
# "mlx5_common: No Verbs device matches PCI device"
# "Failed to initialize device context"

# No PTP device:
$ ls /dev/ptp0
ls: cannot access '/dev/ptp0': No such file or directory
```

**Correct configuration**:

```bash
# RIGHT - Everything works
$ lspci -k -s 01:00.0
Kernel driver in use: mlx5_core  # ✅

# Both work:
$ ls /dev/ptp0                        # ✅ PTP via kernel
$ ls /sys/class/infiniband/mlx5_0     # ✅ DPDK via Verbs
```

---

## Driver Selection Guide

### Decision Tree

```
Do you need DPDK packet processing?
│
├─ NO → Use KERNEL driver
│        • Bind to i40e, mlx5_core, ice, etc.
│        • Access PTP via /dev/ptp*
│        • ptpsyncd uses kernel backend
│        • Full PTP capabilities
│
└─ YES → Is it a Mellanox card?
         │
         ├─ YES → Use BIFURCATED (mlx5_core + DPDK)
         │         • Keep mlx5_core loaded
         │         • DPDK uses libibverbs
         │         • PTP via /dev/ptp* (kernel backend)
         │         • Everything works!
         │
         └─ NO → Is it Intel/Broadcom/etc?
                 │
                 └─ Use VFIO
                    • Bind to vfio-pci
                    • DPDK for packet processing
                    • ptpsyncd uses DPDK backend
                    • Phase-only PTP corrections
```

### ptpsyncd Recommendations

**Scenario 1: PTP sync only (no DPDK testing)**
```bash
# Keep everything on kernel drivers
i40e     → kernel backend  (✅ freq + phase)
mlx5_core → kernel backend  (✅ freq + phase)
ice      → kernel backend  (✅ freq + phase)
```

**Scenario 2: PTP sync + DPDK testing**
```bash
# Mixed configuration
i40e      → vfio-pci      → DPDK backend   (⚠️ phase only)
mlx5_core → mlx5_core     → kernel backend (✅ freq + phase)
ice       → vfio-pci      → DPDK backend   (⚠️ phase only)
```

**Scenario 3: Maximum DPDK testing**
```bash
# Some cards on DPDK, Mellanox stays kernel
i40e      → vfio-pci      → DPDK backend   (⚠️ phase only)
mlx5_core → mlx5_core     → kernel backend (✅ freq + phase)

# Note: Mellanox could theoretically use DPDK via bifurcated driver,
# but kernel backend is simpler and has full PTP capabilities
```

---

## Troubleshooting

### Problem: "mlx5_common: No Verbs device matches PCI device"

**Diagnosis**:
```bash
$ lspci -k -s 01:00.0 | grep "driver in use"
Kernel driver in use: vfio-pci
```

**Root Cause**: Mellanox card bound to vfio-pci instead of mlx5_core

**Solution**:
```bash
# Unbind from vfio-pci
echo "0000:01:00.0" | sudo tee /sys/bus/pci/drivers/vfio-pci/unbind

# Bind to mlx5_core
echo "0000:01:00.0" | sudo tee /sys/bus/pci/drivers/mlx5_core/bind

# Verify
lspci -k -s 01:00.0
ls -l /dev/ptp*
ls -l /sys/class/infiniband/
```

### Problem: Intel card bound to vfio-pci, no /dev/ptp*

**Diagnosis**:
```bash
$ lspci -k -s 21:00.0
Kernel driver in use: vfio-pci

$ ls /dev/ptp0
ls: cannot access '/dev/ptp0': No such file or directory
```

**Root Cause**: Expected behavior for VFIO. Not a problem, just different access method.

**Solution**: Use DPDK backend instead of kernel backend

```bash
# ptpsyncd will automatically:
# 1. Discover device via DPDK
# 2. Use DpdkBackend (phase-only adjustments)
# 3. Work correctly despite no /dev/ptp*
```

### Problem: Device switching between drivers loses PTP sync

**Scenario**:
```bash
# Initially on kernel driver, PTP synced
$ ls /dev/ptp0
/dev/ptp0

# Bind to vfio-pci for DPDK test
$ echo "0000:21:00.0" > /sys/bus/pci/drivers/i40e/unbind
$ echo "0000:21:00.0" > /sys/bus/pci/drivers/vfio-pci/bind

# Device disappears!
$ ls /dev/ptp0
ls: cannot access '/dev/ptp0': No such file or directory
```

**Root Cause**:
- /dev/ptp* devices are numbered dynamically
- Unbinding/rebinding can change the ptp number
- PTP clock state may be lost

**Solution**: Use ptpsyncd which:
- Re-discovers devices after driver changes
- Re-initializes clocks (DPDK clocks start at 0)
- Continues syncing with new backend

---

## Summary

| Aspect | Kernel Driver | VFIO/UIO | Bifurcated |
|--------|---------------|----------|------------|
| **Packet processing** | Kernel stack | Userspace (DPDK) | Both |
| **Latency** | Higher | Ultra-low | Ultra-low |
| **PTP device** | `/dev/ptp*` | None | `/dev/ptp*` |
| **PTP capabilities** | Full | Phase-only | Full |
| **Kernel driver** | Loaded | Unloaded | Loaded |
| **Standard tools** | ✅ Work | ❌ Don't work | ✅ Work |
| **DPDK** | ❌ | ✅ | ✅ |
| **Examples** | i40e, mlx5_core | vfio-pci | mlx5_core + DPDK |
| **ptpsyncd backend** | kernel | dpdk | kernel |

**Key Takeaway**: Choose the driver model based on your needs, and understand that PTP access changes accordingly. ptpsyncd handles both kernel and DPDK backends transparently.
