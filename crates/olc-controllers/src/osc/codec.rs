//! Pure-Rust OSC 1.0 binary codec for messages and bundles.

use serde::{Deserialize, Serialize};
use thiserror::Error;

const BUNDLE_HEADER: &[u8; 8] = b"#bundle\0";

/// Errors produced while encoding or decoding OSC 1.0 packets.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum OscCodecError {
    #[error("empty OSC packet")]
    EmptyPacket,
    #[error("OSC address must start with '/'")]
    InvalidAddress,
    #[error("missing OSC type tag string")]
    MissingTypeTag,
    #[error("unsupported OSC type tag '{0}'")]
    UnsupportedTypeTag(char),
    #[error("truncated OSC packet")]
    Truncated,
    #[error("invalid UTF-8 in OSC string")]
    InvalidUtf8,
    #[error("invalid OSC bundle header")]
    InvalidBundleHeader,
}

/// Typed OSC 1.0 argument value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OscArg {
    Int(i32),
    Float(f32),
    String(String),
    Blob(Vec<u8>),
    Bool(bool),
}

impl OscArg {
    /// Interpret the argument as a boolean trigger (non-zero / non-empty).
    pub fn as_bool(&self) -> bool {
        match self {
            Self::Bool(b) => *b,
            Self::Int(i) => *i != 0,
            Self::Float(f) => *f != 0.0,
            Self::String(s) => !s.is_empty() && s != "0",
            Self::Blob(b) => !b.is_empty(),
        }
    }

    /// Interpret numeric/boolean arguments as a normalized `0.0..=1.0` float.
    pub fn as_normalized_f32(&self) -> Option<f32> {
        match self {
            Self::Float(f) => Some(f.clamp(0.0, 1.0)),
            Self::Int(i) => Some((*i as f32).clamp(0.0, 1.0)),
            Self::Bool(b) => Some(if *b { 1.0 } else { 0.0 }),
            Self::String(_) | Self::Blob(_) => None,
        }
    }

    /// Interpret numeric or string arguments as `f64`.
    pub fn as_f64(&self) -> Option<f64> {
        match self {
            Self::Float(f) => Some(f64::from(*f)),
            Self::Int(i) => Some(f64::from(*i)),
            Self::String(s) => s.parse().ok(),
            Self::Bool(_) | Self::Blob(_) => None,
        }
    }
}

/// Single OSC 1.0 message with address pattern and typed arguments.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OscMessage {
    pub address: String,
    pub args: Vec<OscArg>,
}

impl OscMessage {
    /// Construct an [`OscMessage`] from `address` and `args`.
    pub fn new(address: impl Into<String>, args: Vec<OscArg>) -> Self {
        Self {
            address: address.into(),
            args,
        }
    }
}

/// OSC 1.0 bundle carrying a 64-bit NTP timetag and nested packets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OscBundle {
    pub timetag: u64,
    pub packets: Vec<OscPacket>,
}

/// Top-level OSC 1.0 packet (message or bundle).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum OscPacket {
    Message(OscMessage),
    Bundle(OscBundle),
}

/// Encode an [`OscPacket`] into OSC 1.0 wire bytes.
pub fn encode_packet(packet: &OscPacket) -> Result<Vec<u8>, OscCodecError> {
    let mut out = Vec::new();
    write_packet(packet, &mut out)?;
    Ok(out)
}

fn write_packet(packet: &OscPacket, out: &mut Vec<u8>) -> Result<(), OscCodecError> {
    match packet {
        OscPacket::Message(msg) => write_message(msg, out),
        OscPacket::Bundle(bundle) => write_bundle(bundle, out),
    }
}

