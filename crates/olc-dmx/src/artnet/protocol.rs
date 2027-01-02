//! Art-Net 4 binary packet encoding, decoding, and sequence tracking.

use std::net::Ipv4Addr;
use std::time::{Duration, Instant};

use thiserror::Error;

/// Standard Art-Net UDP port (`0x1936`).
pub const ARTNET_PORT: u16 = 6454;

/// 8-byte Art-Net header magic.
pub const ARTNET_HEADER: [u8; 8] = *b"Art-Net\0";

/// Art-Net 4 protocol revision (`14`).
pub const PROTOCOL_VERSION: u16 = 14;

/// Art-Net packet operation codes (little-endian on the wire).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpCode {
    OpPoll,
    OpPollReply,
    OpDmx,
    OpSync,
    OpAddress,
    OpInput,
    Unknown(u16),
}

impl OpCode {
    /// Convert a raw 16-bit OpCode to [`OpCode`].
    pub fn from_u16(raw: u16) -> Self {
        match raw {
            0x2000 => Self::OpPoll,
            0x2100 => Self::OpPollReply,
            0x5000 => Self::OpDmx,
            0x5200 => Self::OpSync,
            0x6000 => Self::OpAddress,
            0x7000 => Self::OpInput,
            other => Self::Unknown(other),
        }
    }

    /// Return the raw 16-bit OpCode value.
    pub fn to_u16(self) -> u16 {
        match self {
            Self::OpPoll => 0x2000,
            Self::OpPollReply => 0x2100,
            Self::OpDmx => 0x5000,
            Self::OpSync => 0x5200,
            Self::OpAddress => 0x6000,
            Self::OpInput => 0x7000,
            Self::Unknown(v) => v,
        }
    }
}

/// Errors returned when decoding an Art-Net packet.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ArtNetDecodeError {
    #[error("packet too short ({actual} bytes, minimum {min})")]
    TooShort { actual: usize, min: usize },
    #[error("invalid Art-Net header")]
    InvalidHeader,
    #[error("unexpected OpCode: expected 0x{expected:04x}, got 0x{actual:04x}")]
    UnexpectedOpCode { expected: u16, actual: u16 },
    #[error("unsupported Art-Net protocol version: {0}")]
    UnsupportedVersion(u16),
    #[error("ArtDmx payload length mismatch: header declares {declared}, packet has {actual}")]
    LengthMismatch { declared: usize, actual: usize },
}

