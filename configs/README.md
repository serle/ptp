# Configuration Files

## ptpsyncd.toml

Updated configuration file for the new vfiod/ptpsyncd architecture.

### Key Changes from Previous Version

**Old Architecture (deprecated):**
- ptpsyncd was DPDK primary process
- ptpsyncd managed hugepages directly
- ptpsyncd initialized and configured DPDK ports

**New Architecture (current):**
- vfiod is DPDK primary process
- ptpsyncd is DPDK secondary process
- vfiod manages hugepages, EAL init, and port configuration
- ptpsyncd queries vfiod for available DPDK clock handles

### Installation

To replace your existing configuration:

```bash
sudo cp configs/ptpsyncd.toml /etc/ptpsyncd/config.toml
sudo systemctl restart ptpsyncd
```

### Key Configuration Sections

#### [backend]
- `preferred = "auto"` - Try DPDK first, fall back to kernel backend
- Set to `"kernel"` to only use kernel backend (/dev/ptp* devices)
- Set to `"dpdk"` to only use DPDK backend (requires vfiod)

#### [dpdk]
- `vfiod_socket` - Path to vfiod daemon socket for querying clocks
- `vfiod_notify_socket` - Path to vfiod notification socket for real-time updates
- No hugepage configuration needed (managed by vfiod)

#### [sync]
- `method = "local"` - Sync all devices to CLOCK_REALTIME
- `method = "network"` - Sync all devices to a network-synced master device

### Requirements

For DPDK backend to work:
1. vfiod must be running (`systemctl start vfiod`)
2. At least one device must be allocated for DPDK in vfiod
3. ptpsyncd must have proper capabilities (CAP_SYS_TIME, CAP_IPC_LOCK)

The install script automatically creates a systemd service with the correct dependencies and capabilities.
