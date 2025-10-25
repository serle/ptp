# Network PTP Mode Deployment Guide

## Overview

Network PTP mode allows `ptpsyncd` to act as a complete replacement for the standard Linux PTP stack (`ptp4l` + `phc2sys`). In this mode, one PTP device acts as the reference that is synced to a network PTP grandmaster, and all other devices are synchronized to it.

## Architecture

### Standard Linux PTP Stack
```
Network Grandmaster
       ↓
    ptp4l (on one interface)
       ↓
   /dev/ptp0 (synced to network)
       ↓
    phc2sys (syncs other devices)
       ↓
   /dev/ptp1, /dev/ptp2, ... (slave devices)
```

### ptpsyncd Network Mode
```
Network Grandmaster
       ↓
   /dev/ptp0 (master device - synced by ptp4l or hardware)
       ↓
    ptpsyncd (network mode)
       ├─ Reads time from /dev/ptp0
       └─ Syncs all other devices to it
           ├─ /dev/ptp1 → synced to ptp0
           ├─ /dev/ptp2 → synced to ptp0
           └─ ...
```

## Deployment Scenarios

### Scenario 1: Software PTP (ptp4l) + ptpsyncd

**Best for**: Traditional PTP deployments with ptp4l managing the grandmaster sync.

**Setup**:
1. Run `ptp4l` on one interface (the one connected to PTP network)
2. Configure `ptpsyncd` to use that interface's PHC as master
3. All other devices sync to the master PHC

**Example**:
```bash
# Start ptp4l on enp1s0f0 (interface connected to PTP network)
sudo ptp4l -i enp1s0f0 -s -m

# Configure ptpsyncd for network mode
sudo vim /etc/ptpsyncd/config.toml
```

```toml
[sync]
method = "network"
network_master_device = "/dev/ptp0"  # PHC for enp1s0f0
interval_ms = 1000

[servo]
kp = 0.7
ki = 0.3
```

```bash
# Start ptpsyncd
sudo systemctl start ptpsyncd

# Verify
ptpctl status
```

**Result**:
- `ptp4l` maintains `/dev/ptp0` synced to network grandmaster
- `ptpsyncd` syncs all other PHCs to `/dev/ptp0`

---

### Scenario 2: Hardware PTP + ptpsyncd

**Best for**: NICs with built-in PTP support that sync to network automatically (e.g., Intel E810, some Mellanox cards).

**Setup**:
1. Configure hardware PTP on one NIC (via vendor tools or driver params)
2. Configure `ptpsyncd` to use that NIC's PHC as master
3. All other devices sync to the master PHC

**Example with Intel E810**:
```bash
# Intel E810 can sync to network PTP automatically via firmware
# Verify which PHC is being synced by hardware
ethtool -T enp1s0f0

# Configure ptpsyncd
sudo vim /etc/ptpsyncd/config.toml
```

```toml
[sync]
method = "network"
network_master_device = "/dev/ptp0"  # Hardware-synced PHC
interval_ms = 1000
```

**Result**:
- NIC hardware maintains `/dev/ptp0` synced to network
- `ptpsyncd` syncs all other PHCs to `/dev/ptp0`

---

### Scenario 3: Multi-NIC Testing Environment

**Best for**: Testing scenarios where you want consistent time across multiple NICs.

**Setup**:
1. Designate one NIC as "reference" (synced to network or local CLOCK_REALTIME)
2. Sync all test NICs to the reference
3. Run latency/performance tests with synchronized timestamps

**Example**:
```toml
[sync]
method = "network"
network_master_device = "/dev/ptp0"  # Reference device
interval_ms = 1000

[discovery]
auto_discover = true
# Optionally exclude devices not used in testing
exclude = ["ptp5"]
```

**Benefits**:
- All test NICs have synchronized hardware timestamps
- Fair comparison between DPDK, kernel, RDMA stacks
- Nanosecond-level accuracy across devices

---

## Configuration

### Full Network Mode Configuration

