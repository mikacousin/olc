//! Shared data model: scene, fixtures, patch, views.
//!
//! This crate does not depend on UI, networking, or GPU.
//! Units: meters and degrees everywhere; conversion only at boundaries
//! (MVR import in millimeters, plan export according to scale).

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
    pub const ZERO: Vec3 = Vec3 { x: 0.0, y: 0.0, z: 0.0 };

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

/// Fixture type on the OLC side.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureType {
    Dimmer,
    MovingHead,
    LedPar,
    Strobe,
    Laser,
    #[default]
    #[serde(other)]
    Generic,
}

/// Discrete range of a DMX channel (gobo wheel, color, etc.).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ChannelRange {
    pub label: String,
    pub min: u8,
    pub max: u8,
    #[serde(default)]
    pub gobo_id: String,
    #[serde(default)]
    pub physical_min: Option<f32>,
    #[serde(default)]
    pub physical_max: Option<f32>,
}

/// Individual DMX channel of a fixture.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct DmxChannel {
    #[serde(rename = "type")]
    pub channel_type: String,
    #[serde(default)]
    pub label: String,
    pub universe: u16,
    pub address: u16,
    #[serde(default)]
    pub fine: bool,
    #[serde(default)]
    pub ultra_fine: bool,
    #[serde(default)]
    pub default_value: Option<u8>,
    #[serde(default)]
    pub physical_min: Option<f32>,
    #[serde(default)]
    pub physical_max: Option<f32>,
    #[serde(default)]
    pub ranges: Vec<ChannelRange>,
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
        }
    }
}

/// Framing shutters for an ellipsoidal / profile fixture (4 blades + gate rotation).
/// Blade order: 0 = Top (+v), 1 = Right (+u), 2 = Bottom (-v), 3 = Left (-u).
/// Each blade is `[insertion (0.0..=1.0), angle_deg (-45.0..=45.0)]`.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct Shutters {
    #[serde(default)]
    pub blades: [[f32; 2]; 4],
    #[serde(default)]
    pub rotation: f32,
}

impl Shutters {
    /// True when at least one shutter blade is inserted into the beam.
    pub fn is_active(&self) -> bool {
        self.blades.iter().any(|b| b[0] > 1e-4)
    }

    /// Return 4 half-planes `[nx, ny, d, active]` in normalized beam space `(u, v) ∈ [-1, 1]²`.
    /// The lit side satisfies `u * nx + v * ny <= d`.
    pub fn half_planes(&self) -> [[f32; 4]; 4] {
        const BASE_DEG: [f32; 4] = [90.0, 0.0, -90.0, 180.0];
        let mut out = [[0.0f32; 4]; 4];
        for i in 0..4 {
            let ins = self.blades[i][0].clamp(0.0, 1.0);
            let ang = self.blades[i][1].clamp(-45.0, 45.0);
            let theta = (BASE_DEG[i] + self.rotation.clamp(-90.0, 90.0) + ang).to_radians();
            let (sy, cx) = theta.sin_cos();
            let d = 1.0 - 2.0 * ins;
            let active = if ins > 1e-4 { 1.0 } else { 0.0 };
            out[i] = [cx, sy, d, active];
        }
        out
    }
}

/// A fixture placed in the scene.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    /// Stable identifier (MVR UUID if imported).
    pub id: String,
    /// Console channel number.
    pub channel: Option<u32>,
    /// Unit number (light plot).
    pub unit: Option<u32>,
    pub name: String,
    #[serde(default)]
    pub model: String,
    #[serde(default)]
    pub fixture_type: FixtureType,
    /// GDTF file reference (name or fingerprint), not geometry.
    pub gdtf: Option<String>,
    /// Active GDTF DMX mode.
    pub mode: Option<String>,
    pub address: Option<DmxAddress>,
    /// Number of DMX channels occupied starting at `address`.
    pub footprint: Option<u16>,
    pub position: Vec3,
    #[serde(default)]
    pub focus_point: Vec3,
    pub orientation: Orientation,
    #[serde(default = "default_beam_angle")]
    pub beam_angle: f32,
    #[serde(default)]
    pub beam_angle_min: Option<f32>,
    #[serde(default)]
    pub beam_angle_max: Option<f32>,
    #[serde(default = "default_beam_ratio")]
    pub beam_ratio: f32,
    #[serde(default)]
    pub beam_rotation: f32,
    #[serde(default)]
    pub shutters: Shutters,
    #[serde(default)]
    pub static_gobo: String,
    #[serde(default)]
    pub gel: String,
    #[serde(default)]
    pub gel_color: String,
    #[serde(default)]
    pub channels: Vec<DmxChannel>,
    #[serde(default)]
    pub virtual_patch: bool,
}

/// Detailed procedural 3D/2D fixture silhouette resolved from model name or type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureShape {
    #[default]
    Generic,
    Par64,
    Pc,
    Fresnel,
    Profile,
    Blinder4,
    LedBar,
    Strobe,
    LedPar,
    MovingHead,
    Laser,
}

