//! PI (Proportional-Integral) servo controller
//!
//! This servo uses both frequency and phase adjustments to synchronize clocks.
//! It's suitable for backends that support frequency adjustment (kernel drivers).
//!
//! ## Algorithm
//!
//! The PI controller calculates frequency adjustment using:
//! ```text
//! freq_ppb = kp * error + ki * integral
//! ```
//!
//! Where:
//! - `error` is the current time offset (master - slave)
//! - `integral` is the accumulated error over time
//! - `kp` is the proportional gain
//! - `ki` is the integral gain
//!
//! The controller includes anti-windup protection to prevent integral term
//! from growing unbounded when frequency adjustment is saturated.

use super::{Servo, ServoAction, ServoConfig, ServoState};
use libptp::Result;
use tracing::{debug, trace};

/// PI servo controller
pub struct PiServo {
    config: ServoConfig,
    state: ServoState,
    integral: f64,
    current_freq_ppb: i64,
    current_offset_ns: i64,
}

impl PiServo {
    /// Create a new PI servo
    pub fn new(config: ServoConfig) -> Self {
        Self {
            config,
            state: ServoState::Unlocked,
            integral: 0.0,
            current_freq_ppb: 0,
            current_offset_ns: 0,
        }
    }

    /// Check if we should transition to locked state
    fn check_lock_transition(&mut self, error_ns: i64) {
        let abs_error = error_ns.abs();

        match self.state {
            ServoState::Unlocked => {
                if abs_error < self.config.lock_threshold_ns {
                    debug!(
                        "Servo locked: error {}ns < threshold {}ns",
                        abs_error, self.config.lock_threshold_ns
                    );
                    self.state = ServoState::Locked;
                }
            }
            ServoState::Locked => {
                if abs_error > self.config.unlock_threshold_ns {
                    debug!(
                        "Servo unlocked: error {}ns > threshold {}ns",
                        abs_error, self.config.unlock_threshold_ns
                    );
                    self.state = ServoState::Unlocked;
                }
            }
        }
    }
}

impl Servo for PiServo {
    fn update(&mut self, error_ns: i64, dt_ms: u64) -> Result<ServoAction> {
        self.current_offset_ns = error_ns;

        // Convert dt to seconds
        let dt_s = dt_ms as f64 / 1000.0;

        // Update integral term (accumulated error over time)
        // Only accumulate when not saturated (anti-windup)
        if self.current_freq_ppb.abs() < self.config.max_freq_adj {
            self.integral += error_ns as f64 * dt_s;
        }

        // PI controller: freq = kp * error + ki * integral
        let proportional = self.config.kp * error_ns as f64;
        let integral_term = self.config.ki * self.integral;
        let freq_ppb_raw = proportional + integral_term;

        // Clamp to max frequency adjustment
        let freq_ppb = freq_ppb_raw
            .max(-self.config.max_freq_adj as f64)
            .min(self.config.max_freq_adj as f64) as i64;

        self.current_freq_ppb = freq_ppb;

        trace!(
            "PI servo: error={}ns, integral={:.2}, freq={}ppb (p={:.2}, i={:.2})",
            error_ns,
            self.integral,
            freq_ppb,
            proportional,
            integral_term
        );

        // Check for state transitions
        self.check_lock_transition(error_ns);

        // Decide whether to apply phase adjustment
        // Apply phase step in these cases:
        // 1. Error exceeds max_phase_adj threshold (very large error)
        // 2. Frequency is saturated AND error is significant (can't correct via freq alone)
        let is_freq_saturated = freq_ppb.abs() >= self.config.max_freq_adj;
        let error_abs = error_ns.abs();

        if error_abs > self.config.max_phase_adj {
            debug!(
                "Large error {}ns detected, applying both frequency ({} ppb) and phase step",
                error_ns,
                freq_ppb
            );
            Ok(ServoAction::AdjustBoth(freq_ppb, error_ns))
        } else if is_freq_saturated && error_abs > 3_000 {
            // Frequency is maxed out and we have >3µs error
            // Apply phase correction to handle accumulated drift that can't be fixed via frequency alone
            // Lower threshold for tighter accuracy when frequency can't compensate
            trace!(
                "Frequency saturated at {} ppb with {} ns error, applying phase correction",
                freq_ppb,
                error_ns
            );
            Ok(ServoAction::AdjustBoth(freq_ppb, error_ns))
        } else {
            Ok(ServoAction::AdjustFreq(freq_ppb))
        }
    }

    fn reset(&mut self) {
        debug!("Resetting PI servo");
        self.integral = 0.0;
        self.current_freq_ppb = 0;
        self.current_offset_ns = 0;
        self.state = ServoState::Unlocked;
    }

    fn state(&self) -> ServoState {
        self.state
    }

    fn current_freq_ppb(&self) -> Option<i64> {
        Some(self.current_freq_ppb)
    }

    fn current_offset_ns(&self) -> i64 {
        self.current_offset_ns
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pi_servo_basic() {
        let config = ServoConfig::default();
        let mut servo = PiServo::new(config);

        assert_eq!(servo.state(), ServoState::Unlocked);

        // Simulate constant error
        let error_ns = 1000; // 1 microsecond
        let dt_ms = 1000; // 1 second

        // First update
        let action = servo.update(error_ns, dt_ms).unwrap();
        match action {
            ServoAction::AdjustFreq(freq) => {
                // Should be proportional term + some integral
                assert!(freq > 0);
            }
            _ => panic!("Expected frequency adjustment"),
        }
    }

    #[test]
    fn test_pi_servo_lock_transition() {
        let mut config = ServoConfig::default();
        config.lock_threshold_ns = 100;
        config.unlock_threshold_ns = 1000;

        let mut servo = PiServo::new(config);

        // Start unlocked
        assert_eq!(servo.state(), ServoState::Unlocked);

        // Small error should lock
        servo.update(50, 1000).unwrap();
        assert_eq!(servo.state(), ServoState::Locked);

        // Large error should unlock
        servo.update(2000, 1000).unwrap();
        assert_eq!(servo.state(), ServoState::Unlocked);
    }

    #[test]
    fn test_pi_servo_saturation() {
        let mut config = ServoConfig::default();
        config.max_freq_adj = 1000; // Very small limit

        let mut servo = PiServo::new(config);

        // Apply very large error
        let error_ns = 1_000_000; // 1 ms
        servo.update(error_ns, 1000).unwrap();

        // Frequency should be saturated
        let freq = servo.current_freq_ppb().unwrap();
        assert_eq!(freq.abs(), config.max_freq_adj);
    }

    #[test]
    fn test_pi_servo_reset() {
        let config = ServoConfig::default();
        let mut servo = PiServo::new(config);

        // Build up some state
        servo.update(1000, 1000).unwrap();
        assert!(servo.current_freq_ppb().unwrap() != 0);

        // Reset
        servo.reset();
        assert_eq!(servo.current_freq_ppb().unwrap(), 0);
        assert_eq!(servo.state(), ServoState::Unlocked);
    }

    #[test]
    fn test_pi_servo_large_step() {
        let mut config = ServoConfig::default();
        config.max_phase_adj = 10_000; // 10 microseconds

        let mut servo = PiServo::new(config);

        // Very large error triggers phase step
        let error_ns = 100_000_000; // 100 ms
        let action = servo.update(error_ns, 1000).unwrap();

        match action {
            ServoAction::AdjustPhase(phase) => {
                assert_eq!(phase, error_ns);
            }
            _ => panic!("Expected phase adjustment for large error"),
        }
    }
}
