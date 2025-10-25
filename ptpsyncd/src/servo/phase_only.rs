//! Phase-only servo controller
//!
//! This servo uses only phase adjustments (time steps) to synchronize clocks.
//! It's designed for backends that don't support frequency adjustment (DPDK with
//! PMDs like i40e that don't implement rte_eth_timesync_adjust_freq).
//!
//! ## Limitations
//!
//! Phase-only servos cannot correct for frequency drift, as they have no way to
//! adjust the oscillator rate. This means:
//! - Clock will drift over time based on oscillator accuracy
//! - Continuous corrections needed to maintain sync
//! - Not suitable for long-term timekeeping
//!
//! However, for short-term testing scenarios (seconds to minutes), this provides
//! adequate synchronization.
//!
//! ## Algorithm
//!
//! The phase-only controller applies a simple threshold-based approach:
//! - If error > threshold: apply phase step
//! - Otherwise: no action (to avoid constant jitter)

use super::{Servo, ServoAction, ServoConfig, ServoState};
use libptp::Result;
use tracing::{debug, trace, warn};

/// Phase-only servo controller
pub struct PhaseOnlyServo {
    config: ServoConfig,
    state: ServoState,
    current_offset_ns: i64,
    consecutive_small_errors: u32,
    consecutive_large_errors: u32,
}

impl PhaseOnlyServo {
    /// Create a new phase-only servo
    pub fn new(config: ServoConfig) -> Self {
        Self {
            config,
            state: ServoState::Unlocked,
            current_offset_ns: 0,
            consecutive_small_errors: 0,
            consecutive_large_errors: 0,
        }
    }

    /// Check if we should transition to locked state
    ///
    /// For phase-only servos, we require several consecutive small errors
    /// before considering the clock locked, since we can't correct drift.
    fn check_lock_transition(&mut self, error_ns: i64) {
        let abs_error = error_ns.abs();

        match self.state {
            ServoState::Unlocked => {
                if abs_error < self.config.lock_threshold_ns {
                    self.consecutive_small_errors += 1;
                    self.consecutive_large_errors = 0;

                    // Require 5 consecutive small errors to lock
                    if self.consecutive_small_errors >= 5 {
                        debug!(
                            "Phase-only servo locked: {} consecutive errors < {}ns",
                            self.consecutive_small_errors, self.config.lock_threshold_ns
                        );
                        self.state = ServoState::Locked;
                        self.consecutive_small_errors = 0;
                    }
                } else {
                    self.consecutive_small_errors = 0;
                    self.consecutive_large_errors += 1;
                }
            }
            ServoState::Locked => {
                if abs_error > self.config.unlock_threshold_ns {
                    self.consecutive_large_errors += 1;
                    self.consecutive_small_errors = 0;

                    // Unlock immediately on first large error
                    debug!(
                        "Phase-only servo unlocked: error {}ns > threshold {}ns",
                        abs_error, self.config.unlock_threshold_ns
                    );
                    self.state = ServoState::Unlocked;
                    self.consecutive_large_errors = 0;
                } else {
                    self.consecutive_large_errors = 0;
                    self.consecutive_small_errors += 1;
                }
            }
        }
    }

    /// Determine phase adjustment threshold based on state
    ///
    /// When locked, use a tighter threshold to minimize jitter.
    /// When unlocked, use a looser threshold to converge faster.
    fn adjustment_threshold(&self) -> i64 {
        match self.state {
            ServoState::Unlocked => self.config.lock_threshold_ns * 2, // 200ns default
            ServoState::Locked => self.config.lock_threshold_ns,       // 100ns default
        }
    }
}

impl Servo for PhaseOnlyServo {
    fn update(&mut self, error_ns: i64, _dt_ms: u64) -> Result<ServoAction> {
        self.current_offset_ns = error_ns;

        // Check for state transitions
        self.check_lock_transition(error_ns);

        let abs_error = error_ns.abs();
        let threshold = self.adjustment_threshold();

        trace!(
            "Phase-only servo: error={}ns, threshold={}ns, state={:?}",
            error_ns,
            threshold,
            self.state
        );

        // Apply phase adjustment if error exceeds threshold
        if abs_error > threshold {
            // Clamp to max phase adjustment
            let phase_adj = if abs_error > self.config.max_phase_adj {
                warn!(
                    "Large phase error {}ns exceeds max adjustment {}ns, clamping",
                    abs_error, self.config.max_phase_adj
                );
                if error_ns > 0 {
                    self.config.max_phase_adj
                } else {
                    -self.config.max_phase_adj
                }
            } else {
                error_ns
            };

            trace!("Applying phase adjustment: {}ns", phase_adj);
            Ok(ServoAction::AdjustPhase(phase_adj))
        } else {
            trace!("Error within threshold, no adjustment");
            Ok(ServoAction::NoAction)
        }
    }

