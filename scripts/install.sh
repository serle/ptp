#!/bin/bash
# Installation script for ptpsyncd

set -e

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
PROJECT_DIR="$(dirname "$SCRIPT_DIR")"

echo "=== Installing ptpsyncd ==="
echo

# Check if running as root
if [ "$EUID" -ne 0 ]; then
    echo "Error: This script must be run as root (use sudo)"
    exit 1
fi

# Check if VFIO is being used
echo "Checking for VFIO usage..."
VFIO_DEVICES=$(lspci -k | grep -A 3 "Kernel driver in use: vfio-pci" | grep -c "vfio-pci" || true)

if [ "$VFIO_DEVICES" -gt 0 ]; then
    echo "Found $VFIO_DEVICES device(s) using vfio-pci"

    # Check if DPDK is installed
    if ! dpkg -l | grep -q "^ii.*libdpdk-dev"; then
        echo
        echo "VFIO devices detected, but DPDK is not installed."
        echo "DPDK is required for PTP synchronization on VFIO-bound devices."
        echo
        read -p "Install DPDK? [Y/n] " -n 1 -r
        echo
        if [[ ! $REPLY =~ ^[Nn]$ ]]; then
            echo "Installing DPDK..."
            apt-get update
            apt-get install -y dpdk libdpdk-dev dpdk-dev pkg-config
            echo "DPDK installed successfully"
        else
            echo "Warning: Skipping DPDK installation. VFIO devices will not be discovered."
        fi
    else
        echo "DPDK is already installed"
    fi
else
    echo "No VFIO devices detected"

    # Still offer to install DPDK if not present
    if ! dpkg -l | grep -q "^ii.*libdpdk-dev"; then
        echo "DPDK is not installed. It can be installed later if you plan to use VFIO."
    fi
fi
echo

# Build in release mode
echo "Building binaries in release mode..."
cd "$PROJECT_DIR"

# Find cargo (handle sudo environment)
if [ -n "$SUDO_USER" ]; then
    # Running under sudo, find cargo from the original user's environment
    CARGO_CMD=$(su - "$SUDO_USER" -c "command -v cargo" 2>/dev/null)
    if [ -z "$CARGO_CMD" ]; then
        echo "Error: cargo not found. Please install Rust toolchain."
        exit 1
    fi
    echo "Building as user $SUDO_USER..."
    su - "$SUDO_USER" -c "cd '$PROJECT_DIR' && cargo build --release"
else
    # Not running under sudo, use cargo directly
    cargo build --release
fi

# Stop ptpsyncd service if running to avoid "Text file busy" error
PTPSYNCD_WAS_RUNNING=0
if systemctl is-active --quiet ptpsyncd; then
    echo "Stopping ptpsyncd service..."
    systemctl stop ptpsyncd
    PTPSYNCD_WAS_RUNNING=1
fi

# Install binaries
echo "Installing binaries to /usr/local/bin/..."
install -m 755 target/release/ptpsyncd /usr/local/bin/
install -m 755 target/release/ptpctl /usr/local/bin/

echo "✓ Installed: ptpsyncd (daemon)"
echo "✓ Installed: ptpctl (control tool)"

# Create ptp group for device access
echo "Creating ptp group..."
if ! getent group ptp > /dev/null 2>&1; then
    groupadd ptp
    echo "✓ Created ptp group"
else
    echo "✓ ptp group already exists"
fi

# Install udev rule for PTP device permissions
echo "Installing udev rule for PTP devices..."
cat > /etc/udev/rules.d/90-ptp.rules << 'UDEV_EOF'
# PTP device permissions for ptpsyncd
# Allow ptp group to access PTP devices
SUBSYSTEM=="ptp", GROUP="ptp", MODE="0660"
UDEV_EOF

echo "Reloading udev rules..."
udevadm control --reload-rules
udevadm trigger --subsystem-match=ptp
echo "✓ PTP devices will be accessible to ptp group"

# Create config directory
echo "Creating config directory..."
mkdir -p /etc/ptpsyncd

# Install default config if it doesn't exist
if [ ! -f /etc/ptpsyncd/config.toml ]; then
    echo "Installing default configuration..."
    cat > /etc/ptpsyncd/config.toml << 'EOF'