impl Fixture {
    /// Resolve the detailed 3D/2D shape for this fixture from its type, model, and name.
    pub fn shape(&self) -> FixtureShape {
        // Motorized moving heads and lasers always keep their dedicated shape
        // even when their model name contains theatrical optics terms (e.g. "ROBIN T1 Profile", "T1 Fresnel").
        match self.fixture_type {
            FixtureType::MovingHead => return FixtureShape::MovingHead,
            FixtureType::Laser => return FixtureShape::Laser,
            _ => {}
        }
        let m = self.model.to_ascii_lowercase();
        let n = self.name.to_ascii_lowercase();
        let has = |kw: &str| m.contains(kw) || n.contains(kw);
        if has("par 64") || has("par64") {
            return FixtureShape::Par64;
        }
        if has("profile")
            || has("decoupe")
            || has("découpe")
            || has("614")
            || has("ers")
            || has("source four")
        {
            return FixtureShape::Profile;
        }
        if has("fresnel") {
            return FixtureShape::Fresnel;
        }
        if has("pc 1kw")
            || has("pc ")
            || m == "pc"
            || n == "pc"
            || has("plano")
            || has("pebble")
        {
            return FixtureShape::Pc;
        }
        if has("blinder") || has("4-lite") || has("4 lite") || has("molefay") {
            return FixtureShape::Blinder4;
        }
        if has("led bar") || has("bar rgb") || has("batten") || has("sunstrip") {
            return FixtureShape::LedBar;
        }
        if has("strobe") || has("atomic") || has("jdc") {
            return FixtureShape::Strobe;
        }
        match self.fixture_type {
            FixtureType::LedPar => FixtureShape::LedPar,
            FixtureType::Strobe => FixtureShape::Strobe,
            FixtureType::Dimmer | FixtureType::Generic => FixtureShape::Generic,
            FixtureType::MovingHead | FixtureType::Laser => unreachable!(),
        }
    }

    /// True when this fixture represents a PAR 64 canister (by model or label).
    pub fn is_par64(&self) -> bool {
        self.shape() == FixtureShape::Par64
    }

    /// Return the plot-only UID when this fixture has no console channel (`id = "plot:<uid>"`).
    pub fn plot_uid(&self) -> Option<&str> {
        if self.channel.is_none() {
            self.id.strip_prefix("plot:")
        } else {
            None
        }
    }
}

/// Fixture definition available in OLC's library for insertion on the 2D plan.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub manufacturer: String,
    pub model: String,
    #[serde(default)]
    pub mode: String,
    #[serde(default)]
    pub fixture_type: FixtureType,
    #[serde(default = "default_beam_angle")]
    pub beam_angle: f32,
    #[serde(default)]
    pub beam_angle_min: Option<f32>,
    #[serde(default)]
    pub beam_angle_max: Option<f32>,
    #[serde(default = "default_beam_ratio")]
    pub beam_ratio: f32,
    #[serde(default)]
    pub gdtf: String,
}

impl CatalogEntry {
    pub fn display_name(&self) -> String {
        if self.manufacturer.is_empty() || self.manufacturer == "Generic" {
            self.model.clone()
        } else {
            format!("{} {}", self.manufacturer, self.model)
        }
    }
}

fn default_beam_angle() -> f32 {
    25.0
}

fn default_beam_ratio() -> f32 {
    1.0
}

fn default_scenery_color() -> [f32; 3] {
    [0.45, 0.45, 0.48]
}

fn default_roughness() -> f32 {
    0.5
}

fn default_opacity() -> f32 {
    1.0
}

/// Optional PBR material properties for Augment3d scenery meshes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneryMaterial {
    #[serde(default = "default_scenery_color")]
    pub base_color: [f32; 3],
    #[serde(default)]
    pub metallic: f32,
    #[serde(default = "default_roughness")]
    pub roughness: f32,
    #[serde(default)]
    pub emissive: [f32; 3],
    #[serde(default = "default_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub transparent: bool,
}

impl Default for SceneryMaterial {
    fn default() -> Self {
        Self {
            base_color: default_scenery_color(),
            metallic: 0.0,
            roughness: 0.5,
            emissive: [0.0, 0.0, 0.0],
            opacity: 1.0,
            transparent: false,
        }
    }
}

/// One 3D scenery mesh (wall, truss, prop) imported from Augment3d.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneryMesh {
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_scenery_color")]
    pub color: [f32; 3],
    #[serde(default)]
    pub material: Option<SceneryMaterial>,
    #[serde(default)]
    pub vertices: Vec<[f32; 3]>,
    #[serde(default)]
    pub normals: Vec<[f32; 3]>,
    #[serde(default)]
    pub indices: Vec<u32>,
}

