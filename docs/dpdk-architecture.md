# DPDK Architecture and Design Decisions

## Document Purpose

This document captures the architectural decisions, trade-offs, and design rationale for ptpsyncd's DPDK integration. It explains why we chose our specific approach to PTP clock synchronization with VFIO-bound devices and how test applications should integrate.

---

## The Problem Space

### Background: VFIO and PTP Hardware Clocks

Modern high-performance network testing often uses **VFIO (Virtual Function I/O)** to bypass the kernel and give applications direct hardware access via DPDK. However, this creates a challenge for PTP (Precision Time Protocol) synchronization:

1. **Kernel-bound devices**: Network devices using kernel drivers (e.g., `i40e`, `mlx5_core`) expose a `/dev/ptp*` character device for PTP hardware clock (PHC) access via simple `ioctl()` calls.

2. **VFIO-bound devices**: When a device is bound to `vfio-pci` for DPDK use:
   - The kernel driver is **unloaded**
   - The `/dev/ptp*` device **disappears**
   - The PHC is still physically present in hardware but **not accessible** via kernel APIs

### The Core Requirement

We need to synchronize PTP hardware clocks across multiple network interfaces for consistent, high-precision timestamping in performance testing. This must work for:
- Kernel-bound devices (simple `/dev/ptp*` access)
- VFIO-bound devices used by DPDK test applications
- Mixed environments (some kernel, some DPDK)

The synchronization must be **accurate** (sub-microsecond) and **non-interfering** with test application packet processing.

---

## Approaches Considered

### Option 1: Virtual PHC (REJECTED)

**Idea**: Use Linux's virtual PHC feature to create `/dev/ptp*` mirrors of physical clocks.

**Why we rejected it**:
- Virtual PHC devices **disappear when parent device is unbound** from kernel driver
- Defeats the purpose - we'd lose access as soon as we bind to vfio-pci
- Would require keeping devices on kernel drivers, preventing DPDK use

### Option 2: Direct VFIO Register Access (CONSIDERED)

**Idea**: Map PCI BAR (Base Address Register) regions via VFIO and access PTP registers directly.

**Pros**:
- Would work with any DPDK application setup
- No dependency on DPDK library

**Cons**:
- **Hardware-specific** - would need separate implementation for each NIC family:
  - Intel i40e/ice (different register layouts)
  - Mellanox mlx5 (different architecture)
  - Broadcom bnxt
  - etc.
- **Maintenance nightmare** - hardware changes require code updates
- **Difficult to validate** - hardware datasheets often incomplete/NDA'd
- **Error-prone** - direct register manipulation can hang hardware

**Decision**: Too complex and brittle for a research/testing platform.

### Option 3: DPDK Multi-Process (CHOSEN)

**Idea**: Use DPDK's built-in multi-process support with primary/secondary architecture.

**Why we chose it**:
- ✅ **Hardware-agnostic** - works with any DPDK-supported NIC
- ✅ **Uses standard DPDK timesync API** - well-tested by PMD vendors
- ✅ **No interference** with test application packet processing
- ✅ **Shared memory** - both processes access identical PHC
- ✅ **Maintainable** - DPDK handles hardware specifics

---

## Our Architecture: Primary/Secondary Design

### Overview

```
┌─────────────────────────────────────────────────────────────┐
│                    System Boot / Startup                     │
└─────────────────────────────────────────────────────────────┘
                              │
                              ▼
┌─────────────────────────────────────────────────────────────┐
│  ptpsyncd (DPDK PRIMARY)                                    │
│  --file-prefix=vfio-primary                                 │
│                                                              │
│  1. Allocates hugepages (system-wide)                       │
│  2. Initializes DPDK EAL                                    │
│  3. Configures ports minimally (0 RX/TX queues)            │
│  4. Starts ports (enables PHC access)                       │
│  5. Enables PTP timesync on each port                       │
│  6. Continuously syncs PHC to master clock                  │
│                                                              │
│  Memory: Hugepage-backed DPDK shared memory                 │
└─────────────────────────────────────────────────────────────┘
                              │
                              │ Clocks synchronized
                              │ Daemon keeps running
                              ▼
┌─────────────────────────────────────────────────────────────┐
│  User's Test Application (DPDK SECONDARY)                   │
│  --proc-type=secondary --file-prefix=vfio-primary           │
│                                                              │
│  1. Attaches to primary's shared memory                     │
│  2. Configures own RX/TX queues (full packet processing)   │
│  3. Does latency testing with synchronized PHC              │
│  4. Hardware timestamps use ALREADY SYNCED clock            │
│                                                              │
│  Memory: SAME hugepage-backed memory as primary             │
└─────────────────────────────────────────────────────────────┘
```

