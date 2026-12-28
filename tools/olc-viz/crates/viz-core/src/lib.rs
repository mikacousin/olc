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

/// Clip a 2D polygon against the half-plane `nx * x + ny * y <= d` (Sutherland-Hodgman).
pub fn clip_poly_halfplane(poly: &[(f32, f32)], nx: f32, ny: f32, d: f32) -> Vec<(f32, f32)> {
    if poly.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<(f32, f32)> = Vec::with_capacity(poly.len() + 2);
    let n = poly.len();
    for i in 0..n {
        let a = poly[i];
        let b = poly[(i + 1) % n];
        let da = nx * a.0 + ny * a.1 - d;
        let db = nx * b.0 + ny * b.1 - d;
        let a_in = da <= 0.0;
        let b_in = db <= 0.0;
        if a_in {
            out.push(a);
        }
        if a_in != b_in {
            let denom = da - db;
            if denom.abs() > 1e-6 {
                let t = (da / denom).clamp(0.0, 1.0);
                out.push((a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t));
            }
        }
    }
    out
}

/// Compute the focus-dependent central dark spot `(hole_radius, hole_depth)` for a
/// parabolic low-voltage beamlight (e.g. BT 250W, DN 205, Svoboda).
///
/// Near minimum beam angle (`beam_min`, e.g. 6°–7°), the beam is tight with no dark spot (`[0.0, 0.0]`).
/// As the fixture is flooded toward `beam_max` (e.g. 26°), the central lamp shield casts an
/// increasingly pronounced dark core (`hole_radius` up to `0.38`, `hole_depth` up to `0.85`).
pub fn parabolic_beam_hole(beam_angle_deg: f32, beam_min: f32, beam_max: f32) -> [f32; 2] {
    let span = (beam_max - beam_min).max(1.0);
    let t = ((beam_angle_deg - beam_min) / span).clamp(0.0, 1.0);
    if t <= 0.05 {
        return [0.0, 0.0];
    }
    let s = ((t - 0.05) / 0.95).clamp(0.0, 1.0);
    let hole_radius = 0.08 + 0.30 * s;
    let hole_depth = 0.85 * s.powf(0.8);
    [hole_radius, hole_depth]
}

/// Project a fixture's real 3D beam (including oblique incidence, `beam_ratio`,
/// `beam_rotation`, 4-blade `shutters`, and `FixtureShape`) onto the horizontal plane `z = plane_z`.
///
/// Returns a closed convex polygon of world `[x, y]` points in meters (empty if fully shuttered).
#[allow(clippy::too_many_arguments)]
pub fn project_beam_footprint_xy(
    pos: [f32; 3],
    focus_point: [f32; 3],
    beam_angle_deg: f32,
    beam_ratio: f32,
    beam_rotation: f32,
    shape: FixtureShape,
    shutters: &Shutters,
    plane_z: f32,
    max_range_m: f32,
) -> Vec<[f32; 2]> {
    let cross3 = |a: [f32; 3], b: [f32; 3]| -> [f32; 3] {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let normalize3 = |v: [f32; 3]| -> [f32; 3] {
        let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
        if len > 1e-6 {
            [v[0] / len, v[1] / len, v[2] / len]
        } else {
            [0.0, 0.0, -1.0]
        }
    };

    let raw_dir = [
        focus_point[0] - pos[0],
        focus_point[1] - pos[1],
        focus_point[2] - pos[2],
    ];
    let throw_sq = raw_dir[0] * raw_dir[0] + raw_dir[1] * raw_dir[1] + raw_dir[2] * raw_dir[2];
    let throw_m = throw_sq.sqrt();
    let dir = if throw_sq > 1e-6 {
        normalize3(raw_dir)
    } else {
        [0.0, 0.0, -1.0]
    };

    // Orthonormal beam basis matching viz-render: +right, +up perpendicular to beam axis `dir`
    let world_up = if dir[2].abs() < 0.99 {
        [0.0, 0.0, 1.0]
    } else {
        [0.0, 1.0, 0.0]
    };
    let right = normalize3(cross3(dir, world_up));
    let up = normalize3(cross3(right, dir));

    // 1. Build normalized 2D beam cross-section in gate coordinates (u, v)
    let mut section: Vec<(f32, f32)> = match shape {
        FixtureShape::Cyc => {
            let rx = beam_ratio.clamp(1.0, 3.0);
            vec![(-rx, 0.65), (rx, 0.65), (rx, -1.15), (-rx, -1.15)]
        }
        FixtureShape::LedBar => {
            let rx = beam_ratio.clamp(1.2, 4.0);
            vec![(-rx, 0.45), (rx, 0.45), (rx, -0.45), (-rx, -0.45)]
        }
        _ => {
            const SEG: usize = 32;
            let mut ring: Vec<(f32, f32)> = (0..SEG)
                .map(|i| {
                    let a = (i as f32 / SEG as f32) * std::f32::consts::TAU;
                    (a.cos(), a.sin())
                })
                .collect();
            if shutters.is_active() {
                for [nx, ny, d, active] in shutters.half_planes() {
                    if active > 0.5 {
                        ring = clip_poly_halfplane(&ring, nx, ny, d);
                        if ring.len() < 3 {
                            return Vec::new();
                        }
                    }
                }
            }
            if beam_ratio > 1.001 || beam_rotation.abs() > 0.01 {
                let ratio = beam_ratio.clamp(1.0, 4.0);
                let (sr, cr) = beam_rotation.to_radians().sin_cos();
                for p in &mut ring {
                    let u = p.0 * ratio;
                    let v = p.1;
                    p.0 = u * cr - v * sr;
                    p.1 = u * sr + v * cr;
                }
            }
            ring
        }
    };

    if section.len() < 3 {
        return Vec::new();
    }

    // 2. Ray-plane intersection for each contour vertex against z = plane_z
    let tan_half = (beam_angle_deg.clamp(1.0, 170.0).to_radians() * 0.5).tan();
    let dz = plane_z - pos[2];
    let max_t = max_range_m.max(2.0);
    let mut out: Vec<[f32; 2]> = Vec::with_capacity(section.len());

    for (u, v) in section.drain(..) {
        let ray = normalize3([
            dir[0] + tan_half * (u * right[0] + v * up[0]),
            dir[1] + tan_half * (u * right[1] + v * up[1]),
            dir[2] + tan_half * (u * right[2] + v * up[2]),
        ]);
        let t = if dz.abs() < 1e-4 {
            throw_m.clamp(0.5, max_t)
        } else if dz * ray[2] > 1e-3 {
            (dz / ray[2]).min(max_t)
        } else {
            max_t
        };
        out.push([pos[0] + t * ray[0], pos[1] + t * ray[1]]);
    }
    out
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
    #[serde(default)]
    pub focus_point_uid: String,
    pub orientation: Orientation,
    #[serde(default = "default_beam_angle")]
    pub beam_angle: f32,
    #[serde(default)]
    pub beam_angle_min: Option<f32>,
    #[serde(default)]
    pub beam_angle_max: Option<f32>,
    #[serde(default)]
    pub luminous_flux: Option<f32>,
    #[serde(default = "default_beam_ratio")]
    pub beam_ratio: f32,
    #[serde(default)]
    pub beam_rotation: f32,
    #[serde(default)]
    pub shutters: Shutters,
    #[serde(default)]
    pub static_gobo: String,
    #[serde(default)]
    pub static_gobo_rotation: f32,
    #[serde(default = "default_static_iris")]
    pub static_iris: f32,
    #[serde(default)]
    pub beam_softness: f32,
    #[serde(default)]
    pub accessories: Vec<String>,
    #[serde(default)]
    pub gel: String,
    #[serde(default)]
    pub gel_color: String,
    #[serde(default)]
    pub channels: Vec<DmxChannel>,
    #[serde(default)]
    pub virtual_patch: bool,
    #[serde(default = "default_true")]
    pub placed: bool,
    #[serde(default)]
    pub layer: String,
    #[serde(default)]
    pub notes: String,
}

/// Detailed procedural 3D/2D fixture silhouette resolved from model name or type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureShape {
    #[default]
    Generic,
    Par64,
    Pinspot,
    Beamlight,
    Pc,
    Fresnel,
    Profile,
    Cyc,
    Blinder4,
    LedBar,
    Strobe,
    Fogger,
    Hazer,
    LedPar,
    MovingHead,
    Laser,
}

impl FixtureShape {
    /// Passive accessories physically compatible with this fixture shape.
    pub fn compatible_accessories(self) -> &'static [&'static str] {
        match self {
            Self::Profile => &["iris", "gobo_holder", "top_hat", "half_hat", "color_frame"],
            Self::Pc | Self::Fresnel | Self::Par64 | Self::LedPar => {
                &["barndoor", "top_hat", "half_hat", "eggcrate", "color_frame"]
            }
            Self::Pinspot => &["top_hat", "color_frame"],
            Self::Beamlight => &["eggcrate", "color_frame"],
            Self::Cyc => &["barndoor", "eggcrate", "color_frame"],
            Self::LedBar | Self::Strobe => &["barndoor", "eggcrate"],
            Self::Blinder4 => &["color_frame"],
            Self::Generic => &[
                "barndoor",
                "iris",
                "gobo_holder",
                "top_hat",
                "half_hat",
                "eggcrate",
                "color_frame",
            ],
            Self::MovingHead | Self::Laser | Self::Fogger | Self::Hazer => &[],
        }
    }
}