fn read_u16_le(buf: &[u8], offset: usize) -> Option<u16> {
    let s = buf.get(offset..offset + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u16_be(buf: &[u8], offset: usize) -> Option<u16> {
    let s = buf.get(offset..offset + 2)?;
    Some(u16::from_be_bytes([s[0], s[1]]))
}

fn read_u32_be(buf: &[u8], offset: usize) -> Option<u32> {
    let s = buf.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([s[0], s[1], s[2], s[3]]))
}

fn encode_fixed_str<const N: usize>(s: &str) -> [u8; N] {
    let mut out = [0u8; N];
    let bytes = s.as_bytes();
    let len = bytes.len().min(N);
    out[..len].copy_from_slice(&bytes[..len]);
    out
}

fn decode_fixed_str(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

/// Inspect the Art-Net header and return its [`OpCode`].
pub fn peek_opcode(buf: &[u8]) -> Result<OpCode, ArtNetDecodeError> {
    if buf.len() < 10 {
        return Err(ArtNetDecodeError::TooShort {
            actual: buf.len(),
            min: 10,
        });
    }
    if buf.get(..8) != Some(&ARTNET_HEADER) {
        return Err(ArtNetDecodeError::InvalidHeader);
    }
    let raw = read_u16_le(buf, 8).unwrap_or(0);
    Ok(OpCode::from_u16(raw))
}

fn validate_header(buf: &[u8], min_len: usize, expected: OpCode) -> Result<(), ArtNetDecodeError> {
    if buf.len() < min_len {
        return Err(ArtNetDecodeError::TooShort {
            actual: buf.len(),
            min: min_len,
        });
    }
    let op = peek_opcode(buf)?;
    if op != expected {
        return Err(ArtNetDecodeError::UnexpectedOpCode {
            expected: expected.to_u16(),
            actual: op.to_u16(),
        });
    }
    Ok(())
}

/// ArtDmx packet carrying up to 512 DMX512 channels for one universe.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtDmx {
    pub sequence: u8,
    pub physical: u8,
    pub universe: u16,
    pub data: Vec<u8>,
}

impl ArtDmx {
    /// Encode this `ArtDmx` packet into wire bytes (18-byte header + DMX payload).
    pub fn encode(&self) -> Vec<u8> {
        let len = self.data.len().min(512);
        let mut out = Vec::with_capacity(18 + len);
        out.extend_from_slice(&ARTNET_HEADER);
        out.extend_from_slice(&OpCode::OpDmx.to_u16().to_le_bytes());
        out.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
        out.push(self.sequence);
        out.push(self.physical);
        out.push((self.universe & 0xFF) as u8); // SubUni
        out.push((self.universe >> 8) as u8); // Net
        out.extend_from_slice(&(len as u16).to_be_bytes());
        out.extend_from_slice(&self.data[..len]);
        out
    }

    /// Decode an `ArtDmx` packet from wire bytes.
    pub fn decode(buf: &[u8]) -> Result<Self, ArtNetDecodeError> {
        validate_header(buf, 20, OpCode::OpDmx)?;
        let ver = read_u16_be(buf, 10).unwrap_or(0);
        if ver != PROTOCOL_VERSION {
            return Err(ArtNetDecodeError::UnsupportedVersion(ver));
        }
        let sequence = buf[12];
        let physical = buf[13];
        let subuni = u16::from(buf[14]);
        let net = u16::from(buf[15]);
        let universe = (net << 8) | subuni;
        let declared = usize::from(read_u16_be(buf, 16).unwrap_or(0));
        let payload = &buf[18..];
        if payload.len() != declared {
            return Err(ArtNetDecodeError::LengthMismatch {
                declared,
                actual: payload.len(),
            });
        }
        Ok(Self {
            sequence,
            physical,
            universe,
            data: payload.to_vec(),
        })
    }
}

/// ArtPoll discovery request packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtPoll {
    pub flags: u8,
    pub diag_priority: u8,
}

impl Default for ArtPoll {
    fn default() -> Self {
        Self {
            flags: 0b0000_0010,
            diag_priority: 0x10, // DP_LOW
        }
    }
}

impl ArtPoll {
    /// Encode this `ArtPoll` packet into 14 wire bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(14);
        out.extend_from_slice(&ARTNET_HEADER);
        out.extend_from_slice(&OpCode::OpPoll.to_u16().to_le_bytes());
        out.extend_from_slice(&PROTOCOL_VERSION.to_be_bytes());
        out.push(self.flags);
        out.push(self.diag_priority);
        out
    }

    /// Decode an `ArtPoll` packet from wire bytes.
    pub fn decode(buf: &[u8]) -> Result<Self, ArtNetDecodeError> {
        validate_header(buf, 14, OpCode::OpPoll)?;
        let ver = read_u16_be(buf, 10).unwrap_or(0);
        if ver != PROTOCOL_VERSION {
            return Err(ArtNetDecodeError::UnsupportedVersion(ver));
        }
        Ok(Self {
            flags: buf[12],
            diag_priority: buf[13],
        })
    }
}

/// ArtSync frame synchronization packet (14 bytes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ArtSync;

impl ArtSync {
    /// Encode an `ArtSync` packet into 14 wire bytes.
    pub fn encode(self) -> [u8; 14] {
        let mut out = [0u8; 14];
        out[..8].copy_from_slice(&ARTNET_HEADER);
        out[8..10].copy_from_slice(&OpCode::OpSync.to_u16().to_le_bytes());
        out[10..12].copy_from_slice(&PROTOCOL_VERSION.to_be_bytes());
        out
    }

    /// Decode an `ArtSync` packet from wire bytes.
    pub fn decode(buf: &[u8]) -> Result<Self, ArtNetDecodeError> {
        validate_header(buf, 14, OpCode::OpSync)?;
        let ver = read_u16_be(buf, 10).unwrap_or(0);
        if ver != PROTOCOL_VERSION {
            return Err(ArtNetDecodeError::UnsupportedVersion(ver));
        }
        Ok(Self)
    }
}

