//! ANSI E1.31 (sACN) binary packet encoding and decoding.

use std::net::Ipv4Addr;

use thiserror::Error;

/// Standard sACN UDP port.
pub const SACN_PORT: u16 = 5568;

/// ANSI E1.17 Root Layer preamble (16 bytes).
pub const PREAMBLE: [u8; 16] = *b"\x00\x10\x00\x00ASC-E1.17\x00\x00\x00";

/// Root Layer vector for E1.31 Data packets.
pub const VECTOR_ROOT_E131_DATA: u32 = 0x0000_0004;
/// Root Layer vector for E1.31 Extended (Sync / Discovery) packets.
pub const VECTOR_ROOT_E131_EXTENDED: u32 = 0x0000_0008;

/// Framing Layer vector for E1.31 Data packets.
pub const VECTOR_E131_DATA_PACKET: u32 = 0x0000_0002;
/// Framing Layer vector for E1.31 Synchronization packets.
pub const VECTOR_E131_EXTENDED_SYNCHRONIZATION: u32 = 0x0000_0001;
/// Framing Layer vector for E1.31 Universe Discovery packets.
pub const VECTOR_E131_EXTENDED_DISCOVERY: u32 = 0x0000_0002;

/// Discovery Layer vector for Universe List.
pub const VECTOR_UNIVERSE_DISCOVERY_UNIVERSE_LIST: u32 = 0x0000_0001;
/// Reserved universe used for E1.31 Universe Discovery.
pub const DISCOVERY_UNIVERSE: u16 = 64214;

/// Errors returned when decoding an sACN packet.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum SacnDecodeError {
    #[error("packet too short ({actual} bytes, minimum {min})")]
    TooShort { actual: usize, min: usize },
    #[error("invalid ACN root preamble")]
    InvalidPreamble,
    #[error("invalid sACN root vector: 0x{0:08x}")]
    InvalidRootVector(u32),
    #[error("invalid sACN framing vector: 0x{0:08x}")]
    InvalidFramingVector(u32),
    #[error("invalid DMP vector: 0x{0:02x}")]
    InvalidDmpVector(u8),
    #[error("invalid discovery layer vector: 0x{0:08x}")]
    InvalidDiscoveryVector(u32),
    #[error("priority out of range: {0}")]
    InvalidPriority(u8),
    #[error("unsupported DMX start code: 0x{0:02x}")]
    UnsupportedStartCode(u8),
    #[error("packet truncated: got {actual} bytes, expected {expected}")]
    Truncated { actual: usize, expected: usize },
    #[error("discovery universe list has odd byte remainder ({0})")]
    OddDiscoveryList(usize),
}

/// Return the IPv4 multicast address for sACN `universe` (`239.255.<hi>.<lo>`).
pub fn multicast_ipv4(universe: u16) -> Ipv4Addr {
    Ipv4Addr::new(239, 255, (universe >> 8) as u8, (universe & 0xFF) as u8)
}

fn read_u16_be(buf: &[u8], offset: usize) -> Option<u16> {
    let slice = buf.get(offset..offset + 2)?;
    Some(u16::from_be_bytes([slice[0], slice[1]]))
}

fn read_u32_be(buf: &[u8], offset: usize) -> Option<u32> {
    let slice = buf.get(offset..offset + 4)?;
    Some(u32::from_be_bytes([slice[0], slice[1], slice[2], slice[3]]))
}

fn encode_source_name(name: &str) -> [u8; 64] {
    let mut out = [0u8; 64];
    let bytes = name.as_bytes();
    let len = bytes.len().min(64);
    out[..len].copy_from_slice(&bytes[..len]);
    out
}

fn decode_source_name(slice: &[u8]) -> String {
    let end = slice.iter().position(|&b| b == 0).unwrap_or(slice.len());
    String::from_utf8_lossy(&slice[..end]).into_owned()
}

