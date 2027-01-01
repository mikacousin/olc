//! Binary wire-format decoder and encoder for ETC Eos `showdat.dat`.

use crate::error::FileError;

/// Decoded node in an ETC Eos `showdat.dat` object tree.
#[derive(Debug, Clone, PartialEq)]
pub enum EosValue {
    Null,
    Int(i64),
    Uint(u64),
    F32(f32),
    F64(f64),
    Str(String),
    Obj { version: u8, fields: Vec<EosValue> },
}

fn ensure_bytes(data: &[u8], pos: usize, count: usize) -> Result<&[u8], FileError> {
    data.get(pos..pos + count).ok_or_else(|| {
        FileError::InvalidFormat(format!(
            "unexpected end of showdat stream at offset {pos} (need {count} bytes)"
        ))
    })
}

/// Decode an ETC Eos `showdat.dat` binary stream into `(header_version, root_values)`.
pub fn decode_showdat(data: &[u8]) -> Result<(u32, Vec<EosValue>), FileError> {
    let hdr_bytes = ensure_bytes(data, 0, 4)?;
    let header = u32::from_le_bytes([hdr_bytes[0], hdr_bytes[1], hdr_bytes[2], hdr_bytes[3]]);

    let mut pos = 4usize;
    let mut stack: Vec<(Option<u8>, Vec<EosValue>)> = vec![(None, Vec::new())];

    while pos < data.len() {
        let tag_pos = pos;
        let tag = data[pos];
        pos += 1;

        match tag {
            0x00 => {
                if let Some(top) = stack.last_mut() {
                    top.1.push(EosValue::Uint(0));
                }
            }
            0x01 => {
                let ver = ensure_bytes(data, pos, 1)?[0];
                pos += 1;
                stack.push((Some(ver), Vec::new()));
            }
            0x02 => {
                if stack.len() <= 1 {
                    return Err(FileError::InvalidFormat(format!(
                        "unbalanced container close tag 0x02 at offset {tag_pos}"
                    )));
                }
                if let Some((Some(ver), fields)) = stack.pop()
                    && let Some(parent) = stack.last_mut()
                {
                    parent.1.push(EosValue::Obj {
                        version: ver,
                        fields,
                    });
                }
            }
            0x03 => {
                let len_bytes = ensure_bytes(data, pos, 2)?;
                let char_count = u16::from_le_bytes([len_bytes[0], len_bytes[1]]) as usize;
                pos += 2;
                let byte_count = char_count * 2;
                let raw = ensure_bytes(data, pos, byte_count)?;
                pos += byte_count;
                let units: Vec<u16> = raw
                    .chunks_exact(2)
                    .map(|c| u16::from_le_bytes([c[0], c[1]]))
                    .collect();
                let text = String::from_utf16_lossy(&units);
                if let Some(top) = stack.last_mut() {
                    top.1.push(EosValue::Str(text));
                }
            }
            0x04 => {
                if let Some(top) = stack.last_mut() {
                    top.1.push(EosValue::Null);
                }
            }
            0x05 => {
                let b = ensure_bytes(data, pos, 4)?;
                pos += 4;
                let val = f32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                if let Some(top) = stack.last_mut() {
                    top.1.push(EosValue::F32(val));
                }
            }
            0x06 => {
                let b = ensure_bytes(data, pos, 8)?;
                pos += 8;
                let val = f64::from_le_bytes([b[0], b[1], b[2], b[3], b[4], b[5], b[6], b[7]]);
                if let Some(top) = stack.last_mut() {
                    top.1.push(EosValue::F64(val));
                }
            }
            0x08..=0x0F => {
                let size = usize::from(tag - 0x07);
                let b = ensure_bytes(data, pos, size)?;
                pos += size;
                let mut buf = [0u8; 8];
                buf[..size].copy_from_slice(b);
                if let Some(top) = stack.last_mut() {
                    top.1.push(EosValue::Uint(u64::from_le_bytes(buf)));
                }
            }
            0xF1..=0xF8 => {
                let size = usize::from(0xF9 - tag);
                let b = ensure_bytes(data, pos, size)?;
                pos += size;
                let mut buf = [0u8; 8];
                buf[..size].copy_from_slice(b);
                let mag = u64::from_le_bytes(buf);
                let val = -(mag as i64);
                if let Some(top) = stack.last_mut() {
                    top.1.push(EosValue::Int(val));
                }
            }
            other => {
                return Err(FileError::InvalidFormat(format!(
                    "unknown Eos showdat tag 0x{other:02x} at offset {tag_pos}"
                )));
            }
        }
    }

    if stack.len() != 1 {
        return Err(FileError::InvalidFormat(
            "unclosed container in showdat stream".into(),
        ));
    }
    let root = stack.pop().map_or_else(Vec::new, |(_, v)| v);
    Ok((header, root))
}

