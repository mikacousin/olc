//! Show file loading, saving, exporting, and selective category merging for `olc-ui`.

use std::path::{Path, PathBuf};

use olc_files::{
    FileType, OlcDocument, decode_ascii_bytes, detect_from_bytes, detect_from_path,
    import_mvr_into_show, parse_ascii, parse_esf3d_bytes, parse_mvr_bytes, read_olc_bytes,
    write_ascii, write_olc_file,
};
use olc_show::{Lightshow, PaletteCategory, Sequence};

/// Category checkboxes for selective show import (matching legacy `import_dialog.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportSelection {
    pub patch: bool,
    pub sequences: bool,
    pub groups: bool,
    pub palettes: bool,
    pub curves: bool,
    pub effects: bool,
}

impl Default for ImportSelection {
    fn default() -> Self {
        Self {
            patch: true,
            sequences: true,
            groups: true,
            palettes: true,
            curves: true,
            effects: true,
        }
    }
}

/// Staged file awaiting user confirmation in the Import Options dialog.
#[derive(Debug, Clone)]
pub struct PendingImport {
    pub source_path: PathBuf,
    pub file_type: FileType,
    pub show: Lightshow,
    pub selection: ImportSelection,
}

/// Load a [`Lightshow`] from `.olc`, `.mvr`, `.asc`/`.txt`, or `.esf3d`/`.esf2`.
pub fn load_show_from_path(path: &Path) -> Result<(Lightshow, FileType), String> {
    let bytes = std::fs::read(path).map_err(|err| format!("Failed to read file: {err}"))?;
    let mut ftype = detect_from_path(path);
    if ftype == FileType::Unknown {
        ftype = detect_from_bytes(&bytes);
    }

    let stem = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Imported Show")
        .to_string();

    let show = match ftype {
        FileType::Olc => read_olc_bytes(&bytes)
            .map(|doc| doc.show)
            .map_err(|err| format!("Invalid .olc file: {err}"))?,
        FileType::Ascii => {
            let text = decode_ascii_bytes(&bytes);
            parse_ascii(&text).map_err(|err| format!("Invalid USITT ASCII file: {err}"))?
        }
        FileType::Mvr => {
            let scene =
                parse_mvr_bytes(&bytes).map_err(|err| format!("Invalid MVR archive: {err}"))?;
            let mut show = Lightshow::new(stem);
            let lib = olc_devices::builtin_library();
            import_mvr_into_show(&scene, &mut show, &lib);
            show
        }
        FileType::EosEsf3d => {
            let mut archive = parse_esf3d_bytes(&bytes)
                .map_err(|err| format!("Invalid ETC Eos archive: {err}"))?;
            if archive.show.name == "ETC Eos Show" {
                archive.show.name = stem;
            }
            archive.show
        }
        FileType::Unknown => {
            return Err(format!("Unsupported file format: {}", path.display()));
        }
    };

    Ok((show, ftype))
}

