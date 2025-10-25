//! Servo controllers for PTP clock synchronization
//!
//! This module provides servo implementations for different backend capabilities:
//! - PI servo: For frequency-capable backends (kernel drivers)
//! - Phase-only servo: For DPDK backends that don't support frequency adjustment

pub mod pi;
pub mod phase_only;

use libptp::Result;

/// Servo state machine
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServoState {
    /// Clock is not yet synchronized (initial state)
    Unlocked,

    /// Clock is synchronized within acceptable bounds
    Locked,
}

/// Action to take based on servo calculation
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ServoAction {
    /// Adjust clock frequency (ppb)
    AdjustFreq(i64),

    /// Adjust clock phase (ns)
    AdjustPhase(i64),

    /// Adjust both frequency and phase (freq_ppb, phase_ns)
    /// Used when there's both drift and large phase error
    AdjustBoth(i64, i64),

    /// No adjustment needed
    NoAction,
}

/// Servo controller trait
///
/// Servos implement control algorithms to minimize the error between
/// master and slave clocks. Different implementations exist for different
/// backend capabilities.
pub trait Servo: Send + Sync {
    /// Update servo with new error measurement
    ///
    /// # Arguments
    /// * `error_ns` - Time error in nanoseconds (master - slave)
    /// * `dt_ms` - Time since last update in milliseconds
    ///
    /// # Returns
    /// Action to apply to the clock
    fn update(&mut self, error_ns: i64, dt_ms: u64) -> Result<ServoAction>;

    /// Reset servo to initial state
    ///
    /// Called when clock is stepped or when recovering from errors
    fn reset(&mut self);

    /// Get current servo state
    fn state(&self) -> ServoState;

    /// Get current frequency adjustment (ppb) if applicable
    ///
    /// Returns None for phase-only servos
    fn current_freq_ppb(&self) -> Option<i64>;

    /// Get current offset from master (ns)
    fn current_offset_ns(&self) -> i64;
}

/// Servo configuration
#[derive(Debug, Clone, Copy)]
pub struct ServoConfig {
    /// Proportional gain
    pub kp: f64,

    /// Integral gain
    pub ki: f64,

    /// Maximum frequency adjustment (ppb)
    pub max_freq_adj: i64,

    /// Maximum phase adjustment (ns)
    pub max_phase_adj: i64,

    /// Threshold for considering clock locked (ns)
    pub lock_threshold_ns: i64,

    /// Threshold for considering clock unlocked (ns)
    pub unlock_threshold_ns: i64,
}

impl Default for ServoConfig {
    fn default() -> Self {
        Self {
            kp: 0.9,                    // Increased from 0.7 for faster response
            ki: 0.4,                    // Increased from 0.3 for better steady-state
            max_freq_adj: 500_000,      // 500 ppm
            max_phase_adj: 100_000_000, // 100 ms
            lock_threshold_ns: 100,     // Lock when error < 100ns
            unlock_threshold_ns: 1000,  // Unlock when error > 1000ns
        }
    }
}

impl From<&crate::config::ServoConfig> for ServoConfig {
    fn from(config: &crate::config::ServoConfig) -> Self {
        Self {
            kp: config.kp,
            ki: config.ki,
            max_freq_adj: config.max_freq_adj,
            max_phase_adj: config.max_phase_adj,
            lock_threshold_ns: 100,     // Fixed for now
            unlock_threshold_ns: 1000,  // Fixed for now
        }
    }
}
