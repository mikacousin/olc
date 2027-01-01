//! Integration tests for `.esf3d`/`.esf2` and `.gdtf` fixtures in `test/data/`.

use std::path::PathBuf;

use olc_devices::ChannelType;
use olc_files::{parse_esf3d_bytes, parse_gdtf_full_bytes};
use olc_show::PaletteCategory;

fn test_data_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../test/data")
        .join(name)
}

#[test]
fn parses_real_eos_esf3d_32_and_33_fixtures() {
    for (file, expected_title) in [
        ("eos_sample_32.esf3d", "Anon Show 32"),
        ("eos_sample_33.esf3d", "Anon Show 33"),
    ] {
        let bytes = std::fs::read(test_data_path(file)).expect("read esf3d");
        let parsed = parse_esf3d_bytes(&bytes).expect("parse esf3d");
        let show = &parsed.show;

        assert_eq!(show.name, expected_title);
        assert!(
            show.patch.len() >= 2,
            "{file}: expected >= 2 patched fixtures, got {}",
            show.patch.len()
        );
        let ch1 = show.patch.get(1).expect("ch 1");
        assert_eq!(ch1.gel, "L201");
        assert!((ch1.position[2] - 5.0).abs() < 1e-3);

        let seq1 = show.sequences.get(&1).expect("seq 1");
        assert_eq!(seq1.steps.len(), 3, "{file}: expected 3 cues in seq 1");

        assert_eq!(show.groups.len(), 1, "{file}: expected 1 group");
        assert!(
            !show
                .palettes
                .list_category(PaletteCategory::Color)
                .is_empty()
        );
        assert!(
            !show
                .palettes
                .list_category(PaletteCategory::Focus)
                .is_empty()
        );
        assert!(show.curves.len() >= 2, "{file}: expected >= 2 curves");
        assert_eq!(show.effects.len(), 1, "{file}: expected 1 effect");
        assert!(!show.faders.pages.is_empty(), "{file}: expected faders");
    }
}

#[test]
fn parses_nocturne_cergy_if_present() {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("../../work/Conduites Eos/Nocturne Cergy 2026-12-17 11-19-42.esf3d");
    if !path.exists() {
        return;
    }
    let bytes = std::fs::read(&path).expect("read Nocturne Cergy");
    let parsed = parse_esf3d_bytes(&bytes).expect("parse Nocturne Cergy");
    let show = &parsed.show;

    eprintln!(
        "Nocturne Cergy -> patch: {}, seqs: {}, cues(seq1): {}, groups: {}, palettes: {}, effects: {}, curves: {}, faders: {}",
        show.patch.len(),
        show.sequences.len(),
        show.sequences.get(&1).map_or(0, |s| s.steps.len()),
        show.groups.len(),
        show.palettes.len(),
        show.effects.len(),
        show.curves.len(),
        show.faders.pages.len(),
    );
    assert!(
        show.patch.len() >= 102,
        "expected >= 102 channels in patch, got {}",
        show.patch.len()
    );
    let ch1 = show.patch.get(1).expect("ch 1");
    assert_eq!(ch1.manufacturer, "Ayrton");
    assert!(ch1.model.contains("Ghibli"), "ch1 model={}", ch1.model);
    assert!(
        ch1.channels.len() >= 40,
        "ch1 channels={}",
        ch1.channels.len()
    );
    let addr1 = ch1.primary_address().expect("ch1 addr");
    assert_eq!((addr1.universe, addr1.address), (2, 59));

    let ch3 = show.patch.get(3).expect("ch 3");
    let addr3 = ch3.primary_address().expect("ch3 addr");
    assert_eq!((addr3.universe, addr3.address), (2, 1));

    let ch6 = show.patch.get(6).expect("ch 6 unpatched");
    assert!(ch6.primary_address().is_none());
}

#[test]
fn parses_real_gdtf_fixtures_with_wheels_ranges_and_rgbl() {
    let gobo_bytes =
        std::fs::read(test_data_path("sample_moving_head_gobos.gdtf")).expect("read gobo gdtf");
    let gobo = parse_gdtf_full_bytes(&gobo_bytes).expect("parse gobo gdtf");
    assert!(!gobo.wheels.is_empty(), "expected GDTF wheels");
    assert!(
        gobo.definition
            .dmx_modes
            .iter()
            .any(|m| m.channels.iter().any(|c| !c.ranges.is_empty())),
        "expected ChannelFunction/ChannelSet ranges"
    );

    let rgbl_bytes =
        std::fs::read(test_data_path("sample_rgbl_moving_head.gdtf")).expect("read rgbl gdtf");
    let rgbl = parse_gdtf_full_bytes(&rgbl_bytes).expect("parse rgbl gdtf");
    assert!(
        rgbl.definition.dmx_modes.iter().any(|m| m
            .channels
            .iter()
            .any(|c| c.channel_type == ChannelType::Lime)),
        "expected Lime channel in RGBL moving head"
    );
}