/// ArtPollReply node status and port announcement packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ArtPollReply {
    pub ip: Ipv4Addr,
    pub port: u16,
    pub firmware: u16,
    pub net_switch: u8,
    pub sub_switch: u8,
    pub oem: u16,
    pub status: u8,
    pub esta: u16,
    pub short_name: String,
    pub long_name: String,
    pub node_report: String,
    pub num_ports: u16,
    pub port_types: [u8; 4],
    pub good_input: [u8; 4],
    pub good_output_a: [u8; 4],
    pub sw_in: [u8; 4],
    pub sw_out: [u8; 4],
    pub style: u8,
    pub mac: [u8; 6],
    pub bind_index: u8,
}

impl Default for ArtPollReply {
    fn default() -> Self {
        Self {
            ip: Ipv4Addr::UNSPECIFIED,
            port: ARTNET_PORT,
            firmware: 0,
            net_switch: 0,
            sub_switch: 0,
            oem: 0xFFFF,
            status: 0xC0,
            esta: 0xFFFF,
            short_name: "olc".to_string(),
            long_name: "Open Lighting Console".to_string(),
            node_report: "#0001 [0000] OLC OK".to_string(),
            num_ports: 0,
            port_types: [0x85; 4],
            good_input: [0; 4],
            good_output_a: [0x80; 4],
            sw_in: [0; 4],
            sw_out: [0; 4],
            style: 0x01, // StController
            mac: [0; 6],
            bind_index: 0,
        }
    }
}

impl ArtPollReply {
    /// Encode this `ArtPollReply` into the standard 239-byte Art-Net 4 payload.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(239);
        out.extend_from_slice(&ARTNET_HEADER);
        out.extend_from_slice(&OpCode::OpPollReply.to_u16().to_le_bytes());
        out.extend_from_slice(&u32::from(self.ip).to_be_bytes());
        out.extend_from_slice(&self.port.to_le_bytes());
        out.extend_from_slice(&self.firmware.to_be_bytes());
        out.push(self.net_switch);
        out.push(self.sub_switch);
        out.extend_from_slice(&self.oem.to_be_bytes());
        out.push(0); // UBEA
        out.push(self.status);
        out.extend_from_slice(&self.esta.to_le_bytes());
        out.extend_from_slice(&encode_fixed_str::<18>(&self.short_name));
        out.extend_from_slice(&encode_fixed_str::<64>(&self.long_name));
        out.extend_from_slice(&encode_fixed_str::<64>(&self.node_report));
        out.extend_from_slice(&self.num_ports.to_be_bytes());
        out.extend_from_slice(&self.port_types);
        out.extend_from_slice(&self.good_input);
        out.extend_from_slice(&self.good_output_a);
        out.extend_from_slice(&self.sw_in);
        out.extend_from_slice(&self.sw_out);
        out.extend_from_slice(&[0, 0, 0]); // acn_priority, sw_macro, sw_remote
        out.extend_from_slice(&[0, 0, 0]); // spare
        out.push(self.style);
        out.extend_from_slice(&self.mac);
        out.resize(239, 0);
        out[211] = self.bind_index;
        out
    }

    /// Decode an `ArtPollReply` from at least 207 wire bytes.
    pub fn decode(buf: &[u8]) -> Result<Self, ArtNetDecodeError> {
        validate_header(buf, 207, OpCode::OpPollReply)?;
        let ip = Ipv4Addr::from(read_u32_be(buf, 10).unwrap_or(0));
        let port = read_u16_le(buf, 14).unwrap_or(ARTNET_PORT);
        let firmware = read_u16_be(buf, 16).unwrap_or(0);
        let net_switch = buf[18];
        let sub_switch = buf[19];
        let oem = read_u16_be(buf, 20).unwrap_or(0xFFFF);
        let status = buf[23];
        let esta = read_u16_le(buf, 24).unwrap_or(0xFFFF);
        let short_name = decode_fixed_str(&buf[26..44]);
        let long_name = decode_fixed_str(&buf[44..108]);
        let node_report = decode_fixed_str(&buf[108..172]);
        let num_ports = read_u16_be(buf, 172).unwrap_or(0);

        let mut port_types = [0u8; 4];
        port_types.copy_from_slice(&buf[174..178]);
        let mut good_input = [0u8; 4];
        good_input.copy_from_slice(&buf[178..182]);
        let mut good_output_a = [0u8; 4];
        good_output_a.copy_from_slice(&buf[182..186]);
        let mut sw_in = [0u8; 4];
        sw_in.copy_from_slice(&buf[186..190]);
        let mut sw_out = [0u8; 4];
        sw_out.copy_from_slice(&buf[190..194]);
        let style = buf[200];
        let mut mac = [0u8; 6];
        mac.copy_from_slice(&buf[201..207]);
        let bind_index = buf.get(211).copied().unwrap_or(0);

        Ok(Self {
            ip,
            port,
            firmware,
            net_switch,
            sub_switch,
            oem,
            status,
            esta,
            short_name,
            long_name,
            node_report,
            num_ports,
            port_types,
            good_input,
            good_output_a,
            sw_in,
            sw_out,
            style,
            mac,
            bind_index,
        })
    }
}

