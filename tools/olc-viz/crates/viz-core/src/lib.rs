//! Shared data model: scene, fixtures, patch, views.
//!
//! This crate does not depend on UI, networking, or GPU.
//! Units: meters and degrees everywhere; conversion only at boundaries
//! (MVR import in millimeters, plan export according to scale).

pub mod gels;

use serde::{Deserialize, Serialize};

/// Number of channels in a DMX universe.
pub const DMX_CHANNELS: usize = 512;

/// A complete DMX frame.
pub type DmxFrame = [u8; DMX_CHANNELS];

#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub const ZERO: Vec3 = Vec3 {
        x: 0.0,
        y: 0.0,
        z: 0.0,
    };

    pub const fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
}

/// Fixture orientation (degrees).
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Orientation {
    pub yaw: f32,
    pub pitch: f32,
    pub roll: f32,
}

/// DMX address: universe (1-based) and channel (1..=512).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct DmxAddress {
    pub universe: u16,
    pub channel: u16,
}

mod fixture;
mod plan;
mod scenery;

pub use fixture::*;
pub use plan::*;
pub use scenery::*;

pub(crate) fn default_true() -> bool {
    true
}

pub(crate) fn default_static_iris() -> f32 {
    100.0
}

fn default_stage_enabled() -> bool {
    true
}

/// Stage floor and atmospheric fog configuration (in meters, Z-up).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stage {
    pub width: f32,
    pub depth: f32,
    pub color: String,
    pub grid_spacing: f32,
    pub fog_density: f32,
    #[serde(default = "default_stage_enabled")]
    pub enabled: bool,
    /// User-defined Plan coordinate origin `[ox, oy]` in world meters.
    /// Internal world `(0, 0, 0)` stays invariant; Plan rulers, grid, snap,
    /// HUD, Inspector X/Y, and exports display `(world - user_origin)`.
    #[serde(default)]
    pub user_origin: [f32; 2],
}

impl Stage {
    /// Convert a world XY point (meters) into User Origin XY coordinates.
    #[inline]
    pub fn world_to_user_xy(&self, world_xy: [f32; 2]) -> [f32; 2] {
        [
            world_xy[0] - self.user_origin[0],
            world_xy[1] - self.user_origin[1],
        ]
    }

    /// Convert a User Origin XY point (meters) back into world XY coordinates.
    #[inline]
    pub fn user_to_world_xy(&self, user_xy: [f32; 2]) -> [f32; 2] {
        [
            user_xy[0] + self.user_origin[0],
            user_xy[1] + self.user_origin[1],
        ]
    }

    /// True when a non-zero User Origin offset is active.
    #[inline]
    pub fn has_custom_origin(&self) -> bool {
        self.user_origin[0].abs() > 1e-4 || self.user_origin[1].abs() > 1e-4
    }
}

