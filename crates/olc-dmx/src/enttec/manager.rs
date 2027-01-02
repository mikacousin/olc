//! Managed Enttec DMX USB Pro / Mk2 serial connection with hotplug auto-reconnect.

use std::io::Write;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use parking_lot::Mutex;

use crate::config::Protocol;
use crate::engine::DmxOutput;
use crate::enttec::discovery::discover_enttec_ports;
use crate::enttec::protocol::encode_dmx_frame;
use crate::enttec::transport::{SharedSerialWriter, open_enttec_serial, resolve_port_name};
use crate::transport_error::TransportError;
use crate::universe::DmxFrame;

const DEFAULT_RECONNECT_INTERVAL: Duration = Duration::from_secs(2);

/// Current hardware connection state for an Enttec serial port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnttecPortStatus {
    Connected { port: String },
    Reconnecting { port: String, error: String },
    Disconnected { port: String, error: String },
}

/// Connection lifecycle events emitted by [`EnttecPortManager`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EnttecEvent {
    Connected { port: String },
    ConnectFailed { port: String, error: String },
    Disconnected { port: String, error: String },
}

/// Injectable serial opener signature used by [`EnttecPortManager`].
pub type SerialOpener =
    Arc<dyn Fn(&str, bool) -> Result<SharedSerialWriter, TransportError> + Send + Sync>;

struct PortState {
    writer: Option<SharedSerialWriter>,
    status: EnttecPortStatus,
    events: Vec<EnttecEvent>,
    resolved_port: Option<String>,
}

/// Manages one physical Enttec USB Pro / Mk2 port with automatic reconnection.
pub struct EnttecPortManager {
    configured_port: String,
    is_mk2: bool,
    state: Arc<Mutex<PortState>>,
    stop_flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl EnttecPortManager {
    /// Start managing `configured_port` (e.g. `"Auto-detect"` or `"/dev/ttyUSB0"`).
    pub fn start(configured_port: String, is_mk2: bool) -> Arc<Self> {
        let opener: SerialOpener = Arc::new(|cfg_port, mk2| {
            let detected = discover_enttec_ports();
            let resolved = resolve_port_name(cfg_port, &detected).ok_or_else(|| {
                TransportError::Io(std::io::Error::new(
                    std::io::ErrorKind::NotFound,
                    format!("No Enttec port found ({cfg_port})"),
                ))
            })?;
            let detected_mk2 = detected
                .iter()
                .any(|p| p.port_name == resolved && p.is_mk2());
            open_enttec_serial(&resolved, mk2 || detected_mk2)
        });
        Self::start_with_opener(configured_port, is_mk2, DEFAULT_RECONNECT_INTERVAL, opener)
    }

    /// Start managing `configured_port` with a custom `opener` and `reconnect_interval`.
    pub fn start_with_opener(
        configured_port: String,
        is_mk2: bool,
        reconnect_interval: Duration,
        opener: SerialOpener,
    ) -> Arc<Self> {
        let initial = opener(&configured_port, is_mk2);
        let initial_state = match initial {
            Ok(writer) => PortState {
                writer: Some(writer),
                status: EnttecPortStatus::Connected {
                    port: configured_port.clone(),
                },
                events: vec![EnttecEvent::Connected {
                    port: configured_port.clone(),
                }],
                resolved_port: Some(configured_port.clone()),
            },
            Err(err) => {
                let msg = err.to_string();
                PortState {
                    writer: None,
                    status: EnttecPortStatus::Reconnecting {
                        port: configured_port.clone(),
                        error: msg.clone(),
                    },
                    events: vec![EnttecEvent::ConnectFailed {
                        port: configured_port.clone(),
                        error: msg,
                    }],
                    resolved_port: None,
                }
            }
        };

        let state = Arc::new(Mutex::new(initial_state));
        let stop_flag = Arc::new(AtomicBool::new(false));

        let state_clone = Arc::clone(&state);
        let stop_clone = Arc::clone(&stop_flag);
        let port_clone = configured_port.clone();

        let thread = thread::Builder::new()
            .name("olc-enttec-reconnect".to_string())
            .spawn(move || {
                let mut last_attempt = Instant::now();
                while !stop_clone.load(Ordering::Relaxed) {
                    thread::sleep(Duration::from_millis(50));
                    if stop_clone.load(Ordering::Relaxed) {
                        break;
                    }
                    let needs_reconnect = state_clone.lock().writer.is_none();
                    if needs_reconnect && last_attempt.elapsed() >= reconnect_interval {
                        last_attempt = Instant::now();
                        match opener(&port_clone, is_mk2) {
                            Ok(writer) => {
                                let mut guard = state_clone.lock();
                                guard.writer = Some(writer);
                                guard.status = EnttecPortStatus::Connected {
                                    port: port_clone.clone(),
                                };
                                guard.resolved_port = Some(port_clone.clone());
                                guard.events.push(EnttecEvent::Connected {
                                    port: port_clone.clone(),
                                });
                            }
                            Err(err) => {
                                let mut guard = state_clone.lock();
                                guard.status = EnttecPortStatus::Reconnecting {
                                    port: port_clone.clone(),
                                    error: err.to_string(),
                                };
                            }
                        }
                    }
                }
            })
            .ok();

        Arc::new(Self {
            configured_port,
            is_mk2,
            state,
            stop_flag,
            thread,
        })
    }

    /// Return the configured port string.
    pub fn configured_port(&self) -> &str {
        &self.configured_port
    }

    /// Return whether this manager was initialized with Mk2 mode enabled.
    pub fn is_mk2(&self) -> bool {
        self.is_mk2
    }

    /// Return the current connection status.
    pub fn status(&self) -> EnttecPortStatus {
        self.state.lock().status.clone()
    }

    /// Drain all pending lifecycle events.
    pub fn drain_events(&self) -> Vec<EnttecEvent> {
        let mut guard = self.state.lock();
        std::mem::take(&mut guard.events)
    }

    /// Encode and send a DMX frame to `port_index` (`1` or `2`).
    ///
    /// Returns `Ok(())` without blocking if the dongle is currently disconnected/reconnecting.
    pub fn write_frame(&self, port_index: u8, frame: &DmxFrame) -> Result<(), TransportError> {
        let mut writer = {
            let guard = self.state.lock();
            match &guard.writer {
                Some(w) => w.clone(),
                None => return Ok(()),
            }
        };

        let encoded = encode_dmx_frame(port_index, frame);
        let write_res = writer.write_all(&encoded).and_then(|()| writer.flush());
        if let Err(err) = write_res {
            let msg = err.to_string();
            let mut guard = self.state.lock();
            guard.writer = None;
            guard.status = EnttecPortStatus::Reconnecting {
                port: self.configured_port.clone(),
                error: msg.clone(),
            };
            guard.events.push(EnttecEvent::Disconnected {
                port: self.configured_port.clone(),
                error: msg,
            });
            return Err(err.into());
        }
        Ok(())
    }
}

impl Drop for EnttecPortManager {
    fn drop(&mut self) {
        self.stop_flag.store(true, Ordering::Relaxed);
        if let Some(handle) = self.thread.take() {
            let _ = handle.join();
        }
    }
}

/// [`DmxOutput`] adapter delegating to a shared [`EnttecPortManager`].
pub struct ManagedEnttecOutput {
    universe: u16,
    port_index: u8,
    manager: Arc<EnttecPortManager>,
}

impl ManagedEnttecOutput {
    /// Create a managed Enttec output for `universe` on `port_index` (`1` or `2`).
    pub fn new(universe: u16, port_index: u8, manager: Arc<EnttecPortManager>) -> Self {
        Self {
            universe,
            port_index,
            manager,
        }
    }
}

impl DmxOutput for ManagedEnttecOutput {
    fn protocol(&self) -> Option<Protocol> {
        Some(Protocol::DmxUsbPro)
    }

    fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError> {
        if universe != self.universe {
            return Ok(());
        }
        self.manager.write_frame(self.port_index, frame)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;

    use super::*;

    struct FlakyWriter {
        fail_after: usize,
        writes: Arc<AtomicUsize>,
        delivered: Arc<Mutex<Vec<Vec<u8>>>>,
    }

    impl Write for FlakyWriter {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            let n = self.writes.fetch_add(1, Ordering::SeqCst);
            if n == self.fail_after {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::BrokenPipe,
                    "USB unplugged",
                ));
            }
            self.delivered.lock().push(buf.to_vec());
            Ok(buf.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn enttec_port_manager_reconnects_after_write_error() {
        let writes = Arc::new(AtomicUsize::new(0));
        let delivered = Arc::new(Mutex::new(Vec::new()));
        let open_count = Arc::new(AtomicUsize::new(0));

        let w_clone = Arc::clone(&writes);
        let d_clone = Arc::clone(&delivered);
        let o_clone = Arc::clone(&open_count);

        let opener: SerialOpener = Arc::new(move |_port, _mk2| {
            let idx = o_clone.fetch_add(1, Ordering::SeqCst);
            let fail_after = if idx == 0 { 1 } else { usize::MAX };
            Ok(SharedSerialWriter::new(Box::new(FlakyWriter {
                fail_after,
                writes: Arc::clone(&w_clone),
                delivered: Arc::clone(&d_clone),
            })))
        });

        let mgr = EnttecPortManager::start_with_opener(
            "/dev/ttyUSB0".into(),
            false,
            Duration::from_millis(20),
            opener,
        );
        assert!(matches!(mgr.status(), EnttecPortStatus::Connected { .. }));

        let mut out = ManagedEnttecOutput::new(1, 1, Arc::clone(&mgr));
        let mut frame = [0u8; 512];
        frame[0] = 42;

        // First write succeeds
        out.send_frame(1, &frame).expect("first frame succeeds");
        // Second write fails -> triggers Reconnecting + Disconnected event
        assert!(out.send_frame(1, &frame).is_err());
        assert!(matches!(
            mgr.status(),
            EnttecPortStatus::Reconnecting { .. }
        ));

        // Wait for automatic reconnect
        for _ in 0..25 {
            if matches!(mgr.status(), EnttecPortStatus::Connected { .. }) {
                break;
            }
            thread::sleep(Duration::from_millis(20));
        }
        assert!(matches!(mgr.status(), EnttecPortStatus::Connected { .. }));

        // Subsequent write succeeds on recovered handle
        frame[0] = 99;
        out.send_frame(1, &frame).expect("recovered frame succeeds");
        assert_eq!(delivered.lock().len(), 2);

        let events = mgr.drain_events();
        assert!(events.contains(&EnttecEvent::Connected {
            port: "/dev/ttyUSB0".into()
        }));
        assert!(
            events
                .iter()
                .any(|e| matches!(e, EnttecEvent::Disconnected { .. }))
        );
    }
}