```toml
# /etc/ptpsyncd/config.toml

[sync]
# Network mode: sync all devices to a master PHC
method = "network"

# Master device: the PHC that is synced to network grandmaster
# This device will NOT be adjusted by ptpsyncd
network_master_device = "/dev/ptp0"

# Sync interval in milliseconds
interval_ms = 1000

# Sync threshold in nanoseconds
sync_threshold_ns = 100

[servo]
# PI controller gains (tune based on oscillator quality)
kp = 0.7  # Proportional gain
ki = 0.3  # Integral gain

# Maximum frequency adjustment (500 ppm is typical)
max_freq_adj = 500_000

# Maximum phase step (100 ms)
max_phase_adj = 100_000_000

[discovery]
# Auto-discover all PTP devices
auto_discover = true

# Optionally exclude specific devices
# exclude = ["ptp5", "ptp6"]

[backend]
# Backend preference
preferred = "auto"  # kernel, dpdk, or auto

[dpdk]
# Hugepages for DPDK devices
hugepages_2mb = 256

[logging]
level = "info"
```

### Network Mode vs Local Mode

| Feature | Local Mode | Network Mode |
|---------|-----------|--------------|
| Master clock | CLOCK_REALTIME | Specified PTP device |
| Use case | Sync all devices to system time | Sync all devices to network-synced PHC |
| Requires ptp4l | No | Optional (depends on how master is synced) |
| Network accuracy | No network sync | Network grandmaster accuracy |
| Device count | All devices synced | N-1 devices synced (master excluded) |

---

## Systemd Integration

### Running with ptp4l

If using ptp4l for network sync:

```ini
# /etc/systemd/system/ptp4l.service (if not already exists)
[Unit]
Description=Precision Time Protocol (PTP) service
After=network.target

[Service]
Type=simple
ExecStart=/usr/sbin/ptp4l -i enp1s0f0 -s -m
Restart=on-failure

[Install]
WantedBy=multi-user.target
```

```ini
# /etc/systemd/system/ptpsyncd.service (already installed)
[Unit]
Description=PTP Clock Synchronization Daemon
After=network.target
After=ptp4l.service  # Start after ptp4l

[Service]
Type=notify
ExecStart=/usr/local/bin/ptpsyncd
# ... (rest of service config)
```

**Boot sequence**:
```
1. ptp4l.service starts → syncs /dev/ptp0 to network
2. ptpsyncd.service starts → syncs all other devices to /dev/ptp0
```

---

## Monitoring

### Check Master Device Sync

```bash
# If using ptp4l, check its sync status
sudo pmc -u -b 0 'GET TIME_STATUS_NP'

# Check master device time
sudo phc_ctl /dev/ptp0 get

# Check system time vs master device
sudo phc_ctl /dev/ptp0 cmp
```

### Check Slave Devices Sync

```bash
# ptpsyncd status (shows all device sync status)
ptpctl status

# Expected output:
# /dev/ptp0 - Kernel
#   Syncing: ✗  (master device, not synced by ptpsyncd)
#
# /dev/ptp1 - Kernel
#   Syncing: ✓  |  Offset: +5ns  |  Freq: -120ppb
#
# /dev/ptp2 - Kernel
#   Syncing: ✓  |  Offset: -3ns  |  Freq: +85ppb
```

### Check Logs

```bash
# View ptpsyncd logs
journalctl -u ptpsyncd -f

# Look for:
# - "Network mode: using /dev/ptp0 as master device"
# - "Skipping master device (network mode): /dev/ptp0"
# - Sync status for each slave device
```

---

## Troubleshooting

### Master Device Not Being Synced

**Symptom**: Master device shows large offset from network grandmaster.

**Possible causes**:
1. ptp4l not running or not synced
2. Hardware PTP not configured
3. Network connectivity issues

**Debug**:
```bash
# Check ptp4l status
systemctl status ptp4l
journalctl -u ptp4l -n 50

# Check if interface is receiving PTP packets
sudo tcpdump -i enp1s0f0 ether proto 0x88f7

# Manually check master device
sudo phc_ctl /dev/ptp0 get
```

### Slave Devices Not Syncing

**Symptom**: ptpctl status shows large offsets that don't decrease.

**Possible causes**:
1. Master device path incorrect in config
2. Master device not readable
3. Servo gains need tuning

**Debug**:
```bash
# Verify master device exists and is readable
ls -l /dev/ptp0
sudo phc_ctl /dev/ptp0 get

# Check ptpsyncd logs for errors
journalctl -u ptpsyncd | grep -i error

# Try increasing servo gains (in config)
kp = 1.0
ki = 0.5
```

### Master Device Being Synced by ptpsyncd

**Symptom**: Logs show master device being added to sync.

