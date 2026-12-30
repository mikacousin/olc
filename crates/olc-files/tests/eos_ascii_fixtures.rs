//! Integration tests parsing real ETC Eos / USITT ASCII `.asc` show files from `test/data/`.

use std::path::PathBuf;

use olc_files::{decode_ascii_bytes, parse_ascii};

fn test_data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/data")
        .join(name)
}

#[test]
fn parses_real_eos_show_asc_with_multipatch_cues_and_params() {
    let bytes = std::fs::read(test_data_path("eos_show.asc")).expect("read eos_show.asc");
    let text = decode_ascii_bytes(&bytes);
    let show = parse_ascii(&text).expect("parse eos_show.asc");

    assert_eq!(show.name, "OLC Anonymized Eos Show");
    assert!(show.patch.len() >= 20, "expected patched channels");
    // Channel 50 has 3 dimmer parts in eos_show.asc (50<75, 50<67, 50<70)
    let ch50 = show.patch.get(50).expect("channel 50 multipatch");
    assert_eq!(ch50.parts.len(), 3);

    let seq1 = show.sequences.get(&1).expect("sequence 1");
    assert!(seq1.steps.len() >= 25, "expected cues in eos_show.asc");

    let cue99 = seq1.find_cue(99.0).expect("cue 99");
    assert_eq!(cue99.cue.text, "Cue 99 !!!");
    assert!(cue99.cue.is_block);
    assert!(cue99.cue.is_assert);
    assert!(!cue99.cue.device_values.is_empty());

    assert!(!show.faders.pages.is_empty() || !show.faders.fixed_faders.is_empty());
}

#[test]
fn parses_eos_fader_wings_and_sample_asc() {
    for file in ["eos_fader_wings.asc", "sample.asc"] {
        let bytes = std::fs::read(test_data_path(file)).expect("read asc fixture");
        let text = decode_ascii_bytes(&bytes);
        let show = parse_ascii(&text).expect("parse asc fixture");
        assert!(!show.name.is_empty());
    }
}
