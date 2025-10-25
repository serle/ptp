# IPC Stateless Pattern for System Daemons

## Overview

This document describes the IPC stateless pattern used by `ptpsyncd` and how it should be applied to other system daemons like `vfiod`. This pattern ensures clean separation of concerns, enables remote monitoring, and facilitates integration with systemd.

## Core Principles

### 1. Daemon Owns All State

**The daemon is the single source of truth**:
- All device state, configuration, and runtime data lives in the daemon
- Persistent state is stored in configuration files
- Runtime state is maintained in memory by the daemon process
- No external tools maintain their own state

### 2. CLI Tools Are Stateless Clients

**CLI tools (`ptpctl`, `vfioctl`) never:**
- Maintain any state between invocations
- Directly access hardware or system resources
- Cache information from previous runs
- Perform operations independently

**CLI tools always:**
- Connect to daemon via IPC
- Query current state from daemon
- Send commands to daemon
- Display results and exit

### 3. IPC Protocol

**Transport**: Unix domain socket
- Path: `/var/run/<daemon-name>.sock` (e.g., `/var/run/ptpsyncd.sock`)
- Permissions: 0666 (user-accessible for monitoring)
- Length-prefixed JSON messages

**Pattern**:
```rust
// Request
enum IpcRequest {
    List,          // Get current state
    Status,        // Get runtime metrics
    Version,       // Get daemon info
    ReloadConfig,  // Trigger actions
    // ... daemon-specific requests
}

// Response
enum IpcResponse {
    List(Vec<Item>),
    Status(DaemonStatus),
    ConfigReloaded,
    Error { message: String },
    // ... matching responses
}
```

## Implementation Example: ptpsyncd

### Daemon Architecture

```
┌─────────────────────────────────────────────────────────────┐
│                      ptpsyncd Daemon                         │
├─────────────────────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ Configuration (/etc/ptpsyncd/config.toml)               │ │
│ └─────────────────────────────────────────────────────────┘ │
│                                                              │
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ Sync Coordinator (State Manager)                        │ │
│ │  ├─ Device 1: KernelBackend + Servo + Metrics          │ │
│ │  ├─ Device 2: DpdkBackend + Servo + Metrics            │ │
│ │  └─ Master Clock Reference                             │ │
│ └─────────────────────────────────────────────────────────┘ │
│                                                              │
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ IPC Server (/var/run/ptpsyncd.sock)                     │ │
│ │  ├─ handle_list()    → Query coordinator state         │ │
│ │  ├─ handle_status()  → Query runtime metrics           │ │
│ │  └─ handle_reload()  → Trigger config reload           │ │
│ └─────────────────────────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────┘
                          ↑
                          │ IPC (stateless queries)
                          │
                    ┌─────┴──────┐
                    │   ptpctl   │
                    └────────────┘
```

### ptpctl Implementation

```rust
// GOOD: Stateless client
fn cmd_list() -> Result<()> {
    let mut client = IpcClient::connect()?;
    let response = client.request(IpcRequest::List)?;

    match response {
        IpcResponse::List(devices) => {
            display_devices(&devices);
        }
        _ => return Err("Unexpected response"),
    }

    Ok(())
}

// BAD: Don't do this
fn cmd_list_bad() -> Result<()> {
    // ✗ Never discover devices directly
    let devices = discover_devices()?;

    // ✗ Never maintain state between runs
    save_to_cache(&devices)?;

    Ok(())
}
```

## Application to vfiod

### Proposed vfiod Architecture

`vfiod` manages VFIO device bindings at boot. It should follow the same pattern:

```
┌─────────────────────────────────────────────────────────────┐
│                       vfiod Daemon                           │
├─────────────────────────────────────────────────────────────┤
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ Configuration (/etc/vfiod/config.toml)                  │ │
│ │   devices_to_bind = ["0000:21:00.0", "0000:21:00.1"]   │ │
│ └─────────────────────────────────────────────────────────┘ │
│                                                              │
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ Binding Manager (State Manager)                         │ │
│ │  ├─ Device 0000:21:00.0: bound to vfio-pci             │ │
│ │  ├─ Device 0000:21:00.1: bound to vfio-pci             │ │
│ │  └─ IOMMU group information                            │ │
│ └─────────────────────────────────────────────────────────┘ │
│                                                              │
│ ┌─────────────────────────────────────────────────────────┐ │
│ │ IPC Server (/var/run/vfiod.sock)                        │ │
│ │  ├─ handle_list()    → List bound devices              │ │
│ │  ├─ handle_status()  → Show binding status             │ │
│ │  ├─ handle_bind()    → Bind device to vfio-pci         │ │
│ │  └─ handle_unbind()  → Unbind device                   │ │
│ └─────────────────────────────────────────────────────────┘ │
└─────────────────────────────────────────────────────────────┘
                          ↑
                          │ IPC (stateless queries)
                          │
                    ┌─────┴──────┐
                    │  vfioctl   │
                    └────────────┘
```

### vfioctl Commands (Stateless)