impl Fixture {
    /// Effective plan layer id for this fixture (defaults to `"lighting"`).
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            LAYER_LIGHTING
        } else {
            self.layer.as_str()
        }
    }

    /// Patch part number (`>= 2`) parsed from `id` (`"olc:<ch>:p<part>"`), or `None` for Part 1.
    pub fn patch_part(&self) -> Option<u16> {
        let rest = self.id.strip_prefix("olc:")?;
        let (_, p) = rest.split_once(":p")?;
        p.parse::<u16>().ok().filter(|&n| n >= 2)
    }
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
        if has("hazer") || has("haze") || has("brouillard") || has("tour hazer") {
            return FixtureShape::Hazer;
        }
        if has("fog") || has("smoke") || has("fumée") || has("fumee") {
            return FixtureShape::Fogger;
        }
        if has("par 36") || has("par36") || has("pinspot") || m.starts_with("f1") || n.starts_with("f1") || has(" f1") {
            return FixtureShape::Pinspot;
        }
        if has("bt 250")
            || has("bt250")
            || has("bt-250")
            || has("beamlight")
            || has("dn 205")
            || has("dn205")
            || has("svoboda")
        {
            return FixtureShape::Beamlight;
        }
        if has("par 64") || has("par64") {
            return FixtureShape::Par64;
        }
        if has("cycliode") || has("cyc") || has("acp 1001") || has("acp1001") || has("horizon") {
            return FixtureShape::Cyc;
        }
        if has("profile")
            || has("decoupe")
            || has("découpe")
            || has("613")
            || has("614")
            || has("713")
            || has("714")
            || has("ers")
            || has("source four")
        {
            return FixtureShape::Profile;
        }
        if has("fresnel") {
            return FixtureShape::Fresnel;
        }
        if has("pc 500")
            || has("pc 1kw")
            || has("pc 2kw")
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

    /// Physical `(body_scale, barrel_scale)` multiplier relative to the nominal 1kW model.
    /// Reflects wattage/focal-length size differences (PC 500W/1kW/2kW, Fresnel 1kW/5kW,
    /// Profile 613SX/614SX/713SX/714SX).
    pub fn physical_scale(&self) -> (f32, f32) {
        let m = self.model.to_ascii_lowercase();
        let n = self.name.to_ascii_lowercase();
        let has = |kw: &str| m.contains(kw) || n.contains(kw);
        match self.shape() {
            FixtureShape::Pc => {
                if has("500") {
                    (0.78, 0.78)
                } else if has("2kw") || has("2000") || has("2 kw") {
                    (1.28, 1.28)
                } else {
                    (1.0, 1.0)
                }
            }
            FixtureShape::Fresnel => {
                if has("5kw") || has("5000") || has("5 kw") {
                    (1.48, 1.48)
                } else if has("2kw") || has("2000") || has("2 kw") {
                    (1.25, 1.25)
                } else if has("500") || has("650") {
                    (0.80, 0.80)
                } else {
                    (1.0, 1.0)
                }
            }
            FixtureShape::Profile => {
                if has("714") {
                    (1.22, 1.15)
                } else if has("713") {
                    (1.22, 0.85)
                } else if has("613") {
                    (1.0, 0.72)
                } else {
                    (1.0, 1.0)
                }
            }
            _ => (1.0, 1.0),
        }
    }

    /// True when this fixture is an atmospheric effects machine (no light beam).
    pub fn is_atmospheric(&self) -> bool {
        matches!(self.shape(), FixtureShape::Fogger | FixtureShape::Hazer)
    }

    /// Effective luminous flux in lumens (`lm`). Uses explicit `luminous_flux` when provided,
    /// otherwise infers realistic wattage-based flux from `shape()` and `physical_scale()`.
    pub fn effective_luminous_flux(&self) -> f32 {
        if let Some(lm) = self.luminous_flux {
            if lm.is_finite() && lm >= 0.0 {
                return lm;
            }
        }
        let (bs, _) = self.physical_scale();
        match self.shape() {
            FixtureShape::Fogger | FixtureShape::Hazer => 0.0,
            FixtureShape::Pinspot => 500.0,
            FixtureShape::Beamlight => 9000.0,
            FixtureShape::Pc => {
                if bs < 0.85 {
                    6500.0
                } else if bs > 1.15 {
                    28000.0
                } else {
                    12500.0
                }
            }
            FixtureShape::Fresnel => {
                if bs > 1.35 {
                    90000.0
                } else if bs > 1.15 {
                    28000.0
                } else if bs < 0.85 {
                    6500.0
                } else {
                    12500.0
                }
            }
            FixtureShape::Profile => {
                if bs > 1.15 {
                    28000.0
                } else {
                    12500.0
                }
            }
            FixtureShape::Cyc => 14000.0,
            FixtureShape::Par64 => 14000.0,
            FixtureShape::Blinder4 => 45000.0,
            FixtureShape::LedBar => 8000.0,
            FixtureShape::LedPar => 5500.0,
            FixtureShape::Strobe => 40000.0,
            FixtureShape::MovingHead => 15000.0,
            FixtureShape::Laser => 4000.0,
            FixtureShape::Generic => 12500.0,
        }
    }

    /// True when this fixture represents a PAR 64 canister (by model or label).
    pub fn is_par64(&self) -> bool {
        self.shape() == FixtureShape::Par64
    }

    /// True when this fixture is a low-voltage parabolic beamlight (e.g. BT 250W / DN 205 / Svoboda)
    /// whose central lamp shield produces a focus-dependent dark spot ("tache noire") when flooded.
    pub fn is_parabolic_beamlight(&self) -> bool {
        self.shape() == FixtureShape::Beamlight
    }

    /// Compute the central dark-spot `(hole_radius, hole_depth)` for a parabolic beamlight
    /// at the given `beam_angle_deg`, both normalized in `[0.0, 1.0]`.
    /// Returns `[0.0, 0.0]` for non-parabolic fixtures or when focused tightly near minimum beam angle.
    pub fn parabolic_center_hole(&self, beam_angle_deg: f32) -> [f32; 2] {
        if !self.is_parabolic_beamlight() {
            return [0.0, 0.0];
        }
        let min_ang = self.beam_angle_min.unwrap_or(6.0);
        let max_ang = self.beam_angle_max.unwrap_or(26.0);
        parabolic_beam_hole(beam_angle_deg, min_ang, max_ang)
    }

    /// Return the plot-only UID when this fixture has no console channel (`id = "plot:<uid>"`).
    pub fn plot_uid(&self) -> Option<&str> {
        if self.channel.is_none() {
            self.id.strip_prefix("plot:")
        } else {
            None
        }
    }

    /// Compute physical rigging aim angles (vertical tilt, horizontal pan, throw distance)
    /// from `position` to `focus_point`.
    pub fn rigging_angles(&self) -> RiggingAngles {
        RiggingAngles::from_points(
            [self.position.x, self.position.y, self.position.z],
            [self.focus_point.x, self.focus_point.y, self.focus_point.z],
        )
    }
}

/// Vertical tilt angle convention for fixture rigging readouts and presets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TiltConvention {
    /// Plongée from horizontal: 0° = horizontal, +45° = 45° down, +90° = straight down, <0° = up.
    #[default]
    FromHorizontal,
    /// Inclination from vertical (nadir / inclinometer): 0° = straight down, 45° = 45°, 90° = horizontal.
    FromVertical,
}

impl TiltConvention {
    pub fn short_label(self) -> &'static str {
        match self {
            Self::FromHorizontal => "Plongée (0°→90°↓)",
            Self::FromVertical => "Verticale (0°↓→90°)",
        }
    }

    pub fn presets(self) -> &'static [(f32, &'static str)] {
        match self {
            Self::FromHorizontal => &[(30.0, "30°"), (45.0, "45°"), (60.0, "60°"), (90.0, "90°")],
            Self::FromVertical => &[(0.0, "0°"), (30.0, "30°"), (45.0, "45°"), (60.0, "60°")],
        }
    }

    pub fn slider_range(self) -> std::ops::RangeInclusive<f32> {
        match self {
            Self::FromHorizontal => -89.0..=90.0,
            Self::FromVertical => 0.0..=179.0,
        }
    }
}

/// Physical rigging aim angles computed from a fixture's position and focus point.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RiggingAngles {
    /// Plongée angle from horizontal in degrees (`+90°` = straight down, `0°` = horizontal, `<0°` = up).
    pub tilt_from_horizontal_deg: f32,
    /// Inclination angle from vertical/nadir in degrees (`0°` = straight down, `90°` = horizontal).
    pub tilt_from_vertical_deg: f32,
    /// Horizontal azimuth in degrees (`0°` = `+Y` upstage, `+90°` = `+X` SL/Cour, `-90°` = `-X` SR/Jardin, `±180°` = `-Y` downstage).
    pub pan_deg: f32,
    /// 3D throw distance in meters (`position → focus_point`).
    pub throw_m: f32,
    /// Horizontal ground projection distance in meters.
    pub horiz_m: f32,
}

impl RiggingAngles {
    pub fn from_points(pos: [f32; 3], focus: [f32; 3]) -> Self {
        let dx = focus[0] - pos[0];
        let dy = focus[1] - pos[1];
        let dz = focus[2] - pos[2];
        let horiz_m = (dx * dx + dy * dy).sqrt();
        let throw_m = (dx * dx + dy * dy + dz * dz).sqrt();
        if throw_m < 1e-4 {
            return Self {
                tilt_from_horizontal_deg: 90.0,
                tilt_from_vertical_deg: 0.0,
                pan_deg: 0.0,
                throw_m: 0.0,
                horiz_m: 0.0,
            };
        }
        let tilt_from_horizontal_deg = (-dz).atan2(horiz_m).to_degrees();
        let tilt_from_vertical_deg = horiz_m.atan2(-dz).to_degrees();
        let pan_deg = if horiz_m > 1e-4 {
            dx.atan2(dy).to_degrees()
        } else {
            0.0
        };
        Self {
            tilt_from_horizontal_deg,
            tilt_from_vertical_deg,
            pan_deg,
            throw_m,
            horiz_m,
        }
    }

    pub fn display_tilt(&self, conv: TiltConvention) -> f32 {
        match conv {
            TiltConvention::FromHorizontal => self.tilt_from_horizontal_deg,
            TiltConvention::FromVertical => self.tilt_from_vertical_deg,
        }
    }

    /// Compact label for 2D plan & PDF/SVG sheets (e.g. `↓50°` or `40°V`).
    pub fn format_short(&self, conv: TiltConvention) -> String {
        match conv {
            TiltConvention::FromHorizontal => {
                if self.tilt_from_horizontal_deg >= -0.5 {
                    format!("↓{:.0}°", self.tilt_from_horizontal_deg.max(0.0))
                } else {
                    format!("↑{:.0}°", -self.tilt_from_horizontal_deg)
                }
            }
            TiltConvention::FromVertical => format!("{:.0}°V", self.tilt_from_vertical_deg),
        }
    }

    /// Pan offset relative to a horizontal X-axis pipe (`-90°..=+90°`, `+` toward `+X` Cour, `-` toward `-X` Jardin).
    pub fn pan_relative_to_pipe(&self) -> f32 {
        if self.pan_deg.abs() <= 90.0 {
            self.pan_deg
        } else if self.pan_deg > 0.0 {
            180.0 - self.pan_deg
        } else {
            -180.0 - self.pan_deg
        }
    }

    /// Detailed readout for tooltips and OIP (e.g. `↓50° · +37°C (7.8m)`).
    pub fn format_detail(&self, conv: TiltConvention) -> String {
        let tilt = self.format_short(conv);
        if self.horiz_m < 0.05 {
            return format!("{tilt} · Douche ({:.1}m)", self.throw_m);
        }
        let rel = self.pan_relative_to_pipe();
        let pan_str = if rel.abs() < 1.5 {
            "0°".to_string()
        } else if rel > 0.0 {
            format!("+{:.0}°C", rel)
        } else {
            format!("{:.0}°J", rel)
        };
        format!("{tilt} · {pan_str} ({:.1}m)", self.throw_m)
    }
}

/// Compute perceptual photometric intensity multiplier relative to a nominal 1 kW (12,500 lm, 25°)
/// fixture, combining luminous flux, zoom concentration, and optional gel transmission (%).
pub fn photometric_gain(
    luminous_flux: f32,
    beam_angle_deg: f32,
    gel_transmission_pct: Option<f32>,
) -> f32 {
    if luminous_flux <= 1.0 {
        return 0.0;
    }
    let flux_factor = (luminous_flux / 12500.0).clamp(0.03, 12.0).powf(0.65);
    let angle = beam_angle_deg.clamp(4.0, 120.0);
    // Tightening the zoom concentrates flux; clamped so narrow pinspots stay balanced
    let zoom_factor = (25.0 / angle).powf(0.38).clamp(0.62, 1.85);
    // Gentle gel transmission attenuation so deep blues remain legible in 3D
    let gel_factor = match gel_transmission_pct {
        Some(pct) if pct > 0.0 => (pct / 100.0).clamp(0.01, 1.0).powf(0.22),
        _ => 1.0,
    };
    (flux_factor * zoom_factor * gel_factor).clamp(0.12, 4.5)
}

/// Estimate center-beam illuminance in lux (`lx`) at `dist_m` meters (`E ≈ Φ / A_beam`).
pub fn estimate_lux(
    luminous_flux: f32,
    beam_angle_deg: f32,
    dist_m: f32,
    gel_transmission_pct: Option<f32>,
) -> f32 {
    if luminous_flux <= 1.0 {
        return 0.0;
    }
    let d = dist_m.max(0.5);
    let half_rad = (beam_angle_deg.clamp(2.0, 150.0) * 0.5).to_radians();
    let r = d * half_rad.tan();
    let area = (std::f32::consts::PI * r * r).max(0.05);
    let gel_t = match gel_transmission_pct {
        Some(pct) if pct > 0.0 => (pct / 100.0).clamp(0.005, 1.0),
        _ => 1.0,
    };
    // Real-world optical efficiency factor (~0.65 for theatrical lens trains)
    (luminous_flux * 0.65 * gel_t) / area
}

