//! Multi-universe DMX engine coordinating universe buffers, keep-alive, and outputs.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::config::{Protocol, UniverseMap};
use crate::dmx_loop::{DmxLoop, DmxLoopStats};
use crate::transport_error::TransportError;
use crate::universe::{DmxFrame, DmxUniverse};

/// Default periodic refresh interval even when DMX channels do not change.
pub const DEFAULT_KEEP_ALIVE: Duration = Duration::from_secs(1);

/// Output backend receiving DMX512 frames from [`DmxEngine`].
pub trait DmxOutput: Send {
    /// Return the protocol handled by this output, or `None` to receive all active universes.
    fn protocol(&self) -> Option<Protocol> {
        None
    }

    /// Transmit `frame` for `universe`.
    fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError>;

    /// Called once at the end of a tick after all dirty/keep-alive frames are sent.
    fn flush_sync(&mut self) -> Result<(), TransportError> {
        Ok(())
    }

    /// Called when the engine stops so outputs can emit protocol termination packets.
    fn shutdown(&mut self) {}
}

struct UniverseSlot {
    universe: DmxUniverse,
    last_sent: Option<DmxFrame>,
    last_sent_at: Option<Instant>,
}

impl UniverseSlot {
    fn new(id: u16) -> Self {
        Self {
            universe: DmxUniverse::new(id),
            last_sent: None,
            last_sent_at: None,
        }
    }
}

struct EngineState {
    config: UniverseMap,
    slots: BTreeMap<u16, UniverseSlot>,
    outputs: Vec<Box<dyn DmxOutput>>,
    keep_alive_interval: Duration,
}

impl EngineState {
    fn sync_slots_with_config(&mut self) {
        let valid_ids: Vec<u16> = self.config.iter().map(|(&id, _)| id).collect();
        self.slots.retain(|id, _| self.config.get(*id).is_some());
        for id in valid_ids {
            self.slots
                .entry(id)
                .or_insert_with(|| UniverseSlot::new(id));
        }
    }
}

/// Multi-universe DMX512 engine driving registered outputs at a steady rate.
pub struct DmxEngine {
    state: Arc<Mutex<EngineState>>,
    loop_handle: Option<DmxLoop>,
}

impl DmxEngine {
    /// Create a new DMX engine initialized with `config`.
    pub fn new(config: UniverseMap) -> Self {
        let mut state = EngineState {
            config,
            slots: BTreeMap::new(),
            outputs: Vec::new(),
            keep_alive_interval: DEFAULT_KEEP_ALIVE,
        };
        state.sync_slots_with_config();
        Self {
            state: Arc::new(Mutex::new(state)),
            loop_handle: None,
        }
    }

    /// Register an output backend to receive dirty and keep-alive DMX frames.
    pub fn add_output(&self, output: Box<dyn DmxOutput>) {
        self.state.lock().outputs.push(output);
    }

    /// Configure the keep-alive refresh interval for unchanged universes.
    pub fn set_keep_alive_interval(&self, interval: Duration) {
        self.state.lock().keep_alive_interval = interval;
    }

    /// Update a single 0-based channel (`0..512`) on `universe_id`.
    pub fn set_channel(&self, universe_id: u16, ch: usize, val: u8) {
        if let Some(slot) = self.state.lock().slots.get_mut(&universe_id) {
            slot.universe.set_channel(ch, val);
        }
    }

    /// Copy an entire 512-byte DMX frame into `universe_id`.
    pub fn apply_frame(&self, universe_id: u16, frame: &DmxFrame) {
        if let Some(slot) = self.state.lock().slots.get_mut(&universe_id) {
            slot.universe.apply_frame(frame);
        }
    }

    /// Reset all configured universes to zero.
    pub fn blackout_all(&self) {
        let mut guard = self.state.lock();
        for slot in guard.slots.values_mut() {
            slot.universe.blackout();
        }
    }

    /// Return a copy of `universe_id`'s current 512-byte frame, if configured.
    pub fn snapshot(&self, universe_id: u16) -> Option<DmxFrame> {
        self.state
            .lock()
            .slots
            .get(&universe_id)
            .map(|slot| slot.universe.snapshot())
    }

    /// Replace the active [`UniverseMap`], preserving existing frame buffers where IDs remain.
    pub fn reconfigure(&self, config: UniverseMap) {
        let mut guard = self.state.lock();
        guard.config = config;
        guard.sync_slots_with_config();
    }

    /// Ensure `universe_id` (`>= 1`) exists in the engine's configuration and runtime slots.
    pub fn ensure_universe(&self, universe_id: u16) -> bool {
        let mut guard = self.state.lock();
        if guard.config.ensure_universe(universe_id) {
            guard.sync_slots_with_config();
            true
        } else {
            false
        }
    }

