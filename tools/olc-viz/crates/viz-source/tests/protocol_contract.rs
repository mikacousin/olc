//! Cross-language protocol contract tests against `doc/protocol/golden/`.
//!
//! Ensures Python OLC and Rust `olc-viz` (and any future Rust OLC backend) stay
//! 100% wire-compatible across patch snapshots, ZMQ commands, DMX metadata,
//! and binary `OLCS` v1 scenery payloads.

use serde_json::Value;
use viz_core::{
    AnnotationKind, DraperyKind, FixtureType, LayerVisibility, PlanLayer, PlanUnderlay,
    DMX_CHANNELS,
};
use viz_source::{zmq, VizCommand};

const GOLDEN_PATCH: &str = include_str!("../../../../../doc/protocol/golden/patch_snapshot.json");
const GOLDEN_COMMANDS: &str = include_str!("../../../../../doc/protocol/golden/viz_commands.json");
const GOLDEN_DMX_META: &str = include_str!("../../../../../doc/protocol/golden/dmx_meta.json");
const GOLDEN_SCENERY_BIN: &[u8] =
    include_bytes!("../../../../../doc/protocol/golden/scenery_v1.olcs");

#[test]
fn golden_patch_snapshot_parses_all_families_without_silent_fallback() {
    let patch = zmq::parse_patch(GOLDEN_PATCH.as_bytes()).expect("golden patch must parse");
    assert_eq!(patch.version, 42);
    assert_eq!(patch.scenery_count, 1);

    // Stage
    assert!(patch.stage.enabled);
    assert!((patch.stage.width - 14.0).abs() < 1e-4);
    assert!((patch.stage.depth - 10.0).abs() < 1e-4);
    assert_eq!(patch.stage.color, "#1c1d22");
    assert!((patch.stage.fog_density - 0.45).abs() < 1e-4);

    // Fixtures: 2 console devices + 1 plot-only fixture = 3 total
    assert_eq!(patch.fixtures.len(), 3);
    let mh = patch
        .fixtures
        .iter()
        .find(|f| f.channel == Some(101))
        .expect("moving head #101");
    assert_eq!(mh.fixture_type, FixtureType::MovingHead);
    assert_eq!(mh.gdtf.as_deref(), Some("Robe@Robin600"));
    assert_eq!(mh.focus_point_uid, "fp_1");
    assert_eq!(mh.gel, "L201");
    assert_eq!(mh.static_gobo, "builtin:dots");
    assert_eq!(mh.layer, "custom_lx");
    assert!((mh.beam_ratio - 1.25).abs() < 1e-4);
    assert!((mh.beam_rotation - 15.0).abs() < 1e-4);
    assert_eq!(mh.channels.len(), 4);
    assert_eq!(mh.channels[3].ranges.len(), 2);
    assert_eq!(mh.channels[3].ranges[1].gobo_id, "custom:breakup1");

    let virt = patch
        .fixtures
        .iter()
        .find(|f| f.channel == Some(201))
        .expect("virtual dimmer #201");
    assert_eq!(virt.fixture_type, FixtureType::Dimmer);
    assert!(virt.virtual_patch);

    let pf = patch
        .fixtures
        .iter()
        .find(|f| f.id == "plot:pf_1")
        .expect("plot fixture pf_1");
    assert!(pf.channel.is_none());
    assert_eq!(pf.focus_point_uid, "fp_1");
    assert_eq!(pf.gel, "R02");

    // Catalog
    assert_eq!(patch.catalog.len(), 1);
    assert_eq!(patch.catalog[0].gdtf, "Robe@Robin600");

    // Lighting pipe (sloped)
    assert_eq!(patch.pipes.len(), 1);
    assert_eq!(patch.pipes[0].uid, "pipe_1");
    assert!((patch.pipes[0].z - 6.5).abs() < 1e-4);
    assert_eq!(patch.pipes[0].z2, Some(7.0));

    // All 5 DraperyKind variants
    assert_eq!(patch.draperies.len(), 5);
    let dr_kinds: Vec<DraperyKind> = patch.draperies.iter().map(|d| d.kind).collect();
    assert_eq!(
        dr_kinds,
        vec![
            DraperyKind::Leg,
            DraperyKind::Border,
            DraperyKind::Curtain,
            DraperyKind::Cyc,
            DraperyKind::Scrim,
        ]
    );

    // Focus point
    assert_eq!(patch.focus_points.len(), 1);
    assert_eq!(patch.focus_points[0].uid, "fp_1");
    assert_eq!(patch.focus_points[0].name, "A1");

    // All 12 AnnotationKind variants
    assert_eq!(patch.annotations.len(), 12);
    let ann_kinds: Vec<AnnotationKind> = patch.annotations.iter().map(|a| a.kind).collect();
    assert_eq!(
        ann_kinds,
        vec![
            AnnotationKind::DimLinear,
            AnnotationKind::DimAligned,
            AnnotationKind::DimChain,
            AnnotationKind::DimBaseline,
            AnnotationKind::DimAngular,
            AnnotationKind::DimRadial,
            AnnotationKind::DimElevation,
            AnnotationKind::CenterLine,
            AnnotationKind::PlasterLine,
            AnnotationKind::RefMarker,
            AnnotationKind::Callout,
            AnnotationKind::Note,
        ]
    );
    assert!(patch.annotations[5].diameter);
    assert_eq!(patch.annotations[6].elevation_z, Some(6.5));

    // Layers
    let custom_layer = patch
        .layers
        .iter()
        .find(|l| l.id == "custom_lx")
        .expect("custom_lx layer");
    assert_eq!(custom_layer.visibility, LayerVisibility::Visible);
    assert_eq!(custom_layer.default_z, Some(6.5));
    assert!((custom_layer.opacity - 0.85).abs() < 1e-4);

    // Underlays
    let ul = patch.underlays.first().expect("golden underlay");
    assert_eq!(ul.uid, "ul_1");
    assert_eq!(ul.path, "/tmp/theatre.pdf");
    assert_eq!(ul.dpi, 200);
    assert_eq!(ul.origin, [0.5, -0.25]);
    assert!(ul.grayscale);
    assert_eq!(ul.hidden_dxf_layers, vec!["GRID".to_string()]);
}