/// Complete versioned patch received from OLC (stage + fixtures).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Patch {
    pub version: u64,
    #[serde(default)]
    pub stage: Stage,
    pub fixtures: Vec<Fixture>,
    #[serde(default)]
    pub scenery_count: usize,
    #[serde(default)]
    pub catalog: Vec<CatalogEntry>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ViewKind {
    /// Ground plan (top view).
    Plan,
    /// Section cut along a plane.
    Section,
    /// Elevation (front or side view, no cut).
    Elevation,
}

/// Saved view: orthographic camera + export settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct View {
    pub name: String,
    pub kind: ViewKind,
    /// Target point and look direction.
    pub origin: Vec3,
    pub direction: Vec3,
    /// Clipping planes: visible depth in front of/behind origin (meters).
    pub depth_front: f32,
    pub depth_back: f32,
    /// Scale denominator (50 for 1:50).
    pub scale: u32,
    pub paper: Paper,
    /// Visible layers.
    pub layers: Vec<String>,
    pub show_channel: bool,
    pub show_address: bool,
    pub show_unit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum Paper {
    A4,
    A3,
    A2,
    A1,
    A0,
}

impl Paper {
    /// Dimensions in millimeters (landscape).
    pub const fn size_mm(self) -> (f32, f32) {
        match self {
            Paper::A4 => (297.0, 210.0),
            Paper::A3 => (420.0, 297.0),
            Paper::A2 => (594.0, 420.0),
            Paper::A1 => (841.0, 594.0),
            Paper::A0 => (1189.0, 841.0),
        }
    }
}

impl View {
    /// Default top view at 1:50 on A3.
    pub fn plan(name: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            kind: ViewKind::Plan,
            origin: Vec3::ZERO,
            direction: Vec3::new(0.0, 0.0, -1.0),
            depth_front: 100.0,
            depth_back: 100.0,
            scale: 50,
            paper: Paper::A3,
            layers: Vec::new(),
            show_channel: true,
            show_address: false,
            show_unit: true,
        }
    }
}

/// Complete scene: what is saved in the project file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Scene {
    pub patch: Patch,
    pub views: Vec<View>,
}

/// Quality setting for 3D GDTF fixture models in the visualizer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureModelQuality {
    Procedural,
    #[default]
    Standard,
    High,
}

impl FixtureModelQuality {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Procedural => "procedural",
            Self::Standard => "standard",
            Self::High => "high",
        }
    }
}

/// Kinematic role of a GDTF fixture sub-mesh.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PartRole {
    Base,
    Yoke,
    Head,
    Lens,
}

/// One articulated sub-mesh of a GDTF 3D fixture model (Z-up, meters).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixturePartMesh {
    pub role: PartRole,
    /// Column-major 4x4 transform relative to the role's pivot.
    pub local_matrix: [[f32; 4]; 4],
    pub vertices: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub indices: Vec<u32>,
}

/// One 2D stroke polyline extracted from a GDTF 1.2 `models/svg/*.svg` or vector `thumbnail.svg`
/// (coordinates in world meters, local `+u` right, `+v` up).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SvgPolyline2D {
    pub points: Vec<[f32; 2]>,
    pub closed: bool,
}

/// Optional 2D vector symbols extracted from a GDTF archive for Top / Front / Side plan views.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct GdtfSvgSymbols {
    pub top: Vec<SvgPolyline2D>,
    pub front: Vec<SvgPolyline2D>,
    pub side: Vec<SvgPolyline2D>,
}

/// Complete articulated 3D model parsed from a GDTF archive.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixtureModel3D {
    pub parts: Vec<FixturePartMesh>,
    /// Pivot transform of the Yoke relative to Base (column-major 4x4).
    pub yoke_pivot: [[f32; 4]; 4],
    /// Pivot transform of the Head relative to Yoke (column-major 4x4).
    pub head_pivot: [[f32; 4]; 4],
    /// Beam origin relative to Head pivot (meters, Z-up).
    pub beam_offset: [f32; 3],
    /// Optical lens radius in meters (derived from `<Beam>` model dimensions).
    pub beam_radius: f32,
    pub triangle_count: usize,
    /// Optional 2D vector CAD symbols (`models/svg/` or vector `thumbnail.svg`).
    #[serde(default)]
    pub svg_symbols: GdtfSvgSymbols,
    /// True when the GDTF contains only fallback primitives (no `.glb`/`.3ds` and no `.svg`).
    #[serde(default)]
    pub primitive_only: bool,
}

impl Default for FixtureModel3D {
    fn default() -> Self {
        let id = [
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.0],
            [0.0, 0.0, 0.0, 1.0],
        ];
        Self {
            parts: Vec::new(),
            yoke_pivot: id,
            head_pivot: id,
            beam_offset: [0.0, 0.0, 0.0],
            beam_radius: 0.09,
            triangle_count: 0,
            svg_symbols: GdtfSvgSymbols::default(),
            primitive_only: false,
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
            orientation: Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Shutters::default(),
            static_gobo: String::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: Vec::new(),
            virtual_patch: false,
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
}