/// Compute a 3D `focus_point` from `pos`, horizontal `pan_deg` (`0°` = `+Y`, `+90°` = `+X`),
/// and vertical `tilt_deg` under `conv`. Intersects `Z = target_z` when aiming downward toward it,
/// otherwise projects along `fallback_throw`.
pub fn focus_point_from_rigging_angles(
    pos: [f32; 3],
    pan_deg: f32,
    tilt_deg: f32,
    conv: TiltConvention,
    target_z: f32,
    fallback_throw: f32,
) -> [f32; 3] {
    let tilt_horiz_rad = match conv {
        TiltConvention::FromHorizontal => tilt_deg.clamp(-89.0, 90.0).to_radians(),
        TiltConvention::FromVertical => (90.0 - tilt_deg.clamp(0.0, 179.0)).to_radians(),
    };
    let pan_rad = pan_deg.to_radians();
    let h = tilt_horiz_rad.cos();
    let dx = h * pan_rad.sin();
    let dy = h * pan_rad.cos();
    let dz = -tilt_horiz_rad.sin();
    let dist = if dz < -1e-4 && pos[2] > target_z + 1e-3 {
        ((target_z - pos[2]) / dz).clamp(0.5, 40.0)
    } else {
        fallback_throw.clamp(0.5, 40.0)
    };
    [pos[0] + dx * dist, pos[1] + dy * dist, pos[2] + dz * dist]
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
    #[serde(default)]
    pub luminous_flux: Option<f32>,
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

    /// Build a lightweight preview `Fixture` for 2D ghost rendering & shape/scale queries.
    pub fn preview_fixture(&self) -> Fixture {
        Fixture {
            id: String::new(),
            channel: None,
            unit: None,
            name: self.model.clone(),
            model: self.model.clone(),
            fixture_type: self.fixture_type,
            gdtf: (!self.gdtf.is_empty()).then(|| self.gdtf.clone()),
            mode: (!self.mode.is_empty()).then(|| self.mode.clone()),
            address: None,
            footprint: None,
            position: Vec3::ZERO,
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: self.beam_angle,
            beam_angle_min: self.beam_angle_min,
            beam_angle_max: self.beam_angle_max,
            luminous_flux: self.luminous_flux,
            beam_ratio: self.beam_ratio,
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

/// One 3D scenery mesh (wall, truss, prop) imported from Augment3d or MVR.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneryMesh {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub layer: String,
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

impl SceneryMesh {
    /// Effective plan layer ID for this scenery mesh (defaults to built-in `"scenery"`).
    #[inline]
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            LAYER_SCENERY
        } else {
            &self.layer
        }
    }
    /// Extract architectural 2D/3D feature edges (boundary edges, sharp creases, and
    /// non-manifold junctions), filtering out coplanar internal triangulation diagonals
    /// such as triangle-fan lines across flat floors, ceilings, and walls.
    ///
    /// Edges are deduplicated by millimeter-quantized 3D coordinates so meshes with
    /// duplicated per-face vertices (common in glTF/GLB exports) are handled cleanly.
    /// `crease_cos` is the cosine of the dihedral angle threshold (e.g. `0.94` ≈ 20°).
    pub fn feature_edges(&self, crease_cos: f32) -> Vec<([f32; 3], [f32; 3])> {
        type QPos = (i32, i32, i32);
        struct EdgeInfo {
            a: [f32; 3],
            b: [f32; 3],
            first_normal: [f32; 3],
            count: u32,
            is_crease: bool,
        }

        #[inline]
        fn qpos(p: [f32; 3]) -> QPos {
            (
                (p[0] * 1000.0).round() as i32,
                (p[1] * 1000.0).round() as i32,
                (p[2] * 1000.0).round() as i32,
            )
        }

        let mut edges: std::collections::HashMap<(QPos, QPos), EdgeInfo> =
            std::collections::HashMap::with_capacity(self.indices.len());
        // Deduplicate geometric triangles (ignoring winding) so double-sided
        // ESF3D / glTF meshes do not inflate coplanar internal edges to count > 2.
        let mut seen_tris: std::collections::HashSet<(QPos, QPos, QPos)> =
            std::collections::HashSet::with_capacity(self.indices.len() / 3);

        for tri in self.indices.chunks_exact(3) {
            let (Some(&a), Some(&b), Some(&c)) = (
                self.vertices.get(tri[0] as usize),
                self.vertices.get(tri[1] as usize),
                self.vertices.get(tri[2] as usize),
            ) else {
                continue;
            };
            let qa = qpos(a);
            let qb = qpos(b);
            let qc = qpos(c);
            let mut tri_key = [qa, qb, qc];
            tri_key.sort_unstable();
            if !seen_tris.insert((tri_key[0], tri_key[1], tri_key[2])) {
                continue;
            }
            let u = [b[0] - a[0], b[1] - a[1], b[2] - a[2]];
            let v = [c[0] - a[0], c[1] - a[1], c[2] - a[2]];
            let nx = u[1] * v[2] - u[2] * v[1];
            let ny = u[2] * v[0] - u[0] * v[2];
            let nz = u[0] * v[1] - u[1] * v[0];
            let mag = (nx * nx + ny * ny + nz * nz).sqrt();
            if mag <= 1e-8 {
                continue;
            }
            let n = [nx / mag, ny / mag, nz / mag];
            for (p0, p1, q0, q1) in [(a, b, qa, qb), (b, c, qb, qc), (c, a, qc, qa)] {
                if q0 == q1 {
                    continue;
                }
                let (key, va, vb) = if q0 <= q1 {
                    ((q0, q1), p0, p1)
                } else {
                    ((q1, q0), p1, p0)
                };
                edges
                    .entry(key)
                    .and_modify(|info| {
                        info.count += 1;
                        let dot = info.first_normal[0] * n[0]
                            + info.first_normal[1] * n[1]
                            + info.first_normal[2] * n[2];
                        if dot.abs() < crease_cos {
                            info.is_crease = true;
                        }
                    })
                    .or_insert(EdgeInfo {
                        a: va,
                        b: vb,
                        first_normal: n,
                        count: 1,
                        is_crease: false,
                    });
            }
        }

        edges
            .into_values()
            .filter(|e| e.count == 1 || e.is_crease || e.count > 2)
            .map(|e| (e.a, e.b))
            .collect()
    }
}

/// Reusable local-space 3D mesh asset referenced by one or more `SceneObject`s.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct SceneAsset {
    #[serde(default)]
    pub asset_id: String,
    #[serde(default)]
    pub name: String,
    #[serde(default = "default_scenery_color")]
    pub default_color: [f32; 3],
    #[serde(default)]
    pub default_material: Option<SceneryMaterial>,
    #[serde(default)]
    pub vertices: Vec<[f32; 3]>,
    #[serde(default)]
    pub normals: Vec<[f32; 3]>,
    #[serde(default)]
    pub indices: Vec<u32>,
}

fn default_scale_one() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

fn default_true() -> bool {
    true
}

fn default_static_iris() -> f32 {
    100.0
}

impl Fixture {
    pub fn has_accessory(&self, key: &str) -> bool {
        self.accessories
            .iter()
            .any(|a| a.eq_ignore_ascii_case(key))
    }
}

/// Editable 3D stage object (parametric primitive or instanced `SceneAsset`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SceneObject {
    #[serde(default)]
    pub uid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub primitive: String,
    #[serde(default)]
    pub asset_id: String,
    #[serde(default)]
    pub position: [f32; 3],
    #[serde(default)]
    pub rotation: [f32; 3],
    #[serde(default = "default_scale_one")]
    pub scale: [f32; 3],
    #[serde(default = "default_scale_one")]
    pub size: [f32; 3],
    #[serde(default = "default_scenery_color")]
    pub color: [f32; 3],
    #[serde(default)]
    pub material: Option<SceneryMaterial>,
    #[serde(default)]
    pub layer: String,
    #[serde(default)]
    pub group_id: String,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default)]
    pub locked: bool,
    #[serde(default)]
    pub skirt: bool,
    #[serde(default)]
    pub railings: String,
    #[serde(default)]
    pub step_count: u32,
}

impl Default for SceneObject {
    fn default() -> Self {
        Self {
            uid: String::new(),
            name: "Object".to_string(),
            kind: "prop".to_string(),
            primitive: String::new(),
            asset_id: String::new(),
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            size: [1.0, 1.0, 1.0],
            color: default_scenery_color(),
            material: None,
            layer: String::new(),
            group_id: String::new(),
            visible: true,
            locked: false,
            skirt: false,
            railings: String::new(),
            step_count: 0,
        }
    }
}

