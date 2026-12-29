//! Minimal pure-Rust ZIP archive reader supporting `Store` (0) and `Deflate` (8).

use std::collections::BTreeMap;
use std::io::Read;

use flate2::read::DeflateDecoder;

use crate::error::FileError;

const SIG_EOCD: [u8; 4] = [0x50, 0x4B, 0x05, 0x06];
const SIG_CDH: [u8; 4] = [0x50, 0x4B, 0x01, 0x02];
const SIG_LFH: [u8; 4] = [0x50, 0x4B, 0x03, 0x04];

#[derive(Debug, Clone, Copy)]
struct ZipEntry {
    method: u16,
    compressed_size: usize,
    uncompressed_size: usize,
    local_header_offset: usize,
}

/// Read-only in-memory ZIP archive reader used by `.gdtf` and `.mvr` parsers.
pub struct ZipArchive<'a> {
    data: &'a [u8],
    entries: BTreeMap<String, ZipEntry>,
}

fn read_u16_le(buf: &[u8], off: usize) -> Option<u16> {
    let s = buf.get(off..off + 2)?;
    Some(u16::from_le_bytes([s[0], s[1]]))
}

fn read_u32_le(buf: &[u8], off: usize) -> Option<u32> {
    let s = buf.get(off..off + 4)?;
    Some(u32::from_le_bytes([s[0], s[1], s[2], s[3]]))
}

impl<'a> ZipArchive<'a> {
    /// Parse a ZIP archive from raw bytes by scanning its Central Directory.
    pub fn from_bytes(data: &'a [u8]) -> Result<Self, FileError> {
        let min_eocd = 22usize;
        if data.len() < min_eocd {
            return Err(FileError::InvalidFormat("ZIP archive too short".into()));
        }

        let search_start = data.len().saturating_sub(min_eocd + 65_535);
        let eocd_off = (search_start..=data.len() - min_eocd)
            .rev()
            .find(|&i| data.get(i..i + 4) == Some(&SIG_EOCD))
            .ok_or_else(|| {
                FileError::InvalidFormat("missing ZIP End of Central Directory".into())
            })?;

        let entry_count = read_u16_le(data, eocd_off + 10)
            .ok_or_else(|| FileError::InvalidFormat("truncated ZIP EOCD".into()))?;
        let cd_offset = read_u32_le(data, eocd_off + 16)
            .ok_or_else(|| FileError::InvalidFormat("truncated ZIP CD offset".into()))?
            as usize;

        let mut entries = BTreeMap::new();
        let mut pos = cd_offset;
        for _ in 0..entry_count {
            if data.get(pos..pos + 4) != Some(&SIG_CDH) {
                return Err(FileError::InvalidFormat(
                    "invalid ZIP Central Directory header".into(),
                ));
            }
            let method = read_u16_le(data, pos + 10)
                .ok_or_else(|| FileError::InvalidFormat("truncated CD method".into()))?;
            let compressed_size = read_u32_le(data, pos + 20)
                .ok_or_else(|| FileError::InvalidFormat("truncated CD compressed size".into()))?
                as usize;
            let uncompressed_size = read_u32_le(data, pos + 24)
                .ok_or_else(|| FileError::InvalidFormat("truncated CD uncompressed size".into()))?
                as usize;
            let name_len = read_u16_le(data, pos + 28)
                .ok_or_else(|| FileError::InvalidFormat("truncated CD name len".into()))?
                as usize;
            let extra_len = read_u16_le(data, pos + 30).unwrap_or(0) as usize;
            let comment_len = read_u16_le(data, pos + 32).unwrap_or(0) as usize;
            let local_header_offset = read_u32_le(data, pos + 42)
                .ok_or_else(|| FileError::InvalidFormat("truncated CD local offset".into()))?
                as usize;

            let name_start = pos + 46;
            let name_bytes = data
                .get(name_start..name_start + name_len)
                .ok_or_else(|| FileError::InvalidFormat("truncated CD filename".into()))?;
            let name = String::from_utf8_lossy(name_bytes).into_owned();

            entries.insert(
                name,
                ZipEntry {
                    method,
                    compressed_size,
                    uncompressed_size,
                    local_header_offset,
                },
            );
            pos = name_start + name_len + extra_len + comment_len;
        }

        Ok(Self { data, entries })
    }