fn check_root_header(
    buf: &[u8],
    min_len: usize,
    expected_root_vec: u32,
) -> Result<[u8; 16], SacnDecodeError> {
    if buf.len() < min_len {
        return Err(SacnDecodeError::TooShort {
            actual: buf.len(),
            min: min_len,
        });
    }
    if buf.get(..16) != Some(&PREAMBLE) {
        return Err(SacnDecodeError::InvalidPreamble);
    }
    let root_vec = read_u32_be(buf, 18).ok_or(SacnDecodeError::TooShort {
        actual: buf.len(),
        min: min_len,
    })?;
    if root_vec != expected_root_vec {
        return Err(SacnDecodeError::InvalidRootVector(root_vec));
    }
    let mut cid = [0u8; 16];
    if let Some(src) = buf.get(22..38) {
        cid.copy_from_slice(src);
    }
    Ok(cid)
}

/// Standard sACN (E1.31) Data Packet carrying DMX512 slots.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SacnDataPacket {
    pub cid: [u8; 16],
    pub source_name: String,
    pub universe: u16,
    pub priority: u8,
    pub sequence: u8,
    pub data: Vec<u8>,
    pub stream_terminated: bool,
    pub preview_data: bool,
    pub sync_address: u16,
}

impl Default for SacnDataPacket {
    fn default() -> Self {
        Self {
            cid: *uuid::Uuid::new_v4().as_bytes(),
            source_name: "OLC DMX Engine".to_string(),
            universe: 1,
            priority: 100,
            sequence: 0,
            data: vec![0; 512],
            stream_terminated: false,
            preview_data: false,
            sync_address: 0,
        }
    }
}

impl SacnDataPacket {
    /// Encode the sACN Data packet into wire bytes.
    pub fn encode(&self) -> Vec<u8> {
        let dmx_len = self.data.len().min(512);
        let prop_val_count = (dmx_len + 1) as u16;
        let dmp_flags_len = 0x7000 | (prop_val_count + 10);
        let framing_len = (11 + dmx_len + 77) as u16;
        let root_flags_len = 0x7000 | (framing_len + 38 - 16);

        let mut options: u8 = 0;
        if self.stream_terminated {
            options |= 0b0100_0000;
        }
        if self.preview_data {
            options |= 0b1000_0000;
        }

        let mut out = Vec::with_capacity(126 + dmx_len);
        // Root Layer (38 bytes)
        out.extend_from_slice(&PREAMBLE);
        out.extend_from_slice(&root_flags_len.to_be_bytes());
        out.extend_from_slice(&VECTOR_ROOT_E131_DATA.to_be_bytes());
        out.extend_from_slice(&self.cid);

        // Framing Layer (77 bytes)
        out.extend_from_slice(&(0x7000 | framing_len).to_be_bytes());
        out.extend_from_slice(&VECTOR_E131_DATA_PACKET.to_be_bytes());
        out.extend_from_slice(&encode_source_name(&self.source_name));
        out.push(self.priority);
        out.extend_from_slice(&self.sync_address.to_be_bytes());
        out.push(self.sequence);
        out.push(options);
        out.extend_from_slice(&self.universe.to_be_bytes());

        // DMP Layer (11 bytes header + DMX slots)
        out.extend_from_slice(&dmp_flags_len.to_be_bytes());
        out.push(0x02); // VECTOR_DMP_SET_PROPERTY
        out.push(0xA1); // Address Type & Data Type
        out.extend_from_slice(&0x0000u16.to_be_bytes()); // First Property Address
        out.extend_from_slice(&0x0001u16.to_be_bytes()); // Address Increment
        out.extend_from_slice(&prop_val_count.to_be_bytes());
        out.push(0x00); // DMX Start Code
        out.extend_from_slice(&self.data[..dmx_len]);
        out
    }