### Key Design Principles

#### 1. **ptpsyncd as DPDK Primary**

**Why primary, not secondary?**
- Needs to run **at system boot** before test applications
- Primary initializes shared resources (hugepages, memory, port discovery)
- Secondary processes **require** an existing primary to attach to

**What does primary do?**
- Minimal port initialization (no packet processing setup)
- Starts ports (required for PHC access via DPDK timesync API)
- Continuously calls `rte_eth_timesync_*` functions to sync clocks
- **Does NOT** configure RX/TX queues for packet processing

#### 2. **Test Applications as DPDK Secondary**

**Why secondary?**
- Can **start later** (after clocks are synchronized)
- Attaches to primary's shared memory and port configuration
- Can configure **own** RX/TX queues without conflicts
- **Full control** over packet processing

**Integration requirements**:
```c
// In test application's main():
char *argv[] = {
    "my_test",
    "--proc-type=secondary",        // ← Attach as secondary
    "--file-prefix=vfio-primary",   // ← MUST match ptpsyncd's prefix
    // ... other args for your test
};
rte_eal_init(argc, argv);
```

#### 3. **Separation of Concerns**

| Responsibility | ptpsyncd (Primary) | Test App (Secondary) |
|----------------|-------------------|---------------------|
| Hugepage allocation | ✅ Allocates | ⚠️ Reuses (shared) |
| Port initialization | ✅ Minimal (0 queues) | ✅ Full (RX/TX queues) |
| PHC synchronization | ✅ Continuous | ❌ Not needed |
| Packet processing | ❌ None | ✅ Full control |
| Memory | ✅ Creates shared | ✅ Attaches to shared |

---

## Hugepage Architecture

### What Are Hugepages?

Linux normally uses **4KB memory pages**. Hugepages are larger pages (typically **2MB** or **1GB**) that:
- Reduce TLB (Translation Lookaside Buffer) misses
- Improve memory access performance
- Required by DPDK for DMA-capable memory

### System-Wide vs Per-Process

**CRITICAL: Hugepages are SYSTEM-WIDE, not per-process**

When ptpsyncd writes to `/sys/kernel/mm/hugepages/hugepages-2048kB/nr_hugepages`:
```
256 hugepages × 2MB = 512 MB
```

This memory is:
- ❌ **NOT** allocated to ptpsyncd process
- ✅ **Reserved** from system RAM pool
- ✅ **Available** to any process (with permissions)
- ✅ **Shared** between DPDK primary and secondary processes
- ⚠️ **Persistent** until reboot (or manual cleanup)

### Memory Sharing in DPDK Multi-Process

```
System RAM: 128 GB
    │
    ├─ Regular RAM: 127.5 GB (for OS, applications, etc.)
    │
    └─ Hugepages: 512 MB (2MB × 256 pages)
          │
          ├─ DPDK Shared Memory Region
          │   (--file-prefix=vfio-primary)
          │   │
          │   ├─ ptpsyncd (primary) maps this → Uses ~50MB
          │   │
          │   └─ Test app (secondary) maps SAME region → Uses remaining
```

**Key points**:
1. **One allocation** - primary allocates, secondary attaches
2. **Shared memory** - both processes see identical DPDK structures
3. **Independent usage** - test app can use most of the hugepage memory
4. **No double-allocation** - memory isn't duplicated

### Configuration

```toml
# /etc/ptpsyncd/config.toml
[dpdk]
hugepages_2mb = 256  # 512 MB total

# Increase for larger test applications:
# hugepages_2mb = 1024  # 2 GB total
# hugepages_2mb = 2048  # 4 GB total
```

**Sizing guidelines**:
- **256 pages (512 MB)**: Minimal DPDK apps, few queues
- **1024 pages (2 GB)**: Moderate packet buffer pools, typical testing
- **2048+ pages (4+ GB)**: Large buffer pools, many queues, high-throughput testing

### Lifecycle

**At system boot** (ptpsyncd starts):
```
1. Check /sys/kernel/mm/hugepages/hugepages-2048kB/nr_hugepages
2. If insufficient, write requested count
3. Mount hugetlbfs at /dev/hugepages (if needed)
4. Initialize DPDK EAL (maps hugepages into shared memory)
```

**When test starts** (secondary process):
```
1. Hugepages already allocated ✅
2. Attach to existing shared memory ✅
3. Use remaining memory for packet buffers ✅
```

**At reboot**:
```
- Hugepages are freed automatically
- ptpsyncd re-allocates them on next boot
```