impl Default for Stage {
    fn default() -> Self {
        Self {
            width: 12.0,
            depth: 10.0,
            color: "#222226".to_string(),
            grid_spacing: 1.0,
            fog_density: 0.35,
            enabled: true,
            user_origin: [0.0, 0.0],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plan_view_defaults() {
        let v = View::plan("Masse");
        assert_eq!(v.kind, ViewKind::Plan);
        assert_eq!(v.scale, 50);
        assert_eq!(v.paper.size_mm(), (420.0, 297.0));
    }

    #[test]
    fn moving_head_with_profile_or_fresnel_name_keeps_moving_head_shape() {
        let base = |model: &str, ftype: FixtureType| Fixture {
            id: "f1".into(),
            channel: Some(1),
            unit: None,
            name: model.into(),
            model: model.into(),
            fixture_type: ftype,
            gdtf: None,
            mode: None,
            address: None,
            footprint: None,
            position: Vec3::ZERO,
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Shutters::default(),
            static_gobo: String::new(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: Vec::new(),
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        };

        assert_eq!(
            base("ROBIN T1 Profile", FixtureType::MovingHead).shape(),
            FixtureShape::MovingHead
        );
        assert_eq!(
            base("ROBIN T1 Fresnel", FixtureType::MovingHead).shape(),
            FixtureShape::MovingHead
        );
        assert_eq!(
            base("Profile 614SX", FixtureType::Dimmer).shape(),
            FixtureShape::Profile
        );
    }

    #[test]
    fn rigging_angles_both_conventions_and_roundtrip() {
        // 45° front shot from pipe (0, -6, 6) to center stage (0, 0, 0)
        let a45 = RiggingAngles::from_points([0.0, -6.0, 6.0], [0.0, 0.0, 0.0]);
        assert!((a45.tilt_from_horizontal_deg - 45.0).abs() < 1e-3);
        assert!((a45.tilt_from_vertical_deg - 45.0).abs() < 1e-3);
        assert!(a45.pan_deg.abs() < 1e-3);
        assert_eq!(a45.format_short(TiltConvention::FromHorizontal), "↓45°");
        assert_eq!(a45.format_short(TiltConvention::FromVertical), "45°V");

        // Straight down (douche)
        let down = RiggingAngles::from_points([0.0, 0.0, 6.0], [0.0, 0.0, 0.0]);
        assert!((down.tilt_from_horizontal_deg - 90.0).abs() < 1e-3);
        assert!(down.tilt_from_vertical_deg.abs() < 1e-3);
        assert_eq!(down.format_short(TiltConvention::FromHorizontal), "↓90°");
        assert_eq!(down.format_short(TiltConvention::FromVertical), "0°V");

        // Angled shot: (-3, -4, 6) -> (0, 0, 0): dx=+3, dy=+4, dz=-6, horiz=5
        let angled = RiggingAngles::from_points([-3.0, -4.0, 6.0], [0.0, 0.0, 0.0]);
        assert!((angled.tilt_from_horizontal_deg - 50.194).abs() < 0.05);
        assert!((angled.tilt_from_vertical_deg - 39.806).abs() < 0.05);
        assert!((angled.pan_deg - 36.87).abs() < 0.05);

        // Round-trip focus_point_from_rigging_angles in both conventions
        for (conv, tilt) in [
            (TiltConvention::FromHorizontal, 60.0f32),
            (TiltConvention::FromVertical, 30.0f32),
        ] {
            let fp = focus_point_from_rigging_angles([2.0, -4.0, 6.0], -25.0, tilt, conv, 0.0, 6.0);
            assert!(fp[2].abs() < 1e-3);
            let back = RiggingAngles::from_points([2.0, -4.0, 6.0], fp);
            assert!((back.display_tilt(conv) - tilt).abs() < 1e-2);
            assert!((back.pan_deg - (-25.0)).abs() < 1e-2);
        }
    }

    #[test]
    fn photometric_power_scales_monotonically_with_wattage_zoom_and_gel() {
        let g500 = photometric_gain(6500.0, 25.0, None);
        let g1k = photometric_gain(12500.0, 25.0, None);
        let g2k = photometric_gain(28000.0, 25.0, None);
        let g5k = photometric_gain(90000.0, 25.0, None);
        assert!(g500 < g1k && g1k < g2k && g2k < g5k);
        assert!((g1k - 1.0).abs() < 1e-3);

        // Tighter zoom concentrates flux; dense gel attenuates
        assert!(photometric_gain(12500.0, 12.0, None) > g1k);
        assert!(photometric_gain(12500.0, 50.0, None) < g1k);
        assert!(photometric_gain(12500.0, 25.0, Some(5.0)) < g1k);

        // Estimated lux increases with flux and decreases with distance
        let lx_1k = estimate_lux(12500.0, 25.0, 6.0, None);
        let lx_2k = estimate_lux(28000.0, 25.0, 6.0, None);
        assert!(lx_2k > lx_1k * 2.0);
        assert!(estimate_lux(12500.0, 25.0, 12.0, None) < lx_1k * 0.3);
    }

    #[test]
    fn plan_layer_resolve_matrix_covers_all_options_and_states() {
        let mut layer = PlanLayer {
            id: "rigging".into(),
            name: "Rigging".into(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: Some(6.0),
            order: 30,
            builtin: true,
        };

        // Non-active visible unlocked layer across all 4 LayerOptions
        let s_active_only = layer.resolve("lighting", LayerOptions::ActiveOnly);
        assert!(!s_active_only.visible && !s_active_only.interactive && !s_active_only.snappable);

        let s_gray_snap = layer.resolve("lighting", LayerOptions::GraySnapOthers);
        assert!(
            s_gray_snap.visible
                && s_gray_snap.gray
                && !s_gray_snap.interactive
                && s_gray_snap.snappable
        );

        let s_show_snap = layer.resolve("lighting", LayerOptions::ShowSnapOthers);
        assert!(
            s_show_snap.visible
                && !s_show_snap.gray
                && !s_show_snap.interactive
                && s_show_snap.snappable
        );

        let s_all = layer.resolve("lighting", LayerOptions::ShowSnapModifyOthers);
        assert!(s_all.visible && !s_all.gray && s_all.interactive && s_all.snappable);

        // Active layer is always visible & interactive unless locked/gray/hidden
        let s_self = layer.resolve("rigging", LayerOptions::ActiveOnly);
        assert!(s_self.visible && !s_self.gray && s_self.interactive);

        // Locked layer stays visible & snappable but never interactive
        layer.locked = true;
        let s_locked = layer.resolve("rigging", LayerOptions::ShowSnapModifyOthers);
        assert!(s_locked.visible && !s_locked.interactive && s_locked.snappable);

        // Gray layer is visible, non-interactive, reduced alpha
        layer.locked = false;
        layer.visibility = LayerVisibility::Gray;
        let s_gray = layer.resolve("rigging", LayerOptions::ShowSnapModifyOthers);
        assert!(s_gray.visible && s_gray.gray && !s_gray.interactive && s_gray.alpha < 0.4);

        // Hidden layer is invisible regardless of active status
        layer.visibility = LayerVisibility::Hidden;
        let s_hidden = layer.resolve("rigging", LayerOptions::ShowSnapModifyOthers);
        assert!(!s_hidden.visible && !s_hidden.interactive && !s_hidden.snappable);
    }

    #[test]
    fn patch_effective_layers_fills_defaults_and_sorts_by_order() {
        let mut p = Patch::default();
        let defs = p.effective_layers();
        assert_eq!(defs.len(), 9);
        assert_eq!(defs[0].id, LAYER_UNDERLAY);
        assert_eq!(defs[3].id, LAYER_DECKS);
        assert_eq!(defs[4].id, LAYER_DRAPERY);
        assert_eq!(defs[5].id, LAYER_AV);
        assert_eq!(defs[8].id, LAYER_ANNOTATIONS);

        p.layers.push(PlanLayer {
            id: "floor".into(),
            name: "Floor".into(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 35,
            builtin: false,
        });
        let merged = p.effective_layers();
        assert_eq!(merged.len(), 10);
        let floor_idx = merged.iter().position(|l| l.id == "floor").unwrap();
        let rig_idx = merged.iter().position(|l| l.id == LAYER_RIGGING).unwrap();
        let light_idx = merged.iter().position(|l| l.id == LAYER_LIGHTING).unwrap();
        assert!(rig_idx < floor_idx && floor_idx < light_idx);
    }

    #[test]
    fn drapery_helpers_and_defaults() {
        let d: Drapery = serde_json::from_str(
            r#"{"uid":"d1","name":"Pendrillon J1","kind":"leg","x1":-6.0,"y1":1.0,"x2":-4.0,"y2":1.0}"#,
        )
        .unwrap();
        assert_eq!(d.kind, DraperyKind::Leg);
        assert_eq!(d.effective_layer(), LAYER_DRAPERY);
        assert!((d.length() - 2.0).abs() < 1e-5);
        assert!((d.z_top - 7.0).abs() < 1e-5);
        assert!((d.z_bottom() - 0.0).abs() < 1e-5);
        assert!(d.pleated);
        assert_eq!(d.color, "#141418");

        // Closed pleated drapery -> 1 sinusoidal polyline with >2 points
        let poly_closed = d.top_polylines_2d();
        assert_eq!(poly_closed.len(), 1);
        assert!(poly_closed[0].len() > 8);

        // Opened drapery -> 2 panels
        let mut d_open = d.clone();
        d_open.opening = 0.4;
        assert_eq!(d_open.top_polylines_2d().len(), 2);

        // Unpleated cyc -> straight 2-point polyline
        let mut d_cyc = d;
        d_cyc.pleated = false;
        assert_eq!(d_cyc.top_polylines_2d()[0].len(), 2);
    }

    #[test]
    fn scenery_feature_edges_strip_coplanar_fan_and_keep_creases() {
        // Flat floor quad (0,0,0)-(10,0,0)-(10,10,0)-(0,10,0) triangulated as 2 coplanar
        // triangles with DUPLICATED vertices (like glTF exports) + a 90° vertical back wall.
        let mesh = SceneryMesh {
            vertices: vec![
                // Floor tri 1
                [0.0, 0.0, 0.0],
                [10.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                // Floor tri 2 (duplicate vertices at corners 0 and 2)
                [0.0, 0.0, 0.0],
                [10.0, 10.0, 0.0],
                [0.0, 10.0, 0.0],
                // Back wall at Y=10, Z=0..5 (2 coplanar tris)
                [0.0, 10.0, 0.0],
                [10.0, 10.0, 0.0],
                [10.0, 10.0, 5.0],
                [0.0, 10.0, 0.0],
                [10.0, 10.0, 5.0],
                [0.0, 10.0, 5.0],
            ],
            indices: vec![0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11],
            ..Default::default()
        };
        let edges = mesh.feature_edges(0.94);
        // 4 floor boundary edges + 3 remaining wall boundary edges = 7 edges total
        // (the shared crease at Y=10,Z=0 is kept once; both coplanar diagonals are stripped!)
        assert_eq!(edges.len(), 7);
    }

    #[test]
    fn scenery_feature_edges_dedup_double_sided_disk_strips_chords() {
        // Double-sided 8-gon flat disk (like ESF3D Cylindre cap) triangulated as a fan
        // from vertex 0, with every triangle duplicated in reverse winding.
        let n = 8usize;
        let mut vertices = Vec::with_capacity(n);
        for i in 0..n {
            let ang = (i as f32) * std::f32::consts::TAU / (n as f32);
            vertices.push([2.5 * ang.cos(), 2.5 * ang.sin(), 0.1]);
        }
        let mut indices = Vec::new();
        for i in 1..(n - 1) {
            // Front face
            indices.extend_from_slice(&[0u32, i as u32, (i + 1) as u32]);
            // Back face (reversed winding, double-sided ESF3D mesh)
            indices.extend_from_slice(&[0u32, (i + 1) as u32, i as u32]);
        }
        let mesh = SceneryMesh {
            vertices,
            indices,
            ..Default::default()
        };
        let edges = mesh.feature_edges(0.94);
        // Only the 8 outer rim edges must remain — all 5 internal chords stripped!
        assert_eq!(edges.len(), n);
    }

    #[test]
    fn bt_250w_parabolic_center_hole_depends_on_beam_angle() {
        let bt: Fixture = serde_json::from_str(
            r#"{"id":"bt1","name":"BT 1","model":"BT 250W","position":{"x":0,"y":0,"z":5},"orientation":{"yaw":0,"pitch":0,"roll":0},"beam_angle":10.0,"beam_angle_min":6.0,"beam_angle_max":26.0}"#,
        )
        .unwrap();
        assert!(bt.is_parabolic_beamlight());
        assert!((bt.effective_luminous_flux() - 9000.0).abs() < 1e-3);

        // Tight focus (6°-7°): no central dark spot
        assert_eq!(bt.parabolic_center_hole(6.0), [0.0, 0.0]);
        assert_eq!(bt.parabolic_center_hole(7.0), [0.0, 0.0]);

        // Mid focus (16°): moderate dark spot
        let [r_mid, d_mid] = bt.parabolic_center_hole(16.0);
        assert!(
            r_mid > 0.15 && r_mid < 0.30,
            "unexpected mid hole radius: {r_mid}"
        );
        assert!(
            d_mid > 0.35 && d_mid < 0.70,
            "unexpected mid hole depth: {d_mid}"
        );

        // Wide flood (26°): pronounced dark spot
        let [r_wide, d_wide] = bt.parabolic_center_hole(26.0);
        assert!(
            (r_wide - 0.38).abs() < 1e-4,
            "unexpected wide hole radius: {r_wide}"
        );
        assert!(
            (d_wide - 0.85).abs() < 1e-4,
            "unexpected wide hole depth: {d_wide}"
        );

        // Non-parabolic fixture: never has a central dark spot
        let pc: Fixture = serde_json::from_str(
            r#"{"id":"pc1","name":"PC 1","model":"PC 1kW","position":{"x":0,"y":0,"z":5},"orientation":{"yaw":0,"pitch":0,"roll":0}}"#,
        )
        .unwrap();
        assert!(!pc.is_parabolic_beamlight());
        assert_eq!(pc.parabolic_center_hole(26.0), [0.0, 0.0]);
    }

    #[test]
    fn scene_object_primitives_and_world_matrix() {
        for prim in [
            "box",
            "cylinder",
            "plane",
            "ramp",
            "stairs",
            "stage_deck",
            "person_standing",
            "person_seated",
            "chair",
            "table",
            "wall",
            "cone",
            "sphere",
            "led_wall",
            "video_screen",
            "line_array",
            "speaker",
            "monitor",
        ] {
            let obj = SceneObject {
                name: prim.to_string(),
                primitive: prim.to_string(),
                position: [2.0, -1.0, 0.5],
                rotation: [0.0, 0.0, 90.0],
                size: [1.5, 1.0, 1.75],
                ..Default::default()
            };
            let local = obj.build_primitive_mesh().expect("primitive mesh");
            assert!(!local.vertices.is_empty());
            assert!(!local.indices.is_empty());
            let min_z = local
                .vertices
                .iter()
                .map(|v| v[2])
                .fold(f32::INFINITY, f32::min);
            assert!(min_z.abs() < 1e-4, "{prim} base not at Z=0: {min_z}");
            let world = obj.materialize_world_mesh(None).expect("world mesh");
            let w_min_z = world
                .vertices
                .iter()
                .map(|v| v[2])
                .fold(f32::INFINITY, f32::min);
            assert!((w_min_z - 0.5).abs() < 1e-4);
        }

        // Stage deck with skirt and railings vs legs, plus explicit stair step_count
        let deck_legs = SceneObject {
            primitive: "stage_deck".into(),
            size: [2.0, 1.0, 0.4],
            railings: "N".into(),
            ..Default::default()
        };
        let m_legs = deck_legs.build_primitive_mesh().unwrap();
        let max_z_legs = m_legs.vertices.iter().map(|v| v[2]).fold(0.0f32, f32::max);
        assert!((max_z_legs - 1.45).abs() < 0.02, "got {max_z_legs}");

        let deck_skirt = SceneObject {
            primitive: "stage_deck".into(),
            size: [2.0, 1.0, 0.4],
            skirt: true,
            ..Default::default()
        };
        let m_skirt = deck_skirt.build_primitive_mesh().unwrap();
        assert!(m_skirt.indices.len() < m_legs.indices.len());

        let stairs = SceneObject {
            primitive: "stairs".into(),
            size: [1.2, 2.0, 1.0],
            step_count: 6,
            railings: "LR".into(),
            ..Default::default()
        };
        assert!(stairs.build_primitive_mesh().unwrap().vertices.len() > 24 * 6);
    }

    #[test]
    fn lighting_pipe_contains_fixture_across_all_kinds() {
        let straight = LightingPipe {
            x_min: -4.0,
            x_max: 4.0,
            y: 2.0,
            z: 6.0,
            ..Default::default()
        };
        assert!(straight.contains_fixture([0.0, 2.1, 6.0], 0.35, 0.5));
        assert!(!straight.contains_fixture([0.0, 3.0, 6.0], 0.35, 0.5));

        let truss = LightingPipe {
            kind: PipeKind::TrussBox,
            x_min: -4.0,
            x_max: 4.0,
            y: 2.0,
            z: 6.0,
            truss_width: 0.40,
            truss_height: 0.40,
            ..Default::default()
        };
        assert!(truss.contains_fixture([1.0, 2.45, 6.55], 0.35, 0.5));
        assert!(!truss.contains_fixture([1.0, 3.2, 6.0], 0.35, 0.5));

        let cerce = LightingPipe {
            kind: PipeKind::CurvedPipe,
            x_min: 0.0,
            x_max: 0.0,
            y: 1.0,
            z: 7.0,
            arc_radius: 3.0,
            arc_start_deg: 0.0,
            arc_sweep_deg: 180.0,
            ..Default::default()
        };
        assert!(cerce.contains_fixture([3.0, 1.0, 7.0], 0.35, 0.5));
        assert!(cerce.contains_fixture([-3.0, 1.0, 7.0], 0.35, 0.5));
        assert!(!cerce.contains_fixture([0.0, -2.0, 7.0], 0.35, 0.5));

        let curved_truss = LightingPipe {
            kind: PipeKind::CurvedTruss,
            x_min: 0.0,
            x_max: 0.0,
            y: 0.0,
            z: 7.0,
            arc_radius: 3.0,
            arc_start_deg: 0.0,
            arc_sweep_deg: 360.0,
            truss_width: 0.30,
            truss_height: 0.30,
            ..Default::default()
        };
        assert!(curved_truss.contains_fixture([0.0, -3.2, 7.2], 0.35, 0.5));

        let ladder = LightingPipe {
            kind: PipeKind::Ladder,
            x_min: -5.0,
            x_max: -5.0,
            y: 1.0,
            z: 6.0,
            ladder_height: 3.0,
            ..Default::default()
        };
        assert!(ladder.contains_fixture([-5.0, 1.0, 4.0], 0.35, 0.5));
        assert!(!ladder.contains_fixture([-5.0, 1.0, 1.0], 0.35, 0.5));

        let boom = LightingPipe {
            kind: PipeKind::Boom,
            x_min: 5.0,
            x_max: 5.0,
            y: 1.0,
            z: 0.0,
            ladder_height: 3.5,
            ..Default::default()
        };
        assert!(boom.contains_fixture([5.0, 1.0, 2.5], 0.35, 0.5));
        assert!(!boom.contains_fixture([5.0, 1.0, 5.0], 0.35, 0.5));
    }

    #[test]
    fn compatible_accessories_match_fixture_shape() {
        let pc = FixtureShape::Pc.compatible_accessories();
        assert!(pc.contains(&"barndoor"));
        assert!(!pc.contains(&"iris"));
        assert!(!pc.contains(&"gobo_holder"));

        let prof = FixtureShape::Profile.compatible_accessories();
        assert!(prof.contains(&"iris"));
        assert!(prof.contains(&"gobo_holder"));
        assert!(!prof.contains(&"barndoor"));

        assert!(FixtureShape::MovingHead.compatible_accessories().is_empty());
        assert!(FixtureShape::Fogger.compatible_accessories().is_empty());
    }
}