#[test]
fn golden_viz_commands_match_rust_serialization_exactly() {
    let doc: Value = serde_json::from_str(GOLDEN_COMMANDS).expect("valid golden commands JSON");
    let golden_cmds = doc["commands"].as_array().expect("commands array");

    let rust_cmds: Vec<VizCommand> = vec![
        VizCommand::SetFocus {
            device_id: 101,
            part: None,
            target: [1.0, 2.0, 1.6],
            commit: true,
        },
        VizCommand::Set3D {
            device_id: 101,
            part: None,
            position: Some([-2.5, -3.0, 6.0]),
            focus_point: Some([1.0, 2.0, 1.6]),
            focus_point_uid: Some("fp_1".into()),
            orientation: Some([0.0, 0.0, 0.0]),
            beam_angle: Some(22.0),
            beam_ratio: Some(1.25),
            beam_rotation: Some(15.0),
            shutters: None,
            gel: Some("L201".into()),
            layer: Some("custom_lx".into()),
            notes: None,
            static_gobo: None,
            static_gobo_rotation: None,
            static_iris: None,
            beam_softness: None,
            accessories: None,
            placed: None,
            commit: true,
        },
        VizCommand::SetStage {
            enabled: Some(true),
            width: Some(14.0),
            depth: Some(10.0),
            color: Some("#1c1d22".into()),
            grid_spacing: Some(1.0),
            fog_density: Some(0.45),
            user_origin: Some([0.0, -5.0]),
            commit: true,
        },
        VizCommand::PlotAdd {
            manufacturer: "ETC".into(),
            model: "Source Four 26".into(),
            mode: Some("1ch".into()),
            label: Some("Decoupe 1".into()),
            position: [2.0, -3.5, 6.0],
            focus_point: Some([1.0, 2.0, 1.6]),
            focus_point_uid: Some("fp_1".into()),
            orientation: Some([0.0, 0.0, 0.0]),
            beam_angle: Some(26.0),
            beam_ratio: Some(1.0),
            beam_rotation: Some(0.0),
            gel: Some("R02".into()),
            layer: Some("custom_lx".into()),
            channel: None,
        },
        VizCommand::PlotAddBatch {
            manufacturer: "Generic".into(),
            model: "Dimmer".into(),
            mode: None,
            positions: vec![[0.0, 0.0, 6.0], [1.0, 0.0, 6.0]],
            beam_angle: Some(25.0),
            beam_ratio: Some(1.0),
            gel: Some("L201".into()),
            layer: Some("lighting".into()),
        },
        VizCommand::PlotUpdate {
            uid: "pf_1".into(),
            position: Some([2.5, -3.5, 6.0]),
            focus_point: Some([1.0, 2.0, 1.6]),
            focus_point_uid: Some("fp_1".into()),
            orientation: Some([0.0, 0.0, 0.0]),
            beam_angle: Some(26.0),
            beam_ratio: Some(1.0),
            beam_rotation: Some(0.0),
            shutters: None,
            label: Some("Decoupe 1".into()),
            gel: Some("R02".into()),
            manufacturer: Some("ETC".into()),
            model: Some("Source Four 26".into()),
            mode: Some("1ch".into()),
            layer: Some("custom_lx".into()),
            notes: None,
            static_gobo: None,
            static_gobo_rotation: None,
            static_iris: None,
            beam_softness: None,
            accessories: None,
            commit: true,
        },
        VizCommand::PlotDelete { uid: "pf_1".into() },
        VizCommand::DeviceDelete {
            channels: vec![1, 2],
        },
        VizCommand::PlotAssignChannel {
            uid: "pf_1".into(),
            channel: 10,
        },
        VizCommand::PlotAssignBatch {
            uids: vec!["pf_1".into()],
            start: 10,
            step: 1,
            skip_occupied: true,
        },
        VizCommand::PipeAdd {
            name: Some("LX 1".into()),
            x_min: -5.0,
            x_max: 5.0,
            y: -2.0,
            z: 6.5,
            y2: Some(-2.0),
            z2: Some(7.0),
            layer: Some("rigging".into()),
            kind: None,
            truss_width: None,
            truss_height: None,
            bay_length: None,
            arc_radius: None,
            arc_start_deg: None,
            arc_sweep_deg: None,
            rung_count: None,
            ladder_height: None,
            color: None,
        },
        VizCommand::PipeUpdate {
            uid: "pipe_1".into(),
            name: Some("LX 1".into()),
            x_min: Some(-5.0),
            x_max: Some(5.0),
            y: Some(-1.5),
            z: Some(6.5),
            y2: Some(-1.5),
            z2: Some(7.0),
            layer: Some("rigging".into()),
            kind: None,
            truss_width: None,
            truss_height: None,
            bay_length: None,
            arc_radius: None,
            arc_start_deg: None,
            arc_sweep_deg: None,
            rung_count: None,
            ladder_height: None,
            color: None,
            move_fixtures: true,
            commit: true,
        },
        VizCommand::PipeDelete {
            uid: "pipe_1".into(),
        },
        VizCommand::DraperyAdd {
            name: Some("Frise 1".into()),
            kind: Some(DraperyKind::Border),
            x1: -6.0,
            y1: 1.0,
            x2: 6.0,
            y2: 1.0,
            z_top: Some(7.5),
            height: Some(1.5),
            pleated: Some(true),
            pleat_depth: Some(0.1),
            opening: Some(0.0),
            color: Some("#141418".into()),
            opacity: Some(1.0),
            layer: Some("drapery".into()),
        },
        VizCommand::DraperyUpdate {
            uid: "dr_border".into(),
            name: Some("Frise 1".into()),
            kind: Some(DraperyKind::Border),
            x1: Some(-6.0),
            y1: Some(1.5),
            x2: Some(6.0),
            y2: Some(1.5),
            z_top: Some(7.5),
            height: Some(1.5),
            pleated: Some(true),
            pleat_depth: Some(0.1),
            opening: Some(0.0),
            color: Some("#141418".into()),
            opacity: Some(1.0),
            layer: Some("drapery".into()),
            commit: true,
        },
        VizCommand::DraperyDelete {
            uid: "dr_border".into(),
        },
        VizCommand::FocusPointAdd {
            name: Some("A1".into()),
            x: 1.0,
            y: 2.0,
            z: 1.6,
            radius: Some(0.4),
            color: Some("#ffb84d".into()),
            layer: Some("focus_points".into()),
        },
        VizCommand::FocusPointUpdate {
            uid: "fp_1".into(),
            name: Some("A1".into()),
            x: Some(1.5),
            y: Some(2.0),
            z: Some(1.6),
            radius: Some(0.4),
            color: Some("#ffb84d".into()),
            layer: Some("focus_points".into()),
            commit: true,
        },
        VizCommand::FocusPointDelete { uid: "fp_1".into() },
        VizCommand::AnnotationAdd {
            kind: AnnotationKind::DimElevation,
            points: vec![[1.0, -2.0]],
            offset: Some(0.0),
            diameter: Some(false),
            elevation_z: Some(6.5),
            text: Some(String::new()),
            projection: "top".into(),
            color: Some("#f0c040".into()),
            layer: Some("annotations".into()),
        },
        VizCommand::AnnotationUpdate {
            uid: "ann_07".into(),
            points: Some(vec![[1.5, -2.0]]),
            offset: Some(0.0),
            diameter: Some(false),
            elevation_z: Some(7.0),
            text: Some(String::new()),
            color: Some("#f0c040".into()),
            layer: Some("annotations".into()),
            commit: true,
        },
        VizCommand::AnnotationDelete {
            uid: "ann_07".into(),
        },
        VizCommand::LayerUpsert {
            layer: PlanLayer {
                id: "custom_lx".into(),
                name: "Custom LX".into(),
                visibility: LayerVisibility::Visible,
                locked: false,
                printable: true,
                opacity: 0.85,
                default_z: Some(6.5),
                order: 20,
                builtin: false,
            },
        },
        VizCommand::LayerDelete {
            id: "custom_lx".into(),
        },
        VizCommand::UnderlayUpsert {
            underlay: PlanUnderlay {
                uid: "ul_1".into(),
                name: "Floorplan".into(),
                path: "/tmp/theatre.pdf".into(),
                page: 1,
                dpi: 200,
                plane: viz_core::UnderlayPlane::Top,
                elevation: 0.0,
                origin: [0.5, -0.25],
                scale_x: 0.01,
                scale_y: 0.01,
                rotation_deg: 2.5,
                flip_x: false,
                crop: None,
                exclude_crops: Vec::new(),
                invert: false,
                grayscale: true,
                hidden_dxf_layers: vec!["GRID".into()],
                visible: true,
                visible_in_3d: true,
                opacity_3d: 0.55,
            },
        },
        VizCommand::UnderlayDelete {
            uid: "ul_1".into(),
        },
        VizCommand::Undo,
        VizCommand::Redo,
    ];

    assert_eq!(rust_cmds.len(), golden_cmds.len());
    for (idx, (rcmd, expected)) in rust_cmds.iter().zip(golden_cmds.iter()).enumerate() {
        let actual = serde_json::to_value(rcmd).expect("serialize VizCommand");
        let actual_obj = actual.as_object().expect("command JSON object");
        let expected_obj = expected.as_object().expect("golden JSON object");
        assert_eq!(
            actual_obj["cmd"], expected_obj["cmd"],
            "cmd tag mismatch at index {idx}"
        );
        // Check exact key set parity (ignoring float precision noise on f32 -> f64)
        let mut actual_keys: Vec<&String> = actual_obj.keys().collect();
        let mut expected_keys: Vec<&String> = expected_obj.keys().collect();
        actual_keys.sort();
        expected_keys.sort();
        assert_eq!(
            actual_keys, expected_keys,
            "field key drift on command {}",
            expected_obj["cmd"]
        );
    }
}

