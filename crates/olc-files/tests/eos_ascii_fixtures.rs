//! Integration tests parsing real ETC Eos / USITT ASCII `.asc` show files from `test/data/`.

use std::path::PathBuf;

use olc_files::{
    AsciiDialect, decode_ascii_bytes, detect_ascii_chasers, parse_ascii_with_meta, write_ascii,
};
use olc_show::PaletteCategory;

fn test_data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/data")
        .join(name)
}

#[test]
fn parses_real_eos_show_asc_with_devices_palettes_curves_effects_and_cues() {
    let bytes = std::fs::read(test_data_path("eos_show.asc")).expect("read eos_show.asc");
    let text = decode_ascii_bytes(&bytes);
    let res = parse_ascii_with_meta(&text).expect("parse eos_show.asc");
    let show = &res.show;

    assert_eq!(res.dialect, AsciiDialect::Eos);
    assert_eq!(show.name, "OLC Anonymized Eos Show");
    assert_eq!(show.patch.len(), 31, "expected 31 DMX-patched channels");

    // Moving head fixtures from $Personality + $Patch with 3D coordinates
    let ch1 = show.patch.get(1).expect("channel 1 moving head");
    assert_eq!(ch1.manufacturer, "Ayrton");
    assert_eq!(ch1.model, "Ghibli_Extended");
    assert!((ch1.position[1] - 2.5).abs() < 1e-3);
    assert!((ch1.position[2] - 6.75).abs() < 1e-3);

    let ch4 = show.patch.get(4).expect("channel 4 moving head");
    assert_eq!(ch4.manufacturer, "Ayrton");
    assert_eq!(ch4.model, "Diablo_S_Extended_Pan_540");

    // Channel 50 has 3 dimmer parts in eos_show.asc (50<75, 50<67, 50<70)
    let ch50 = show.patch.get(50).expect("channel 50 multipatch");
    assert_eq!(ch50.parts.len(), 3);

    // 3 CueLists (37, 23, 62 cues)
    assert_eq!(show.sequences.len(), 3);
    let seq1 = show.sequences.get(&1).expect("sequence 1");
    assert_eq!(seq1.steps.len(), 37);
    assert_eq!(show.sequences.get(&2).map(|s| s.steps.len()), Some(23));
    assert_eq!(show.sequences.get(&3).map(|s| s.steps.len()), Some(62));

    let cue99 = seq1.find_cue(99.0).expect("cue 99");
    assert_eq!(cue99.cue.text, "Cue 99 !!!");
    assert!(cue99.cue.is_block);
    assert!(cue99.cue.is_assert);
    assert!(!cue99.cue.device_values.is_empty());

    // Groups, Palettes, Curves, Effects, Faders
    assert_eq!(show.groups.len(), 7);
    assert_eq!(show.palettes.list_category(PaletteCategory::Focus).len(), 8);
    assert_eq!(
        show.palettes.list_category(PaletteCategory::Color).len(),
        26
    );
    assert_eq!(show.palettes.list_category(PaletteCategory::Beam).len(), 64);
    assert!(show.curves.len() >= 11);
    assert_eq!(show.effects.len(), 34);
    assert!(!show.faders.pages.is_empty());

    // Export + re-parse round-trip smoke check
    let exported = write_ascii(show);
    let reparsed = parse_ascii_with_meta(&exported).expect("reparse exported eos_show");
    assert_eq!(reparsed.show.name, show.name);
    assert_eq!(reparsed.show.effects.len(), 34);
}

#[test]
fn parses_eos_fader_wings_and_sample_asc_with_full_dialect_coverage() {
    let fw_bytes = std::fs::read(test_data_path("eos_fader_wings.asc")).expect("read fader wings");
    let fw = parse_ascii_with_meta(&decode_ascii_bytes(&fw_bytes)).expect("parse fader wings");
    assert_eq!(fw.dialect, AsciiDialect::Eos);
    assert_eq!(fw.show.patch.len(), 18);
    assert_eq!(
        fw.show.sequences.get(&1).map(|s| s.text.as_str()),
        Some("Main List")
    );
    assert_eq!(
        fw.show.sequences.get(&2).map(|s| s.text.as_str()),
        Some("Secondary List")
    );
    assert_eq!(fw.show.effects.len(), 1);
    assert!(!fw.show.faders.pages.is_empty());

    let sample_bytes = std::fs::read(test_data_path("sample.asc")).expect("read sample.asc");
    let sample =
        parse_ascii_with_meta(&decode_ascii_bytes(&sample_bytes)).expect("parse sample.asc");
    assert_eq!(sample.dialect, AsciiDialect::Olc);
    assert_eq!(sample.show.patch.len(), 58);
    assert_eq!(sample.show.groups.len(), 22);
    assert_eq!(sample.show.independents.len(), 9);
    assert!(sample.show.sequences.contains_key(&1));
    assert!(sample.show.sequences.contains_key(&2));
    assert!(sample.show.sequences.contains_key(&11));
    assert_eq!(sample.show.sequences[&1].steps.len(), 52);
    assert_eq!(sample.show.sequences[&2].steps.len(), 3);
    assert_eq!(sample.show.sequences[&11].steps.len(), 8);
    assert!(!sample.show.faders.pages.is_empty());

    let chasers = detect_ascii_chasers(&sample.show, &sample.explicit_chaser_seqs);
    assert!(
        !chasers.is_empty(),
        "expected chaser detection on sample.asc"
    );
}