impl SceneObject {
    /// Effective plan layer ID (defaults to `"av"` for A/V primitives/kinds, otherwise `"scenery"`).
    #[inline]
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            if matches!(
                self.primitive.as_str(),
                "led_wall" | "video_screen" | "line_array" | "speaker" | "monitor"
            ) || matches!(self.kind.as_str(), "video" | "audio")
            {
                LAYER_AV
            } else {
                LAYER_SCENERY
            }
        } else {
            &self.layer
        }
    }

    /// Column-major 4x4 world transform `T(pos) * Rz(rot.z) * Ry(rot.y) * Rx(rot.x) * S(scale)`.
    pub fn world_matrix(&self) -> [[f32; 4]; 4] {
        let (sx_r, cx_r) = self.rotation[0].to_radians().sin_cos();
        let (sy_r, cy_r) = self.rotation[1].to_radians().sin_cos();
        let (sz_r, cz_r) = self.rotation[2].to_radians().sin_cos();
        let r00 = cz_r * cy_r;
        let r10 = sz_r * cy_r;
        let r20 = -sy_r;
        let r01 = cz_r * sy_r * sx_r - sz_r * cx_r;
        let r11 = sz_r * sy_r * sx_r + cz_r * cx_r;
        let r21 = cy_r * sx_r;
        let r02 = cz_r * sy_r * cx_r + sz_r * sx_r;
        let r12 = sz_r * sy_r * cx_r - cz_r * sx_r;
        let r22 = cy_r * cx_r;
        let [sx, sy, sz] = self.scale;
        [
            [r00 * sx, r10 * sx, r20 * sx, 0.0],
            [r01 * sy, r11 * sy, r21 * sy, 0.0],
            [r02 * sz, r12 * sz, r22 * sz, 0.0],
            [self.position[0], self.position[1], self.position[2], 1.0],
        ]
    }

    #[inline]
    pub fn transform_point_mat(m: &[[f32; 4]; 4], p: [f32; 3]) -> [f32; 3] {
        [
            m[0][0] * p[0] + m[1][0] * p[1] + m[2][0] * p[2] + m[3][0],
            m[0][1] * p[0] + m[1][1] * p[1] + m[2][1] * p[2] + m[3][1],
            m[0][2] * p[0] + m[1][2] * p[1] + m[2][2] * p[2] + m[3][2],
        ]
    }

    #[inline]
    pub fn transform_normal_mat(m: &[[f32; 4]; 4], n: [f32; 3]) -> [f32; 3] {
        let nx = m[0][0] * n[0] + m[1][0] * n[1] + m[2][0] * n[2];
        let ny = m[0][1] * n[0] + m[1][1] * n[1] + m[2][1] * n[2];
        let nz = m[0][2] * n[0] + m[1][2] * n[1] + m[2][2] * n[2];
        let mag = (nx * nx + ny * ny + nz * nz).sqrt();
        if mag > 1e-6 {
            [nx / mag, ny / mag, nz / mag]
        } else {
            [0.0, 0.0, 1.0]
        }
    }

    /// Generate a local-space mesh (centered XY, base at Z=0) for parametric primitives.
    pub fn build_primitive_mesh(&self) -> Option<SceneryMesh> {
        if self.primitive.is_empty() {
            return None;
        }
        let w = self.size[0].max(0.02);
        let d = self.size[1].max(0.02);
        let h = self.size[2].max(0.02);
        let mut verts: Vec<[f32; 3]> = Vec::new();
        let mut norms: Vec<[f32; 3]> = Vec::new();
        let mut idx: Vec<u32> = Vec::new();

        fn push_box(
            verts: &mut Vec<[f32; 3]>,
            norms: &mut Vec<[f32; 3]>,
            idx: &mut Vec<u32>,
            center_z0: [f32; 3],
            size: [f32; 3],
        ) {
            let [cx, cy, z0] = center_z0;
            let [bw, bd, bh] = size;
            let hx = bw * 0.5;
            let hy = bd * 0.5;
            let x0 = cx - hx;
            let x1 = cx + hx;
            let y0 = cy - hy;
            let y1 = cy + hy;
            let z1 = z0 + bh;
            let faces: [([[f32; 3]; 4], [f32; 3]); 6] = [
                ([[x0, y0, z1], [x1, y0, z1], [x1, y1, z1], [x0, y1, z1]], [0.0, 0.0, 1.0]),
                ([[x0, y1, z0], [x1, y1, z0], [x1, y0, z0], [x0, y0, z0]], [0.0, 0.0, -1.0]),
                ([[x1, y0, z0], [x1, y1, z0], [x1, y1, z1], [x1, y0, z1]], [1.0, 0.0, 0.0]),
                ([[x0, y1, z0], [x0, y0, z0], [x0, y0, z1], [x0, y1, z1]], [-1.0, 0.0, 0.0]),
                ([[x1, y1, z0], [x0, y1, z0], [x0, y1, z1], [x1, y1, z1]], [0.0, 1.0, 0.0]),
                ([[x0, y0, z0], [x1, y0, z0], [x1, y0, z1], [x0, y0, z1]], [0.0, -1.0, 0.0]),
            ];
            for (q, n) in faces {
                let b = verts.len() as u32;
                verts.extend_from_slice(&q);
                norms.extend_from_slice(&[n, n, n, n]);
                idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            }
        }

        fn push_cylinder(
            verts: &mut Vec<[f32; 3]>,
            norms: &mut Vec<[f32; 3]>,
            idx: &mut Vec<u32>,
            center_z0: [f32; 3],
            radii_h: [f32; 3],
            segs: usize,
        ) {
            let [cx, cy, z0] = center_z0;
            let [rx, ry, bh] = radii_h;
            let z1 = z0 + bh;
            let top_center = verts.len() as u32;
            verts.push([cx, cy, z1]);
            norms.push([0.0, 0.0, 1.0]);
            for i in 0..segs {
                let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                verts.push([cx + rx * a.cos(), cy + ry * a.sin(), z1]);
                norms.push([0.0, 0.0, 1.0]);
            }
            for i in 0..segs {
                let n = (i + 1) % segs;
                idx.extend_from_slice(&[top_center, top_center + 1 + i as u32, top_center + 1 + n as u32]);
            }
            let bot_center = verts.len() as u32;
            verts.push([cx, cy, z0]);
            norms.push([0.0, 0.0, -1.0]);
            for i in 0..segs {
                let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                verts.push([cx + rx * a.cos(), cy + ry * a.sin(), z0]);
                norms.push([0.0, 0.0, -1.0]);
            }
            for i in 0..segs {
                let n = (i + 1) % segs;
                idx.extend_from_slice(&[bot_center, bot_center + 1 + n as u32, bot_center + 1 + i as u32]);
            }
            let side_base = verts.len() as u32;
            for i in 0..=segs {
                let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                let (sa, ca) = a.sin_cos();
                let nx = ca / rx.max(1e-4);
                let ny = sa / ry.max(1e-4);
                let mag = nx.hypot(ny).max(1e-5);
                let n = [nx / mag, ny / mag, 0.0];
                verts.push([cx + rx * ca, cy + ry * sa, z0]);
                norms.push(n);
                verts.push([cx + rx * ca, cy + ry * sa, z1]);
                norms.push(n);
            }
            for i in 0..segs {
                let b = side_base + (i * 2) as u32;
                idx.extend_from_slice(&[b, b + 2, b + 3, b, b + 3, b + 1]);
            }
        }

        fn push_sloped_rail(
            verts: &mut Vec<[f32; 3]>,
            norms: &mut Vec<[f32; 3]>,
            idx: &mut Vec<u32>,
            x: f32,
            start_yz: [f32; 2],
            end_yz: [f32; 2],
            thick: f32,
        ) {
            let [y0, z0] = start_yz;
            let [y1, z1] = end_yz;
            let ht = thick * 0.5;
            let dy = y1 - y0;
            let dz = z1 - z0;
            let len = dy.hypot(dz).max(1e-4);
            let ny = -dz / len;
            let nz = dy / len;
            let p0b = [x - ht, y0 + ny * (-ht), z0 + nz * (-ht)];
            let p0t = [x - ht, y0 + ny * ht, z0 + nz * ht];
            let p1t = [x - ht, y1 + ny * ht, z1 + nz * ht];
            let p1b = [x - ht, y1 + ny * (-ht), z1 + nz * (-ht)];
            let q0b = [x + ht, p0b[1], p0b[2]];
            let q0t = [x + ht, p0t[1], p0t[2]];
            let q1t = [x + ht, p1t[1], p1t[2]];
            let q1b = [x + ht, p1b[1], p1b[2]];
            let faces: [([[f32; 3]; 4], [f32; 3]); 4] = [
                ([p0t, p1t, q1t, q0t], [0.0, ny, nz]),
                ([q0b, q1b, p1b, p0b], [0.0, -ny, -nz]),
                ([p0b, p1b, p1t, p0t], [-1.0, 0.0, 0.0]),
                ([q0t, q1t, q1b, q0b], [1.0, 0.0, 0.0]),
            ];
            for (q, n) in faces {
                let b = verts.len() as u32;
                verts.extend_from_slice(&q);
                norms.extend_from_slice(&[n, n, n, n]);
                idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
            }
        }

        match self.primitive.as_str() {
            "box" | "wall" | "plane" => {
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.0], [w, d, h]);
            }
            "led_wall" => {
                // Solid cabinet + front bezel strips so it masks beams cleanly
                let back_d = (d * 0.80).max(0.03);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.04 * d, 0.0], [w, back_d, h]);
                let rim = 0.04_f32.min(w * 0.08).min(h * 0.08);
                let front_y = -0.45 * d;
                let rim_d = (d * 0.12).max(0.02);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, front_y, h - rim], [w, rim_d, rim]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, front_y, 0.0], [w, rim_d, rim]);
                push_box(&mut verts, &mut norms, &mut idx, [-w * 0.5 + rim * 0.5, front_y, 0.0], [rim, rim_d, h]);
                push_box(&mut verts, &mut norms, &mut idx, [w * 0.5 - rim * 0.5, front_y, 0.0], [rim, rim_d, h]);
            }
            "video_screen" => {
                let rim = 0.08_f32.min(w * 0.1).min(h * 0.1);
                let frame_d = d.max(0.05);
                // Outer frame
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, h - rim], [w, frame_d, rim]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.0], [w, frame_d, rim]);
                push_box(&mut verts, &mut norms, &mut idx, [-w * 0.5 + rim * 0.5, 0.0, 0.0], [rim, frame_d, h]);
                push_box(&mut verts, &mut norms, &mut idx, [w * 0.5 - rim * 0.5, 0.0, 0.0], [rim, frame_d, h]);
                // Inner screen surface
                let iw = (w - 2.0 * rim).max(0.05);
                let ih = (h - 2.0 * rim).max(0.05);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.01, rim], [iw, (frame_d * 0.35).max(0.02), ih]);
            }
            "line_array" => {
                let n = if self.step_count > 0 {
                    (self.step_count as usize).clamp(2, 24)
                } else {
                    ((h / 0.35).round() as usize).clamp(3, 12)
                };
                // Top bumper frame
                let bumper_h = (h * 0.06).clamp(0.05, 0.14);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, h - bumper_h], [w, d, bumper_h]);
                let body_h = (h - bumper_h).max(0.2);
                let box_pitch = body_h / (n as f32);
                let box_h = (box_pitch * 0.88).max(0.08);
                for i in 0..n {
                    let t = i as f32 / (n.saturating_sub(1).max(1) as f32);
                    // Progressive J-curve forward offset near the bottom
                    let y_off = -d * 0.28 * (t * t);
                    let bw = w * (1.0 - 0.06 * t);
                    let bd = d * (1.0 - 0.10 * t);
                    let bz = (h - bumper_h) - (i as f32 + 1.0) * box_pitch;
                    push_box(&mut verts, &mut norms, &mut idx, [0.0, y_off, bz.max(0.0)], [bw, bd, box_h]);
                }
            }
            "speaker" => {
                // Main trapezoidal-look stepped enclosure (base at Z = 0)
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.05 * d, 0.0], [w * 0.78, d * 0.65, h]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, -0.18 * d, 0.0], [w, d * 0.45, h]);
            }
            "monitor" => {
                // Low-profile angled stage wedge (base at Z = 0)
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.0], [w, d, h * 0.45]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, -0.12 * d, h * 0.42], [w * 0.96, d * 0.72, h * 0.58]);
            }
            "stage_deck" => {
                let deck_t = h.min(0.10);
                let deck_z0 = (h - deck_t).max(0.0);
                if self.skirt {
                    push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.0], [w, d, h]);
                } else {
                    push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, deck_z0], [w, d, deck_t]);
                    if deck_z0 > 0.01 {
                        let leg_w = 0.05_f32.min(w * 0.2).min(d * 0.2);
                        let ox = (w * 0.5 - 0.06).max(0.0);
                        let oy = (d * 0.5 - 0.06).max(0.0);
                        for (lx, ly) in [(-ox, -oy), (ox, -oy), (ox, oy), (-ox, oy)] {
                            push_box(&mut verts, &mut norms, &mut idx, [lx, ly, 0.0], [leg_w, leg_w, deck_z0]);
                        }
                    }
                }
                let rail_flags = self.railings.to_ascii_uppercase();
                let rh = 1.05_f32;
                let post_w = 0.04_f32;
                let inset = 0.025_f32;
                for side in ['N', 'S', 'E', 'W'] {
                    if !rail_flags.contains(side) {
                        continue;
                    }
                    let along_x = matches!(side, 'N' | 'S');
                    let span = if along_x { w } else { d };
                    let n_posts = ((span / 2.0).ceil() as usize + 1).clamp(2, 8);
                    for i in 0..n_posts {
                        let t = i as f32 / (n_posts - 1) as f32 - 0.5;
                        let (px, py) = match side {
                            'N' => (t * (w - post_w), d * 0.5 - inset),
                            'S' => (t * (w - post_w), -d * 0.5 + inset),
                            'E' => (w * 0.5 - inset, t * (d - post_w)),
                            _ => (-w * 0.5 + inset, t * (d - post_w)),
                        };
                        push_box(&mut verts, &mut norms, &mut idx, [px, py, h], [post_w, post_w, rh]);
                    }
                    for rz in [h + rh - 0.03, h + 0.55] {
                        let (cx, cy, bw, bd) = match side {
                            'N' => (0.0, d * 0.5 - inset, w, post_w),
                            'S' => (0.0, -d * 0.5 + inset, w, post_w),
                            'E' => (w * 0.5 - inset, 0.0, post_w, d),
                            _ => (-w * 0.5 + inset, 0.0, post_w, d),
                        };
                        push_box(&mut verts, &mut norms, &mut idx, [cx, cy, rz], [bw, bd, 0.035]);
                    }
                }
            }
            "cylinder" => {
                push_cylinder(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.0], [w * 0.5, d * 0.5, h], 24);
            }
            "cone" => {
                let segs = 24usize;
                let rx = (w * 0.5).max(0.01);
                let ry = (d * 0.5).max(0.01);
                // Bottom cap at Z = 0
                let bot_c = verts.len() as u32;
                verts.push([0.0, 0.0, 0.0]);
                norms.push([0.0, 0.0, -1.0]);
                for i in 0..segs {
                    let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                    verts.push([rx * a.cos(), ry * a.sin(), 0.0]);
                    norms.push([0.0, 0.0, -1.0]);
                }
                for i in 0..segs {
                    let next = (i + 1) % segs;
                    idx.extend_from_slice(&[bot_c, bot_c + 1 + next as u32, bot_c + 1 + i as u32]);
                }
                // Conical side surface
                for i in 0..segs {
                    let next = (i + 1) % segs;
                    let a0 = (i as f32) * std::f32::consts::TAU / (segs as f32);
                    let a1 = (next as f32) * std::f32::consts::TAU / (segs as f32);
                    let p0 = [rx * a0.cos(), ry * a0.sin(), 0.0];
                    let p1 = [rx * a1.cos(), ry * a1.sin(), 0.0];
                    let apex = [0.0, 0.0, h];
                    let n_for = |a: f32| {
                        let nx = a.cos() / rx;
                        let ny = a.sin() / ry;
                        let nz = 1.0 / h.max(0.01);
                        let l = (nx * nx + ny * ny + nz * nz).sqrt().max(1e-5);
                        [nx / l, ny / l, nz / l]
                    };
                    let n0 = n_for(a0);
                    let n1 = n_for(a1);
                    let na = n_for(0.5 * (a0 + a1));
                    let b = verts.len() as u32;
                    verts.extend_from_slice(&[p0, p1, apex]);
                    norms.extend_from_slice(&[n0, n1, na]);
                    idx.extend_from_slice(&[b, b + 1, b + 2]);
                }
            }
            "sphere" => {
                let rings = 12usize;
                let segs = 24usize;
                let rx = w * 0.5;
                let ry = d * 0.5;
                let rz = h * 0.5;
                let cz = rz;
                let base = verts.len() as u32;
                for r in 0..=rings {
                    let phi = -std::f32::consts::FRAC_PI_2
                        + std::f32::consts::PI * (r as f32 / rings as f32);
                    let cp = phi.cos();
                    let sp = phi.sin();
                    for s in 0..=segs {
                        let theta = std::f32::consts::TAU * (s as f32 / segs as f32);
                        let ct = theta.cos();
                        let st = theta.sin();
                        let nx = cp * ct;
                        let ny = cp * st;
                        let nz = sp;
                        verts.push([rx * nx, ry * ny, cz + rz * nz]);
                        let nl = (nx / rx.max(0.01)).hypot(ny / ry.max(0.01)).hypot(nz / rz.max(0.01)).max(1e-5);
                        norms.push([
                            (nx / rx.max(0.01)) / nl,
                            (ny / ry.max(0.01)) / nl,
                            (nz / rz.max(0.01)) / nl,
                        ]);
                    }
                }
                let stride = (segs + 1) as u32;
                for r in 0..rings {
                    for s in 0..segs {
                        let i0 = base + (r as u32) * stride + (s as u32);
                        let i1 = i0 + 1;
                        let i2 = i0 + stride;
                        let i3 = i2 + 1;
                        idx.extend_from_slice(&[i0, i1, i3, i0, i3, i2]);
                    }
                }
            }
            "ramp" => {
                let hx = w * 0.5;
                let hy = d * 0.5;
                // Wedge rising from y=-hy (z=0) to y=+hy (z=h)
                let slope_n_mag = d.hypot(h).max(1e-5);
                let slope_n = [0.0, -h / slope_n_mag, d / slope_n_mag];
                let quads: [([[f32; 3]; 4], [f32; 3]); 3] = [
                    ([[-hx, -hy, 0.0], [hx, -hy, 0.0], [hx, hy, h], [-hx, hy, h]], slope_n),
                    ([[-hx, hy, 0.0], [hx, hy, 0.0], [hx, -hy, 0.0], [-hx, -hy, 0.0]], [0.0, 0.0, -1.0]),
                    ([[hx, hy, 0.0], [-hx, hy, 0.0], [-hx, hy, h], [hx, hy, h]], [0.0, 1.0, 0.0]),
                ];
                for (q, n) in quads {
                    let b = verts.len() as u32;
                    verts.extend_from_slice(&q);
                    norms.extend_from_slice(&[n, n, n, n]);
                    idx.extend_from_slice(&[b, b + 1, b + 2, b, b + 2, b + 3]);
                }
                let tris: [([[f32; 3]; 3], [f32; 3]); 2] = [
                    ([[-hx, -hy, 0.0], [-hx, hy, h], [-hx, hy, 0.0]], [-1.0, 0.0, 0.0]),
                    ([[hx, -hy, 0.0], [hx, hy, 0.0], [hx, hy, h]], [1.0, 0.0, 0.0]),
                ];
                for (t, n) in tris {
                    let b = verts.len() as u32;
                    verts.extend_from_slice(&t);
                    norms.extend_from_slice(&[n, n, n]);
                    idx.extend_from_slice(&[b, b + 1, b + 2]);
                }
                let rail_flags = self.railings.to_ascii_uppercase();
                for (flag, rx) in [('L', -hx + 0.03), ('R', hx - 0.03)] {
                    if rail_flags.contains(flag) {
                        push_box(&mut verts, &mut norms, &mut idx, [rx, -hy + 0.03, 0.0], [0.04, 0.04, 0.95]);
                        push_box(&mut verts, &mut norms, &mut idx, [rx, hy - 0.03, h], [0.04, 0.04, 0.95]);
                        push_sloped_rail(&mut verts, &mut norms, &mut idx, rx, [-hy + 0.03, 0.95], [hy - 0.03, h + 0.95], 0.04);
                    }
                }
            }
            "stairs" => {
                let n_steps = if self.step_count > 0 {
                    (self.step_count as usize).clamp(2, 32)
                } else {
                    ((h / 0.20).round() as usize).clamp(2, 16)
                };
                let step_d = d / (n_steps as f32);
                let step_h = h / (n_steps as f32);
                for s in 0..n_steps {
                    let cy = -d * 0.5 + step_d * (s as f32 + 0.5);
                    let bh = step_h * ((s + 1) as f32);
                    push_box(&mut verts, &mut norms, &mut idx, [0.0, cy, 0.0], [w, step_d, bh]);
                }
                let rail_flags = self.railings.to_ascii_uppercase();
                for (flag, rx) in [('L', -w * 0.5 + 0.03), ('R', w * 0.5 - 0.03)] {
                    if rail_flags.contains(flag) {
                        let y0 = -d * 0.5 + 0.03;
                        let y1 = d * 0.5 - 0.03;
                        push_box(&mut verts, &mut norms, &mut idx, [rx, y0, step_h], [0.04, 0.04, 0.95]);
                        push_box(&mut verts, &mut norms, &mut idx, [rx, y1, h], [0.04, 0.04, 0.95]);
                        push_sloped_rail(&mut verts, &mut norms, &mut idx, rx, [y0, step_h + 0.95], [y1, h + 0.95], 0.04);
                    }
                }
            }
            "person_standing" => {
                let s = h / 1.75;
                // Left & right legs, torso, shoulders/arms, neck, head
                push_box(&mut verts, &mut norms, &mut idx, [-0.10 * s, 0.0, 0.0], [0.13 * s, 0.14 * s, 0.85 * s]);
                push_box(&mut verts, &mut norms, &mut idx, [0.10 * s, 0.0, 0.0], [0.13 * s, 0.14 * s, 0.85 * s]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.85 * s], [0.36 * s, 0.22 * s, 0.58 * s]);
                push_box(&mut verts, &mut norms, &mut idx, [-0.24 * s, 0.0, 0.86 * s], [0.10 * s, 0.12 * s, 0.54 * s]);
                push_box(&mut verts, &mut norms, &mut idx, [0.24 * s, 0.0, 0.86 * s], [0.10 * s, 0.12 * s, 0.54 * s]);
                push_cylinder(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 1.43 * s], [0.11 * s, 0.12 * s, 0.32 * s], 12);
            }
            "person_seated" => {
                let s = h / 1.25;
                push_box(&mut verts, &mut norms, &mut idx, [-0.10 * s, 0.18 * s, 0.0], [0.13 * s, 0.14 * s, 0.45 * s]);
                push_box(&mut verts, &mut norms, &mut idx, [0.10 * s, 0.18 * s, 0.0], [0.13 * s, 0.14 * s, 0.45 * s]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, 0.38 * s], [0.36 * s, 0.42 * s, 0.16 * s]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, -0.06 * s, 0.54 * s], [0.36 * s, 0.22 * s, 0.44 * s]);
                push_cylinder(&mut verts, &mut norms, &mut idx, [0.0, -0.06 * s, 0.98 * s], [0.11 * s, 0.12 * s, 0.27 * s], 12);
            }
            "chair" => {
                let seat_h = h * 0.52;
                let leg = 0.04;
                let lx = (w * 0.5 - leg * 0.5).max(0.05);
                let ly = (d * 0.5 - leg * 0.5).max(0.05);
                for (sx_sign, sy_sign) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    push_box(&mut verts, &mut norms, &mut idx, [sx_sign * lx, sy_sign * ly, 0.0], [leg, leg, seat_h]);
                }
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, seat_h], [w, d, 0.04]);
                push_box(&mut verts, &mut norms, &mut idx, [0.0, -d * 0.5 + 0.02, seat_h + 0.04], [w, 0.04, (h - seat_h - 0.04).max(0.1)]);
            }
            "table" => {
                let top_t = 0.04;
                let leg = 0.05;
                let leg_h = (h - top_t).max(0.1);
                let lx = (w * 0.5 - leg).max(0.05);
                let ly = (d * 0.5 - leg).max(0.05);
                for (sx_sign, sy_sign) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
                    push_box(&mut verts, &mut norms, &mut idx, [sx_sign * lx, sy_sign * ly, 0.0], [leg, leg, leg_h]);
                }
                push_box(&mut verts, &mut norms, &mut idx, [0.0, 0.0, leg_h], [w, d, top_t]);
            }
            _ => return None,
        }

        let mut mat = self.material.clone().unwrap_or_default();
        mat.base_color = self.color;
        Some(SceneryMesh {
            name: self.name.clone(),
            layer: self.effective_layer().to_string(),
            color: self.color,
            material: Some(mat),
            vertices: verts,
            normals: norms,
            indices: idx,
        })
    }

    /// Materialize a world-space `SceneryMesh` from either `build_primitive_mesh()` or `asset`.
    pub fn materialize_world_mesh(&self, asset: Option<&SceneAsset>) -> Option<SceneryMesh> {
        let local = if let Some(prim) = self.build_primitive_mesh() {
            prim
        } else if let Some(a) = asset {
            let mut mat = self.material.clone().or_else(|| a.default_material.clone());
            if let Some(ref mut m) = mat {
                m.base_color = self.color;
            }
            SceneryMesh {
                name: self.name.clone(),
                layer: self.effective_layer().to_string(),
                color: self.color,
                material: mat,
                vertices: a.vertices.clone(),
                normals: a.normals.clone(),
                indices: a.indices.clone(),
            }
        } else {
            return None;
        };
        let m = self.world_matrix();
        let vertices = local
            .vertices
            .into_iter()
            .map(|p| Self::transform_point_mat(&m, p))
            .collect();
        let normals = local
            .normals
            .into_iter()
            .map(|n| Self::transform_normal_mat(&m, n))
            .collect();
        Some(SceneryMesh {
            name: local.name,
            layer: self.effective_layer().to_string(),
            color: self.color,
            material: local.material,
            vertices,
            normals,
            indices: local.indices,
        })
    }
}