    /// Atomically replace `config` and `outputs` without stopping the 44 Hz [`DmxLoop`].
    /// Calls `shutdown()` on replaced outputs so E1.31 Stream Termination is emitted.
    pub fn replace_outputs(&self, config: UniverseMap, outputs: Vec<Box<dyn DmxOutput>>) {
        let mut old_outputs = {
            let mut guard = self.state.lock();
            guard.config = config;
            guard.sync_slots_with_config();
            for slot in guard.slots.values_mut() {
                slot.last_sent = None;
            }
            std::mem::replace(&mut guard.outputs, outputs)
        };
        for out in &mut old_outputs {
            out.shutdown();
        }
    }

    /// Flush all dirty or keep-alive-due universes to registered outputs.
    pub fn flush_once(&self) {
        Self::flush_state(&self.state, Instant::now());
    }

    fn flush_state(state: &Arc<Mutex<EngineState>>, now: Instant) {
        let mut guard = state.lock();
        let keep_alive = guard.keep_alive_interval;
        let EngineState {
            config,
            slots,
            outputs,
            ..
        } = &mut *guard;

        let mut any_sent = false;
        for (&uid, slot) in slots.iter_mut() {
            let Some(cfg) = config.get(uid) else {
                continue;
            };
            if cfg.protocols().is_empty() {
                continue;
            }

            let current = *slot.universe.as_slice();
            let dirty = slot.last_sent.as_ref() != Some(&current);
            let due_keep_alive = slot
                .last_sent_at
                .is_none_or(|t| now.duration_since(t) >= keep_alive);

            if dirty || due_keep_alive {
                any_sent = true;
                for out in outputs.iter_mut() {
                    if out.protocol().is_none_or(|p| cfg.protocols().contains(&p)) {
                        let _ = out.send_frame(uid, &current);
                    }
                }
                slot.last_sent = Some(current);
                slot.last_sent_at = Some(now);
            }
        }
        if any_sent {
            for out in outputs.iter_mut() {
                let _ = out.flush_sync();
            }
        }
    }

    /// Start the real-time DMX loop at `hz` Hz (e.g. `44.0`).
    pub fn start(&mut self, hz: f64) -> Result<(), TransportError> {
        if self.loop_handle.as_ref().is_some_and(DmxLoop::is_running) {
            return Err(TransportError::AlreadyRunning);
        }
        let state = Arc::clone(&self.state);
        let handle = DmxLoop::start(hz, move || {
            Self::flush_state(&state, Instant::now());
        })?;
        self.loop_handle = Some(handle);
        Ok(())
    }

    /// Stop the real-time DMX loop cleanly and notify outputs to shut down.
    pub fn stop(&mut self) {
        if let Some(mut handle) = self.loop_handle.take() {
            handle.stop();
        }
        let mut guard = self.state.lock();
        for out in guard.outputs.iter_mut() {
            out.shutdown();
        }
    }

    /// Return timing statistics for the active DMX loop, if running.
    pub fn stats(&self) -> Option<DmxLoopStats> {
        self.loop_handle.as_ref().map(DmxLoop::stats)
    }
}

impl Drop for DmxEngine {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{Protocol, UniverseConfig};

    struct MockOutput {
        sent: Arc<Mutex<Vec<(u16, DmxFrame)>>>,
    }

    impl DmxOutput for MockOutput {
        fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError> {
            self.sent.lock().push((universe, *frame));
            Ok(())
        }
    }

    #[test]
    fn dmx_engine_sends_on_change_keepalive_blackout_and_reconfigure() {
        let mut map = UniverseMap::new();
        let mut u1 = UniverseConfig::new(1);
        u1.enable(Protocol::Sacn).expect("enable sacn on u1");
        map.insert(u1);
        // Universe 2 has no active protocols -> should not be emitted
        map.insert(UniverseConfig::new(2));

        let engine = DmxEngine::new(map);
        engine.set_keep_alive_interval(Duration::from_millis(20));
        let sent = Arc::new(Mutex::new(Vec::new()));
        engine.add_output(Box::new(MockOutput {
            sent: Arc::clone(&sent),
        }));

        // Initial flush emits universe 1 once
        engine.flush_once();
        assert_eq!(sent.lock().len(), 1);
        assert_eq!(sent.lock()[0].0, 1);

        // Immediate second flush without changes does not re-emit
        engine.flush_once();
        assert_eq!(sent.lock().len(), 1);

        // Channel change triggers immediate emit
        engine.set_channel(1, 0, 255);
        engine.flush_once();
        assert_eq!(sent.lock().len(), 2);
        assert_eq!(sent.lock()[1].1[0], 255);

        // Keep-alive triggers emit after interval
        std::thread::sleep(Duration::from_millis(25));
        engine.flush_once();
        assert_eq!(sent.lock().len(), 3);

        // Blackout clears and emits
        engine.blackout_all();
        engine.flush_once();
        assert_eq!(sent.lock().len(), 4);
        assert_eq!(sent.lock()[3].1[0], 0);

        // Reconfigure drops universe 2 and adds universe 3
        let mut map2 = UniverseMap::new();
        let mut u3 = UniverseConfig::new(3);
        u3.enable(Protocol::ArtNet).expect("enable artnet on u3");
        map2.insert(u3);
        engine.reconfigure(map2);
        assert!(engine.snapshot(2).is_none());
        assert!(engine.snapshot(3).is_some());
        engine.flush_once();
        assert_eq!(sent.lock().last().map(|x| x.0), Some(3));
    }