fn encode_value(val: &EosValue, out: &mut Vec<u8>) {
    match val {
        EosValue::Null => out.push(0x04),
        EosValue::Uint(0) => out.push(0x00),
        EosValue::Uint(u) => {
            let bytes = u.to_le_bytes();
            let used = (8 - bytes.iter().rev().take_while(|&&b| b == 0).count()).max(1);
            out.push(0x07 + used as u8);
            out.extend_from_slice(&bytes[..used]);
        }
        EosValue::Int(i) => {
            if *i < 0 {
                let mag = i.unsigned_abs();
                let bytes = mag.to_le_bytes();
                let used = (8 - bytes.iter().rev().take_while(|&&b| b == 0).count()).max(1);
                out.push(0xF9 - used as u8);
                out.extend_from_slice(&bytes[..used]);
            } else if *i == 0 {
                out.push(0x00);
            } else {
                let mag = *i as u64;
                let bytes = mag.to_le_bytes();
                let used = (8 - bytes.iter().rev().take_while(|&&b| b == 0).count()).max(1);
                out.push(0x07 + used as u8);
                out.extend_from_slice(&bytes[..used]);
            }
        }
        EosValue::F32(f) => {
            out.push(0x05);
            out.extend_from_slice(&f.to_le_bytes());
        }
        EosValue::F64(f) => {
            out.push(0x06);
            out.extend_from_slice(&f.to_le_bytes());
        }
        EosValue::Str(s) => {
            let units: Vec<u16> = s.encode_utf16().collect();
            let len = units.len().min(usize::from(u16::MAX)) as u16;
            out.push(0x03);
            out.extend_from_slice(&len.to_le_bytes());
            for u in &units[..usize::from(len)] {
                out.extend_from_slice(&u.to_le_bytes());
            }
        }
        EosValue::Obj { version, fields } => {
            out.push(0x01);
            out.push(*version);
            for f in fields {
                encode_value(f, out);
            }
            out.push(0x02);
        }
    }
}

/// Encode an ETC Eos `showdat.dat` stream from `(header_version, root_values)`.
pub fn encode_showdat(header: u32, tree: &[EosValue]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend_from_slice(&header.to_le_bytes());
    for v in tree {
        encode_value(v, &mut out);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eos_showdat_roundtrips_objects_utf16_and_numbers() {
        let tree = vec![EosValue::Obj {
            version: 3,
            fields: vec![
                EosValue::Uint(0),
                EosValue::Uint(42),
                EosValue::Int(-5),
                EosValue::Int(-300),
                EosValue::Int(-70_000),
                EosValue::F32(1.5),
                EosValue::F64(3.25),
                EosValue::Str("Cue élève 1".into()),
                EosValue::Null,
            ],
        }];

        let encoded = encode_showdat(0x78, &tree);
        let (hdr, decoded) = decode_showdat(&encoded).expect("decode showdat");
        assert_eq!(hdr, 0x78);
        assert_eq!(decoded, tree);
    }
}