```bash
# ✓ GOOD: Query daemon state
vfioctl list                    # → IpcRequest::List
vfioctl status 0000:21:00.0     # → IpcRequest::Status { pci_addr }
vfioctl bind 0000:21:00.0       # → IpcRequest::Bind { pci_addr }
vfioctl reload                  # → IpcRequest::ReloadConfig

# ✗ BAD: Don't implement these
vfioctl list --scan-pci         # ✗ Never scan directly
vfioctl list --cached           # ✗ Never maintain cache
```

### vfiod IPC Protocol

```rust
// libvfio/src/ipc.rs
#[derive(Serialize, Deserialize)]
pub enum IpcRequest {
    /// List all VFIO-bound devices
    List,

    /// Get status of specific device
    Status { pci_addr: String },

    /// Bind device to vfio-pci
    Bind { pci_addr: String },

    /// Unbind device from vfio-pci
    Unbind { pci_addr: String },

    /// Reload configuration
    ReloadConfig,

    /// Health check
    Ping,
}

#[derive(Serialize, Deserialize)]
pub enum IpcResponse {
    /// List of bound devices
    List(Vec<VfioDevice>),

    /// Device status
    Status(DeviceStatus),

    /// Device bound successfully
    DeviceBound { pci_addr: String },

    /// Device unbound successfully
    DeviceUnbound { pci_addr: String },

    /// Config reloaded
    ConfigReloaded,

    /// Pong
    Pong,

    /// Error
    Error { message: String },
}
```

## Integration with ptpsyncd

### Boot Sequence

```
1. vfiod.service starts
   ├─ Reads /etc/vfiod/config.toml
   ├─ Binds devices to vfio-pci
   ├─ Starts IPC server
   └─ Notifies systemd: Ready

2. ptpsyncd.service starts (After=vfiod.service)
   ├─ Reads /etc/ptpsyncd/config.toml
   ├─ Initializes DPDK with hugepages
   ├─ Discovers devices (kernel + VFIO)
   ├─ Creates sync coordinator
   ├─ Starts sync tasks
   ├─ Starts IPC server
   └─ Notifies systemd: Ready
```

### Device Rebinding Scenario

```
User: vfioctl unbind 0000:21:00.0
  ↓
vfiod: Unbinds device, returns to kernel driver
  ↓
ptpsyncd: Automatically rediscovers (now shows as kernel device)
  ↓
User: vfioctl bind 0000:21:00.0
  ↓
vfiod: Binds device to vfio-pci
  ↓
ptpsyncd: Rediscovers (now shows as DPDK device)
```

## Benefits of This Pattern

### 1. Clean Separation
- Daemon owns hardware/state management
- CLI tools are simple query interfaces
- Clear responsibility boundaries

### 2. Remote Monitoring
```bash
# Can query daemon from scripts, monitoring tools, etc.
ssh server1 "ptpctl status | grep offset"
```

### 3. Systemd Integration
```bash
# Daemon can be restarted without losing CLI functionality
systemctl restart ptpsyncd

# CLI queries work immediately after daemon restart
ptpctl status
```

### 4. Testing
```bash
# Start daemon
sudo systemctl start ptpsyncd

# Test from another terminal (no state conflicts)
ptpctl list
ptpctl status
```

### 5. Security
- Daemon runs as root (requires hardware access)
- CLI runs as user (only needs socket access)
- IPC socket can have restricted permissions if needed

## Anti-Patterns to Avoid

### ✗ Dual-Mode Tools
```bash
# DON'T: Tools that work with or without daemon
ptpctl list              # Queries daemon
ptpctl list --direct     # ✗ Direct hardware access
```

### ✗ Caching in CLI
```bash
# DON'T: CLI maintaining its own state
ptpctl list > /tmp/cache
ptpctl status            # ✗ Reads from cache instead of daemon
```

### ✗ Direct Hardware Access
```rust
// DON'T: CLI accessing hardware directly
fn cmd_list() -> Result<()> {
    let devices = discover_devices()?;  // ✗ Never do this
    // ...
}
```

### ✗ Configuration in CLI
```bash
# DON'T: CLI reading config files
ptpctl --config /etc/ptpsyncd/config.toml status  # ✗ Daemon owns config
```

## Checklist for New Daemons

When implementing a new daemon following this pattern:

- [ ] Daemon owns all state (no shared state files)
- [ ] Unix domain socket IPC at `/var/run/<name>.sock`
- [ ] JSON-based request/response protocol
- [ ] CLI is stateless (no caching, no direct hardware access)
- [ ] Systemd integration (sd-notify, signal handling)
- [ ] Clear error messages when daemon is not running
- [ ] IPC socket has appropriate permissions
- [ ] Documentation of IPC protocol
- [ ] Example integration with other daemons

## Reference Implementation

See `ptpsyncd` for complete reference implementation:
- `ptpsyncd/src/ipc/` - IPC server
- `libptp/src/ipc_client.rs` - IPC client
- `ptpsyncd/src/bin/ptpctl.rs` - Stateless CLI
- `ptpsyncd/src/sync/coordinator.rs` - State manager

## Conclusion

This pattern provides:
- **Simplicity**: Clear separation between daemon and tools
- **Reliability**: Single source of truth (the daemon)
- **Flexibility**: Easy to add new CLI commands
- **Integration**: Works well with systemd, monitoring, automation

Any system daemon managing hardware or state should follow this pattern for consistency and maintainability.