/// Merge selected categories from `source` into `target`, returning a summary string.
pub fn merge_show_selective(
    target: &mut Lightshow,
    source: &Lightshow,
    sel: &ImportSelection,
) -> String {
    let mut parts = Vec::new();

    if sel.patch {
        let mut added = 0usize;
        for (_, dev) in source.patch.iter() {
            if target.patch.add_device(dev.clone()).is_ok() {
                added += 1;
            }
        }
        if added > 0 {
            parts.push(format!("{added} fixture(s)"));
        }
    }

    if sel.sequences {
        let mut cues = 0usize;
        for (&seq_id, src_seq) in &source.sequences {
            let dst_seq = target
                .sequences
                .entry(seq_id)
                .or_insert_with(|| Sequence::new(seq_id, src_seq.text.clone()));
            for step in &src_seq.steps {
                dst_seq.insert_step(step.clone());
                cues += 1;
            }
        }
        if cues > 0 {
            parts.push(format!("{cues} cue(s)"));
        }
    }

    if sel.groups {
        let mut count = 0usize;
        for (_, grp) in source.groups.iter() {
            target.groups.insert(grp.clone());
            count += 1;
        }
        if count > 0 {
            parts.push(format!("{count} group(s)"));
        }
    }

    if sel.palettes {
        let mut count = 0usize;
        for cat in [
            PaletteCategory::Intensity,
            PaletteCategory::Focus,
            PaletteCategory::Color,
            PaletteCategory::Beam,
            PaletteCategory::Preset,
        ] {
            for pal in source.palettes.list_category(cat) {
                target.palettes.insert(pal.clone());
                count += 1;
            }
        }
        if count > 0 {
            parts.push(format!("{count} palette(s)"));
        }
    }

    if sel.curves {
        let mut count = 0usize;
        for (_, curve) in source.curves.iter() {
            if curve.editable {
                target.curves.insert(curve.clone());
                count += 1;
            }
        }
        if count > 0 {
            parts.push(format!("{count} curve(s)"));
        }
    }

    if sel.effects {
        let mut count = 0usize;
        for (_, fx) in source.effects.iter() {
            target.effects.insert(fx.clone());
            count += 1;
        }
        if count > 0 {
            parts.push(format!("{count} effect(s)"));
        }
    }

    if parts.is_empty() {
        "Nothing imported".to_string()
    } else {
        format!("Imported {}", parts.join(", "))
    }
}

/// Save `show` as a compressed `.olc` file.
pub fn save_show_olc(path: &Path, show: &Lightshow) -> Result<(), String> {
    let doc = OlcDocument {
        show: show.clone(),
        ..Default::default()
    };
    write_olc_file(path, &doc).map_err(|err| format!("Failed to save .olc: {err}"))
}

/// Export `show` as USITT ASCII Light Cue text (`.asc`).
pub fn export_show_ascii(path: &Path, show: &Lightshow) -> Result<(), String> {
    let ascii = write_ascii(show);
    std::fs::write(path, ascii).map_err(|err| format!("Failed to export ASCII: {err}"))
}

#[cfg(test)]
mod tests {
    use olc_show::{Cue, Group, Step};

    use super::*;

    #[test]
    fn saves_loads_exports_and_merges_selectively() {
        let dir = std::env::temp_dir().join("olc_ui_file_io_test");
        let _ = std::fs::create_dir_all(&dir);
        let olc_path = dir.join("test_show.olc");
        let asc_path = dir.join("test_show.asc");

        let mut src = Lightshow::new("Tour Act I");
        src.groups.insert(Group {
            index: 1,
            text: "Front".into(),
            channels: vec![1, 2],
        });
        let mut cue = Cue::new(1, 1.0, "Intro");
        cue.channels.insert(1, 0.75);
        if let Some(seq) = src.sequences.get_mut(&1) {
            seq.insert_step(Step::new(cue, 2.0, 2.0));
        }

        save_show_olc(&olc_path, &src).expect("save olc");
        let (loaded_olc, ftype) = load_show_from_path(&olc_path).expect("load olc");
        assert_eq!(ftype, FileType::Olc);
        assert_eq!(loaded_olc.name, "Tour Act I");

        export_show_ascii(&asc_path, &src).expect("export asc");
        let (loaded_asc, asc_type) = load_show_from_path(&asc_path).expect("load asc");
        assert_eq!(asc_type, FileType::Ascii);
        assert!(loaded_asc.sequences[&1].find_cue(1.0).is_some());

        let mut dst = Lightshow::default();
        let summary = merge_show_selective(
            &mut dst,
            &src,
            &ImportSelection {
                patch: false,
                sequences: true,
                groups: false,
                palettes: false,
                curves: false,
                effects: false,
            },
        );
        assert!(summary.contains("1 cue(s)"));
        assert!(dst.groups.is_empty());

        let _ = std::fs::remove_file(&olc_path);
        let _ = std::fs::remove_file(&asc_path);
        let _ = std::fs::remove_dir(&dir);
    }
}