    /// Decode an sACN Data packet from wire bytes.
    pub fn decode(buf: &[u8]) -> Result<Self, SacnDecodeError> {
        let cid = check_root_header(buf, 126, VECTOR_ROOT_E131_DATA)?;
        let framing_vec = read_u32_be(buf, 40).ok_or(SacnDecodeError::TooShort {
            actual: buf.len(),
            min: 126,
        })?;
        if framing_vec != VECTOR_E131_DATA_PACKET {
            return Err(SacnDecodeError::InvalidFramingVector(framing_vec));
        }

        let source_name = decode_source_name(&buf[44..108]);
        let priority = buf[108];
        if priority > 200 {
            return Err(SacnDecodeError::InvalidPriority(priority));
        }
        let sync_address = read_u16_be(buf, 109).unwrap_or(0);
        let sequence = buf[111];
        let options = buf[112];
        let stream_terminated = (options & 0b0100_0000) != 0;
        let preview_data = (options & 0b1000_0000) != 0;
        let universe = read_u16_be(buf, 113).unwrap_or(0);

        let dmp_vec = buf[117];
        if dmp_vec != 0x02 {
            return Err(SacnDecodeError::InvalidDmpVector(dmp_vec));
        }
        let prop_val_count = read_u16_be(buf, 123).unwrap_or(0) as usize;
        if prop_val_count == 0 {
            return Err(SacnDecodeError::Truncated {
                actual: buf.len(),
                expected: 126,
            });
        }
        let start_code = buf[125];
        if start_code != 0x00 {
            return Err(SacnDecodeError::UnsupportedStartCode(start_code));
        }

        let dmx_len = prop_val_count - 1;
        let expected = 126 + dmx_len;
        if buf.len() < expected {
            return Err(SacnDecodeError::Truncated {
                actual: buf.len(),
                expected,
            });
        }

        Ok(Self {
            cid,
            source_name,
            universe,
            priority,
            sequence,
            data: buf[126..expected].to_vec(),
            stream_terminated,
            preview_data,
            sync_address,
        })
    }
}

/// ANSI E1.31 Synchronization Packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SacnSyncPacket {
    pub cid: [u8; 16],
    pub sequence: u8,
    pub sync_address: u16,
}

impl SacnSyncPacket {
    /// Encode the sACN Synchronization packet into 49 wire bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(49);
        out.extend_from_slice(&PREAMBLE);
        out.extend_from_slice(&(0x7000u16 | (11 + 38 - 16)).to_be_bytes());
        out.extend_from_slice(&VECTOR_ROOT_E131_EXTENDED.to_be_bytes());
        out.extend_from_slice(&self.cid);

        out.extend_from_slice(&(0x7000u16 | 11).to_be_bytes());
        out.extend_from_slice(&VECTOR_E131_EXTENDED_SYNCHRONIZATION.to_be_bytes());
        out.push(self.sequence);
        out.extend_from_slice(&self.sync_address.to_be_bytes());
        out.extend_from_slice(&[0x00, 0x00]); // Reserved
        out
    }

    /// Decode an sACN Synchronization packet from wire bytes.
    pub fn decode(buf: &[u8]) -> Result<Self, SacnDecodeError> {
        let cid = check_root_header(buf, 49, VECTOR_ROOT_E131_EXTENDED)?;
        let framing_vec = read_u32_be(buf, 40).ok_or(SacnDecodeError::TooShort {
            actual: buf.len(),
            min: 49,
        })?;
        if framing_vec != VECTOR_E131_EXTENDED_SYNCHRONIZATION {
            return Err(SacnDecodeError::InvalidFramingVector(framing_vec));
        }
        let sequence = buf[44];
        let sync_address = read_u16_be(buf, 45).unwrap_or(0);
        Ok(Self {
            cid,
            sequence,
            sync_address,
        })
    }
}

/// ANSI E1.31 Universe Discovery Packet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SacnDiscoveryPacket {
    pub cid: [u8; 16],
    pub source_name: String,
    pub page: u8,
    pub last_page: u8,
    pub universes: Vec<u16>,
}

impl SacnDiscoveryPacket {
    /// Encode the sACN Universe Discovery packet into wire bytes.
    pub fn encode(&self) -> Vec<u8> {
        let mut sorted = self.universes.clone();
        sorted.sort_unstable();

        let discovery_len = (8 + 2 * sorted.len()) as u16;
        let framing_len = discovery_len + 74;
        let root_flags_len = 0x7000 | (framing_len + 38 - 16);

        let mut out = Vec::with_capacity(120 + 2 * sorted.len());
        out.extend_from_slice(&PREAMBLE);
        out.extend_from_slice(&root_flags_len.to_be_bytes());
        out.extend_from_slice(&VECTOR_ROOT_E131_EXTENDED.to_be_bytes());
        out.extend_from_slice(&self.cid);

        out.extend_from_slice(&(0x7000 | framing_len).to_be_bytes());
        out.extend_from_slice(&VECTOR_E131_EXTENDED_DISCOVERY.to_be_bytes());
        out.extend_from_slice(&encode_source_name(&self.source_name));
        out.extend_from_slice(&0u32.to_be_bytes()); // Reserved

        out.extend_from_slice(&(0x7000 | discovery_len).to_be_bytes());
        out.extend_from_slice(&VECTOR_UNIVERSE_DISCOVERY_UNIVERSE_LIST.to_be_bytes());
        out.push(self.page);
        out.push(self.last_page);
        for u in sorted {
            out.extend_from_slice(&u.to_be_bytes());
        }
        out
    }

