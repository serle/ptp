# ptpsyncd Project Roadmap

## Current Status

### ✅ Completed (Phase 1: Foundation)

1. **Core Infrastructure**
   - [x] libptp shared library (types, error handling, IPC protocol)
   - [x] Discovery module (kernel and DPDK device detection)
   - [x] Backend trait with capability detection
   - [x] Kernel backend (full POSIX clock support)
   - [x] DPDK backend (runtime capability detection, phase-only for i40e)

2. **DPDK Integration**
   - [x] FFI bindings to DPDK timesync API
   - [x] EAL initialization (primary process, hugepages)
   - [x] Minimal port initialization (1 RX/TX queue, small mempool)
   - [x] Clock auto-initialization (DPDK clocks start at 0)
   - [x] Multi-process architecture (primary/secondary design)

3. **Documentation**
   - [x] Network driver models guide (kernel/VFIO/bifurcated)
   - [x] DPDK architecture and design decisions
   - [x] Capability-based backend interface

4. **Tooling**
   - [x] ptpctl CLI tool with `list` command
   - [x] test_backend for device validation
   - [x] Installation script with systemd integration

---

## 🚧 Remaining Work (Phases 2-4)

### Phase 2: Core Daemon Functionality

#### 2.1 Configuration Management
**Priority: High** | **Estimated: 4-6 hours**

- [ ] **Configuration file parser**
  - Load `/etc/ptpsyncd/config.toml`
  - Validate configuration schema
  - Provide defaults for missing values
  - Hot-reload support (watch for file changes)

- [ ] **Configuration schema**
  ```toml
  [sync]
  method = "local"           # local | network
  interval_ms = 1000         # Sync loop interval
  sync_threshold_ns = 100    # Accuracy target

  [servo]
  kp = 0.7                   # Proportional gain
  ki = 0.3                   # Integral gain

  [discovery]
  auto_discover = true
  exclude = []               # Devices to skip

  [backend]
  preferred = "kernel"       # kernel | dpdk | auto

  [dpdk]
  hugepages_2mb = 256

  [logging]
  level = "info"             # trace | debug | info | warn | error
  ```

- [ ] **Device selection logic**
  - Auto-discovery vs manual device list
  - Exclude patterns (by device name, driver, PCI address)
  - Backend preference (kernel vs DPDK)

**Deliverables:**
- `ptpsyncd/src/config.rs` - Configuration module
- Updated `/etc/ptpsyncd/config.toml` template
- Configuration validation tests

---

#### 2.2 Servo Module (Clock Control Algorithm)
**Priority: High** | **Estimated: 8-10 hours**

- [ ] **PI Servo Controller**
  - Proportional-Integral algorithm
  - Separate implementations for freq-capable vs phase-only backends
  - State tracking (integral term accumulation)
  - Anti-windup protection

- [ ] **Frequency adjustment path** (for kernel backends)
  ```rust
  // Full PI controller
  error = master_time - slave_time
  integral += error * dt
  freq_ppb = kp * error + ki * integral
  backend.adjust_freq(freq_ppb)?
  ```

- [ ] **Phase adjustment path** (for DPDK backends)
  ```rust
  // Phase-only corrections (no integral term)
  error = master_time - slave_time
  if abs(error) > threshold {
      backend.adjust_time(error)?
  }
  ```

- [ ] **Servo state machine**
  - UNLOCKED → LOCKED transition
  - Drift detection
  - Error bounds checking
  - Reset on large step changes

- [ ] **Metrics tracking**
  - Offset from master (current error)
  - Frequency drift (ppb)
  - Lock status
  - Time since last sync

**Deliverables:**
- `ptpsyncd/src/servo.rs` - PI controller implementation
- `ptpsyncd/src/servo/mod.rs` - Servo trait
- `ptpsyncd/src/servo/pi.rs` - PI implementation
- `ptpsyncd/src/servo/phase_only.rs` - Phase-only implementation
- Unit tests for servo algorithms

---

#### 2.3 Sync Coordinator (Multi-Device Management)
**Priority: High** | **Estimated: 10-12 hours**

- [ ] **Per-device sync tasks**
  - Async task per PTP device
  - Independent sync loops
  - Backend-specific servo selection
  - Error handling and recovery

- [ ] **Master clock selection**
  - CLOCK_REALTIME as reference (for "local" mode)
  - Future: PTP network master (for "network" mode)
  - Clock quality metrics

- [ ] **Sync coordinator**
  ```rust
  struct SyncCoordinator {
      devices: Vec<DeviceSync>,
      config: Config,
      master_clock: MasterClock,
  }

  struct DeviceSync {
      backend: Box<dyn PtpBackend>,
      servo: Box<dyn Servo>,
      task: JoinHandle<()>,
      metrics: Arc<Mutex<SyncMetrics>>,
  }
  ```