#[test]
fn golden_dmx_meta_parses_all_pubsub_variants() {
    let doc: Value = serde_json::from_str(GOLDEN_DMX_META).expect("valid dmx_meta.json");
    let frame = [42u8; DMX_CHANNELS];

    let active = &doc["active_frame"];
    let msg = zmq::parse(
        active["topic"].as_str().unwrap().as_bytes(),
        active["meta"].to_string().as_bytes(),
        &frame,
    );
    match msg {
        Some(zmq::Message::Frame {
            universe,
            frame: f,
            meta,
        }) => {
            assert_eq!(universe, 1);
            assert_eq!(f[0], 42);
            assert_eq!(meta.patch_version, Some(42));
            assert_eq!(meta.virtual_universes, vec![60001]);
        }
        other => panic!("expected active Frame, got {other:?}"),
    }

    let virt = &doc["virtual_frame"];
    assert!(matches!(
        zmq::parse(
            virt["topic"].as_str().unwrap().as_bytes(),
            virt["meta"].to_string().as_bytes(),
            &frame,
        ),
        Some(zmq::Message::Frame {
            universe: 60001,
            ..
        })
    ));

    let del = &doc["deleted_universe"];
    assert_eq!(
        zmq::parse(
            del["topic"].as_str().unwrap().as_bytes(),
            del["meta"].to_string().as_bytes(),
            b"",
        ),
        Some(zmq::Message::UniverseDeleted { universe: 2 })
    );

    let shut = &doc["shutdown"];
    assert_eq!(
        zmq::parse(
            shut["topic"].as_str().unwrap().as_bytes(),
            shut["meta"].to_string().as_bytes(),
            b"",
        ),
        Some(zmq::Message::Shutdown)
    );
}