**Cause**: Configuration error - master device path doesn't match discovered device.

**Fix**:
```bash
# List all discovered devices
ptpctl list

# Ensure network_master_device exactly matches
# Example: if list shows "/dev/ptp0", config must have "/dev/ptp0"
# NOT "ptp0" or "/sys/.../ptp0"
```

---

## Performance Expectations

### Sync Accuracy

With proper configuration:
- **Kernel devices**: < 100ns offset typical
- **DPDK devices** (phase-only): < 1µs offset typical
- **Convergence time**: 10-30 seconds to < 100ns
- **Long-term stability**: Depends on oscillator quality

### Network Grandmaster Accuracy

Overall accuracy depends on master device sync:
- **ptp4l software PTP**: 100ns - 1µs typical
- **Hardware PTP (E810)**: < 100ns typical
- **IEEE 1588 BC/OC**: < 100ns typical

### Multi-Hop Accuracy

```
Network GM → ptp4l/HW PTP → ptpsyncd → Slave devices
  <100ns        <100ns           <100ns

Total accuracy: < 300ns end-to-end (typical)
```

---

## Best Practices

### 1. Master Device Selection

Choose a device:
- ✓ Directly connected to PTP network
- ✓ Has lowest network latency to grandmaster
- ✓ High-quality oscillator
- ✓ Supports hardware timestamping

### 2. Servo Tuning

For stable oscillators:
```toml
kp = 0.7  # Lower values = slower, more stable
ki = 0.3  # Lower values = less sensitive to drift
```

For poor oscillators:
```toml
kp = 1.0  # Higher values = faster convergence
ki = 0.5  # Higher values = compensate for drift
```

### 3. Monitoring

Set up continuous monitoring:
```bash
# cron job to log sync status
*/5 * * * * /usr/local/bin/ptpctl status >> /var/log/ptp-sync.log
```

### 4. Failover

For critical deployments, configure multiple potential master devices:
```bash
# In config comments, document backup masters
# network_master_device = "/dev/ptp0"  # Primary
# network_master_device = "/dev/ptp1"  # Backup (manual switch)
```

---

## Migration from ptp4l + phc2sys

### Current Setup
```bash
# Old setup using phc2sys
ptp4l -i enp1s0f0 -s
phc2sys -s /dev/ptp0 -c /dev/ptp1 -c /dev/ptp2
```

### New Setup
```bash
# 1. Keep ptp4l (or use hardware PTP)
ptp4l -i enp1s0f0 -s

# 2. Stop phc2sys
sudo systemctl stop phc2sys
sudo systemctl disable phc2sys

# 3. Configure ptpsyncd
sudo vim /etc/ptpsyncd/config.toml
# Set method = "network"
# Set network_master_device = "/dev/ptp0"

# 4. Start ptpsyncd
sudo systemctl start ptpsyncd

# 5. Verify
ptpctl status
```

### Benefits Over phc2sys

- ✓ Supports both kernel and DPDK devices
- ✓ Runtime capability detection
- ✓ Better error handling and resilience
- ✓ IPC monitoring interface
- ✓ Per-device metrics and status
- ✓ Automatic servo selection (PI vs phase-only)
- ✓ Configuration-driven hugepages for DPDK

---

## Complete Replacement Guide

ptpsyncd can completely replace the Linux PTP stack:

| Component | Traditional | ptpsyncd Network Mode |
|-----------|-------------|----------------------|
| Network sync | ptp4l | ptp4l OR hardware PTP |
| PHC sync | phc2sys | ptpsyncd |
| Configuration | /etc/ptp4l.conf + phc2sys args | /etc/ptpsyncd/config.toml |
| Monitoring | pmc, phc_ctl | ptpctl |
| Systemd | ptp4l.service, phc2sys.service | ptp4l.service, ptpsyncd.service |
| DPDK support | No | Yes |

---

## Summary

Network mode makes ptpsyncd a drop-in replacement for `phc2sys` with additional benefits:

✓ Unified management of kernel and DPDK devices
✓ Runtime capability detection
✓ IPC-based monitoring
✓ Better resilience and error handling
✓ Configuration-driven deployment
✓ Compatible with standard PTP tools (ptp4l, pmc)

For most deployments:
1. Keep `ptp4l` managing network sync to one device
2. Replace `phc2sys` with `ptpsyncd` in network mode
3. Enjoy improved monitoring and DPDK support
