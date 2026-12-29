//! Show file format detection from extension and magic bytes.

use std::path::Path;

/// Supported lighting show / plot file formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileType {
    Olc,
    Ascii,
    Mvr,
    EosEsf3d,
    Unknown,
}

/// Detect [`FileType`] from a file path extension (case-insensitive).
pub fn detect_from_path(path: &Path) -> FileType {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return FileType::Unknown;
    };
    match ext.to_ascii_lowercase().as_str() {
        "olc" => FileType::Olc,
        "asc" | "ascii" | "txt" => FileType::Ascii,
        "mvr" => FileType::Mvr,
        "esf3d" | "esf2" => FileType::EosEsf3d,
        _ => FileType::Unknown,
    }
}

/// Detect [`FileType`] from leading magic bytes or text header.
pub fn detect_from_bytes(bytes: &[u8]) -> FileType {
    if bytes.starts_with(&[0x1F, 0x8B]) {
        return FileType::Olc;
    }
    if bytes.starts_with(b"PK\x03\x04") {
        return FileType::Mvr;
    }
    let head = std::str::from_utf8(&bytes[..bytes.len().min(512)]).unwrap_or("");
    let trimmed = head.trim_start();
    if trimmed.starts_with('{') && trimmed.contains("\"application\"") {
        return FileType::Olc;
    }
    if trimmed
        .lines()
        .take(5)
        .any(|l| l.trim_start().to_ascii_uppercase().starts_with("IDENT"))
    {
        return FileType::Ascii;
    }
    FileType::Unknown
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_formats_from_path_and_bytes() {
        assert_eq!(detect_from_path(Path::new("show.OLC")), FileType::Olc);
        assert_eq!(detect_from_path(Path::new("cue.asc")), FileType::Ascii);
        assert_eq!(detect_from_path(Path::new("plot.mvr")), FileType::Mvr);
        assert_eq!(detect_from_path(Path::new("eos.esf3d")), FileType::EosEsf3d);

        assert_eq!(detect_from_bytes(&[0x1F, 0x8B, 0x08]), FileType::Olc);
        assert_eq!(
            detect_from_bytes(br#"{"application":"olc"}"#),
            FileType::Olc
        );
        assert_eq!(detect_from_bytes(b"PK\x03\x04..."), FileType::Mvr);
        assert_eq!(detect_from_bytes(b"IDENT 3:0\n"), FileType::Ascii);
    }
}