---

## Port Initialization Strategy

### The Challenge

DPDK's `rte_eth_timesync_*` API **requires ports to be started** before PHC access works. But full port initialization typically involves:
1. Creating memory pools (`rte_pktmbuf_pool_create`)
2. Configuring RX queues (`rte_eth_rx_queue_setup`)
3. Configuring TX queues (`rte_eth_tx_queue_setup`)
4. Starting port (`rte_eth_dev_start`)

**Problem**: If ptpsyncd does full initialization, it owns the queues and test app can't configure them.

### Our Solution: Minimal Configuration

```rust
// ptpsyncd's minimal port init
let port_conf = rte_eth_conf {
    // All zeros - minimal config
    ..std::mem::zeroed()
};

// Configure with ZERO queues
rte_eth_dev_configure(port_id, 0, 0, &port_conf);

// Start port (enables PHC access)
rte_eth_dev_start(port_id);

// Now timesync API works!
rte_eth_timesync_enable(port_id);
```

**Why this works**:
- Port is **initialized** (PMD driver loaded, hardware accessible)
- **No queues configured** (test app has full control)
- **PHC accessible** (timesync API operational)
- Secondary process can **configure own queues** later

**Test app then does**:
```c
// Attach as secondary
rte_eal_init(argc, argv);

// Configure YOUR queues
rte_eth_rx_queue_setup(port_id, 0, 1024, ...);
rte_eth_tx_queue_setup(port_id, 0, 1024, ...);

// Do packet processing with synchronized clock
```

---

## Testing Scenarios

### Scenario 1: Latency Testing with Kernel + DPDK Devices

**Hardware**:
- 2× Intel i40e NICs (kernel driver) → `/dev/ptp0`, `/dev/ptp1`
- 2× Mellanox mlx5 NICs (vfio-pci) → DPDK port 0, port 1

**Setup**:
```bash
# ptpsyncd syncs ALL clocks
sudo systemctl start ptpsyncd

# All 4 clocks now synchronized ✅
```

**Test app**:
```c
// Use DPDK ports (already synced)
--proc-type=secondary --file-prefix=vfio-primary -a 0000:21:00.0 -a 0000:21:00.1

// Hardware timestamps automatically use synchronized PHC
```

### Scenario 2: Comparing DPDK vs Kernel vs RDMA

**Goal**: Measure latency differences between frameworks with **identical clock source**.

**Setup**:
```bash
# Sync reference clock
sudo systemctl start ptpsyncd

# Test 1: DPDK path (secondary process)
./test_dpdk --proc-type=secondary --file-prefix=vfio-primary

# Test 2: Kernel path (uses /dev/ptp0)
./test_kernel

# Test 3: RDMA path (uses same PHC)
./test_rdma
```

**Guarantee**: All tests use **same synchronized PHC** → apples-to-apples comparison.

---

## Failure Modes and Troubleshooting

### Problem: "Cannot open /dev/vfio/XX: Device or resource busy"

**Cause**: Another process already has VFIO device open (usually ptpsyncd daemon).

**Solution**:
```bash
# Stop daemon to release devices
sudo systemctl stop ptpsyncd

# Run standalone test
./your_test_app --proc-type=primary  # Now works

# Or run as secondary (daemon keeps running)
./your_test_app --proc-type=secondary --file-prefix=vfio-primary
```

### Problem: "Failed to enable timesync: -95 (EOPNOTSUPP)"

**Cause**: Port not started before calling `rte_eth_timesync_enable()`.

**Solution**: Ensure port is configured and started first (ptpsyncd does this automatically).

### Problem: "Only allocated X of Y hugepages"

**Cause**: Insufficient free memory on system.

**Solution**:
```bash
# Check available memory
free -h

# Reduce hugepage request in config
# /etc/ptpsyncd/config.toml
[dpdk]
hugepages_2mb = 128  # Try smaller value
```

### Problem: Test app can't attach as secondary

**Cause**: File prefix mismatch.

**Solution**:
```c
// MUST match ptpsyncd's prefix:
"--file-prefix=vfio-primary"  // ← Exact match required
```

---

## Design Trade-offs

### What We Gained

✅ **Hardware agnostic**: Works with any DPDK PMD (i40e, mlx5, ice, bnxt, etc.)
✅ **No interference**: Test app has full control of packet processing
✅ **Standard APIs**: Uses well-tested DPDK timesync functions
✅ **Maintainable**: DPDK updates benefit us automatically
✅ **Flexible**: Test app can start/stop independently
✅ **Accurate**: Sub-microsecond clock synchronization

### What We Traded

