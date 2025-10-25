//! Per-device synchronization
//!
//! Each PTP device gets its own sync task that runs independently,
//! reading the master clock and adjusting the device clock via its servo.

use crate::backend::{BackendCapabilities, PtpBackend};
use crate::servo::{Servo, ServoAction, ServoConfig, ServoState};
use crate::sync::master::MasterClock;
use libptp::Result;
use std::sync::{atomic::AtomicBool, Arc, Mutex};
use std::time::{Duration, Instant};
use tracing::{debug, error, info, trace};

/// Synchronization metrics for a device
#[derive(Debug, Clone)]
pub struct SyncMetrics {
    /// Current offset from master (ns)
    pub offset_ns: i64,

    /// Current frequency adjustment (ppb), if applicable
    pub freq_ppb: Option<i64>,

    /// Servo lock status
    pub lock_status: ServoState,

    /// Time of last successful sync
    pub last_sync: Instant,

    /// Number of sync cycles completed
    pub sync_count: u64,

    /// Number of errors encountered
    pub error_count: u64,
}

impl Default for SyncMetrics {
    fn default() -> Self {
        Self {
            offset_ns: 0,
            freq_ppb: None,
            lock_status: ServoState::Unlocked,
            last_sync: Instant::now(),
            sync_count: 0,
            error_count: 0,
        }
    }
}

/// Per-device synchronization state
pub struct DeviceSync {
    /// Device path (for identification)
    device_path: String,

    /// Backend for clock access
    backend: Box<dyn PtpBackend>,

    /// Servo controller
    servo: Box<dyn Servo>,

    /// Current metrics
    metrics: Arc<Mutex<SyncMetrics>>,

    /// Sync interval
    interval: Duration,

    /// Learned write_time latency (exponential moving average, in nanoseconds)
    learned_write_latency_ns: f64,

    /// Number of write_time samples collected
    write_samples: u32,
}

impl DeviceSync {
    /// Create a new device sync
    pub fn new(
        backend: Box<dyn PtpBackend>,
        servo: Box<dyn Servo>,
        interval_ms: u64,
    ) -> Self {
        let device_path = backend.device_path().display().to_string();

        Self {
            device_path,
            backend,
            servo,
            metrics: Arc::new(Mutex::new(SyncMetrics::default())),
            interval: Duration::from_millis(interval_ms),
            learned_write_latency_ns: 0.0,
            write_samples: 0,
        }
    }

    /// Get device path
    pub fn device_path(&self) -> &str {
        &self.device_path
    }

    /// Get backend capabilities
    pub fn capabilities(&self) -> BackendCapabilities {
        self.backend.capabilities()
    }

    /// Get metrics reference for sharing
    pub fn metrics_ref(&self) -> Arc<Mutex<SyncMetrics>> {
        Arc::clone(&self.metrics)
    }

    /// Run synchronization loop
    ///
    /// This is the main sync task that runs continuously in a thread.
    pub fn run_sync_loop(
        mut self,
        master: Arc<MasterClock>,
        shutdown: Arc<AtomicBool>,
    ) {
        info!(
            "Starting sync loop for {} (backend: {}, interval: {}ms)",
            self.device_path,
            self.backend.backend_name(),
            self.interval.as_millis()
        );

        let mut last_sync = Instant::now();

        loop {
            // Check shutdown signal
            if shutdown.load(std::sync::atomic::Ordering::Relaxed) {
                info!("Shutting down sync loop for {}", self.device_path);
                break;
            }

            // Sleep until next sync interval
            let elapsed = last_sync.elapsed();
            if elapsed < self.interval {
                std::thread::sleep(self.interval - elapsed);
            }
            last_sync = Instant::now();

            // Perform sync
            match self.sync_once(&master) {
                Ok(()) => {
                    // Sync succeeded
                }
                Err(e) => {
                    error!("Sync error for {}: {}", self.device_path, e);
                    if let Ok(mut metrics) = self.metrics.lock() {
                        metrics.error_count += 1;
                    }
                }
            }
        }
    }