pub const LAYER_UNDERLAY: &str = "underlay";
pub const LAYER_STAGE: &str = "stage";
pub const LAYER_SCENERY: &str = "scenery";
pub const LAYER_DECKS: &str = "decks";
pub const LAYER_DRAPERY: &str = "drapery";
pub const LAYER_AV: &str = "av";
pub const LAYER_RIGGING: &str = "rigging";
pub const LAYER_LIGHTING: &str = "lighting";
pub const LAYER_ANNOTATIONS: &str = "annotations";

/// Three-state visibility for a plan layer (inspired by theatrical CAD design layers).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerVisibility {
    #[default]
    Visible,
    Gray,
    Hidden,
}

impl LayerVisibility {
    pub fn cycle(self) -> Self {
        match self {
            Self::Visible => Self::Gray,
            Self::Gray => Self::Hidden,
            Self::Hidden => Self::Visible,
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Visible => "V",
            Self::Gray => "G",
            Self::Hidden => "H",
        }
    }
}

/// Global cross-layer interaction mode (determines how non-active layers behave).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LayerOptions {
    ActiveOnly,
    GraySnapOthers,
    ShowSnapOthers,
    #[default]
    ShowSnapModifyOthers,
}

impl LayerOptions {
    pub fn label(self) -> &'static str {
        match self {
            Self::ActiveOnly => "Active Only",
            Self::GraySnapOthers => "Gray / Snap Others",
            Self::ShowSnapOthers => "Show / Snap Others",
            Self::ShowSnapModifyOthers => "Show / Snap / Modify",
        }
    }
}