fn write_message(msg: &OscMessage, out: &mut Vec<u8>) -> Result<(), OscCodecError> {
    if !msg.address.starts_with('/') {
        return Err(OscCodecError::InvalidAddress);
    }
    write_osc_string(&msg.address, out);

    let mut tags = String::with_capacity(msg.args.len() + 1);
    tags.push(',');
    for arg in &msg.args {
        let tag = match arg {
            OscArg::Int(_) => 'i',
            OscArg::Float(_) => 'f',
            OscArg::String(_) => 's',
            OscArg::Blob(_) => 'b',
            OscArg::Bool(true) => 'T',
            OscArg::Bool(false) => 'F',
        };
        tags.push(tag);
    }
    write_osc_string(&tags, out);

    for arg in &msg.args {
        match arg {
            OscArg::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
            OscArg::Float(v) => out.extend_from_slice(&v.to_be_bytes()),
            OscArg::String(s) => write_osc_string(s, out),
            OscArg::Blob(b) => {
                let len = b.len() as i32;
                out.extend_from_slice(&len.to_be_bytes());
                out.extend_from_slice(b);
                pad_to_4(out);
            }
            OscArg::Bool(_) => {}
        }
    }
    Ok(())
}

fn write_bundle(bundle: &OscBundle, out: &mut Vec<u8>) -> Result<(), OscCodecError> {
    out.extend_from_slice(BUNDLE_HEADER);
    out.extend_from_slice(&bundle.timetag.to_be_bytes());
    for pkt in &bundle.packets {
        let payload = encode_packet(pkt)?;
        let len = payload.len() as i32;
        out.extend_from_slice(&len.to_be_bytes());
        out.extend_from_slice(&payload);
    }
    Ok(())
}

fn write_osc_string(s: &str, out: &mut Vec<u8>) {
    out.extend_from_slice(s.as_bytes());
    out.push(0);
    pad_to_4(out);
}

fn pad_to_4(buf: &mut Vec<u8>) {
    while buf.len() % 4 != 0 {
        buf.push(0);
    }
}

/// Decode OSC 1.0 wire bytes into an [`OscPacket`].
pub fn decode_packet(bytes: &[u8]) -> Result<OscPacket, OscCodecError> {
    if bytes.is_empty() {
        return Err(OscCodecError::EmptyPacket);
    }
    if bytes.starts_with(BUNDLE_HEADER) {
        decode_bundle(bytes).map(OscPacket::Bundle)
    } else {
        decode_message(bytes).map(OscPacket::Message)
    }
}

fn decode_bundle(bytes: &[u8]) -> Result<OscBundle, OscCodecError> {
    if bytes.len() < 16 {
        return Err(OscCodecError::Truncated);
    }
    if &bytes[..8] != BUNDLE_HEADER {
        return Err(OscCodecError::InvalidBundleHeader);
    }
    let timetag = u64::from_be_bytes([
        bytes[8], bytes[9], bytes[10], bytes[11], bytes[12], bytes[13], bytes[14], bytes[15],
    ]);
    let mut pos = 16usize;
    let mut packets = Vec::new();
    while pos < bytes.len() {
        if pos + 4 > bytes.len() {
            return Err(OscCodecError::Truncated);
        }
        let elem_len =
            i32::from_be_bytes([bytes[pos], bytes[pos + 1], bytes[pos + 2], bytes[pos + 3]]);
        pos += 4;
        if elem_len < 0 || pos + elem_len as usize > bytes.len() {
            return Err(OscCodecError::Truncated);
        }
        let end = pos + elem_len as usize;
        packets.push(decode_packet(&bytes[pos..end])?);
        pos = end;
    }
    Ok(OscBundle { timetag, packets })
}

