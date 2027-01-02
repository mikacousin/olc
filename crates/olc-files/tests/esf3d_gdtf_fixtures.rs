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
fn matches_legacy_oracle_on_work_esf3d_shows() {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../work/Conduites Eos");
    if !dir.exists() {
        return;
    }

    let cases: &[(&str, usize, usize, usize, usize)] = &[
        ("Nocturne Cergy 2026-12-17 11-19-42.esf3d", 37, 3, 7, 34),
        (
            "08 La Roche sur Yon 2025-12-09 12-55-00.esf3d",
            36,
            3,
            7,
            34,
        ),
        ("CDA Enghein 01-25 2025-01-18 18-15-30.esf3d", 71, 1, 17, 19),
        (
            "CONTES IMMORAUX -REFERENCE- 2021-10-10 21-13-49.esf3d",
            894,
            1,
            16,
            40,
        ),
        (
            "EDF- AGEN DUCOURNEAU - 17 NOVEMBRE 2026 2026-11-17 22-13-10.esf3d",
            157,
            2,
            13,
            23,
        ),
        ("Strip Th13 2024-01-15 15-58-08.esf3d", 98, 2, 14, 20),
    ];

    let mut mismatches = Vec::new();
    for &(file, exp_patch, exp_seqs, exp_groups, exp_effects) in cases {
        let path = dir.join(file);
        if !path.exists() {
            continue;
        }
        let bytes = std::fs::read(&path).expect("read work esf3d");
        let parsed = parse_esf3d_bytes(&bytes).expect("parse work esf3d");
        let show = &parsed.show;
        let seq_counts: Vec<(u32, usize)> = show
            .sequences
            .iter()
            .map(|(&id, s)| (id, s.steps.len()))
            .collect();
        eprintln!(
            "{file}: patch={} (exp {exp_patch}) seqs={seq_counts:?} (exp {exp_seqs}) groups={} (exp {exp_groups}) palettes={} curves={} effects={} (exp {exp_effects}) faders={} stage=({:.1}x{:.1}) drapes={}",
            show.patch.len(),
            show.groups.len(),
            show.palettes.len(),
            show.curves.len(),
            show.effects.len(),
            show.faders.pages.len(),
            show.stage.width,
            show.stage.depth,
            show.draperies.len(),
        );
        if !(exp_patch.saturating_sub(4)..=exp_patch + 2).contains(&show.patch.len())
            || show.sequences.len() != exp_seqs
            || show.groups.len() != exp_groups
            || show.effects.len() != exp_effects
        {
            mismatches.push(file);
        }
    }
    assert!(mismatches.is_empty(), "mismatches in: {mismatches:?}");

    let cergy_path = dir.join("Nocturne Cergy 2026-12-17 11-19-42.esf3d");
    if cergy_path.exists() {
        let bytes = std::fs::read(&cergy_path).expect("read Cergy");
        let show = parse_esf3d_bytes(&bytes).expect("parse Cergy").show;
        let addressed = show
            .patch
            .iter()
            .filter(|(_, d)| d.primary_address().is_some())
            .count();
        assert_eq!(addressed, 31, "expected all 31 DMX-addressed channels");

        for (ch, exp_univ, exp_dmx, exp_fp) in [
            (1, 2, 59, 58),
            (2, 2, 117, 58),
            (3, 2, 1, 58),
            (4, 2, 231, 56),
            (5, 2, 175, 56),
        ] {
            let dev = show.patch.get(ch).unwrap_or_else(|| panic!("ch {ch}"));
            let addr = dev
                .primary_address()
                .unwrap_or_else(|| panic!("ch {ch} addr"));
            assert_eq!(
                (addr.universe, addr.address),
                (exp_univ, exp_dmx),
                "ch {ch}"
            );
            assert_eq!(dev.footprint(), exp_fp, "ch {ch} footprint");
        }
    }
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