    /// Perform one synchronization cycle
    fn sync_once(&mut self, master: &MasterClock) -> Result<()> {
        let start = Instant::now();

        // Read master time
        let master_time = master.read_time()?;

        // Read slave time
        let slave_time = self.backend.read_time()?;

        // Calculate error (master - slave)
        let error_ns = master_time - slave_time;

        trace!(
            "{}: master={}ns, slave={}ns, error={}ns",
            self.device_path,
            master_time,
            slave_time,
            error_ns
        );

        // Feed error to servo
        let dt_ms = self.interval.as_millis() as u64;
        let action = self.servo.update(error_ns, dt_ms)?;

        // Apply servo action to backend
        match action {
            ServoAction::AdjustFreq(freq_ppb) => {
                trace!("{}: adjusting frequency by {}ppb", self.device_path, freq_ppb);
                self.backend.adjust_freq(freq_ppb)?;
            }
            ServoAction::AdjustPhase(phase_ns) => {
                trace!("{}: adjusting phase by {}ns", self.device_path, phase_ns);
                // Try adjust_time first, fall back to write_time if not supported
                match self.backend.adjust_time(phase_ns) {
                    Ok(()) => {
                        trace!("{}: phase adjustment successful via ADJ_SETOFFSET", self.device_path);
                    }
                    Err(e) => {
                        trace!("{}: ADJ_SETOFFSET failed ({}), using write_time with learned latency compensation",
                               self.device_path, e);

                        // ADJ_SETOFFSET not supported, use write_time with learned latency compensation
                        // We track the typical write latency and use it to make better predictions

                        // Measure write_time latency
                        let before_master = master.read_time()?;
                        let before_write = std::time::Instant::now();
                        self.backend.write_time(before_master)?;
                        let write_latency_ns = before_write.elapsed().as_nanos() as i64;

                        // Update learned latency (exponential moving average, alpha=0.3 for responsiveness)
                        if self.write_samples == 0 {
                            self.learned_write_latency_ns = write_latency_ns as f64;
                        } else {
                            self.learned_write_latency_ns = 0.7 * self.learned_write_latency_ns + 0.3 * write_latency_ns as f64;
                        }
                        self.write_samples += 1;

                        // Read actual error after first write
                        let after_slave = self.backend.read_time()?;
                        let after_master = master.read_time()?;
                        let error_after_first = after_master - after_slave;

                        trace!("{}: write latency={}ns (learned avg={:.0}ns), error={}ns",
                               self.device_path, write_latency_ns, self.learned_write_latency_ns, error_after_first);

                        // Apply compensated write if error is significant
                        if error_after_first.abs() > 500 { // > 500ns threshold for better accuracy
                            // The error_after_first already includes the latency effect
                            // Simply set the clock ahead by that amount to compensate
                            let target_time = master.read_time()? + error_after_first;

                            self.backend.write_time(target_time)?;

                            let final_slave = self.backend.read_time()?;
                            let final_master = master.read_time()?;
                            let final_error = final_master - final_slave;

                            debug!("{}: compensated write (learned_avg={:.0}ns), final error={}ns",
                                   self.device_path, self.learned_write_latency_ns, final_error);
                        }
                    }
                }
            }
            ServoAction::AdjustBoth(freq_ppb, phase_ns) => {
                trace!("{}: adjusting frequency by {}ppb AND phase by {}ns", self.device_path, freq_ppb, phase_ns);
                // Apply frequency adjustment first to set the drift correction
                self.backend.adjust_freq(freq_ppb)?;

                // Re-read both master and slave times AFTER adjust_freq completes
                // This is critical because adjust_freq() syscall can take significant time
                let fresh_master_time = master.read_time()?;
                let fresh_slave_time = self.backend.read_time()?;

                // Recalculate the actual current error
                let fresh_error = fresh_master_time - fresh_slave_time;

                // Then apply phase adjustment to get close to target quickly
                // Try adjust_time first, fall back to write_time if not supported
                match self.backend.adjust_time(fresh_error) {
                    Ok(()) => {
                        trace!("{}: phase adjustment successful via ADJ_SETOFFSET", self.device_path);
                    }
                    Err(e) => {
                        trace!("{}: ADJ_SETOFFSET failed ({}), using write_time with learned latency compensation",
                               self.device_path, e);

                        // ADJ_SETOFFSET not supported, use write_time with learned latency compensation
                        // Measure write_time latency
                        let before_master = master.read_time()?;
                        let before_write = std::time::Instant::now();
                        self.backend.write_time(before_master)?;
                        let write_latency_ns = before_write.elapsed().as_nanos() as i64;

                        // Update learned latency (exponential moving average, alpha=0.3)
                        if self.write_samples == 0 {
                            self.learned_write_latency_ns = write_latency_ns as f64;
                        } else {
                            self.learned_write_latency_ns = 0.7 * self.learned_write_latency_ns + 0.3 * write_latency_ns as f64;
                        }
                        self.write_samples += 1;

                        // Read actual error after first write
                        let after_slave = self.backend.read_time()?;
                        let after_master = master.read_time()?;
                        let error_after_first = after_master - after_slave;

                        trace!("{}: write latency={}ns (learned avg={:.0}ns), error={}ns",
                               self.device_path, write_latency_ns, self.learned_write_latency_ns, error_after_first);

                        // Apply compensated write if error is significant
                        if error_after_first.abs() > 500 { // > 500ns threshold
                            // The error_after_first already includes the latency effect
                            // Simply set the clock ahead by that amount to compensate
                            let target_time = master.read_time()? + error_after_first;

                            self.backend.write_time(target_time)?;

                            let final_slave = self.backend.read_time()?;
                            let final_master = master.read_time()?;
                            let final_error = final_master - final_slave;

                            debug!("{}: compensated write (learned_avg={:.0}ns), final error={}ns",
                                   self.device_path, self.learned_write_latency_ns, final_error);
                        }
                    }
                }
            }
            ServoAction::NoAction => {
                trace!("{}: no adjustment needed", self.device_path);
            }
        }

        // Update metrics with ACTUAL current error after all adjustments
        // Re-read to get the true current state after all adjustments completed
        let final_master_time = master.read_time()?;
        let final_slave_time = self.backend.read_time()?;
        let actual_error_ns = final_master_time - final_slave_time;

        if let Ok(mut metrics) = self.metrics.lock() {
            metrics.offset_ns = actual_error_ns;  // Use actual measured error, not servo's stale value
            metrics.freq_ppb = self.servo.current_freq_ppb();
            metrics.lock_status = self.servo.state();
            metrics.last_sync = Instant::now();
            metrics.sync_count += 1;

            // Log status on state transitions
            if metrics.sync_count % 10 == 0 || metrics.lock_status == ServoState::Locked {
                let status = match metrics.lock_status {
                    ServoState::Locked => "LOCKED",
                    ServoState::Unlocked => "unlocked",
                };

                debug!(
                    "{}: {} - offset={}ns, freq={:?}ppb (cycle {} in {:?})",
                    self.device_path,
                    status,
                    metrics.offset_ns,
                    metrics.freq_ppb,
                    metrics.sync_count,
                    start.elapsed()
                );
            }
        }

        Ok(())
    }
}

