//! OS hardware MIDI port enumeration and non-blocking I/O abstraction.

use std::collections::VecDeque;
use std::io::Read;

use crate::midi::message::{MidiMessage, decode_midi, encode_midi};

/// Metadata for a discovered OS MIDI port.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MidiPortInfo {
    pub id: String,
    pub name: String,
}

/// Cross-platform MIDI port backend trait.
pub trait MidiPortBackend: Send {
    /// Enumerate available MIDI input ports.
    fn list_inputs(&self) -> Vec<MidiPortInfo>;
    /// Enumerate available MIDI output ports.
    fn list_outputs(&self) -> Vec<MidiPortInfo>;
    /// Poll all pending incoming [`MidiMessage`]s without blocking.
    fn poll_incoming(&mut self) -> Vec<MidiMessage>;
    /// Send an outgoing [`MidiMessage`] to the currently opened output port.
    fn send_outgoing(&mut self, msg: &MidiMessage) -> std::io::Result<()>;
}

/// Pure-Rust OS MIDI backend (reads Linux `/dev/snd/midiC*D*` rawmidi devices; safe stub on other OSes).
#[derive(Debug, Default)]
pub struct OsMidiBackend {
    input_file: Option<std::fs::File>,
    output_file: Option<std::fs::File>,
    rx_buf: Vec<u8>,
}

impl OsMidiBackend {
    /// Create a new idle OS MIDI backend.
    pub fn new() -> Self {
        Self::default()
    }

    /// Open a raw MIDI device path (e.g. `/dev/snd/midiC0D0`) for reading/writing.
    pub fn open_device(&mut self, path: &str) -> std::io::Result<()> {
        let f_in = std::fs::OpenOptions::new().read(true).open(path)?;
        let f_out = std::fs::OpenOptions::new().write(true).open(path).ok();
        self.input_file = Some(f_in);
        self.output_file = f_out;
        Ok(())
    }

    /// Close any open MIDI device handles.
    pub fn close(&mut self) {
        self.input_file = None;
        self.output_file = None;
        self.rx_buf.clear();
    }
}

impl MidiPortBackend for OsMidiBackend {
    fn list_inputs(&self) -> Vec<MidiPortInfo> {
        discover_rawmidi_ports()
    }

    fn list_outputs(&self) -> Vec<MidiPortInfo> {
        discover_rawmidi_ports()
    }

    fn poll_incoming(&mut self) -> Vec<MidiMessage> {
        let Some(file) = self.input_file.as_mut() else {
            return Vec::new();
        };
        let mut tmp = [0u8; 256];
        match file.read(&mut tmp) {
            Ok(n) if n > 0 => self.rx_buf.extend_from_slice(&tmp[..n]),
            _ => return Vec::new(),
        }
        let mut out = Vec::new();
        // Decode 3-byte standard MIDI messages when buffered.
        while self.rx_buf.len() >= 3 {
            if let Ok(msg) = decode_midi(&self.rx_buf[..3]) {
                out.push(msg);
                self.rx_buf.drain(..3);
            } else {
                self.rx_buf.remove(0);
            }
        }
        out
    }

    fn send_outgoing(&mut self, msg: &MidiMessage) -> std::io::Result<()> {
        use std::io::Write;
        let Some(file) = self.output_file.as_mut() else {
            return Ok(());
        };
        let bytes = encode_midi(msg);
        file.write_all(&bytes)?;
        file.flush()
    }
}

fn discover_rawmidi_ports() -> Vec<MidiPortInfo> {
    #[cfg(target_os = "linux")]
    {
        let mut ports = Vec::new();
        if let Ok(entries) = std::fs::read_dir("/dev/snd") {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().to_string();
                if name.starts_with("midi") {
                    ports.push(MidiPortInfo {
                        id: entry.path().to_string_lossy().to_string(),
                        name: format!("ALSA RawMIDI ({name})"),
                    });
                }
            }
        }
        ports.sort_by(|a, b| a.id.cmp(&b.id));
        ports
    }
    #[cfg(not(target_os = "linux"))]
    {
        Vec::new()
    }
}

/// In-memory loopback MIDI backend for deterministic testing.
#[derive(Debug, Default)]
pub struct LoopbackMidiBackend {
    pub incoming: VecDeque<MidiMessage>,
    pub outgoing: Vec<MidiMessage>,
}

impl MidiPortBackend for LoopbackMidiBackend {
    fn list_inputs(&self) -> Vec<MidiPortInfo> {
        vec![MidiPortInfo {
            id: "loopback:in".into(),
            name: "Loopback MIDI In".into(),
        }]
    }

    fn list_outputs(&self) -> Vec<MidiPortInfo> {
        vec![MidiPortInfo {
            id: "loopback:out".into(),
            name: "Loopback MIDI Out".into(),
        }]
    }

    fn poll_incoming(&mut self) -> Vec<MidiMessage> {
        self.incoming.drain(..).collect()
    }

    fn send_outgoing(&mut self, msg: &MidiMessage) -> std::io::Result<()> {
        self.outgoing.push(msg.clone());
        Ok(())
    }
}