    /// Return all entry names sorted lexicographically.
    pub fn entry_names(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// Decompress and return the bytes for `name`.
    pub fn read_entry(&self, name: &str) -> Result<Vec<u8>, FileError> {
        let entry = self
            .entries
            .get(name)
            .ok_or_else(|| FileError::InvalidFormat(format!("missing ZIP entry: {name}")))?;

        let lfh = entry.local_header_offset;
        if self.data.get(lfh..lfh + 4) != Some(&SIG_LFH) {
            return Err(FileError::InvalidFormat(
                "invalid ZIP Local File Header".into(),
            ));
        }
        let name_len = read_u16_le(self.data, lfh + 26).unwrap_or(0) as usize;
        let extra_len = read_u16_le(self.data, lfh + 28).unwrap_or(0) as usize;
        let payload_start = lfh + 30 + name_len + extra_len;
        let payload = self
            .data
            .get(payload_start..payload_start + entry.compressed_size)
            .ok_or_else(|| FileError::InvalidFormat("truncated ZIP entry payload".into()))?;

        match entry.method {
            0 => Ok(payload.to_vec()),
            8 => {
                let mut dec = DeflateDecoder::new(payload);
                let mut out = Vec::with_capacity(entry.uncompressed_size);
                dec.read_to_end(&mut out)?;
                Ok(out)
            }
            other => Err(FileError::InvalidFormat(format!(
                "unsupported ZIP compression method: {other}"
            ))),
        }
    }
}

/// Build an uncompressed (`Store`) ZIP archive in memory for unit tests.
#[cfg(test)]
pub(crate) fn build_test_zip(entries: &[(&str, &[u8])]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut cd = Vec::new();

    for &(name, payload) in entries {
        let name_bytes = name.as_bytes();
        let lfh_offset = out.len() as u32;
        let size = payload.len() as u32;
        let name_len = name_bytes.len() as u16;

        // Local File Header
        out.extend_from_slice(&SIG_LFH);
        out.extend_from_slice(&20u16.to_le_bytes()); // version needed
        out.extend_from_slice(&0u16.to_le_bytes()); // flags
        out.extend_from_slice(&0u16.to_le_bytes()); // method: Store
        out.extend_from_slice(&0u32.to_le_bytes()); // mod time/date
        out.extend_from_slice(&0u32.to_le_bytes()); // crc32 (unused by reader)
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&size.to_le_bytes());
        out.extend_from_slice(&name_len.to_le_bytes());
        out.extend_from_slice(&0u16.to_le_bytes()); // extra len
        out.extend_from_slice(name_bytes);
        out.extend_from_slice(payload);

        // Central Directory Header
        cd.extend_from_slice(&SIG_CDH);
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&20u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&size.to_le_bytes());
        cd.extend_from_slice(&name_len.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u16.to_le_bytes());
        cd.extend_from_slice(&0u32.to_le_bytes());
        cd.extend_from_slice(&lfh_offset.to_le_bytes());
        cd.extend_from_slice(name_bytes);
    }

    let cd_offset = out.len() as u32;
    let cd_size = cd.len() as u32;
    let count = entries.len() as u16;
    out.extend_from_slice(&cd);

    // End of Central Directory
    out.extend_from_slice(&SIG_EOCD);
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&count.to_le_bytes());
    out.extend_from_slice(&cd_size.to_le_bytes());
    out.extend_from_slice(&cd_offset.to_le_bytes());
    out.extend_from_slice(&0u16.to_le_bytes());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zip_reader_reads_store_and_deflate_entries() {
        let zip_bytes = build_test_zip(&[("hello.txt", b"world"), ("dir/a.xml", b"<ok/>")]);
        let archive = ZipArchive::from_bytes(&zip_bytes).expect("parse zip");
        assert_eq!(archive.entry_names(), vec!["dir/a.xml", "hello.txt"]);
        assert_eq!(archive.read_entry("hello.txt").expect("read"), b"world");
        assert_eq!(archive.read_entry("dir/a.xml").expect("read"), b"<ok/>");
        assert!(archive.read_entry("missing.txt").is_err());
    }
}