/// Create appropriate servo for backend capabilities
pub fn create_servo_for_backend(
    capabilities: &BackendCapabilities,
    config: ServoConfig,
) -> Box<dyn Servo> {
    match (capabilities.supports_freq_adjustment, capabilities.supports_phase_adjustment) {
        (true, true) => {
            // Backend supports both freq and phase adjustment
            // Phase adjustment may use ADJ_SETOFFSET or fall back to clock_settime
            debug!("Creating PI servo with full freq + phase support");
            Box::new(crate::servo::pi::PiServo::new(config))
        }
        (true, false) => {
            // Backend only supports frequency adjustment (rare case)
            // This shouldn't happen for kernel clocks since write_time is always available
            debug!("Creating PI servo with frequency-only support");
            let mut freq_config = config;
            freq_config.max_phase_adj = i64::MAX;
            Box::new(crate::servo::pi::PiServo::new(freq_config))
        }
        (false, true) => {
            // Backend only supports phase adjustment
            debug!("Creating phase-only servo");
            Box::new(crate::servo::phase_only::PhaseOnlyServo::new(config))
        }
        (false, false) => {
            // Backend supports neither - this shouldn't happen
            debug!("Creating phase-only servo (fallback for limited backend)");
            Box::new(crate::servo::phase_only::PhaseOnlyServo::new(config))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_sync_metrics_default() {
        let metrics = SyncMetrics::default();
        assert_eq!(metrics.offset_ns, 0);
        assert_eq!(metrics.freq_ppb, None);
        assert_eq!(metrics.lock_status, ServoState::Unlocked);
        assert_eq!(metrics.sync_count, 0);
        assert_eq!(metrics.error_count, 0);
    }

    #[test]
    fn test_create_servo_for_backend() {
        let config = ServoConfig::default();

        // Frequency-capable backend should get PI servo
        let caps = BackendCapabilities {
            supports_freq_adjustment: true,
            supports_phase_adjustment: true,
            supports_write_time: true,
        };
        let servo = create_servo_for_backend(&caps, config);
        assert!(servo.current_freq_ppb().is_some());

        // Phase-only backend should get phase-only servo
        let caps = BackendCapabilities {
            supports_freq_adjustment: false,
            supports_phase_adjustment: true,
            supports_write_time: true,
        };
        let servo = create_servo_for_backend(&caps, config);
        assert!(servo.current_freq_ppb().is_none());
    }
}