    struct FilteredOutput {
        proto: Protocol,
        sent: Arc<Mutex<Vec<u16>>>,
    }

    impl DmxOutput for FilteredOutput {
        fn protocol(&self) -> Option<Protocol> {
            Some(self.proto)
        }

        fn send_frame(&mut self, universe: u16, _frame: &DmxFrame) -> Result<(), TransportError> {
            self.sent.lock().push(universe);
            Ok(())
        }
    }

    #[test]
    fn dmx_engine_filters_outputs_by_protocol_and_ensures_universe() {
        let mut map = UniverseMap::new();
        let mut u1 = UniverseConfig::new(1);
        u1.enable(Protocol::Sacn).expect("enable sacn on u1");
        map.insert(u1);

        let engine = DmxEngine::new(map);
        let art_sent = Arc::new(Mutex::new(Vec::new()));
        let sacn_sent = Arc::new(Mutex::new(Vec::new()));
        engine.add_output(Box::new(FilteredOutput {
            proto: Protocol::ArtNet,
            sent: Arc::clone(&art_sent),
        }));
        engine.add_output(Box::new(FilteredOutput {
            proto: Protocol::Sacn,
            sent: Arc::clone(&sacn_sent),
        }));

        engine.flush_once();
        assert!(art_sent.lock().is_empty());
        assert_eq!(*sacn_sent.lock(), vec![1]);

        assert!(engine.ensure_universe(5));
        engine.flush_once();
        assert_eq!(*art_sent.lock(), vec![5]);
        assert_eq!(*sacn_sent.lock(), vec![1, 5]);
    }

    #[test]
    fn dmx_engine_replace_outputs_hot_reloads_without_stopping_loop() {
        let mut map = UniverseMap::new();
        let mut u1 = UniverseConfig::new(1);
        u1.enable(Protocol::Sacn).expect("enable sacn");
        map.insert(u1);

        let mut engine = DmxEngine::new(map.clone());
        let sent_a = Arc::new(Mutex::new(Vec::new()));
        engine.add_output(Box::new(FilteredOutput {
            proto: Protocol::Sacn,
            sent: Arc::clone(&sent_a),
        }));
        let wait_for_frames = |sent: &Arc<Mutex<Vec<u16>>>| {
            let deadline = std::time::Instant::now() + Duration::from_millis(500);
            while std::time::Instant::now() < deadline {
                if !sent.lock().is_empty() {
                    return true;
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            !sent.lock().is_empty()
        };

        engine.set_channel(1, 0, 123);
        engine.start(44.0).expect("start loop");
        assert!(wait_for_frames(&sent_a));

        let sent_b = Arc::new(Mutex::new(Vec::new()));
        engine.replace_outputs(
            map,
            vec![Box::new(FilteredOutput {
                proto: Protocol::Sacn,
                sent: Arc::clone(&sent_b),
            })],
        );
        assert!(wait_for_frames(&sent_b));
        let frame = engine.snapshot(1).expect("snapshot");
        assert_eq!(frame[0], 123);
        engine.stop();
    }

    #[test]
    fn dmx_engine_replace_outputs_calls_shutdown_on_old_outputs() {
        struct ShutdownOutput {
            shutdown_called: Arc<std::sync::atomic::AtomicBool>,
        }
        impl DmxOutput for ShutdownOutput {
            fn send_frame(&mut self, _u: u16, _f: &DmxFrame) -> Result<(), TransportError> {
                Ok(())
            }
            fn shutdown(&mut self) {
                self.shutdown_called
                    .store(true, std::sync::atomic::Ordering::SeqCst);
            }
        }

        let map = UniverseMap::new();
        let engine = DmxEngine::new(map.clone());
        let flag = Arc::new(std::sync::atomic::AtomicBool::new(false));
        engine.add_output(Box::new(ShutdownOutput {
            shutdown_called: Arc::clone(&flag),
        }));
        engine.replace_outputs(map, Vec::new());
        assert!(flag.load(std::sync::atomic::Ordering::SeqCst));
    }
}