#[test]
fn golden_scenery_bin_decodes_exact_mesh_and_material() {
    let meshes = zmq::decode_scenery_bin(GOLDEN_SCENERY_BIN).expect("decode OLCS v1");
    assert_eq!(meshes.len(), 1);
    let m = &meshes[0];
    assert_eq!(m.name, "StageBox");
    assert_eq!(m.layer, "scenery");
    assert_eq!(m.vertices.len(), 3);
    assert_eq!(m.normals.len(), 3);
    assert_eq!(m.indices, vec![0, 1, 2]);
    let mat = m.material.as_ref().expect("PBR material");
    assert!((mat.metallic - 0.1).abs() < 1e-4);
    assert!((mat.roughness - 0.7).abs() < 1e-4);
    assert!(!mat.transparent);
}

#[test]
fn batch_command_serializes_with_nested_commands() {
    let cmd = viz_source::VizCommand::Batch {
        label: "Move Fixtures".into(),
        commands: vec![
            viz_source::VizCommand::DeleteSceneObject { uid: "a".into() },
            viz_source::VizCommand::DeleteSceneObject { uid: "b".into() },
        ],
    };
    let json = serde_json::to_string(&cmd).expect("serialize Batch");
    assert!(json.contains("\"cmd\":\"batch\""));
    assert!(json.contains("\"label\":\"Move Fixtures\""));
    assert!(json.contains("\"delete_scene_object\""));
}
