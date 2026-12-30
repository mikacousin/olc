//! Reader for ETC Eos `.esf3d` / `.esf2` ZIP archives wrapping `showdat.dat`.

use std::path::Path;

use olc_show::Lightshow;

use crate::eos_wire::{EosValue, decode_showdat};
use crate::error::FileError;
use crate::zip_reader::ZipArchive;

/// Decoded contents of an ETC Eos `.esf3d` / `.esf2` archive.
#[derive(Debug, Clone, PartialEq)]
pub struct Esf3dArchive {
    pub header_version: u32,
    pub root_values: Vec<EosValue>,
    pub show: Lightshow,
}

/// Parse an ETC Eos `.esf3d` / `.esf2` ZIP archive from raw bytes.
pub fn parse_esf3d_bytes(bytes: &[u8]) -> Result<Esf3dArchive, FileError> {
    let zip = ZipArchive::from_bytes(bytes)?;
    let showdat_name = zip
        .entry_names()
        .into_iter()
        .find(|name| name.to_ascii_lowercase().ends_with("showdat.dat"))
        .ok_or_else(|| {
            FileError::InvalidFormat("missing showdat.dat entry in ETC Eos archive".into())
        })?
        .to_string();

    let showdat_bytes = zip.read_entry(&showdat_name)?;
    let (header_version, root_values) = decode_showdat(&showdat_bytes)?;
    let title = extract_first_label(&root_values).unwrap_or_else(|| "ETC Eos Show".to_string());
    let show = Lightshow::new(title);

    Ok(Esf3dArchive {
        header_version,
        root_values,
        show,
    })
}

/// Read and parse an ETC Eos `.esf3d` / `.esf2` file from disk.
pub fn read_esf3d_file(path: &Path) -> Result<Esf3dArchive, FileError> {
    let bytes = std::fs::read(path)?;
    let mut archive = parse_esf3d_bytes(&bytes)?;
    if archive.show.name == "ETC Eos Show"
        && let Some(stem) = path.file_stem().and_then(|s| s.to_str())
    {
        archive.show.name = stem.to_string();
    }
    Ok(archive)
}

fn extract_first_label(values: &[EosValue]) -> Option<String> {
    for val in values {
        match val {
            EosValue::Str(s) if !s.trim().is_empty() => return Some(s.trim().to_string()),
            EosValue::Obj { fields, .. } => {
                if let Some(found) = extract_first_label(fields) {
                    return Some(found);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use crate::eos_wire::encode_showdat;
    use crate::zip_reader::build_test_zip;

    use super::*;

    #[test]
    fn parses_synthetic_esf3d_archive() {
        let showdat = encode_showdat(
            42,
            &[EosValue::Obj {
                version: 1,
                fields: vec![EosValue::Str("Hamlet Eos".into()), EosValue::Uint(10)],
            }],
        );
        let zip = build_test_zip(&[("showdat.dat", &showdat)]);
        let parsed = parse_esf3d_bytes(&zip).expect("parse esf3d");
        assert_eq!(parsed.header_version, 42);
        assert_eq!(parsed.show.name, "Hamlet Eos");
    }
}