    fn reset(&mut self) {
        debug!("Resetting phase-only servo");
        self.current_offset_ns = 0;
        self.consecutive_small_errors = 0;
        self.consecutive_large_errors = 0;
        self.state = ServoState::Unlocked;
    }

    fn state(&self) -> ServoState {
        self.state
    }

    fn current_freq_ppb(&self) -> Option<i64> {
        // Phase-only servos don't support frequency adjustment
        None
    }

    fn current_offset_ns(&self) -> i64 {
        self.current_offset_ns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_phase_only_servo_basic() {
        let config = ServoConfig::default();
        let mut servo = PhaseOnlyServo::new(config);

        assert_eq!(servo.state(), ServoState::Unlocked);
        assert_eq!(servo.current_freq_ppb(), None);

        // Small error should result in no action
        let error_ns = 50;
        let action = servo.update(error_ns, 1000).unwrap();
        assert_eq!(action, ServoAction::NoAction);

        // Large error should trigger phase adjustment
        let error_ns = 1000;
        let action = servo.update(error_ns, 1000).unwrap();
        match action {
            ServoAction::AdjustPhase(phase) => {
                assert_eq!(phase, error_ns);
            }
            _ => panic!("Expected phase adjustment"),
        }
    }

    #[test]
    fn test_phase_only_lock_transition() {
        let mut config = ServoConfig::default();
        config.lock_threshold_ns = 100;
        config.unlock_threshold_ns = 1000;

        let mut servo = PhaseOnlyServo::new(config);

        // Start unlocked
        assert_eq!(servo.state(), ServoState::Unlocked);

        // Need 5 consecutive small errors to lock
        for _ in 0..4 {
            servo.update(50, 1000).unwrap();
            assert_eq!(servo.state(), ServoState::Unlocked);
        }

        // Fifth small error locks
        servo.update(50, 1000).unwrap();
        assert_eq!(servo.state(), ServoState::Locked);

        // Large error immediately unlocks
        servo.update(2000, 1000).unwrap();
        assert_eq!(servo.state(), ServoState::Unlocked);
    }

    #[test]
    fn test_phase_only_threshold_adjustment() {
        let mut config = ServoConfig::default();
        config.lock_threshold_ns = 100;

        let mut servo = PhaseOnlyServo::new(config);

        // When unlocked, threshold is 2x lock threshold
        assert_eq!(servo.adjustment_threshold(), 200);

        // Lock the servo
        for _ in 0..5 {
            servo.update(50, 1000).unwrap();
        }
        assert_eq!(servo.state(), ServoState::Locked);

        // When locked, threshold is lock threshold
        assert_eq!(servo.adjustment_threshold(), 100);
    }

    #[test]
    fn test_phase_only_max_adjustment() {
        let mut config = ServoConfig::default();
        config.max_phase_adj = 10_000; // 10 microseconds

        let mut servo = PhaseOnlyServo::new(config);

        // Very large error should be clamped
        let error_ns = 100_000_000; // 100 ms
        let action = servo.update(error_ns, 1000).unwrap();

        match action {
            ServoAction::AdjustPhase(phase) => {
                assert_eq!(phase, config.max_phase_adj);
            }
            _ => panic!("Expected phase adjustment"),
        }
    }

    #[test]
    fn test_phase_only_reset() {
        let config = ServoConfig::default();
        let mut servo = PhaseOnlyServo::new(config);

        // Build up some state
        servo.update(1000, 1000).unwrap();
        assert!(servo.current_offset_ns() != 0);

        // Reset
        servo.reset();
        assert_eq!(servo.current_offset_ns(), 0);
        assert_eq!(servo.state(), ServoState::Unlocked);
        assert_eq!(servo.consecutive_small_errors, 0);
    }

    #[test]
    fn test_phase_only_no_frequency() {
        let config = ServoConfig::default();
        let servo = PhaseOnlyServo::new(config);

        // Phase-only servos should always return None for frequency
        assert_eq!(servo.current_freq_ppb(), None);
    }
}
