//! Fixture model, rigging angles, photometry, and beam footprint math.

use serde::{Deserialize, Serialize};

use crate::{DmxAddress, LAYER_LIGHTING, Orientation, Vec3, default_static_iris, default_true};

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
        if has("par 36")
            || has("par36")
            || has("pinspot")
            || m.starts_with("f1")
            || n.starts_with("f1")
            || has(" f1")
        {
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

impl Fixture {
    pub fn has_accessory(&self, key: &str) -> bool {
        self.accessories.iter().any(|a| a.eq_ignore_ascii_case(key))
    }
}
