//! 2D CAD plan layers, pipes, drapery, focus points, annotations, underlays, and Patch.

use serde::{Deserialize, Serialize};

use crate::{CatalogEntry, Fixture, SceneObject, Stage, Vec3, default_true};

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
                    let t = if n == 1 {
                        1.0
                    } else {
                        i as f32 / (n - 1) as f32
                    };
                    zs.push(bot + (top - bot) * t);
                }
            }
            _ => {
                let top = self.z;
                let bot = (self.z - h).max(0.0);
                for i in 0..n {
                    let t = if n == 1 {
                        0.5
                    } else {
                        i as f32 / (n - 1) as f32
                    };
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
                let half_w = if is_truss {
                    self.truss_width * 0.5
                } else {
                    0.0
                };
                let half_h = if is_truss {
                    self.truss_height * 0.5
                } else {
                    0.0
                };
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