fn decode_message(bytes: &[u8]) -> Result<OscMessage, OscCodecError> {
    let mut pos = 0usize;
    let address = read_osc_string(bytes, &mut pos)?;
    if !address.starts_with('/') {
        return Err(OscCodecError::InvalidAddress);
    }

    if pos >= bytes.len() {
        return Ok(OscMessage {
            address,
            args: Vec::new(),
        });
    }

    let type_tags = read_osc_string(bytes, &mut pos)?;
    if !type_tags.starts_with(',') {
        return Err(OscCodecError::MissingTypeTag);
    }

    let mut args = Vec::new();
    for tag in type_tags[1..].chars() {
        match tag {
            'i' => {
                let v = read_i32(bytes, &mut pos)?;
                args.push(OscArg::Int(v));
            }
            'f' => {
                let bits = read_u32(bytes, &mut pos)?;
                args.push(OscArg::Float(f32::from_bits(bits)));
            }
            's' => {
                let s = read_osc_string(bytes, &mut pos)?;
                args.push(OscArg::String(s));
            }
            'b' => {
                let len = read_i32(bytes, &mut pos)?;
                if len < 0 || pos + len as usize > bytes.len() {
                    return Err(OscCodecError::Truncated);
                }
                let blob = bytes[pos..pos + len as usize].to_vec();
                pos += len as usize;
                pos = (pos + 3) & !3;
                if pos > bytes.len() {
                    return Err(OscCodecError::Truncated);
                }
                args.push(OscArg::Blob(blob));
            }
            'T' => args.push(OscArg::Bool(true)),
            'F' => args.push(OscArg::Bool(false)),
            other => return Err(OscCodecError::UnsupportedTypeTag(other)),
        }
    }

    Ok(OscMessage { address, args })
}

fn read_osc_string(bytes: &[u8], pos: &mut usize) -> Result<String, OscCodecError> {
    let start = *pos;
    let Some(rel_nul) = bytes[start..].iter().position(|&b| b == 0) else {
        return Err(OscCodecError::Truncated);
    };
    let end = start + rel_nul;
    let text = std::str::from_utf8(&bytes[start..end])
        .map_err(|_| OscCodecError::InvalidUtf8)?
        .to_string();
    let padded_end = ((end + 1) + 3) & !3;
    if padded_end > bytes.len() {
        return Err(OscCodecError::Truncated);
    }
    *pos = padded_end;
    Ok(text)
}

fn read_i32(bytes: &[u8], pos: &mut usize) -> Result<i32, OscCodecError> {
    if *pos + 4 > bytes.len() {
        return Err(OscCodecError::Truncated);
    }
    let val = i32::from_be_bytes([
        bytes[*pos],
        bytes[*pos + 1],
        bytes[*pos + 2],
        bytes[*pos + 3],
    ]);
    *pos += 4;
    Ok(val)
}

fn read_u32(bytes: &[u8], pos: &mut usize) -> Result<u32, OscCodecError> {
    if *pos + 4 > bytes.len() {
        return Err(OscCodecError::Truncated);
    }
    let val = u32::from_be_bytes([
        bytes[*pos],
        bytes[*pos + 1],
        bytes[*pos + 2],
        bytes[*pos + 3],
    ]);
    *pos += 4;
    Ok(val)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_message_with_all_supported_arg_types() {
        let pkt = OscPacket::Message(OscMessage::new(
            "/olc/test/all",
            vec![
                OscArg::Int(42),
                OscArg::Float(0.75),
                OscArg::String("cue".into()),
                OscArg::Blob(vec![1, 2, 3, 4, 5]),
                OscArg::Bool(true),
                OscArg::Bool(false),
            ],
        ));
        let wire = encode_packet(&pkt).expect("encode");
        assert_eq!(wire.len() % 4, 0);
        let decoded = decode_packet(&wire).expect("decode");
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn roundtrips_bundle_with_nested_messages() {
        let pkt = OscPacket::Bundle(OscBundle {
            timetag: 1,
            packets: vec![
                OscPacket::Message(OscMessage::new("/olc/key/go", vec![OscArg::Float(1.0)])),
                OscPacket::Message(OscMessage::new("/olc/blackout", vec![OscArg::Bool(false)])),
            ],
        });
        let wire = encode_packet(&pkt).expect("encode bundle");
        let decoded = decode_packet(&wire).expect("decode bundle");
        assert_eq!(decoded, pkt);
    }

    #[test]
    fn rejects_invalid_and_truncated_packets() {
        assert_eq!(decode_packet(&[]), Err(OscCodecError::EmptyPacket));
        assert_eq!(decode_packet(b"bad\0"), Err(OscCodecError::InvalidAddress));
        assert_eq!(
            decode_packet(b"/a\0\0,i\0\0\x00"),
            Err(OscCodecError::Truncated)
        );
    }
}