/// Resolved rendering and interaction permissions for one layer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EffectiveLayerState {
    pub visible: bool,
    pub gray: bool,
    pub interactive: bool,
    pub snappable: bool,
    pub alpha: f32,
}

fn default_layer_printable() -> bool {
    true
}

fn default_layer_opacity() -> f32 {
    1.0
}

/// Design layer for organizing 2D plan elements (underlays, stage, scenery, rigging, lighting, annotations).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanLayer {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub visibility: LayerVisibility,
    #[serde(default)]
    pub locked: bool,
    #[serde(default = "default_layer_printable")]
    pub printable: bool,
    #[serde(default = "default_layer_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub default_z: Option<f32>,
    #[serde(default)]
    pub order: i32,
    #[serde(default)]
    pub builtin: bool,
}

impl PlanLayer {
    /// Resolve effective rendering & interaction state given the active layer and global LayerOptions.
    pub fn resolve(&self, active_layer_id: &str, options: LayerOptions) -> EffectiveLayerState {
        let is_active = self.id == active_layer_id;
        let opacity = self.opacity.clamp(0.05, 1.0);

        if self.visibility == LayerVisibility::Hidden {
            return EffectiveLayerState {
                visible: false,
                gray: false,
                interactive: false,
                snappable: false,
                alpha: 0.0,
            };
        }

        if is_active {
            let gray = self.visibility == LayerVisibility::Gray;
            return EffectiveLayerState {
                visible: true,
                gray,
                interactive: !gray && !self.locked,
                snappable: true,
                alpha: if gray { opacity * 0.28 } else { opacity },
            };
        }

        match options {
            LayerOptions::ActiveOnly => EffectiveLayerState {
                visible: false,
                gray: false,
                interactive: false,
                snappable: false,
                alpha: 0.0,
            },
            LayerOptions::GraySnapOthers => EffectiveLayerState {
                visible: true,
                gray: true,
                interactive: false,
                snappable: true,
                alpha: opacity * 0.28,
            },
            LayerOptions::ShowSnapOthers => {
                let gray = self.visibility == LayerVisibility::Gray;
                EffectiveLayerState {
                    visible: true,
                    gray,
                    interactive: false,
                    snappable: true,
                    alpha: if gray { opacity * 0.28 } else { opacity },
                }
            }
            LayerOptions::ShowSnapModifyOthers => {
                let gray = self.visibility == LayerVisibility::Gray;
                EffectiveLayerState {
                    visible: true,
                    gray,
                    interactive: !gray && !self.locked,
                    snappable: true,
                    alpha: if gray { opacity * 0.28 } else { opacity },
                }
            }
        }
    }
}

/// Built-in default plan layers (used when a show file does not define custom layers yet).
pub fn default_plan_layers() -> Vec<PlanLayer> {
    vec![
        PlanLayer {
            id: LAYER_UNDERLAY.to_string(),
            name: "Underlay".to_string(),
            visibility: LayerVisibility::Visible,
            locked: true,
            printable: true,
            opacity: 0.7,
            default_z: Some(0.0),
            order: 0,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_STAGE.to_string(),
            name: "Stage & Grid".to_string(),
            visibility: LayerVisibility::Visible,
            locked: true,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 10,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_SCENERY.to_string(),
            name: "Scenery".to_string(),
            visibility: LayerVisibility::Visible,
            locked: true,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 20,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_DECKS.to_string(),
            name: "Stage Decks".to_string(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 22,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_DRAPERY.to_string(),
            name: "Drapery".to_string(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: Some(7.0),
            order: 25,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_AV.to_string(),
            name: "Audio / Video".to_string(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 27,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_RIGGING.to_string(),
            name: "Rigging / Pipes".to_string(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: Some(6.0),
            order: 30,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_LIGHTING.to_string(),
            name: "Lighting".to_string(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: None,
            order: 40,
            builtin: true,
        },
        PlanLayer {
            id: LAYER_ANNOTATIONS.to_string(),
            name: "Annotations".to_string(),
            visibility: LayerVisibility::Visible,
            locked: false,
            printable: true,
            opacity: 1.0,
            default_z: None,
            order: 50,
            builtin: true,
        },
    ]
}

fn default_pipe_diameter() -> f32 {
    0.05
}

fn default_drapery_z_top() -> f32 {
    7.0
}

fn default_drapery_height() -> f32 {
    7.0
}

fn default_drapery_pleated() -> bool {
    true
}

fn default_drapery_pleat_depth() -> f32 {
    0.12
}

fn default_drapery_color() -> String {
    "#141418".to_string()
}

fn default_drapery_opacity() -> f32 {
    1.0
}

/// Kind of parametric theatrical drapery / soft good.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DraperyKind {
    #[default]
    Curtain,
    Leg,
    Border,
    Cyc,
    Scrim,
}

impl DraperyKind {
    /// Human-readable label for UI selectors and legends.
    pub fn label(self) -> &'static str {
        match self {
            Self::Curtain => "Curtain",
            Self::Leg => "Leg",
            Self::Border => "Border",
            Self::Cyc => "Cyc",
            Self::Scrim => "Scrim",
        }
    }
}

/// Parametric theatrical drapery / soft good (leg, border, curtain, cyc, scrim).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Drapery {
    pub uid: String,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub kind: DraperyKind,
    pub x1: f32,
    pub y1: f32,
    pub x2: f32,
    pub y2: f32,
    #[serde(default = "default_drapery_z_top")]
    pub z_top: f32,
    #[serde(default = "default_drapery_height")]
    pub height: f32,
    #[serde(default = "default_drapery_pleated")]
    pub pleated: bool,
    #[serde(default = "default_drapery_pleat_depth")]
    pub pleat_depth: f32,
    #[serde(default)]
    pub opening: f32,
    #[serde(default = "default_drapery_color")]
    pub color: String,
    #[serde(default = "default_drapery_opacity")]
    pub opacity: f32,
    #[serde(default)]
    pub layer: String,
}

impl Drapery {
    /// Effective layer ID (empty falls back to `LAYER_DRAPERY`).
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            LAYER_DRAPERY
        } else {
            &self.layer
        }
    }

    /// Bottom elevation in meters (`(z_top - height).max(0.0)`).
    pub fn z_bottom(&self) -> f32 {
        (self.z_top - self.height).max(0.0)
    }

    /// Horizontal plan length in meters.
    pub fn length(&self) -> f32 {
        (self.x2 - self.x1).hypot(self.y2 - self.y1)
    }

    /// Midpoint in plan coordinates `[x, y]`.
    pub fn center_2d(&self) -> [f32; 2] {
        [(self.x1 + self.x2) * 0.5, (self.y1 + self.y2) * 0.5]
    }

    /// Plan orientation angle in degrees (`0°` = +X Cour-Jardin).
    pub fn angle_deg(&self) -> f32 {
        (self.y2 - self.y1).atan2(self.x2 - self.x1).to_degrees()
    }

    /// Return 1 (closed) or 2 (split by `opening`) horizontal 2D panel segments.
    pub fn panel_segments_2d(&self) -> Vec<([f32; 2], [f32; 2])> {
        let a = [self.x1, self.y1];
        let b = [self.x2, self.y2];
        let open = self.opening.clamp(0.0, 0.98);
        if open <= 0.01 {
            return vec![(a, b)];
        }
        let frac = (1.0 - open) * 0.5;
        let lerp = |t: f32| [a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t];
        vec![(a, lerp(frac)), (lerp(1.0 - frac), b)]
    }

    /// Generate 2D top-view polylines (sinusoidal wave when `pleated`, straight otherwise).
    pub fn top_polylines_2d(&self) -> Vec<Vec<[f32; 2]>> {
        let mut out = Vec::new();
        let amp = if self.pleated {
            self.pleat_depth.clamp(0.0, 0.5) * 0.5
        } else {
            0.0
        };
        for (a, b) in self.panel_segments_2d() {
            let dx = b[0] - a[0];
            let dy = b[1] - a[1];
            let seg_len = dx.hypot(dy);
            if amp <= 1e-4 || seg_len < 1e-3 {
                out.push(vec![a, b]);
                continue;
            }
            let nx = -dy / seg_len;
            let ny = dx / seg_len;
            let half_waves = (seg_len / 0.25).round().max(2.0);
            let samples = (half_waves * 4.0).clamp(8.0, 240.0) as usize;
            let mut pts = Vec::with_capacity(samples + 1);
            for i in 0..=samples {
                let t = i as f32 / samples as f32;
                let off = (t * half_waves * std::f32::consts::PI).sin() * amp;
                pts.push([a[0] + dx * t + nx * off, a[1] + dy * t + ny * off]);
            }
            out.push(pts);
        }
        out
    }
}

fn default_truss_dim() -> f32 {
    0.29
}

fn default_bay_length() -> f32 {
    0.50
}

fn default_arc_radius() -> f32 {
    2.0
}

fn default_arc_sweep() -> f32 {
    180.0
}

fn default_rung_count() -> u32 {
    4
}

fn default_ladder_height() -> f32 {
    2.5
}

/// Parametric rigging type for `LightingPipe`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PipeKind {
    #[default]
    Pipe,
    TrussBox,
    TrussTri,
    TrussFlat,
    CurvedPipe,
    CurvedTruss,
    Ladder,
    Boom,
}

