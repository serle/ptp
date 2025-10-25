#!/bin/bash
# Uninstallation script for ptpsyncd

set -e

echo "=== Uninstalling ptpsyncd ==="
echo

# Check if running as root
if [ "$EUID" -ne 0 ]; then
    echo "Error: This script must be run as root (use sudo)"
    exit 1
fi

# Stop and disable service
echo "Stopping and disabling service..."
if systemctl is-active --quiet ptpsyncd.service; then
    systemctl stop ptpsyncd.service
fi

if systemctl is-enabled --quiet ptpsyncd.service; then
    systemctl disable ptpsyncd.service
fi

# Remove systemd service file
echo "Removing systemd service file..."
rm -f /etc/systemd/system/ptpsyncd.service

# Reload systemd
echo "Reloading systemd daemon..."
systemctl daemon-reload
systemctl reset-failed 2>/dev/null || true

# Remove binaries
echo "Removing binaries..."
rm -f /usr/local/bin/ptpsyncd
rm -f /usr/local/bin/ptpctl

# Remove udev rule
echo "Removing udev rule..."
if [ -f "/etc/udev/rules.d/90-ptp.rules" ]; then
    rm -f /etc/udev/rules.d/90-ptp.rules
    udevadm control --reload-rules
    udevadm trigger --subsystem-match=ptp
    echo "✓ Removed PTP udev rule"
fi

# Ask about config directory
echo
read -p "Remove configuration directory /etc/ptpsyncd? [y/N] " -n 1 -r
echo
if [[ $REPLY =~ ^[Yy]$ ]]; then
    echo "Removing configuration directory..."
    rm -rf /etc/ptpsyncd
else
    echo "Keeping configuration directory"
fi

echo
echo "=== Uninstallation complete ==="
echo