- [ ] **Sync loop implementation**
  - Read master time
  - Read slave time
  - Calculate error
  - Feed to servo
  - Apply correction
  - Sleep until next interval

- [ ] **Device lifecycle management**
  - Start sync task
  - Stop sync task
  - Restart on error
  - Resource cleanup

- [ ] **Health monitoring**
  - Detect stuck clocks
  - Detect excessive drift
  - Automatic recovery attempts
  - Logging of sync events

**Deliverables:**
- `ptpsyncd/src/sync/mod.rs` - Sync coordinator
- `ptpsyncd/src/sync/device.rs` - Per-device sync logic
- `ptpsyncd/src/sync/master.rs` - Master clock abstraction
- Integration tests for multi-device scenarios

---

### Phase 3: IPC and Control Interface

#### 3.1 IPC Protocol Definition
**Priority: Medium** | **Estimated: 4-6 hours**

- [ ] **Message protocol**
  ```rust
  enum Request {
      ListDevices,
      GetStatus { device: Option<String> },
      GetMetrics { device: String },
      SetConfig { config: Config },
      ReloadConfig,
      Shutdown,
  }

  enum Response {
      DeviceList(Vec<DeviceInfo>),
      Status(DaemonStatus),
      Metrics(SyncMetrics),
      Ok,
      Error(String),
  }

  struct DeviceInfo {
      path: String,
      backend: String,
      driver: String,
      status: DeviceStatus,
      capabilities: BackendCapabilities,
  }

  struct SyncMetrics {
      offset_ns: i64,
      freq_ppb: Option<i64>,
      lock_status: LockStatus,
      time_since_sync_ms: u64,
  }
  ```

- [ ] **Transport layer**
  - Unix domain socket: `/var/run/ptpsyncd.sock`
  - JSON-based serialization (human-readable for debugging)
  - Request/response pattern
  - Timeout handling

**Deliverables:**
- `libptp/src/ipc.rs` - IPC protocol definitions
- Protocol documentation

---

#### 3.2 ptpsyncd IPC Server
**Priority: Medium** | **Estimated: 6-8 hours**

- [ ] **Server implementation**
  - Listen on Unix domain socket
  - Accept client connections
  - Parse requests
  - Route to appropriate handler
  - Send responses

- [ ] **Request handlers**
  - `list_devices()` - Query coordinator for device list
  - `get_status()` - Return daemon status and sync state
  - `get_metrics(device)` - Return sync metrics for specific device
  - `reload_config()` - Reload configuration file
  - `shutdown()` - Graceful shutdown

- [ ] **Security**
  - Socket permissions (root-only by default)
  - Request validation
  - Rate limiting (prevent DoS)

- [ ] **Concurrent client handling**
  - Tokio async runtime
  - Multiple simultaneous clients
  - Per-client timeout

**Deliverables:**
- `ptpsyncd/src/ipc/server.rs` - IPC server
- `ptpsyncd/src/ipc/handlers.rs` - Request handlers
- Integration with main daemon

---

#### 3.3 ptpctl IPC Client
**Priority: Medium** | **Estimated: 4-6 hours**

- [ ] **Client implementation**
  - Connect to `/var/run/ptpsyncd.sock`
  - Send requests
  - Receive and parse responses
  - Pretty-print results

- [ ] **Update `list` command**
  - Query daemon instead of direct discovery
  - Show live sync metrics
  - Display lock status

- [ ] **New `status` command**
  - Overall daemon status
  - Per-device sync state
  - Time since last sync
  - Error counts

- [ ] **New `metrics` command**
  ```bash
  $ ptpctl metrics ptp0
  Device: /dev/ptp0
  Backend: kernel
  Driver: i40e

  Sync Status: LOCKED
  Offset: +12 ns
  Frequency: -234 ppb
  Last sync: 0.5s ago
  ```

- [ ] **New `reload` command**
  ```bash
  $ ptpctl reload
  Reloading configuration...
  ✓ Configuration reloaded successfully
  ```

**Deliverables:**
- Updated `ptpsyncd/src/bin/ptpctl.rs` with IPC client
- New commands: `status`, `metrics`, `reload`
- Error handling for daemon unavailable

---

### Phase 4: Production Readiness

#### 4.1 Systemd Integration
**Priority: Medium** | **Estimated: 2-4 hours**

- [ ] **SD-Notify support**
  - Notify systemd when ready (after device initialization)
  - Watchdog heartbeat (prove daemon is alive)
  - Status updates

- [ ] **Proper signal handling**
  - SIGTERM - Graceful shutdown
  - SIGHUP - Reload configuration
  - SIGINT - Graceful shutdown (for interactive use)

- [ ] **Graceful shutdown**
  - Stop all sync tasks
  - Flush metrics
  - Clean up DPDK resources
  - Close IPC socket