impl PipeKind {
    pub const ALL: [PipeKind; 8] = [
        PipeKind::Pipe,
        PipeKind::TrussBox,
        PipeKind::TrussTri,
        PipeKind::TrussFlat,
        PipeKind::CurvedPipe,
        PipeKind::CurvedTruss,
        PipeKind::Ladder,
        PipeKind::Boom,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Pipe => "Pipe",
            Self::TrussBox => "Truss Box",
            Self::TrussTri => "Truss Tri",
            Self::TrussFlat => "Truss Flat",
            Self::CurvedPipe => "Curved Pipe",
            Self::CurvedTruss => "Curved Truss",
            Self::Ladder => "Ladder",
            Self::Boom => "Boom",
        }
    }

    pub fn short_badge(self) -> &'static str {
        match self {
            Self::Pipe => "Pipe",
            Self::TrussBox => "Truss",
            Self::TrussTri => "Tri",
            Self::TrussFlat => "Flat",
            Self::CurvedPipe => "Cerce",
            Self::CurvedTruss => "C.Truss",
            Self::Ladder => "Ladder",
            Self::Boom => "Boom",
        }
    }
}

/// Explicit lighting pipe / truss / cerce / ladder segment stored in the show.
///
/// Endpoints are `(x_min, y, z)` and `(x_max, y2.unwrap_or(y), z2.unwrap_or(z))`,
/// supporting horizontal X-axis pipes, front-to-back pipes, diagonal pipes,
/// sloped trusses, curved pipes/cerces, and vertical ladders/booms.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightingPipe {
    pub uid: String,
    #[serde(default)]
    pub name: String,
    pub x_min: f32,
    pub x_max: f32,
    pub y: f32,
    pub z: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y2: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub z2: Option<f32>,
    #[serde(default = "default_pipe_diameter")]
    pub diameter: f32,
    #[serde(default)]
    pub layer: String,
    #[serde(default)]
    pub kind: PipeKind,
    #[serde(default = "default_truss_dim")]
    pub truss_width: f32,
    #[serde(default = "default_truss_dim")]
    pub truss_height: f32,
    #[serde(default = "default_bay_length")]
    pub bay_length: f32,
    #[serde(default = "default_arc_radius")]
    pub arc_radius: f32,
    #[serde(default)]
    pub arc_start_deg: f32,
    #[serde(default = "default_arc_sweep")]
    pub arc_sweep_deg: f32,
    #[serde(default = "default_rung_count")]
    pub rung_count: u32,
    #[serde(default = "default_ladder_height")]
    pub ladder_height: f32,
    #[serde(default)]
    pub color: String,
}

impl Default for LightingPipe {
    fn default() -> Self {
        Self {
            uid: String::new(),
            name: "Pipe".to_string(),
            x_min: -4.0,
            x_max: 4.0,
            y: 0.0,
            z: 5.0,
            y2: None,
            z2: None,
            diameter: default_pipe_diameter(),
            layer: String::new(),
            kind: PipeKind::Pipe,
            truss_width: default_truss_dim(),
            truss_height: default_truss_dim(),
            bay_length: default_bay_length(),
            arc_radius: default_arc_radius(),
            arc_start_deg: 0.0,
            arc_sweep_deg: default_arc_sweep(),
            rung_count: default_rung_count(),
            ladder_height: default_ladder_height(),
            color: String::new(),
        }
    }
}

impl LightingPipe {
    /// Effective plan layer id for this pipe (defaults to `"rigging"`).
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            LAYER_RIGGING
        } else {
            self.layer.as_str()
        }
    }

    pub fn is_curved(&self) -> bool {
        matches!(self.kind, PipeKind::CurvedPipe | PipeKind::CurvedTruss)
    }

    pub fn is_truss(&self) -> bool {
        matches!(
            self.kind,
            PipeKind::TrussBox | PipeKind::TrussTri | PipeKind::TrussFlat | PipeKind::CurvedTruss
        )
    }

    pub fn is_vertical_rig(&self) -> bool {
        matches!(self.kind, PipeKind::Ladder | PipeKind::Boom)
    }

    /// Center `[cx, cy, cz]` for curved pipes / cerces.
    pub fn arc_center(&self) -> [f32; 3] {
        [self.x_min, self.y, self.z]
    }

    /// Sample points along the curved arc with optional radial offset.
    pub fn sample_arc_points(&self, segments: usize, radial_offset: f32) -> Vec<[f32; 3]> {
        let segs = segments.max(4);
        let c = self.arc_center();
        let r = (self.arc_radius + radial_offset).max(0.05);
        let a0 = self.arc_start_deg.to_radians();
        let sw = self.arc_sweep_deg.to_radians();
        let mut pts = Vec::with_capacity(segs + 1);
        for i in 0..=segs {
            let t = i as f32 / segs as f32;
            let a = a0 + sw * t;
            pts.push([c[0] + r * a.cos(), c[1] + r * a.sin(), c[2]]);
        }
        pts
    }

    /// Z heights of rungs/arms for `Ladder` (hanging down from `z`) or `Boom` (from `0` up to `ladder_height`).
    pub fn ladder_rung_z_levels(&self) -> Vec<f32> {
        let n = self.rung_count.clamp(1, 24) as usize;
        let h = self.ladder_height.clamp(0.3, 12.0);
        let mut zs = Vec::with_capacity(n);
        match self.kind {
            PipeKind::Boom => {
                let top = h;
                let bot = (h * 0.25).min(0.8);
                for i in 0..n {
                    let t = if n == 1 { 1.0 } else { i as f32 / (n - 1) as f32 };
                    zs.push(bot + (top - bot) * t);
                }
            }
            _ => {
                let top = self.z;
                let bot = (self.z - h).max(0.0);
                for i in 0..n {
                    let t = if n == 1 { 0.5 } else { i as f32 / (n - 1) as f32 };
                    zs.push(bot + (top - bot) * t);
                }
            }
        }
        zs
    }

    /// Second endpoint Y coordinate (defaults to `self.y`).
    pub fn effective_y2(&self) -> f32 {
        self.y2.unwrap_or(self.y)
    }

    /// Second endpoint Z coordinate (defaults to `self.z`).
    pub fn effective_z2(&self) -> f32 {
        self.z2.unwrap_or(self.z)
    }

    /// First 3D endpoint `[x0, y0, z0]`.
    pub fn p0(&self) -> [f32; 3] {
        [self.x_min, self.y, self.z]
    }

    /// Second 3D endpoint `[x1, y1, z1]`.
    pub fn p1(&self) -> [f32; 3] {
        [self.x_max, self.effective_y2(), self.effective_z2()]
    }

    /// 3D midpoint of the pipe.
    pub fn center(&self) -> [f32; 3] {
        let p0 = self.p0();
        let p1 = self.p1();
        [
            0.5 * (p0[0] + p1[0]),
            0.5 * (p0[1] + p1[1]),
            0.5 * (p0[2] + p1[2]),
        ]
    }

    /// Return `true` if a fixture at `pos` `[x, y, z]` is attached to / covered by this rigging element.
    pub fn contains_fixture(&self, pos: [f32; 3], xy_tol: f32, z_tol: f32) -> bool {
        match self.kind {
            PipeKind::CurvedPipe | PipeKind::CurvedTruss => {
                let c = self.arc_center();
                let is_truss = self.kind == PipeKind::CurvedTruss;
                let half_w = if is_truss { self.truss_width * 0.5 } else { 0.0 };
                let half_h = if is_truss { self.truss_height * 0.5 } else { 0.0 };
                if (pos[2] - c[2]).abs() > half_h + z_tol {
                    return false;
                }
                let dx = pos[0] - c[0];
                let dy = pos[1] - c[1];
                let ang_deg = dy.atan2(dx).to_degrees();
                let sw = self.arc_sweep_deg;
                let a0 = self.arc_start_deg;
                let mut rel = (ang_deg - a0).rem_euclid(360.0);
                let clamped_deg = if sw.abs() >= 359.5 {
                    ang_deg
                } else if sw >= 0.0 {
                    if rel <= sw {
                        a0 + rel
                    } else if rel - sw < 360.0 - rel {
                        a0 + sw
                    } else {
                        a0
                    }
                } else {
                    rel -= 360.0;
                    if rel >= sw {
                        a0 + rel
                    } else if (sw - rel).abs() < rel.abs() {
                        a0 + sw
                    } else {
                        a0
                    }
                };
                let rad = clamped_deg.to_radians();
                let arc_pt = [
                    c[0] + self.arc_radius * rad.cos(),
                    c[1] + self.arc_radius * rad.sin(),
                ];
                let dist = (pos[0] - arc_pt[0]).hypot(pos[1] - arc_pt[1]);
                dist <= half_w + xy_tol
            }
            PipeKind::Ladder | PipeKind::Boom => {
                let c = if self.kind == PipeKind::Boom {
                    [self.x_min, self.y]
                } else {
                    let p0 = self.p0();
                    let p1 = self.p1();
                    [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])]
                };
                let dist = (pos[0] - c[0]).hypot(pos[1] - c[1]);
                let half_w = (self.truss_width * 0.5).max(0.25);
                if dist > half_w + xy_tol {
                    return false;
                }
                let h = self.ladder_height.clamp(0.3, 12.0);
                let (z_bot, z_top) = if self.kind == PipeKind::Boom {
                    (0.0_f32, h)
                } else {
                    ((self.z - h).max(0.0), self.z)
                };
                pos[2] >= z_bot - z_tol && pos[2] <= z_top + z_tol
            }
            PipeKind::TrussBox | PipeKind::TrussTri | PipeKind::TrussFlat => {
                let (_, z, dist, _) = self.project_point_2d([pos[0], pos[1]]);
                dist <= self.truss_width * 0.5 + xy_tol
                    && (pos[2] - z).abs() <= self.truss_height * 0.5 + z_tol
            }
            PipeKind::Pipe => {
                let (_, z, dist, _) = self.project_point_2d([pos[0], pos[1]]);
                dist <= xy_tol && (pos[2] - z).abs() <= z_tol
            }
        }
    }

    /// 2D horizontal plan length in meters.
    pub fn length_2d(&self) -> f32 {
        if self.is_curved() {
            return (self.arc_radius * self.arc_sweep_deg.to_radians().abs()).max(0.1);
        }
        if self.is_vertical_rig() {
            return self.ladder_height.max(0.3);
        }
        let dx = self.x_max - self.x_min;
        let dy = self.effective_y2() - self.y;
        dx.hypot(dy)
    }

    /// Full 3D segment length in meters.
    pub fn length_3d(&self) -> f32 {
        let dx = self.x_max - self.x_min;
        let dy = self.effective_y2() - self.y;
        let dz = self.effective_z2() - self.z;
        (dx * dx + dy * dy + dz * dz).sqrt()
    }

    /// Plan-view orientation angle in degrees (`0°` = left-to-right X+, `90°` = front-to-back Y+).
    pub fn angle_deg(&self) -> f32 {
        let dx = self.x_max - self.x_min;
        let dy = self.effective_y2() - self.y;
        if dx.hypot(dy) < 1e-5 {
            0.0
        } else {
            dy.atan2(dx).to_degrees()
        }
    }

    /// Project a 2D plan point `[x, y]` onto this pipe's XY segment.
    /// Returns `(closest_xy, z_at_t, dist_2d, t_clamped)`.
    pub fn project_point_2d(&self, pt: [f32; 2]) -> ([f32; 2], f32, f32, f32) {
        let p0 = self.p0();
        let p1 = self.p1();
        let dx = p1[0] - p0[0];
        let dy = p1[1] - p0[1];
        let len_sq = dx * dx + dy * dy;
        let t = if len_sq < 1e-6 {
            0.0
        } else {
            (((pt[0] - p0[0]) * dx + (pt[1] - p0[1]) * dy) / len_sq).clamp(0.0, 1.0)
        };
        let cx = p0[0] + dx * t;
        let cy = p0[1] + dy * t;
        let cz = p0[2] + (p1[2] - p0[2]) * t;
        let dist = (pt[0] - cx).hypot(pt[1] - cy);
        ([cx, cy], cz, dist, t)
    }
}

