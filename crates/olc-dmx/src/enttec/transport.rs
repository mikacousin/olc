//! Enttec DMX USB Pro port resolution and [`DmxOutput`] writer adapter.

use std::io::Write;
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use serialport::{ClearBuffer, DataBits, Parity, StopBits};

use crate::config::Protocol;
use crate::engine::DmxOutput;
use crate::enttec::protocol::{FTDI_PID, FTDI_VID, encode_dmx_frame, encode_mk2_api2_init};
use crate::transport_error::TransportError;
use crate::universe::DmxFrame;

/// Metadata describing an enumerated serial port candidate.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EnttecPortInfo {
    pub port_name: String,
    pub vid: u16,
    pub pid: u16,
    pub product: Option<String>,
}

impl EnttecPortInfo {
    /// Return `true` if this USB-serial adapter matches FTDI VID/PID (`0x0403:0x6001`).
    pub fn is_ftdi_enttec(&self) -> bool {
        self.vid == FTDI_VID && self.pid == FTDI_PID
    }

    /// Return `true` if the USB product string identifies an Enttec DMX USB Pro Mk2.
    pub fn is_mk2(&self) -> bool {
        self.product.as_deref().is_some_and(|p| {
            let up = p.to_ascii_uppercase();
            up.contains("MK2") || up.contains("MK II")
        })
    }
}

/// Thread-safe shared serial writer allowing Port 1 and Port 2 on a Pro Mk2 to share one handle.
#[derive(Clone)]
pub struct SharedSerialWriter {
    inner: Arc<Mutex<Box<dyn Write + Send>>>,
}

impl SharedSerialWriter {
    /// Wrap any `Write + Send` sink in a shared mutex-protected writer.
    pub fn new(writer: Box<dyn Write + Send>) -> Self {
        Self {
            inner: Arc::new(Mutex::new(writer)),
        }
    }
}

impl Write for SharedSerialWriter {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        self.inner.lock().write(buf)
    }

    fn flush(&mut self) -> std::io::Result<()> {
        self.inner.lock().flush()
    }
}

/// Open and configure an Enttec DMX USB Pro / Mk2 serial port (`57600 8N1`, `RTS=false`).
pub fn open_enttec_serial(
    port_name: &str,
    is_mk2: bool,
) -> Result<SharedSerialWriter, TransportError> {
    let mut port = serialport::new(port_name, 57_600)
        .data_bits(DataBits::Eight)
        .parity(Parity::None)
        .stop_bits(StopBits::One)
        .timeout(Duration::from_millis(500))
        .open()
        .map_err(std::io::Error::other)?;

    let _ = port.write_request_to_send(false);
    let _ = port.clear(ClearBuffer::Input);

    if is_mk2 {
        std::thread::sleep(Duration::from_millis(150));
        let (key_frame, assign_frame) = encode_mk2_api2_init();
        port.write_all(&key_frame)?;
        port.flush()?;
        std::thread::sleep(Duration::from_millis(50));
        port.write_all(&assign_frame)?;
        port.flush()?;
    }

    Ok(SharedSerialWriter::new(port))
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
    fn protocol(&self) -> Option<Protocol> {
        Some(Protocol::DmxUsbPro)
    }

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
    use crate::enttec::protocol::{LABEL_SEND_DMX_PORT1, LABEL_SEND_DMX_PORT2, decode_frame};
    use crate::universe::NUM_CHANNELS;

    #[test]
    fn resolve_port_name_handles_autodetect_and_explicit() {
        let ports = vec![
            EnttecPortInfo {
                port_name: "/dev/ttyACM0".into(),
                vid: 0x1234,
                pid: 0x5678,
                product: None,
            },
            EnttecPortInfo {
                port_name: "/dev/ttyUSB0".into(),
                vid: FTDI_VID,
                pid: FTDI_PID,
                product: Some("DMX USB PRO".into()),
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

    #[derive(Clone, Default)]
    struct SharedBuf(Arc<Mutex<Vec<u8>>>);

    impl Write for SharedBuf {
        fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
            self.0.lock().extend_from_slice(buf);
            Ok(buf.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn shared_serial_writer_supports_mk2_port1_and_port2() {
        let backing = SharedBuf::default();
        let writer = SharedSerialWriter::new(Box::new(backing.clone()));
        let mut out1 = EnttecOutput::new(1, 1, writer.clone());
        let mut out2 = EnttecOutput::new(2, 2, writer);

        let mut f1 = [0u8; NUM_CHANNELS];
        f1[0] = 111;
        let mut f2 = [0u8; NUM_CHANNELS];
        f2[0] = 222;

        out1.send_frame(1, &f1).expect("send port 1");
        out2.send_frame(2, &f2).expect("send port 2");

        let bytes = backing.0.lock();
        let frame_len = 5 + 513;
        assert_eq!(bytes.len(), frame_len * 2);
        let (l1, p1) = decode_frame(&bytes[..frame_len]).expect("decode p1");
        let (l2, p2) = decode_frame(&bytes[frame_len..]).expect("decode p2");
        assert_eq!(l1, LABEL_SEND_DMX_PORT1);
        assert_eq!(p1[1], 111);
        assert_eq!(l2, LABEL_SEND_DMX_PORT2);
        assert_eq!(p2[1], 222);
    }
}