# ptpsyncd configuration

[sync]
# Sync method: "local" (to CLOCK_REALTIME) or "network" (PTP from network)
method = "local"

# For network mode, specify the master device that is synced to network grandmaster
# (via ptp4l or hardware PTP). All other devices will sync to this device.
# Example: network_master_device = "/dev/ptp0"
# network_master_device = "/dev/ptp0"

# Sync interval in milliseconds
interval_ms = 1000

# Sync threshold in nanoseconds (accuracy target)
sync_threshold_ns = 100

[servo]
# PI controller gains
kp = 0.7  # Proportional gain
ki = 0.3  # Integral gain

[discovery]
# Auto-discover all PTP devices
auto_discover = true

# Optional: exclude specific devices
# exclude = ["ptp1", "ptp5"]

[backend]
# Preferred backend: "kernel", "dpdk", or "auto"
# kernel: Use ioctl on /dev/ptp* (works for physical and virtual PHC)
# dpdk: Use DPDK APIs for direct hardware access (VFIO devices)
# auto: Try dpdk first, fall back to kernel
preferred = "auto"

[dpdk]
# DPDK backend configuration
# Note: vfiod manages DPDK primary process and port initialization
# ptpsyncd runs as DPDK secondary process and queries vfiod for clock handles

# Socket path for vfiod daemon (for querying DPDK clocks)
vfiod_socket = "/var/run/vfiod.sock"

# Socket path for vfiod notifications (for real-time clock availability updates)
vfiod_notify_socket = "/var/run/vfiod-ptp-notify.sock"

[logging]
# Log level: "trace", "debug", "info", "warn", "error"
level = "info"
EOF
fi

# Install systemd service
echo "Installing systemd service..."
mkdir -p /etc/systemd/system
cat > /etc/systemd/system/ptpsyncd.service << 'EOF'
[Unit]
Description=PTP Clock Synchronization Daemon
Documentation=https://github.com/yourusername/ptp
After=network.target
# Start after vfiod to ensure DPDK primary is ready
After=vfiod.service
Wants=vfiod.service

[Service]
Type=notify
ExecStart=/usr/local/bin/ptpsyncd
ExecReload=/bin/kill -HUP $MAINPID
Restart=on-failure
RestartSec=5s

# Security hardening
PrivateTmp=yes
RuntimeDirectory=ptpsyncd
ProtectSystem=strict
ProtectHome=yes
NoNewPrivileges=yes

# Run with ptp group for device access
SupplementaryGroups=ptp

# PTP operations require CAP_SYS_TIME
# DPDK secondary process needs CAP_IPC_LOCK for shared memory
# CAP_NET_ADMIN for network device access
AmbientCapabilities=CAP_SYS_TIME CAP_IPC_LOCK CAP_NET_ADMIN
CapabilityBoundingSet=CAP_SYS_TIME CAP_IPC_LOCK CAP_NET_ADMIN

[Install]
WantedBy=multi-user.target
EOF

# Reload systemd
echo "Reloading systemd daemon..."
systemctl daemon-reload

# Enable service
echo "Enabling ptpsyncd service..."
systemctl enable ptpsyncd.service

# Restart ptpsyncd if it was running
if [ $PTPSYNCD_WAS_RUNNING -eq 1 ]; then
    echo "Starting ptpsyncd service..."
    systemctl start ptpsyncd
    echo "✓ Service restarted"
    sleep 1
    systemctl status ptpsyncd --no-pager
fi

echo
echo "=== Installation complete ==="
echo
echo "Configuration file: /etc/ptpsyncd/config.toml"
echo "PTP device permissions: /etc/udev/rules.d/90-ptp.rules"
echo "  - PTP devices are accessible to 'ptp' group (mode 0660)"
echo
if [ $PTPSYNCD_WAS_RUNNING -eq 0 ]; then
    echo "To start the service:"
    echo "  sudo systemctl start ptpsyncd"
    echo
fi
echo "To check status:"
echo "  systemctl status ptpsyncd"
echo "  ptpctl status"
echo
echo "To view logs:"
echo "  journalctl -u ptpsyncd -f"
echo
echo "PTP device permissions:"
ls -la /dev/ptp* 2>/dev/null || echo "  (no PTP devices currently present)"
echo