⚠️ **Primary process required**: ptpsyncd must run for secondary apps
⚠️ **Hugepage setup**: System-level configuration needed
⚠️ **DPDK dependency**: Test apps must use DPDK (but that's the goal)
⚠️ **File prefix coordination**: Must match `vfio-primary` exactly

### Alternative for Standalone Testing

If you need to run tests **without** ptpsyncd:

```bash
# Option 1: Use kernel drivers instead of VFIO
sudo driverctl set-override 0000:21:00.0 i40e  # Bind back to kernel
# Now /dev/ptp* available, use kernel path

# Option 2: Run as primary (no sync, but works)
./your_test --proc-type=primary  # You manage everything
```

---

## DPDK Timesync API Limitations

### Clock Adjustment Methods

DPDK provides two methods for adjusting PTP hardware clocks:

1. **`rte_eth_timesync_adjust_time(port_id, delta_ns)`** - Phase adjustment
   - ✅ **Widely supported** by most PMDs (i40e, mlx5, ice, ixgbe, etc.)
   - Adjusts clock by adding/subtracting a fixed offset
   - Used for correcting phase errors
   - This is what DPDK's ptpclient example uses

2. **`rte_eth_timesync_adjust_freq(port_id, ppb)`** - Frequency adjustment
   - ⚠️ **Experimental** API (marked `__rte_experimental` in DPDK 24.11)
   - ❌ **Not supported** by Intel i40e PMD (returns -95 EOPNOTSUPP)
   - ❌ **Not supported** by many other PMDs
   - Only available in newer DPDK versions (24.11+)
   - Adjusts clock frequency to correct for drift

### Impact on Clock Synchronization

**For ptpsyncd**:
- Kernel backends: Use full PI controller with `adjust_freq` for frequency correction
- DPDK backends: Use **phase-only corrections** with `adjust_time`
- This matches DPDK's own ptpclient example implementation

**Trade-offs**:
- ✅ Works with all DPDK-supported NICs
- ⚠️ Phase-only correction means more frequent adjustments needed
- ⚠️ Cannot correct for clock drift over long periods
- ✅ Still achieves sub-microsecond synchronization for short-term testing

### Clock Initialization

DPDK PTP clocks **start at zero** and must be initialized:

```rust
// After enabling timesync, initialize clock
let current_time = SystemTime::now()
    .duration_since(UNIX_EPOCH)?
    .as_nanos() as i64;

rte_eth_timesync_write_time(port_id, current_time)?;
```

This is handled automatically by ptpsyncd during backend initialization.

## Future Enhancements

### Potential Improvements

1. **Dynamic hugepage adjustment**: Detect test app memory needs
2. **Multiple primary support**: Different file-prefix per test
3. **Clock source selection**: Sync to external PTP grandmaster vs local
4. **Per-port sync control**: Enable/disable sync on specific devices
5. **Frequency adjustment fallback**: Detect adjust_freq support and use when available

### Not Planned (By Design)

- ❌ **Per-process hugepages**: Linux limitation, not fixable
- ❌ **Running as secondary**: Architectural constraint (need device init)
- ❌ **No-hugepage mode**: DPDK requires hugepages for DMA
- ❌ **Frequency correction for all PMDs**: Hardware/driver limitation

---

## Quick Reference

### ptpsyncd Configuration

```toml
[dpdk]
hugepages_2mb = 256  # System-wide hugepage allocation
```

### Test Application Integration

```c
// REQUIRED EAL arguments
char *argv[] = {
    "my_test",
    "--proc-type=secondary",       // Attach to ptpsyncd
    "--file-prefix=vfio-primary",  // MUST match exactly
    // Your other args...
};
```

### System Commands

```bash
# Check hugepage status
cat /sys/kernel/mm/hugepages/hugepages-2048kB/nr_hugepages

# Check allocated hugepages
cat /sys/kernel/mm/hugepages/hugepages-2048kB/free_hugepages

# View DPDK shared memory
ls -lh /dev/hugepages/

# Stop ptpsyncd (releases VFIO devices)
sudo systemctl stop ptpsyncd

# Check which process owns VFIO device
sudo lsof | grep vfio
```

---

## Conclusion

This architecture provides a robust, maintainable foundation for high-precision timestamp synchronization across heterogeneous network testing setups. By leveraging DPDK's multi-process support, we achieve hardware-agnostic PTP synchronization without interfering with test application packet processing.

The primary/secondary model naturally fits the use case: ptpsyncd maintains clock synchronization in the background while test applications focus solely on their performance measurements, confident that all timestamps reference a common, synchronized time base.