fn default_underlay_page() -> u32 {
    1
}

fn default_underlay_dpi() -> u32 {
    200
}

fn default_underlay_scale() -> f32 {
    0.01
}

/// Spatial plane on which a 2D underlay is anchored in 2D projections and 3D space.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UnderlayPlane {
    #[default]
    Top,
    Front,
    Side,
}

impl UnderlayPlane {
    pub const ALL: [Self; 3] = [Self::Top, Self::Front, Self::Side];

    pub fn label(self) -> &'static str {
        match self {
            Self::Top => "Top (X/Y)",
            Self::Front => "Front (X/Z)",
            Self::Side => "Side (Y/Z)",
        }
    }
}

fn default_opacity_3d() -> f32 {
    0.55
}

/// Calibrated 2D background underlay (PDF page, PNG, JPEG, DXF, or DWG) rendered in 2D/3D.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanUnderlay {
    #[serde(default)]
    pub uid: String,
    #[serde(default)]
    pub name: String,
    pub path: String,
    #[serde(default = "default_underlay_page")]
    pub page: u32,
    #[serde(default = "default_underlay_dpi")]
    pub dpi: u32,
    #[serde(default)]
    pub plane: UnderlayPlane,
    #[serde(default)]
    pub elevation: f32,
    #[serde(default)]
    pub origin: [f32; 2],
    #[serde(default = "default_underlay_scale")]
    pub scale_x: f32,
    #[serde(default = "default_underlay_scale")]
    pub scale_y: f32,
    #[serde(default)]
    pub rotation_deg: f32,
    #[serde(default)]
    pub flip_x: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub crop: Option<[f32; 4]>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub exclude_crops: Vec<[f32; 4]>,
    #[serde(default)]
    pub invert: bool,
    #[serde(default)]
    pub grayscale: bool,
    #[serde(default)]
    pub hidden_dxf_layers: Vec<String>,
    #[serde(default = "default_true")]
    pub visible: bool,
    #[serde(default = "default_true")]
    pub visible_in_3d: bool,
    #[serde(default = "default_opacity_3d")]
    pub opacity_3d: f32,
}

impl Default for PlanUnderlay {
    fn default() -> Self {
        Self {
            uid: String::new(),
            name: String::new(),
            path: String::new(),
            page: 1,
            dpi: 200,
            plane: UnderlayPlane::Top,
            elevation: 0.0,
            origin: [0.0, 0.0],
            scale_x: 0.01,
            scale_y: 0.01,
            rotation_deg: 0.0,
            flip_x: false,
            crop: None,
            exclude_crops: Vec::new(),
            invert: false,
            grayscale: false,
            hidden_dxf_layers: Vec::new(),
            visible: true,
            visible_in_3d: true,
            opacity_3d: 0.55,
        }
    }
}

fn default_fp_z() -> f32 {
    1.6
}
fn default_fp_radius() -> f32 {
    0.45
}
fn default_fp_color() -> String {
    "#f0a030".to_string()
}

/// Named 3D focus target shared by linked lighting fixtures (Vectorworks Spotlight style).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FocusPoint {
    pub uid: String,
    pub name: String,
    pub x: f32,
    pub y: f32,
    #[serde(default = "default_fp_z")]
    pub z: f32,
    #[serde(default = "default_fp_radius")]
    pub radius: f32,
    #[serde(default = "default_fp_color")]
    pub color: String,
    #[serde(default)]
    pub layer: String,
}

impl FocusPoint {
    /// Effective plan layer id (defaults to `"lighting"` when unspecified).
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            LAYER_LIGHTING
        } else {
            &self.layer
        }
    }

    /// World-space 3D coordinates `[x, y, z]` in meters.
    pub fn pos(&self) -> [f32; 3] {
        [self.x, self.y, self.z]
    }
}

fn default_ann_offset() -> f32 {
    0.6
}
fn default_ann_proj() -> String {
    "top".to_string()
}

/// Kind of persistent 2D dimension, stage axis/reference marker, callout, or note.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AnnotationKind {
    /// Constrained horizontal/vertical linear dimension (2 points).
    #[default]
    DimLinear,
    /// Aligned linear dimension parallel to [A, B] (2 points).
    DimAligned,
    /// Continuous chained dimensions along N >= 2 points.
    DimChain,
    /// Running / baseline dimensions stacked from origin P0 across N >= 2 points.
    DimBaseline,
    /// Angular dimension in degrees across 3 points [vertex, ray1, ray2].
    DimAngular,
    /// Radial (`R`) or diameter (`Ø`) dimension across 2 points [center, rim].
    DimRadial,
    /// Elevation benchmark (`Z = +6.50 m`) at 1 point.
    DimElevation,
    /// Stage Center Line (`CL`) dash-dot axis across 2 points.
    CenterLine,
    /// Stage Plaster Line (`PL`) dash-double-dot reference axis across 2 points.
    PlasterLine,
    /// Reference / section-elevation marker across 2 points [origin, dir].
    RefMarker,
    /// Leader arrow from P0 to text box at P1.
    Callout,
    /// Free text note at P0.
    Note,
}

impl AnnotationKind {
    pub const ALL: [Self; 12] = [
        Self::DimLinear,
        Self::DimAligned,
        Self::DimChain,
        Self::DimBaseline,
        Self::DimAngular,
        Self::DimRadial,
        Self::DimElevation,
        Self::CenterLine,
        Self::PlasterLine,
        Self::RefMarker,
        Self::Callout,
        Self::Note,
    ];

    pub fn short_label(self) -> &'static str {
        match self {
            Self::DimLinear => "H/V",
            Self::DimAligned => "Aligned",
            Self::DimChain => "Chain",
            Self::DimBaseline => "Base",
            Self::DimAngular => "Angle",
            Self::DimRadial => "Rad/Ø",
            Self::DimElevation => "Elev Z",
            Self::CenterLine => "CL",
            Self::PlasterLine => "PL",
            Self::RefMarker => "Ref",
            Self::Callout => "Callout",
            Self::Note => "Note",
        }
    }

    pub fn full_label(self) -> &'static str {
        match self {
            Self::DimLinear => "Linear Dimension (H/V)",
            Self::DimAligned => "Aligned Dimension",
            Self::DimChain => "Chain Dimension",
            Self::DimBaseline => "Baseline Dimension",
            Self::DimAngular => "Angular Dimension",
            Self::DimRadial => "Radial / Diameter Dimension",
            Self::DimElevation => "Elevation Benchmark (Z)",
            Self::CenterLine => "Center Line (CL)",
            Self::PlasterLine => "Plaster Line (PL)",
            Self::RefMarker => "Reference / Section Marker",
            Self::Callout => "Callout",
            Self::Note => "Note",
        }
    }

    pub fn next(self) -> Self {
        let idx = Self::ALL.iter().position(|&k| k == self).unwrap_or(0);
        Self::ALL[(idx + 1) % Self::ALL.len()]
    }

    pub fn uses_offset(self) -> bool {
        matches!(
            self,
            Self::DimLinear
                | Self::DimAligned
                | Self::DimChain
                | Self::DimBaseline
                | Self::DimAngular
        )
    }

    pub fn is_multi_point(self) -> bool {
        matches!(self, Self::DimChain | Self::DimBaseline)
    }

    pub fn required_clicks(self) -> usize {
        match self {
            Self::DimElevation | Self::Note => 1,
            Self::DimAngular => 3,
            _ => 2,
        }
    }
}

/// Persistent 2D dimension, stage axis, reference marker, callout, or note.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PlanAnnotation {
    pub uid: String,
    #[serde(default)]
    pub kind: AnnotationKind,
    #[serde(default)]
    pub points: Vec<[f32; 2]>,
    #[serde(default = "default_ann_offset")]
    pub offset: f32,
    #[serde(default)]
    pub diameter: bool,
    #[serde(default)]
    pub elevation_z: Option<f32>,
    #[serde(default)]
    pub text: String,
    #[serde(default = "default_ann_proj")]
    pub projection: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub layer: String,
}

impl PlanAnnotation {
    /// Effective plan layer id (defaults to `"annotations"` when unspecified).
    pub fn effective_layer(&self) -> &str {
        if self.layer.is_empty() {
            LAYER_ANNOTATIONS
        } else {
            &self.layer
        }
    }

    /// True if this annotation belongs to projection `"top"`, `"front"`, or `"side"`.
    pub fn matches_projection(&self, proj_str: &str) -> bool {
        if self.projection.is_empty() {
            proj_str == "top"
        } else {
            self.projection.eq_ignore_ascii_case(proj_str)
        }
    }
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
    pub scene_objects: Vec<SceneObject>,
    #[serde(default)]
    pub scene_assets_count: usize,
    #[serde(default)]
    pub scene_assets_hash: String,
    #[serde(default)]
    pub catalog: Vec<CatalogEntry>,
    #[serde(default)]
    pub pipes: Vec<LightingPipe>,
    #[serde(default)]
    pub draperies: Vec<Drapery>,
    #[serde(default)]
    pub focus_points: Vec<FocusPoint>,
    #[serde(default)]
    pub annotations: Vec<PlanAnnotation>,
    #[serde(default)]
    pub layers: Vec<PlanLayer>,
    #[serde(default)]
    pub underlays: Vec<PlanUnderlay>,
}

impl Patch {
    /// Return layers sorted by stacking `order` (ascending = bottom to top),
    /// ensuring all built-in default layers are present.
    pub fn effective_layers(&self) -> Vec<PlanLayer> {
        let mut out = if self.layers.is_empty() {
            default_plan_layers()
        } else {
            let mut list = self.layers.clone();
            for def in default_plan_layers() {
                if !list.iter().any(|l| l.id == def.id) {
                    list.push(def);
                }
            }
            list
        };
        out.sort_by_key(|l| l.order);
        out
    }

    /// Resolve the effective state of a layer id (falling back to `"lighting"` if unknown).
    pub fn resolve_layer(
        &self,
        layer_id: &str,
        active_layer_id: &str,
        options: LayerOptions,
    ) -> EffectiveLayerState {
        let layers = self.effective_layers();
        let target = layers
            .iter()
            .find(|l| l.id == layer_id)
            .or_else(|| layers.iter().find(|l| l.id == LAYER_LIGHTING));
        match target {
            Some(l) => l.resolve(active_layer_id, options),
            None => EffectiveLayerState {
                visible: true,
                gray: false,
                interactive: true,
                snappable: true,
                alpha: 1.0,
            },
        }
    }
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
        assert!(r_mid > 0.15 && r_mid < 0.30, "unexpected mid hole radius: {r_mid}");
        assert!(d_mid > 0.35 && d_mid < 0.70, "unexpected mid hole depth: {d_mid}");

        // Wide flood (26°): pronounced dark spot
        let [r_wide, d_wide] = bt.parabolic_center_hole(26.0);
        assert!((r_wide - 0.38).abs() < 1e-4, "unexpected wide hole radius: {r_wide}");
        assert!((d_wide - 0.85).abs() < 1e-4, "unexpected wide hole depth: {d_wide}");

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
            let min_z = local.vertices.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min);
            assert!(min_z.abs() < 1e-4, "{prim} base not at Z=0: {min_z}");
            let world = obj.materialize_world_mesh(None).expect("world mesh");
            let w_min_z = world.vertices.iter().map(|v| v[2]).fold(f32::INFINITY, f32::min);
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
