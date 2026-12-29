//! Enttec DMX USB Pro port resolution and [`DmxOutput`] writer adapter.

use std::io::Write;

use crate::engine::DmxOutput;
use crate::enttec::protocol::{FTDI_PID, FTDI_VID, encode_dmx_frame};
use crate::transport_error::TransportError;
use crate::universe::DmxFrame;

/// Metadata describing an enumerated serial port candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnttecPortInfo {
    pub port_name: String,
    pub vid: u16,
    pub pid: u16,
}

impl EnttecPortInfo {
    /// Return `true` if this USB-serial adapter matches FTDI VID/PID (`0x0403:0x6001`).
    pub fn is_ftdi_enttec(&self) -> bool {
        self.vid == FTDI_VID && self.pid == FTDI_PID
    }
}

/// Resolve `"Auto-detect"` to the first FTDI Enttec port, or return the explicit port name.
pub fn resolve_port_name(configured: &str, detected: &[EnttecPortInfo]) -> Option<String> {
    if configured == "Auto-detect" {
        return detected
            .iter()
            .find(|p| p.is_ftdi_enttec())
            .map(|p| p.port_name.clone());
    }
    let trimmed = configured.trim();
    if trimmed.is_empty() {
        None
    } else {
        Some(trimmed.to_string())
    }
}

/// Synchronous [`DmxOutput`] adapter framing DMX universes for an Enttec DMX USB Pro/Mk2 writer.
pub struct EnttecOutput<W: Write + Send> {
    universe: u16,
    port_index: u8,
    writer: W,
}

impl<W: Write + Send> EnttecOutput<W> {
    /// Create an Enttec output targeting `universe` on `port_index` (`1` or `2`).
    pub fn new(universe: u16, port_index: u8, writer: W) -> Self {
        Self {
            universe,
            port_index,
            writer,
        }
    }

    /// Consume the adapter and return the underlying writer.
    pub fn into_inner(self) -> W {
        self.writer
    }
}

impl<W: Write + Send> DmxOutput for EnttecOutput<W> {
    fn send_frame(&mut self, universe: u16, frame: &DmxFrame) -> Result<(), TransportError> {
        if universe != self.universe {
            return Ok(());
        }
        let encoded = encode_dmx_frame(self.port_index, frame);
        self.writer.write_all(&encoded)?;
        self.writer.flush()?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::enttec::protocol::{LABEL_SEND_DMX_PORT1, decode_frame};
    use crate::universe::NUM_CHANNELS;

    #[test]
    fn resolve_port_name_handles_autodetect_and_explicit() {
        let ports = vec![
            EnttecPortInfo {
                port_name: "/dev/ttyACM0".into(),
                vid: 0x1234,
                pid: 0x5678,
            },
            EnttecPortInfo {
                port_name: "/dev/ttyUSB0".into(),
                vid: FTDI_VID,
                pid: FTDI_PID,
            },
        ];
        assert_eq!(
            resolve_port_name("Auto-detect", &ports),
            Some("/dev/ttyUSB0".into())
        );
        assert_eq!(resolve_port_name("Auto-detect", &ports[..1]), None);
        assert_eq!(resolve_port_name("COM4", &ports), Some("COM4".into()));
        assert_eq!(resolve_port_name("  ", &ports), None);
    }

    #[test]
    fn enttec_output_writes_only_matching_universe() {
        let buf: Vec<u8> = Vec::new();
        let mut out = EnttecOutput::new(1, 1, buf);
        let mut frame = [0u8; NUM_CHANNELS];
        frame[0] = 255;
        frame[511] = 42;

        out.send_frame(2, &frame).expect("skip universe 2");
        out.send_frame(1, &frame).expect("write universe 1");

        let written = out.into_inner();
        let (label, payload) = decode_frame(&written).expect("valid enttec frame");
        assert_eq!(label, LABEL_SEND_DMX_PORT1);
        assert_eq!(payload.len(), 513);
        assert_eq!(payload[0], 0x00);
        assert_eq!(payload[1], 255);
        assert_eq!(payload[512], 42);
    }
}
