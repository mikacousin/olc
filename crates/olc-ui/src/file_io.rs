//! Show file loading, saving, exporting, and selective category merging for `olc-ui`.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use olc_files::{
    FileType, OlcDocument, convert_chasers_to_effects, decode_ascii_bytes, detect_ascii_chasers,
    detect_from_bytes, detect_from_path, import_mvr_into_show, parse_ascii, parse_esf3d_bytes,
    parse_mvr_bytes, read_olc_bytes, write_ascii, write_olc_file,
};
use olc_show::{Lightshow, PaletteCategory, PatchManager, Sequence};

/// Category checkboxes for selective show import (matching legacy `import_dialog.py`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportSelection {
    pub patch: bool,
    pub sequences: bool,
    pub groups: bool,
    pub palettes: bool,
    pub curves: bool,
    pub effects: bool,
    pub faders: bool,
    pub independents: bool,
    pub scenery: bool,
    pub focus_points: bool,
    pub draperies: bool,
    pub recenter_xy: bool,
    pub convert_chasers: bool,
    pub replace_existing: bool,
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
            faders: true,
            independents: true,
            scenery: true,
            focus_points: true,
            draperies: true,
            recenter_xy: false,
            convert_chasers: false,
            replace_existing: false,
        }
    }
}

impl ImportSelection {
    /// Build format- and content-aware import defaults (e.g. MVR has no cues/sequences).
    pub fn for_show(file_type: FileType, show: &Lightshow) -> Self {
        let has_cues =
            file_type != FileType::Mvr && show.sequences.values().any(|s| !s.steps.is_empty());
        Self {
            patch: !show.patch.is_empty(),
            sequences: has_cues,
            groups: !show.groups.is_empty(),
            palettes: !show.palettes.is_empty(),
            curves: show.curves.iter().any(|(_, c)| c.editable && c.id != 0),
            effects: !show.effects.is_empty(),
            faders: !show.faders.pages.is_empty() || !show.faders.fixed_faders.is_empty(),
            independents: !show.independents.is_empty(),
            scenery: !show.scenery.is_empty() || !show.trusses.is_empty(),
            focus_points: !show.focus_points.is_empty(),
            draperies: !show.draperies.is_empty(),
            recenter_xy: false,
            convert_chasers: false,
            replace_existing: false,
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
    pub detected_chasers: usize,
}

impl PendingImport {
    /// Construct a [`PendingImport`] with format-specific defaults and chaser count.
    pub fn new(source_path: PathBuf, file_type: FileType, show: Lightshow) -> Self {
        let selection = ImportSelection::for_show(file_type, &show);
        let detected_chasers = if file_type == FileType::Ascii {
            detect_ascii_chasers(&show, &BTreeSet::new()).len()
        } else {
            0
        };
        Self {
            source_path,
            file_type,
            show,
            selection,
            detected_chasers,
        }
    }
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
        if sel.replace_existing {
            target.patch = PatchManager::new();
        }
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
        if sel.replace_existing {
            target.sequences.clear();
        }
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
        if sel.convert_chasers {
            let converted = convert_chasers_to_effects(target, &BTreeSet::new());
            if !converted.is_empty() {
                parts.push(format!("{} chaser(s) -> effect", converted.len()));
            }
        }
    }

    if sel.groups {
        if sel.replace_existing {
            target.groups = olc_show::GroupManager::new();
        }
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
        if sel.replace_existing {
            target.palettes = olc_show::PaletteManager::new();
        }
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
            if curve.editable && curve.id != 0 {
                target.curves.insert(curve.clone());
                count += 1;
            }
        }
        if count > 0 {
            parts.push(format!("{count} curve(s)"));
        }
    }

    if sel.effects {
        if sel.replace_existing {
            target.effects = olc_show::EffectManager::new();
        }
        let mut count = 0usize;
        for (_, fx) in source.effects.iter() {
            target.effects.insert(fx.clone());
            count += 1;
        }
        if count > 0 {
            parts.push(format!("{count} effect(s)"));
        }
    }