/// Validates incoming `ArtDmx` sequence numbers (`1..=255`) with wrap-around handling.
#[derive(Debug, Clone)]
pub struct PacketTracker {
    last_seq: Option<u8>,
    last_time: Instant,
    reset_timeout: Duration,
}

impl PacketTracker {
    /// Create a sequence tracker resetting after `reset_timeout` of inactivity.
    pub fn new(reset_timeout: Duration) -> Self {
        Self {
            last_seq: None,
            last_time: Instant::now(),
            reset_timeout,
        }
    }

    /// Return `true` if `seq` should be accepted (`0` disables ordering per Art-Net spec).
    pub fn accept_at(&mut self, seq: u8, now: Instant) -> bool {
        if seq == 0 {
            return true;
        }
        let Some(prev) = self.last_seq else {
            self.last_seq = Some(seq);
            self.last_time = now;
            return true;
        };
        if now.duration_since(self.last_time) > self.reset_timeout {
            self.last_seq = Some(seq);
            self.last_time = now;
            return true;
        }

        let diff = (i16::from(seq) - i16::from(prev)).rem_euclid(255);
        let in_order = (1..=127).contains(&diff);

        if in_order {
            self.last_seq = Some(seq);
            self.last_time = now;
        }
        in_order
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn art_dmx_roundtrips_and_checks_length() {
        let pkt = ArtDmx {
            sequence: 42,
            physical: 1,
            universe: (3 << 8) | 0x25,
            data: vec![255, 128, 0, 64],
        };
        let raw = pkt.encode();
        assert_eq!(peek_opcode(&raw), Ok(OpCode::OpDmx));
        assert_eq!(ArtDmx::decode(&raw), Ok(pkt));

        assert_eq!(
            ArtDmx::decode(&raw[..raw.len() - 1]),
            Err(ArtNetDecodeError::LengthMismatch {
                declared: 4,
                actual: 3
            })
        );
    }

    #[test]
    fn art_poll_sync_and_reply_roundtrip() {
        let poll = ArtPoll::default();
        assert_eq!(ArtPoll::decode(&poll.encode()), Ok(poll));

        let sync = ArtSync;
        assert_eq!(ArtSync::decode(&sync.encode()), Ok(sync));

        let reply = ArtPollReply {
            ip: Ipv4Addr::new(192, 168, 1, 50),
            num_ports: 2,
            sw_in: [1, 2, 0, 0],
            mac: [0xDE, 0xAD, 0xBE, 0xEF, 0x00, 0x01],
            bind_index: 2,
            ..Default::default()
        };
        let raw = reply.encode();
        assert_eq!(raw.len(), 239);
        assert_eq!(ArtPollReply::decode(&raw), Ok(reply));
    }

    #[test]
    fn packet_tracker_handles_wraparound_and_timeout() {
        let t0 = Instant::now();
        let mut tr = PacketTracker::new(Duration::from_secs(5));
        assert!(tr.accept_at(0, t0));
        assert!(tr.accept_at(254, t0));
        assert!(tr.accept_at(255, t0));
        assert!(tr.accept_at(1, t0));
        assert!(!tr.accept_at(250, t0));
        assert!(tr.accept_at(250, t0 + Duration::from_secs(6)));
    }
}