**Deliverables:**
- Updated `ptpsyncd/src/main.rs` with systemd integration
- Signal handler implementation

---

#### 4.2 Logging and Observability
**Priority: Medium** | **Estimated: 3-4 hours**

- [ ] **Structured logging**
  - Use `tracing` crate (already added)
  - Log levels: trace, debug, info, warn, error
  - Contextual information (device, backend, etc.)

- [ ] **Log important events**
  - Device discovery
  - Sync lock acquired/lost
  - Large time steps
  - Configuration changes
  - Errors and recovery

- [ ] **Metrics export** (future enhancement)
  - Prometheus metrics endpoint
  - Time series data for monitoring

**Deliverables:**
- Comprehensive logging throughout codebase
- Log format documentation

---

#### 4.3 Testing and Validation
**Priority: High** | **Estimated: 8-10 hours**

- [ ] **Unit tests**
  - Servo algorithms
  - Configuration parsing
  - Backend capability detection
  - IPC protocol serialization

- [ ] **Integration tests**
  - Multi-device sync
  - Config reload
  - IPC request/response
  - Error recovery

- [ ] **End-to-end tests**
  - Full daemon lifecycle
  - ptpctl commands against running daemon
  - Stress testing (many devices)

- [ ] **Hardware validation**
  - Test on actual hardware with PTP NICs
  - Validate sync accuracy
  - Long-running stability test (24+ hours)

**Deliverables:**
- Test suite in `ptpsyncd/tests/`
- CI/CD configuration (if applicable)
- Validation report

---

#### 4.4 Documentation Completion
**Priority: Medium** | **Estimated: 6-8 hours**

- [ ] **DPDK port initialization guide**
  - What we initialize (ports, queues, mempools)
  - Resource requirements
  - Why minimal configuration
  - Reference: `docs/dpdk-port-init.md`

- [ ] **Secondary application integration**
  - How to run DPDK apps as secondary
  - Required EAL arguments
  - Queue configuration guidelines
  - Resource cleanup requirements
  - Reference: `docs/secondary-app-integration.md`

- [ ] **User guide**
  - Installation instructions
  - Configuration guide
  - Common use cases
  - Troubleshooting
  - Reference: `docs/user-guide.md`

- [ ] **API documentation**
  - Backend trait
  - Configuration options
  - IPC protocol
  - Reference: Rust docs (`cargo doc`)

- [ ] **Architecture overview**
  - Component diagram
  - Data flow
  - Design decisions
  - Reference: Update `docs/README.md`

**Deliverables:**
- Complete documentation set
- Generated rustdoc
- README updates

---

## Task Dependencies

```
Configuration Management
  └─→ Sync Coordinator
       └─→ IPC Server
            └─→ IPC Client

Servo Module
  └─→ Sync Coordinator

DPDK Port Init Docs ────┐
Secondary App Docs ──────┼─→ Documentation Completion
User Guide ──────────────┘

Testing ─→ (Can run in parallel with all phases)
```

---

## Priority Matrix

| Priority | Tasks | Estimated Total |
|----------|-------|-----------------|
| **Critical Path** | Config → Servo → Coordinator → IPC | 30-36 hours |
| **High** | Testing, Documentation | 14-18 hours |
| **Medium** | Systemd, Logging, Observability | 11-16 hours |

**Total Estimated Effort: 55-70 hours**

---

## Milestones

### Milestone 1: "Basic Sync" (20-24 hours)
- Configuration management
- Servo module
- Sync coordinator
- **Deliverable**: Daemon can sync multiple PTP clocks

### Milestone 2: "Control Interface" (14-20 hours)
- IPC protocol
- Server implementation
- Client commands
- **Deliverable**: ptpctl can query running daemon

### Milestone 3: "Production Ready" (21-26 hours)
- Systemd integration
- Logging
- Testing
- Documentation
- **Deliverable**: Ready for deployment

---

## Next Immediate Steps

1. **Configuration Management** (Start here)
   - Implement config parser
   - Define configuration schema
   - Add config loading to daemon

2. **Servo Module** (Build in parallel)
   - PI controller for kernel backends
   - Phase-only controller for DPDK backends
   - Unit tests

3. **Sync Coordinator** (Integrates config + servo)
   - Per-device async tasks
   - Master clock abstraction
   - Device lifecycle management

---

## Future Enhancements (Beyond MVP)

- [ ] PTP network mode (sync to external grandmaster)
- [ ] Web dashboard (status visualization)
- [ ] Prometheus metrics export
- [ ] Clock comparison tool (measure sync accuracy)
- [ ] Advanced servo algorithms (adaptive gains, Kalman filter)
- [ ] Multi-master failover
- [ ] Per-device configuration overrides
- [ ] Dynamic device hotplug support