    if sel.faders {
        if sel.replace_existing {
            target.faders = olc_show::FaderBank::default();
        }
        let mut count = 0usize;
        for (&page, slots) in &source.faders.pages {
            for fader in slots.values() {
                target.faders.set_fader(page, fader.clone());
                count += 1;
            }
        }
        for (&slot, fader) in &source.faders.fixed_faders {
            target.faders.fix_fader(slot, fader.clone());
            count += 1;
        }
        if count > 0 {
            parts.push(format!("{count} fader(s)"));
        }
    }

    if sel.independents {
        if sel.replace_existing {
            target.independents = olc_show::IndependentManager::new();
        }
        let mut count = 0usize;
        for (_, inde) in source.independents.iter() {
            target.independents.insert(inde.clone());
            count += 1;
        }
        if count > 0 {
            parts.push(format!("{count} independent(s)"));
        }
    }

    if sel.scenery {
        if sel.replace_existing {
            target.scenery.clear();
            target.trusses.clear();
        }
        if !source.scenery.is_empty() {
            target.scenery.extend(source.scenery.iter().cloned());
            parts.push(format!("{} mesh(es)", source.scenery.len()));
        }
        if !source.trusses.is_empty() {
            target.trusses.extend(source.trusses.iter().cloned());
            parts.push(format!("{} truss(es)", source.trusses.len()));
        }
    }

    if sel.focus_points {
        if sel.replace_existing {
            target.focus_points.clear();
        }
        if !source.focus_points.is_empty() {
            target
                .focus_points
                .extend(source.focus_points.iter().cloned());
            parts.push(format!("{} focus point(s)", source.focus_points.len()));
        }
    }

    if sel.draperies {
        if sel.replace_existing {
            target.draperies.clear();
        }
        if !source.draperies.is_empty() {
            target.draperies.extend(source.draperies.iter().cloned());
            parts.push(format!("{} drapery(ies)", source.draperies.len()));
        }
    }

    if sel.recenter_xy {
        recenter_show_xy(target);
    }

    if parts.is_empty() {
        "Nothing imported".to_string()
    } else {
        format!("Imported {}", parts.join(", "))
    }
}

fn recenter_show_xy(show: &mut Lightshow) {
    let mut sum_x = 0.0_f64;
    let mut sum_y = 0.0_f64;
    let mut count = 0usize;
    for (_, dev) in show.patch.iter() {
        sum_x += f64::from(dev.position[0]);
        sum_y += f64::from(dev.position[1]);
        count += 1;
    }
    if count == 0 {
        for m in &show.scenery {
            for v in &m.vertices {
                sum_x += f64::from(v[0]);
                sum_y += f64::from(v[1]);
                count += 1;
            }
        }
    }
    if count == 0 {
        return;
    }
    let cx = (sum_x / count as f64) as f32;
    let cy = (sum_y / count as f64) as f32;
    let dev_ids: Vec<u32> = show.patch.iter().map(|(&id, _)| id).collect();
    for id in dev_ids {
        if let Some(dev) = show.patch.get_mut(id) {
            dev.position[0] -= cx;
            dev.position[1] -= cy;
            if let Some(fp) = &mut dev.focus_point {
                fp[0] -= cx;
                fp[1] -= cy;
            }
        }
    }
    for m in &mut show.scenery {
        for v in &mut m.vertices {
            v[0] -= cx;
            v[1] -= cy;
        }
    }
    for tr in &mut show.trusses {
        tr.position[0] -= cx;
        tr.position[1] -= cy;
    }
    for fp in &mut show.focus_points {
        fp.position[0] -= cx;
        fp.position[1] -= cy;
    }
    for dr in &mut show.draperies {
        dr.position[0] -= cx;
        dr.position[1] -= cy;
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
                faders: false,
                independents: false,
                scenery: false,
                focus_points: false,
                draperies: false,
                recenter_xy: false,
                convert_chasers: false,
                replace_existing: false,
            },
        );
        assert!(summary.contains("1 cue(s)"));
        assert!(dst.groups.is_empty());

        let mvr_sel = ImportSelection::for_show(FileType::Mvr, &src);
        assert!(!mvr_sel.sequences);
        assert!(mvr_sel.groups);

        let _ = std::fs::remove_file(&olc_path);
        let _ = std::fs::remove_file(&asc_path);
        let _ = std::fs::remove_dir(&dir);
    }
}