    /// Decode an sACN Universe Discovery packet from wire bytes.
    pub fn decode(buf: &[u8]) -> Result<Self, SacnDecodeError> {
        let cid = check_root_header(buf, 120, VECTOR_ROOT_E131_EXTENDED)?;
        let framing_vec = read_u32_be(buf, 40).ok_or(SacnDecodeError::TooShort {
            actual: buf.len(),
            min: 120,
        })?;
        if framing_vec != VECTOR_E131_EXTENDED_DISCOVERY {
            return Err(SacnDecodeError::InvalidFramingVector(framing_vec));
        }
        let source_name = decode_source_name(&buf[44..108]);
        let disc_vec = read_u32_be(buf, 114).unwrap_or(0);
        if disc_vec != VECTOR_UNIVERSE_DISCOVERY_UNIVERSE_LIST {
            return Err(SacnDecodeError::InvalidDiscoveryVector(disc_vec));
        }
        let page = buf[118];
        let last_page = buf[119];
        let rem = buf.len() - 120;
        if rem % 2 != 0 {
            return Err(SacnDecodeError::OddDiscoveryList(rem));
        }
        let universes = buf[120..]
            .chunks_exact(2)
            .map(|c| u16::from_be_bytes([c[0], c[1]]))
            .collect();

        Ok(Self {
            cid,
            source_name,
            page,
            last_page,
            universes,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sacn_data_packet_roundtrips_and_validates_errors() {
        let mut data = vec![0u8; 512];
        data[0] = 255;
        data[511] = 42;
        let pkt = SacnDataPacket {
            cid: [0xAB; 16],
            source_name: "OLC Rust".into(),
            universe: 3,
            priority: 150,
            sequence: 77,
            data: data.clone(),
            stream_terminated: true,
            preview_data: true,
            sync_address: 6000,
        };
        let raw = pkt.encode();
        assert_eq!(raw.len(), 638);
        let decoded = SacnDataPacket::decode(&raw).expect("valid sACN data packet");
        assert_eq!(decoded, pkt);

        assert_eq!(
            SacnDataPacket::decode(&raw[..100]),
            Err(SacnDecodeError::TooShort {
                actual: 100,
                min: 126
            })
        );
        let mut bad_preamble = raw.clone();
        bad_preamble[4] = b'X';
        assert_eq!(
            SacnDataPacket::decode(&bad_preamble),
            Err(SacnDecodeError::InvalidPreamble)
        );
    }

    #[test]
    fn sacn_sync_and_discovery_roundtrip() {
        let sync = SacnSyncPacket {
            cid: [0x11; 16],
            sequence: 12,
            sync_address: 4000,
        };
        let sync_raw = sync.encode();
        assert_eq!(sync_raw.len(), 49);
        assert_eq!(SacnSyncPacket::decode(&sync_raw).unwrap(), sync);

        let disc = SacnDiscoveryPacket {
            cid: [0x22; 16],
            source_name: "OLC".into(),
            page: 0,
            last_page: 1,
            universes: vec![5, 1, 3],
        };
        let disc_raw = disc.encode();
        let decoded = SacnDiscoveryPacket::decode(&disc_raw).unwrap();
        assert_eq!(decoded.universes, vec![1, 3, 5]);
        assert_eq!(decoded.last_page, 1);
    }

    #[test]
    fn multicast_address_matches_e131_spec() {
        assert_eq!(multicast_ipv4(1), Ipv4Addr::new(239, 255, 0, 1));
        assert_eq!(multicast_ipv4(256), Ipv4Addr::new(239, 255, 1, 0));
        assert_eq!(
            multicast_ipv4(DISCOVERY_UNIVERSE),
            Ipv4Addr::new(239, 255, 250, 214)
        );
    }
}
