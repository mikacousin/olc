//! Drift-free real-time DMX output loop with jitter and rate telemetry.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::transport_error::TransportError;

/// Runtime timing statistics reported by [`DmxLoop`].
#[derive(Debug, Clone, Copy, Default)]
pub struct DmxLoopStats {
    pub frame_count: u64,
    pub late_count: u64,
    pub last_jitter: Duration,
    pub effective_hz: f64,
}

#[derive(Debug, Default)]
struct LoopTelemetry {
    frame_count: u64,
    late_count: u64,
    last_jitter: Duration,
    start_time: Option<Instant>,
}

/// Dedicated thread driving DMX frame output at a fixed frequency (e.g. 44 Hz).
pub struct DmxLoop {
    stop_flag: Arc<AtomicBool>,
    telemetry: Arc<Mutex<LoopTelemetry>>,
    thread: Option<JoinHandle<()>>,
}

impl DmxLoop {
    /// Start a dedicated DMX loop thread running `tick_fn` at `hz` Hz.
    pub fn start<F>(hz: f64, mut tick_fn: F) -> Result<Self, TransportError>
    where
        F: FnMut() + Send + 'static,
    {
        if !hz.is_finite() || hz <= 0.0 {
            return Err(TransportError::InvalidFrequency(hz));
        }

        let period = Duration::from_secs_f64(1.0 / hz);
        let busywait = if cfg!(target_os = "windows") {
            Duration::from_millis(2)
        } else {
            Duration::ZERO
        };

        let stop_flag = Arc::new(AtomicBool::new(false));
        let telemetry = Arc::new(Mutex::new(LoopTelemetry::default()));
        let stop_clone = Arc::clone(&stop_flag);
        let tel_clone = Arc::clone(&telemetry);

        let handle = thread::Builder::new()
            .name("olc-dmx-loop".to_string())
            .spawn(move || {
                let start = Instant::now();
                {
                    let mut tel = tel_clone.lock();
                    tel.start_time = Some(start);
                }

                let mut next_tick = start;
                let late_threshold = period.mul_f64(0.10);
                let max_drift = period.saturating_mul(5);

                while !stop_clone.load(Ordering::Relaxed) {
                    let now = Instant::now();
                    if now < next_tick {
                        let remaining = next_tick.duration_since(now);
                        if remaining > busywait {
                            thread::sleep(remaining - busywait);
                        }
                        while Instant::now() < next_tick {
                            if stop_clone.load(Ordering::Relaxed) {
                                return;
                            }
                            std::hint::spin_loop();
                        }
                    }

                    let actual = Instant::now();
                    let jitter = actual.saturating_duration_since(next_tick);

                    tick_fn();

                    {
                        let mut tel = tel_clone.lock();
                        tel.frame_count = tel.frame_count.saturating_add(1);
                        tel.last_jitter = jitter;
                        if jitter > late_threshold {
                            tel.late_count = tel.late_count.saturating_add(1);
                        }
                    }

                    next_tick += period;
                    if actual > next_tick + max_drift {
                        next_tick = actual + period;
                    }
                }
            })?;

        Ok(Self {
            stop_flag,
            telemetry,
            thread: Some(handle),
        })
    }

    /// Return `true` if the loop thread has not been stopped and is still alive.
    pub fn is_running(&self) -> bool {
        self.thread
            .as_ref()
            .is_some_and(|handle| !handle.is_finished())
    }

    /// Return a snapshot of current loop timing statistics.
    pub fn stats(&self) -> DmxLoopStats {
        let tel = self.telemetry.lock();
        let effective_hz = tel
            .start_time
            .map(|t| t.elapsed().as_secs_f64())
            .filter(|&secs| secs > 0.0)
            .map_or(0.0, |secs| tel.frame_count as f64 / secs);
        DmxLoopStats {
            frame_count: tel.frame_count,
            late_count: tel.late_count,
            last_jitter: tel.last_jitter,
            effective_hz,
        }
    }

    /// Signal the loop thread to stop and wait for it to finish.
    pub fn stop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

impl Drop for DmxLoop {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicU64;

    use super::*;

    #[test]
    fn dmx_loop_ticks_and_stops_cleanly() {
        let ticks = Arc::new(AtomicU64::new(0));
        let ticks_clone = Arc::clone(&ticks);

        let mut loop_handle = DmxLoop::start(100.0, move || {
            ticks_clone.fetch_add(1, Ordering::Relaxed);
        })
        .expect("start dmx loop");

        assert!(loop_handle.is_running());
        thread::sleep(Duration::from_millis(80));
        loop_handle.stop();

        assert!(!loop_handle.is_running());
        let count = ticks.load(Ordering::Relaxed);
        assert!(count >= 3, "expected at least 3 ticks, got {count}");
        assert!(loop_handle.stats().frame_count >= 3);
    }
}
