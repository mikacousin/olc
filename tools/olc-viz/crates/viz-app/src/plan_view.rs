//! Vectorworks-style 2D orthographic lighting plan view.

use std::collections::{hash_map::DefaultHasher, BTreeMap, HashMap};
use std::hash::{Hash, Hasher};
use std::sync::{mpsc, Arc};

type Edge3D = ([f32; 3], [f32; 3]);
type LayeredSceneryEdges = Vec<(String, Vec<Edge3D>)>;
type SceneryEdges3D = Arc<LayeredSceneryEdges>;
const SCENERY_EDGES_ASYNC_TRIS: usize = 60_000;

fn extract_all_scenery_edges(scenery: &[SceneryMesh]) -> LayeredSceneryEdges {
    let mut by_layer: BTreeMap<String, Vec<Edge3D>> = BTreeMap::new();
    for mesh in scenery {
        let edges = mesh.feature_edges(0.94);
        if !edges.is_empty() {
            by_layer
                .entry(mesh.effective_layer().to_string())
                .or_default()
                .extend(edges);
        }
    }
    by_layer.into_iter().collect()
}

fn project_scenery_edges_2d(
    edges_by_layer: &[(String, Vec<Edge3D>)],
    proj: PlanProjection,
    base_color: egui::Color32,
    patch: &Patch,
    active_layer: &str,
    layer_options: viz_core::LayerOptions,
) -> Vec<viz_render::PlanLineVertex> {
    let total_edges: usize = edges_by_layer.iter().map(|(_, e)| e.len()).sum();
    let mut sverts = Vec::with_capacity(total_edges * 2);
    for (layer_id, edges) in edges_by_layer {
        let st = patch.resolve_layer(layer_id, active_layer, layer_options);
        if !st.visible {
            continue;
        }
        // `scenery_st.alpha` is applied uniformly on `PlanLinesScene`; only bake the
        // per-layer alpha for non-default scenery layers to avoid double-dimming.
        let layer_alpha = if layer_id == viz_core::LAYER_SCENERY {
            1.0
        } else {
            st.alpha
        };
        let rgba = base_color.gamma_multiply(layer_alpha).to_array();
        for &(a, b) in edges {
            sverts.push(viz_render::PlanLineVertex::from_rgba_u8(
                proj.project(a),
                rgba,
            ));
            sverts.push(viz_render::PlanLineVertex::from_rgba_u8(
                proj.project(b),
                rgba,
            ));
        }
    }
    sverts
}

use eframe::egui;
use viz_core::{
    CatalogEntry, Fixture, FixtureModel3D, FixtureModelQuality, FixtureShape, Paper, Patch,
    SceneryMesh, Stage, TiltConvention,
};
pub use viz_export::PlanProjection;
use viz_export::{compute_model_footprint, ModelFootprint2D};
use viz_render::dmx_eval::ResolvedFixture;
use viz_render::math::parse_hex_color;

const MIN_PPM: f32 = 8.0;
const MAX_PPM: f32 = 300.0;

/// Orthographic 2D top-down camera (world +X right, +Y upstage/up).
#[derive(Debug, Clone)]
pub struct PlanCamera {
    pub center: [f32; 2],
    pub pixels_per_meter: f32,
}

impl Default for PlanCamera {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            pixels_per_meter: 45.0,
        }
    }
}

impl PlanCamera {
    pub fn world_to_screen(&self, xy: [f32; 2], rect: egui::Rect) -> egui::Pos2 {
        let c = rect.center();
        egui::pos2(
            c.x + (xy[0] - self.center[0]) * self.pixels_per_meter,
            c.y - (xy[1] - self.center[1]) * self.pixels_per_meter,
        )
    }

    pub fn screen_to_world(&self, pos: egui::Pos2, rect: egui::Rect) -> [f32; 2] {
        let c = rect.center();
        let ppm = self.pixels_per_meter.max(1e-3);
        [
            self.center[0] + (pos.x - c.x) / ppm,
            self.center[1] - (pos.y - c.y) / ppm,
        ]
    }

    pub fn pan_px(&mut self, delta: egui::Vec2) {
        let ppm = self.pixels_per_meter.max(1e-3);
        self.center[0] -= delta.x / ppm;
        self.center[1] += delta.y / ppm;
    }

    pub fn zoom_at(&mut self, factor: f32, anchor_screen: egui::Pos2, rect: egui::Rect) {
        let before = self.screen_to_world(anchor_screen, rect);
        self.pixels_per_meter = (self.pixels_per_meter * factor).clamp(MIN_PPM, MAX_PPM);
        let after = self.screen_to_world(anchor_screen, rect);
        self.center[0] += before[0] - after[0];
        self.center[1] += before[1] - after[1];
    }

    /// Frame the stage and all fixtures comfortably inside `rect`.
    pub fn fit_scene(
        &mut self,
        stage: &Stage,
        fixtures: &[Fixture],
        proj: PlanProjection,
        rect: egui::Rect,
    ) {
        let (mut min_u, mut max_u, mut min_v, mut max_v) = match proj {
            PlanProjection::Top => (
                -stage.width * 0.5,
                stage.width * 0.5,
                -stage.depth * 0.5,
                stage.depth * 0.5,
            ),
            PlanProjection::Front => (-stage.width * 0.5, stage.width * 0.5, 0.0, 8.0),
            PlanProjection::Side => (-stage.depth * 0.5, stage.depth * 0.5, 0.0, 8.0),
        };
        for f in fixtures {
            let uv = proj.project([f.position.x, f.position.y, f.position.z]);
            min_u = min_u.min(uv[0] - 0.5);
            max_u = max_u.max(uv[0] + 0.5);
            min_v = min_v.min(uv[1] - 0.5);
            max_v = max_v.max(uv[1] + 0.5);
        }
        let span_u = (max_u - min_u).max(2.0);
        let span_v = (max_v - min_v).max(2.0);
        self.center = [(min_u + max_u) * 0.5, (min_v + max_v) * 0.5];
        let avail_w = (rect.width() * 0.85).max(50.0);
        let avail_h = (rect.height() * 0.85).max(50.0);
        self.pixels_per_meter = (avail_w / span_u)
            .min(avail_h / span_v)
            .clamp(MIN_PPM, MAX_PPM);
    }
}

/// Active interactive tool in the 2D lighting plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlanTool {
    #[default]
    SelectMove,
    Insert,
    InsertPipe,
    InsertDrapery,
    Focus,
    Number,
    Ruler,
    Annotate,
}

/// Axis for CAD alignment operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AlignAxis {
    X,
    Y,
    Z,
}

/// Axis for CAD uniform distribution operations.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DistributeAxis {
    X,
    Y,
}

/// Sort order for Spotlight batch auto-numbering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AutoNumberOrder {
    #[default]
    LeftToRight,
    RightToLeft,
    FrontToBack,
    SelectionOrder,
}

impl AutoNumberOrder {
    pub fn label(self) -> &'static str {
        match self {
            Self::LeftToRight => "J→C (X+)",
            Self::RightToLeft => "C→J (X-)",
            Self::FrontToBack => "Face→Loin (Y+)",
            Self::SelectionOrder => "Ordre clic",
        }
    }
}

/// Grid snapping increment in meters.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SnapStep {
    Off,
    #[default]
    Q25,
    Half,
    One,
}

impl SnapStep {
    pub fn step_m(self) -> Option<f32> {
        match self {
            Self::Off => None,
            Self::Q25 => Some(0.25),
            Self::Half => Some(0.5),
            Self::One => Some(1.0),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Off => "Off",
            Self::Q25 => "0.25m",
            Self::Half => "0.5m",
            Self::One => "1.0m",
        }
    }
}

/// Active group-drag state for one or more selected fixtures.
#[derive(Debug, Clone)]
pub struct DragGroupState {
    pub anchor_id: String,
    pub anchor_start: [f32; 3],
    pub initial_positions: Vec<(String, [f32; 3])>,
    pub current_delta: [f32; 3],
}

impl DragGroupState {
    pub fn current_positions(&self) -> Vec<(String, [f32; 3])> {
        let d = self.current_delta;
        self.initial_positions
            .iter()
            .map(|(id, p)| (id.clone(), [p[0] + d[0], p[1] + d[1], p[2] + d[2]]))
            .collect()
    }

    pub fn position_of(&self, id: &str) -> Option<[f32; 3]> {
        let d = self.current_delta;
        self.initial_positions
            .iter()
            .find(|(fid, _)| fid == id)
            .map(|(_, p)| [p[0] + d[0], p[1] + d[1], p[2] + d[2]])
    }

    pub fn anchor_current(&self) -> [f32; 3] {
        let d = self.current_delta;
        [
            self.anchor_start[0] + d[0],
            self.anchor_start[1] + d[1],
            self.anchor_start[2] + d[2],
        ]
    }
}

/// Insertion workflow mode for the `+ Add` tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum InsertMode {
    /// 1 click places a single fixture at the cursor.
    #[default]
    Single,
    /// 2 clicks: 1st fixes position, 2nd aims orientation or focus point.
    Orient,
    /// 2 clicks: distributes `N` fixtures evenly along a line / lighting pipe.
    Line,
}

impl InsertMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Single => "1×",
            Self::Orient => "Orient",
            Self::Line => "Line N×",
        }
    }
}

/// Insertion workflow mode for the `+ Pipe` tool.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PipeInsertMode {
    /// 1 click places a horizontal pipe of fixed length centered on the cursor.
    #[default]
    Fixed,
    /// 2 clicks: 1st fixes one end `(x1, y)`, 2nd fixes the opposite end `x2`.
    Span,
}

impl PipeInsertMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Fixed => "1× Fixed",
            Self::Span => "2-Click Span",
        }
    }
}

/// Compute `(p0, p1)` for a fixed-length horizontal pipe centered on `world_pos` at `angle_deg`.
/// `0°` = left-to-right (X+), `90°` = front-to-back (Y+).
pub fn compute_pipe_fixed(
    world_pos: [f32; 3],
    length: f32,
    angle_deg: f32,
) -> ([f32; 3], [f32; 3]) {
    let half = (length.clamp(0.5, 60.0) * 0.5).max(0.25);
    let rad = angle_deg.to_radians();
    let dx = half * rad.cos();
    let dy = half * rad.sin();
    let z = world_pos[2].max(0.0);
    (
        [world_pos[0] - dx, world_pos[1] - dy, z],
        [world_pos[0] + dx, world_pos[1] + dy, z],
    )
}

/// Snap a 2D vector `(dx, dy)` to the nearest 45° increment (`0°, 45°, 90°, ...`).
pub fn snap_angle_45(dx: f32, dy: f32) -> (f32, f32) {
    let len = dx.hypot(dy);
    if len < 1e-5 {
        return (0.0, 0.0);
    }
    let step = std::f32::consts::FRAC_PI_4;
    let snapped_ang = (dy.atan2(dx) / step).round() * step;
    (len * snapped_ang.cos(), len * snapped_ang.sin())
}

/// Compute `(p0, p1)` for a 2-click pipe between `anchor` and `cursor_world`.
/// When `constrain_45` is true, snaps XY angle to 45° increments (0° cour-jardin, 90° face-lointain, 45°).
pub fn compute_pipe_span(
    anchor: [f32; 3],
    cursor_world: [f32; 3],
    constrain_45: bool,
) -> ([f32; 3], [f32; 3]) {
    let p0 = [anchor[0], anchor[1], anchor[2].max(0.0)];
    let mut dx = cursor_world[0] - p0[0];
    let mut dy = cursor_world[1] - p0[1];
    let dz = cursor_world[2].max(0.0) - p0[2];
    if constrain_45 {
        (dx, dy) = snap_angle_45(dx, dy);
    }
    let len3 = (dx * dx + dy * dy + dz * dz).sqrt();
    if len3 < 0.5 {
        return ([p0[0] - 0.25, p0[1], p0[2]], [p0[0] + 0.25, p0[1], p0[2]]);
    }
    (p0, [p0[0] + dx, p0[1] + dy, (p0[2] + dz).max(0.0)])
}

/// Focus workflow mode for single or multi-selected fixtures.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusMode {
    /// All selected fixtures converge on a single target point.
    #[default]
    Point,
    /// Selected fixtures stay parallel relative to their group centroid.
    Parallel,
    /// 2 clicks (start -> end): distribute focus points evenly along a line.
    Spread,
}

impl FocusMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Point => "Point",
            Self::Parallel => "Parallel",
            Self::Spread => "Spread",
        }
    }
}

/// Handle grabbed when dragging an explicit lighting pipe in 2D.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PipeDragHandle {
    Body,
    LeftEnd,
    RightEnd,
}

/// Active drag state for moving or resizing an explicit lighting pipe in 2D.
#[derive(Debug, Clone)]
pub struct DragPipeState {
    pub uid: String,
    pub handle: PipeDragHandle,
    pub grab_world: [f32; 2],
    pub start_p0: [f32; 3],
    pub start_p1: [f32; 3],
    pub cur_p0: [f32; 3],
    pub cur_p1: [f32; 3],
}

/// Active drag state for moving or resizing a parametric drapery in 2D.
#[derive(Debug, Clone)]
pub struct DragDraperyState {
    pub uid: String,
    pub handle: PipeDragHandle,
    pub grab_world: [f32; 2],
    pub start_p0: [f32; 2],
    pub start_p1: [f32; 2],
    pub cur_p0: [f32; 2],
    pub cur_p1: [f32; 2],
}

/// Interactive calibration workflow for the 2D background underlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnderlayCalibMode {
    CalibrateScale { p1: Option<[f32; 2]> },
    AlignHorizontal { p1: Option<[f32; 2]> },
    SetOrigin,
    Move {
        grab_world: Option<[f32; 2]>,
        start_origin: [f32; 2],
        snap_x: Option<f32>,
        snap_y: Option<f32>,
    },
}

/// Pre-shaped text galleys for one fixture's 2D plan labels (cached by `patch.version`).
#[derive(Debug, Clone, Default)]
pub struct CachedFixtureLabels {
    pub channel: Option<Arc<egui::Galley>>,
    pub address: Option<Arc<egui::Galley>>,
    pub gel: Option<Arc<egui::Galley>>,
    pub z_height: Option<Arc<egui::Galley>>,
    pub angles: Option<Arc<egui::Galley>>,
}

/// Active drag state for a persistent 2D annotation (body or vertex handle).
#[derive(Debug, Clone)]
pub struct DragAnnotationState {
    pub uid: String,
    pub handle: Option<usize>,
    pub grab_world: [f32; 2],
    pub start_points: Vec<[f32; 2]>,
    pub cur_points: Vec<[f32; 2]>,
}

/// Active drag state for a named 3D Focus Point in the 2D plan.
#[derive(Debug, Clone)]
pub struct DragFocusPointState {
    pub uid: String,
    pub cur_pos: [f32; 3],
}

/// Ephemeral interaction state for dragging, focusing, inserting, numbering, and measuring in 2D.
#[derive(Debug)]
pub struct PlanInteractionState {
    pub dragging_group: Option<DragGroupState>,
    pub dragging_pipe: Option<DragPipeState>,
    pub dragging_drapery: Option<DragDraperyState>,
    pub dragging_focus_point: Option<DragFocusPointState>,
    pub dragging_annotation: Option<DragAnnotationState>,
    pub marquee: Option<(egui::Pos2, egui::Pos2)>,
    pub focus_preview: Vec<(String, [f32; 3])>,
    pub focus_mode: FocusMode,
    pub focus_create_mode: bool,
    pub annotate_kind: viz_core::AnnotationKind,
    pub annotate_offset: f32,
    pub annotate_diameter: bool,
    pub annotate_elevation_z: f32,
    pub annotate_text: String,
    pub annotate_points: Vec<[f32; 2]>,
    pub focus_spread_anchor: Option<[f32; 3]>,
    pub ruler: Option<([f32; 2], [f32; 2])>,
    pub align_guides: (Option<f32>, Option<f32>),
    pub focus_height_z: f32,
    pub insert_height_z: f32,
    pub insert_mode: InsertMode,
    pub insert_line_count: usize,
    pub insert_anchor: Option<[f32; 3]>,
    pub pipe_insert_mode: PipeInsertMode,
    pub pipe_insert_length: f32,
    pub pipe_insert_angle_deg: f32,
    pub pipe_insert_anchor: Option<[f32; 3]>,
    pub drapery_insert_kind: viz_core::DraperyKind,
    pub drapery_insert_mode: PipeInsertMode,
    pub drapery_insert_length: f32,
    pub drapery_insert_angle_deg: f32,
    pub drapery_insert_z_top: f32,
    pub drapery_insert_height: f32,
    pub drapery_insert_pleated: bool,
    pub drapery_insert_mirror_pair: bool,
    pub drapery_insert_anchor: Option<[f32; 2]>,
    pub number_next: u32,
    pub number_step: u32,
    pub number_skip_occupied: bool,
    pub number_order: AutoNumberOrder,
    /// Last hovered 2D world coordinates inside the plan canvas (for rulers & status bar).
    pub hover_world: Option<[f32; 2]>,
    /// Active DXF/DWG object snap hit for the current pointer position.
    pub last_osnap: Option<crate::osnap::OsnapHit>,
    /// Active interactive underlay calibration step (overrides normal tool clicks).
    pub underlay_calib: Option<UnderlayCalibMode>,
    /// Cached 2D GDTF footprints keyed by `(gdtf_id, projection_idx)`.
    pub footprint_cache: HashMap<(String, u8), Option<ModelFootprint2D>>,
    /// Cached 3D feature edges of MVR scenery (independent of 2D projection & theme).
    pub scenery_edges_key: Option<u64>,
    pub scenery_edges_3d: Option<SceneryEdges3D>,
    pub scenery_edges_pending: Option<(u64, mpsc::Receiver<(u64, SceneryEdges3D)>)>,
    /// Cached GPU display list for MVR 2D scenery wireframes.
    pub scenery_mesh_key: Option<u64>,
    pub scenery_mesh_verts: Option<Arc<Vec<viz_render::PlanLineVertex>>>,
    /// Cached GPU display list for the stage metric grid & axes.
    pub grid_mesh_key: Option<u64>,
    pub grid_mesh_verts: Option<Arc<Vec<viz_render::PlanLineVertex>>>,
    /// Cached GPU display list for static GDTF 2D SVG fixture symbol strokes.
    pub fixture_strokes_key: Option<u64>,
    pub fixture_strokes_verts: Option<Arc<Vec<viz_render::PlanLineVertex>>>,
    /// Dedicated full Gel Cut List window visibility & compact overlay collapse toggle.
    pub gel_cut_list_open: bool,
    pub gel_cut_list_collapsed: bool,
    /// Patch-version-keyed caches for Instrument Summary and Gel Cut List.
    pub summary_cache_version: Option<u64>,
    pub cached_instrument_summary: Vec<InstrumentSummaryRow>,
    pub cached_gel_cut_list: Vec<viz_core::gels::GelCutListRow>,
    /// Pre-shaped `egui::Galley` cache for fixture labels (keyed by patch/theme/label toggles).
    pub label_cache_key: Option<u64>,
    pub cached_fixture_labels: Vec<CachedFixtureLabels>,
    /// Patch-version-keyed cache for auto-detected lighting pipes not covered by explicit pipes.
    pub auto_pipes_cache_version: Option<u64>,
    pub cached_uncovered_auto_pipes: Vec<DetectedPipe>,
    /// Keyed cache for snappable auto-detected pipes during drag/insert.
    pub snappable_pipes_cache_key: Option<u64>,
    pub cached_snappable_auto_pipes: Vec<DetectedPipe>,
}

impl PlanInteractionState {
    /// Apply standard theatrical dimensions & defaults for a drapery preset kind.
    pub fn apply_drapery_preset(&mut self, kind: viz_core::DraperyKind) {
        self.drapery_insert_kind = kind;
        self.drapery_insert_anchor = None;
        match kind {
            viz_core::DraperyKind::Leg => {
                self.drapery_insert_length = 2.0;
                self.drapery_insert_z_top = 7.0;
                self.drapery_insert_height = 7.0;
                self.drapery_insert_pleated = true;
            }
            viz_core::DraperyKind::Border => {
                self.drapery_insert_length = 12.0;
                self.drapery_insert_z_top = 7.5;
                self.drapery_insert_height = 1.5;
                self.drapery_insert_pleated = true;
                self.drapery_insert_mirror_pair = false;
            }
            viz_core::DraperyKind::Curtain => {
                self.drapery_insert_length = 14.0;
                self.drapery_insert_z_top = 7.0;
                self.drapery_insert_height = 7.0;
                self.drapery_insert_pleated = true;
                self.drapery_insert_mirror_pair = false;
            }
            viz_core::DraperyKind::Cyc | viz_core::DraperyKind::Scrim => {
                self.drapery_insert_length = 12.0;
                self.drapery_insert_z_top = 7.0;
                self.drapery_insert_height = 7.0;
                self.drapery_insert_pleated = false;
                self.drapery_insert_mirror_pair = false;
            }
        }
    }

    /// Return cached auto-detected pipes not covered by explicit `patch.pipes`,
    /// recomputing only when `patch.version` changes.
    pub fn uncovered_auto_pipes_cached(&mut self, patch: &Patch) -> &[DetectedPipe] {
        if self.auto_pipes_cache_version != Some(patch.version) {
            self.cached_uncovered_auto_pipes = uncovered_auto_pipes(patch);
            self.auto_pipes_cache_version = Some(patch.version);
        }
        &self.cached_uncovered_auto_pipes
    }
}

impl Default for PlanInteractionState {
    fn default() -> Self {
        Self {
            dragging_group: None,
            dragging_pipe: None,
            dragging_drapery: None,
            dragging_focus_point: None,
            dragging_annotation: None,
            marquee: None,
            focus_preview: Vec::new(),
            focus_mode: FocusMode::Point,
            focus_create_mode: false,
            annotate_kind: viz_core::AnnotationKind::DimLinear,
            annotate_offset: 0.6,
            annotate_diameter: false,
            annotate_elevation_z: 0.0,
            annotate_text: String::new(),
            annotate_points: Vec::new(),
            focus_spread_anchor: None,
            ruler: None,
            align_guides: (None, None),
            focus_height_z: 0.0,
            insert_height_z: 5.0,
            insert_mode: InsertMode::Single,
            insert_line_count: 4,
            insert_anchor: None,
            pipe_insert_mode: PipeInsertMode::Fixed,
            pipe_insert_length: 10.0,
            pipe_insert_angle_deg: 0.0,
            pipe_insert_anchor: None,
            drapery_insert_kind: viz_core::DraperyKind::Leg,
            drapery_insert_mode: PipeInsertMode::Fixed,
            drapery_insert_length: 2.0,
            drapery_insert_angle_deg: 0.0,
            drapery_insert_z_top: 7.0,
            drapery_insert_height: 7.0,
            drapery_insert_pleated: true,
            drapery_insert_mirror_pair: false,
            drapery_insert_anchor: None,
            number_next: 1,
            number_step: 1,
            number_skip_occupied: true,
            number_order: AutoNumberOrder::LeftToRight,
            hover_world: None,
            last_osnap: None,
            underlay_calib: None,
            footprint_cache: HashMap::new(),
            scenery_edges_key: None,
            scenery_edges_3d: None,
            scenery_edges_pending: None,
            scenery_mesh_key: None,
            scenery_mesh_verts: None,
            grid_mesh_key: None,
            grid_mesh_verts: None,
            fixture_strokes_key: None,
            fixture_strokes_verts: None,
            gel_cut_list_open: false,
            gel_cut_list_collapsed: false,
            summary_cache_version: None,
            cached_instrument_summary: Vec::new(),
            cached_gel_cut_list: Vec::new(),
            label_cache_key: None,
            cached_fixture_labels: Vec::new(),
            auto_pipes_cache_version: None,
            cached_uncovered_auto_pipes: Vec::new(),
            snappable_pipes_cache_key: None,
            cached_snappable_auto_pipes: Vec::new(),
        }
    }
}

/// Command emitted by user interaction on the 2D plan.
#[derive(Debug, Clone, PartialEq)]
pub enum PlanAction {
    SetPositions {
        updates: Vec<(String, [f32; 3])>,
        commit: bool,
    },
    SetFocus {
        updates: Vec<(String, [f32; 3])>,
        commit: bool,
    },
    InsertFixture {
        position: [f32; 3],
        focus_point: Option<[f32; 3]>,
        orientation: Option<[f32; 3]>,
    },
    InsertFixturesBatch {
        positions: Vec<[f32; 3]>,
    },
    InsertPipe {
        p0: [f32; 3],
        p1: [f32; 3],
    },
    InsertDrapery {
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        kind: viz_core::DraperyKind,
        z_top: f32,
        height: f32,
        pleated: bool,
        color: String,
        opacity: f32,
        mirror_pair: bool,
    },
    SelectDrapery {
        uid: Option<String>,
    },
    MoveDrapery {
        uid: String,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        commit: bool,
    },
    DeleteDrapery {
        uid: String,
    },
    InsertFocusPoint {
        pos: [f32; 3],
    },
    SelectFocusPoint {
        uid: Option<String>,
    },
    MoveFocusPoint {
        uid: String,
        pos: [f32; 3],
        commit: bool,
    },
    DeleteFocusPoint {
        uid: String,
    },
    LinkFixturesToFocusPoint {
        fixture_ids: Vec<String>,
        focus_point_uid: String,
        focus_pos: [f32; 3],
    },
    InsertAnnotation {
        kind: viz_core::AnnotationKind,
        points: Vec<[f32; 2]>,
        offset: f32,
        diameter: bool,
        elevation_z: Option<f32>,
        text: String,
        projection: String,
    },
    SelectAnnotation {
        uid: Option<String>,
    },
    MoveAnnotation {
        uid: String,
        points: Vec<[f32; 2]>,
        commit: bool,
    },
    DeleteAnnotation {
        uid: String,
    },
    ClearSelection,
    NumberFixture {
        fixture_id: String,
    },
    DuplicateSelected {
        fixture_ids: Vec<String>,
    },
    DeleteSelected {
        fixture_ids: Vec<String>,
    },
    SelectPipe {
        uid: Option<String>,
    },
    MovePipe {
        uid: String,
        p0: [f32; 3],
        p1: [f32; 3],
        commit: bool,
    },
    UnderlayCalibratePoints {
        p1: [f32; 2],
        p2: [f32; 2],
    },
    UnderlayAlignHorizontal {
        p1: [f32; 2],
        p2: [f32; 2],
    },
    UnderlaySetOrigin {
        point: [f32; 2],
    },
    UnderlayMove {
        origin: [f32; 2],
        commit: bool,
    },
}

/// Display options for the 2D lighting plan (Vectorworks Label Legend style).
#[derive(Debug, Clone)]
pub struct PlanSettings {
    pub projection: PlanProjection,
    pub tool: PlanTool,
    pub snap: SnapStep,
    pub osnap: crate::osnap::OsnapConfig,
    pub show_crosshair: bool,
    pub paper_theme: bool,
    pub show_channel: bool,
    pub show_address: bool,
    pub show_gel: bool,
    pub show_z_height: bool,
    pub show_angles: bool,
    pub tilt_convention: TiltConvention,
    pub show_focus_lines: bool,
    pub show_live_fill: bool,
    pub show_scenery: bool,
    pub show_drapery: bool,
    pub show_pipes: bool,
    pub show_summary: bool,
    pub show_page_frame: bool,
    pub page_paper: Paper,
    pub page_scale_denom: Option<u32>,
    pub use_gdtf_symbols: bool,
    pub active_layer: String,
    pub layer_options: viz_core::LayerOptions,
}

impl Default for PlanSettings {
    fn default() -> Self {
        Self {
            projection: PlanProjection::Top,
            tool: PlanTool::SelectMove,
            snap: SnapStep::Q25,
            osnap: crate::osnap::OsnapConfig::default(),
            show_crosshair: true,
            paper_theme: true,
            show_channel: true,
            show_address: true,
            show_gel: true,
            show_z_height: false,
            show_angles: false,
            tilt_convention: TiltConvention::default(),
            show_focus_lines: false,
            show_live_fill: true,
            show_scenery: true,
            show_drapery: true,
            show_pipes: true,
            show_summary: true,
            show_page_frame: true,
            page_paper: Paper::A3,
            page_scale_denom: None,
            use_gdtf_symbols: true,
            active_layer: viz_core::LAYER_LIGHTING.to_string(),
            layer_options: viz_core::LayerOptions::ShowSnapModifyOthers,
        }
    }
}

/// Snap a single world coordinate (meters) to the configured grid increment.
pub fn snap_coord(v: f32, step: SnapStep) -> f32 {
    match step.step_m() {
        Some(s) if s > 0.0 => (v / s).round() * s,
        _ => v,
    }
}

/// Snap a 2D world point unless `alt_held` temporarily bypasses snapping.
pub fn snap_world_point(pt: [f32; 2], step: SnapStep, alt_held: bool) -> [f32; 2] {
    if alt_held {
        pt
    } else {
        [snap_coord(pt[0], step), snap_coord(pt[1], step)]
    }
}

/// Snap an underlay drag anchor point against world axes (`X=0`, `Y=0`), stage edges,
/// and the active metric grid. Returns `(snapped_point, snapped_x_guide, snapped_y_guide)`.
pub fn snap_underlay_anchor(
    target: [f32; 2],
    stage: &Stage,
    step: SnapStep,
    pixels_per_meter: f32,
    alt_held: bool,
) -> ([f32; 2], Option<f32>, Option<f32>) {
    if alt_held {
        return (target, None, None);
    }
    let tol_m = 12.0 / pixels_per_meter.max(1.0);
    let mut x_guides = vec![0.0f32];
    let mut y_guides = vec![0.0f32];
    if stage.enabled {
        let hw = stage.width * 0.5;
        let hd = stage.depth * 0.5;
        x_guides.push(-hw);
        x_guides.push(hw);
        y_guides.push(-hd);
        y_guides.push(hd);
    }

    let best_x = x_guides
        .into_iter()
        .map(|g| (g, (target[0] - g).abs()))
        .filter(|&(_, d)| d <= tol_m)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(g, _)| g);
    let best_y = y_guides
        .into_iter()
        .map(|g| (g, (target[1] - g).abs()))
        .filter(|&(_, d)| d <= tol_m)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(g, _)| g);

    let sx = best_x.unwrap_or_else(|| snap_coord(target[0], step));
    let sy = best_y.unwrap_or_else(|| snap_coord(target[1], step));
    ([sx, sy], best_x, best_y)
}

/// Align all selected fixtures to the first selected fixture's coordinate on `axis`.
pub fn align_positions(items: &[(String, [f32; 3])], axis: AlignAxis) -> Vec<(String, [f32; 3])> {
    if items.len() < 2 {
        return Vec::new();
    }
    let idx = match axis {
        AlignAxis::X => 0,
        AlignAxis::Y => 1,
        AlignAxis::Z => 2,
    };
    let target = items[0].1[idx];
    items
        .iter()
        .map(|(id, p)| {
            let mut next = *p;
            next[idx] = target;
            (id.clone(), next)
        })
        .collect()
}

/// Uniformly distribute 3+ fixtures along `axis` between their min and max endpoints.
pub fn distribute_positions(
    items: &[(String, [f32; 3])],
    axis: DistributeAxis,
) -> Vec<(String, [f32; 3])> {
    if items.len() < 3 {
        return Vec::new();
    }
    let idx = match axis {
        DistributeAxis::X => 0,
        DistributeAxis::Y => 1,
    };
    let mut sorted: Vec<(String, [f32; 3])> = items.to_vec();
    sorted.sort_by(|a, b| a.1[idx].total_cmp(&b.1[idx]));
    let start = sorted[0].1[idx];
    let end = sorted[sorted.len() - 1].1[idx];
    let n = (sorted.len() - 1) as f32;
    for (i, (_, p)) in sorted.iter_mut().enumerate() {
        p[idx] = start + (end - start) * (i as f32 / n);
    }
    sorted
}

/// Mirror a fixture's 3D position, focus point, Euler orientation, and lamp rotation across `X = 0`.
pub fn mirror_x_transform(
    pos: [f32; 3],
    focus: [f32; 3],
    ori: [f32; 3],
    beam_rot: f32,
) -> ([f32; 3], [f32; 3], [f32; 3], f32) {
    (
        [-pos[0], pos[1], pos[2]],
        [-focus[0], focus[1], focus[2]],
        [-ori[0], ori[1], -ori[2]],
        -beam_rot,
    )
}

/// Sort fixture IDs according to the chosen Spotlight auto-numbering sweep direction.
pub fn sort_for_numbering(items: &[(String, [f32; 3])], order: AutoNumberOrder) -> Vec<String> {
    let mut list = items.to_vec();
    match order {
        AutoNumberOrder::SelectionOrder => {}
        AutoNumberOrder::LeftToRight => {
            list.sort_by(|a, b| {
                a.1[0]
                    .total_cmp(&b.1[0])
                    .then_with(|| a.1[1].total_cmp(&b.1[1]))
            });
        }
        AutoNumberOrder::RightToLeft => {
            list.sort_by(|a, b| {
                b.1[0]
                    .total_cmp(&a.1[0])
                    .then_with(|| a.1[1].total_cmp(&b.1[1]))
            });
        }
        AutoNumberOrder::FrontToBack => {
            list.sort_by(|a, b| {
                a.1[1]
                    .total_cmp(&b.1[1])
                    .then_with(|| a.1[0].total_cmp(&b.1[0]))
            });
        }
    }
    list.into_iter().map(|(id, _)| id).collect()
}

/// Collect all fixture IDs whose projected 2D center falls inside `marquee_rect`.
pub fn pick_fixtures_in_rect(
    marquee_rect: egui::Rect,
    camera: &PlanCamera,
    canvas_rect: egui::Rect,
    fixtures: &[Fixture],
    proj: PlanProjection,
) -> Vec<String> {
    let mut out = Vec::new();
    for f in fixtures {
        let sp = camera.world_to_screen(proj.project([f.position.x, f.position.y, f.position.z]), canvas_rect);
        if marquee_rect.contains(sp) {
            out.push(f.id.clone());
        }
    }
    out
}

/// Softly align a dragged fixture's projected `(u, v)` to stage axes or other fixtures.
pub fn find_alignment_guides(
    moving_id: &str,
    pt: [f32; 2],
    fixtures: &[Fixture],
    proj: PlanProjection,
    tolerance_m: f32,
) -> ([f32; 2], Option<f32>, Option<f32>) {
    let mut best_u: Option<(f32, f32)> = None;
    let mut best_v: Option<(f32, f32)> = None;

    let mut check_u = |cand: f32| {
        let d = (pt[0] - cand).abs();
        if d <= tolerance_m && best_u.is_none_or(|(_, bd)| d < bd) {
            best_u = Some((cand, d));
        }
    };
    let mut check_v = |cand: f32| {
        let d = (pt[1] - cand).abs();
        if d <= tolerance_m && best_v.is_none_or(|(_, bd)| d < bd) {
            best_v = Some((cand, d));
        }
    };

    check_u(0.0);
    check_v(0.0);
    for f in fixtures {
        if !moving_id.is_empty() && f.id == moving_id {
            continue;
        }
        let uv = proj.project([f.position.x, f.position.y, f.position.z]);
        check_u(uv[0]);
        check_v(uv[1]);
    }

    let gu = best_u.map(|(v, _)| v);
    let gv = best_v.map(|(v, _)| v);
    ([gu.unwrap_or(pt[0]), gv.unwrap_or(pt[1])], gu, gv)
}

/// Auto-detected horizontal hanging pipe / truss inferred from fixture positions.
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedPipe {
    pub y: f32,
    pub z: f32,
    pub x_min: f32,
    pub x_max: f32,
    pub count: usize,
}

/// Cluster elevated fixtures (`z > 1.0 m`) sharing the same Y (±0.15 m) and Z (±0.25 m)
/// into horizontal lighting pipes for Vectorworks-style drafting lines.
pub fn detect_lighting_pipes(fixtures: &[Fixture]) -> Vec<DetectedPipe> {
    struct Cluster {
        sum_y: f32,
        sum_z: f32,
        x_min: f32,
        x_max: f32,
        count: usize,
    }

    let mut clusters: Vec<Cluster> = Vec::new();
    for f in fixtures {
        if f.position.z <= 1.0 {
            continue;
        }
        let mut matched = false;
        for c in &mut clusters {
            let avg_y = c.sum_y / c.count as f32;
            let avg_z = c.sum_z / c.count as f32;
            if (f.position.y - avg_y).abs() <= 0.15 && (f.position.z - avg_z).abs() <= 0.25 {
                c.sum_y += f.position.y;
                c.sum_z += f.position.z;
                c.x_min = c.x_min.min(f.position.x);
                c.x_max = c.x_max.max(f.position.x);
                c.count += 1;
                matched = true;
                break;
            }
        }
        if !matched {
            clusters.push(Cluster {
                sum_y: f.position.y,
                sum_z: f.position.z,
                x_min: f.position.x,
                x_max: f.position.x,
                count: 1,
            });
        }
    }

    let mut pipes: Vec<DetectedPipe> = clusters
        .into_iter()
        .filter(|c| c.count >= 2 && (c.x_max - c.x_min) >= 0.2)
        .map(|c| DetectedPipe {
            y: c.sum_y / c.count as f32,
            z: c.sum_z / c.count as f32,
            x_min: c.x_min - 0.45,
            x_max: c.x_max + 0.45,
            count: c.count,
        })
        .collect();
    pipes.sort_by(|a, b| a.y.total_cmp(&b.y));
    pipes
}

/// Return auto-detected pipes not already covered by an explicit `patch.pipes` entry.
pub fn uncovered_auto_pipes(patch: &Patch) -> Vec<DetectedPipe> {
    detect_lighting_pipes(&patch.fixtures)
        .into_iter()
        .filter(|dp| {
            !patch
                .pipes
                .iter()
                .any(|p| (p.y - dp.y).abs() <= 0.35 && (p.z - dp.z).abs() <= 0.5)
        })
        .collect()
}

/// Return the IDs of fixtures hanging on the given auto-detected pipe.
pub fn fixtures_on_detected_pipe(patch: &Patch, pipe: &DetectedPipe) -> Vec<String> {
    patch
        .fixtures
        .iter()
        .filter(|f| {
            f.position.z > 1.0
                && (f.position.y - pipe.y).abs() <= 0.25
                && (f.position.z - pipe.z).abs() <= 0.35
                && f.position.x >= pipe.x_min - 0.1
                && f.position.x <= pipe.x_max + 0.1
        })
        .map(|f| f.id.clone())
        .collect()
}

/// Merge explicit `patch.pipes` with auto-detected pipes (skipping auto pipes already covered
/// by an explicit pipe) so 3D rendering shows tubes for all overhead rigging positions.
pub fn all_3d_pipes(patch: &Patch) -> Vec<viz_core::LightingPipe> {
    let mut out: Vec<viz_core::LightingPipe> = patch.pipes.clone();
    for dp in uncovered_auto_pipes(patch) {
        out.push(viz_core::LightingPipe {
            uid: String::new(),
            name: String::new(),
            x_min: dp.x_min,
            x_max: dp.x_max,
            y: dp.y,
            z: dp.z,
            y2: None,
            z2: None,
            diameter: 0.05,
            layer: String::new(),
        });
    }
    out
}

/// Point-to-segment distance in screen space.
fn dist_point_to_segment(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Hit-test explicit lighting pipes in screen space (supports any angle & Top/Front/Side).
fn pick_explicit_pipe_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    pipes: &[viz_core::LightingPipe],
    proj: PlanProjection,
) -> Option<(usize, PipeDragHandle)> {
    for (idx, pipe) in pipes.iter().enumerate() {
        let p0 = camera.world_to_screen(proj.project(pipe.p0()), rect);
        let p1 = camera.world_to_screen(proj.project(pipe.p1()), rect);
        let seg_px = p0.distance(p1);
        if seg_px < 4.0 {
            if pos.distance(p0) <= 14.0 {
                return Some((idx, PipeDragHandle::Body));
            }
            continue;
        }
        if pos.distance(p0) <= 12.0 {
            return Some((idx, PipeDragHandle::LeftEnd));
        }
        if pos.distance(p1) <= 12.0 {
            return Some((idx, PipeDragHandle::RightEnd));
        }
        if dist_point_to_segment(pos, p0, p1) <= 11.0 {
            return Some((idx, PipeDragHandle::Body));
        }
    }
    None
}

/// Hit-test parametric draperies in screen space (supports Top/Front/Side).
fn dist_point_to_seg_px(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-4 {
        return (p - a).length();
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    (p - (a + ab * t)).length()
}

fn pick_annotation_at(
    cursor: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    annotations: &[viz_core::PlanAnnotation],
    max_px: f32,
) -> Option<(usize, Option<usize>)> {
    use viz_core::AnnotationKind;
    let to_sc = |pt: [f32; 2]| camera.world_to_screen(pt, rect);
    let mut best: Option<(usize, Option<usize>, f32)> = None;
    let mut consider = |idx: usize, handle: Option<usize>, d: f32, limit: f32| {
        if d <= limit && best.is_none_or(|(_, _, bd)| d < bd) {
            best = Some((idx, handle, d));
        }
    };

    for (idx, ann) in annotations.iter().enumerate() {
        let spts: Vec<egui::Pos2> = ann.points.iter().map(|&pt| to_sc(pt)).collect();
        // 1. Vertex handles first (tighter radius)
        for (hi, &sp) in spts.iter().enumerate() {
            consider(idx, Some(hi), (sp - cursor).length(), max_px * 0.75);
        }

        // 2. Actual drawn geometry (offset dim lines, extension lines, arcs, callout/note labels)
        match ann.kind {
            AnnotationKind::DimLinear if ann.points.len() >= 2 => {
                let (p0, p1) = (ann.points[0], ann.points[1]);
                let horiz = (p1[0] - p0[0]).abs() >= (p1[1] - p0[1]).abs();
                let (d0, d1) = if horiz {
                    let y = if ann.offset >= 0.0 {
                        p0[1].max(p1[1]) + ann.offset
                    } else {
                        p0[1].min(p1[1]) + ann.offset
                    };
                    ([p0[0], y], [p1[0], y])
                } else {
                    let x = if ann.offset >= 0.0 {
                        p0[0].max(p1[0]) + ann.offset
                    } else {
                        p0[0].min(p1[0]) + ann.offset
                    };
                    ([x, p0[1]], [x, p1[1]])
                };
                let (a, b, da, db) = (to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1));
                consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                consider(idx, None, dist_point_to_seg_px(cursor, a, da), max_px * 0.85);
                consider(idx, None, dist_point_to_seg_px(cursor, b, db), max_px * 0.85);
            }
            AnnotationKind::DimAligned if ann.points.len() >= 2 => {
                let (p0, p1) = (ann.points[0], ann.points[1]);
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let dist = dx.hypot(dy).max(1e-4);
                let nx = -dy / dist * ann.offset;
                let ny = dx / dist * ann.offset;
                let (d0, d1) = ([p0[0] + nx, p0[1] + ny], [p1[0] + nx, p1[1] + ny]);
                let (a, b, da, db) = (to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1));
                consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                consider(idx, None, dist_point_to_seg_px(cursor, a, da), max_px * 0.85);
                consider(idx, None, dist_point_to_seg_px(cursor, b, db), max_px * 0.85);
            }
            AnnotationKind::DimChain if ann.points.len() >= 2 => {
                let first = ann.points[0];
                let last = *ann.points.last().unwrap();
                let horiz = (last[0] - first[0]).abs() >= (last[1] - first[1]).abs();
                let ref_c = if horiz {
                    if ann.offset >= 0.0 {
                        ann.points.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max) + ann.offset
                    } else {
                        ann.points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min) + ann.offset
                    }
                } else if ann.offset >= 0.0 {
                    ann.points.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max) + ann.offset
                } else {
                    ann.points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min) + ann.offset
                };
                for seg in ann.points.windows(2) {
                    let (p0, p1) = (seg[0], seg[1]);
                    let (d0, d1) = if horiz {
                        ([p0[0], ref_c], [p1[0], ref_c])
                    } else {
                        ([ref_c, p0[1]], [ref_c, p1[1]])
                    };
                    let (a, b, da, db) = (to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1));
                    consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                    consider(idx, None, dist_point_to_seg_px(cursor, a, da), max_px * 0.85);
                    consider(idx, None, dist_point_to_seg_px(cursor, b, db), max_px * 0.85);
                }
            }
            AnnotationKind::DimBaseline if ann.points.len() >= 2 => {
                let p0 = ann.points[0];
                let last = *ann.points.last().unwrap();
                let horiz = (last[0] - p0[0]).abs() >= (last[1] - p0[1]).abs();
                let sign = if ann.offset >= 0.0 { 1.0 } else { -1.0 };
                let step = ann.offset.abs().max(0.45);
                for (i, &pi) in ann.points.iter().enumerate().skip(1) {
                    let off = sign * (ann.offset.abs() + (i as f32 - 1.0) * step * 0.75);
                    let (d0, d1) = if horiz {
                        ([p0[0], p0[1] + off], [pi[0], p0[1] + off])
                    } else {
                        ([p0[0] + off, p0[1]], [p0[0] + off, pi[1]])
                    };
                    let (a, b, da, db) = (to_sc(p0), to_sc(pi), to_sc(d0), to_sc(d1));
                    consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                    consider(idx, None, dist_point_to_seg_px(cursor, a, da), max_px * 0.85);
                    consider(idx, None, dist_point_to_seg_px(cursor, b, db), max_px * 0.85);
                }
            }
            AnnotationKind::DimAngular if ann.points.len() >= 3 => {
                let (v, r1, r2) = (ann.points[0], ann.points[1], ann.points[2]);
                let a1 = (r1[1] - v[1]).atan2(r1[0] - v[0]);
                let a2 = (r2[1] - v[1]).atan2(r2[0] - v[0]);
                let mut sweep = a2 - a1;
                while sweep <= -std::f32::consts::PI {
                    sweep += std::f32::consts::TAU;
                }
                while sweep > std::f32::consts::PI {
                    sweep -= std::f32::consts::TAU;
                }
                let r = ann.offset.abs().max(0.4);
                let d1 = (r1[0] - v[0]).hypot(r1[1] - v[1]).max(r * 1.15);
                let d2 = (r2[0] - v[0]).hypot(r2[1] - v[1]).max(r * 1.15);
                let vs = to_sc(v);
                let e1 = to_sc([v[0] + a1.cos() * d1, v[1] + a1.sin() * d1]);
                let e2 = to_sc([v[0] + a2.cos() * d2, v[1] + a2.sin() * d2]);
                consider(idx, None, dist_point_to_seg_px(cursor, vs, e1), max_px);
                consider(idx, None, dist_point_to_seg_px(cursor, vs, e2), max_px);
                let arc_pts: Vec<egui::Pos2> = (0..=16)
                    .map(|i| {
                        let a = a1 + sweep * (i as f32 / 16.0);
                        to_sc([v[0] + a.cos() * r, v[1] + a.sin() * r])
                    })
                    .collect();
                for pair in arc_pts.windows(2) {
                    consider(idx, None, dist_point_to_seg_px(cursor, pair[0], pair[1]), max_px);
                }
            }
            AnnotationKind::DimRadial if ann.points.len() >= 2 => {
                let (c, rim) = (ann.points[0], ann.points[1]);
                let p_start = if ann.diameter {
                    to_sc([2.0 * c[0] - rim[0], 2.0 * c[1] - rim[1]])
                } else {
                    to_sc(c)
                };
                consider(idx, None, dist_point_to_seg_px(cursor, p_start, to_sc(rim)), max_px);
            }
            AnnotationKind::DimElevation | AnnotationKind::Note if !spts.is_empty() => {
                let p0 = spts[0];
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, p0, p0 + egui::vec2(64.0, 0.0)),
                    max_px * 1.2,
                );
            }
            AnnotationKind::Callout if spts.len() >= 2 => {
                consider(idx, None, dist_point_to_seg_px(cursor, spts[0], spts[1]), max_px);
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, spts[1], spts[1] + egui::vec2(72.0, 0.0)),
                    max_px * 1.2,
                );
            }
            _ => {
                for pair in spts.windows(2) {
                    consider(idx, None, dist_point_to_seg_px(cursor, pair[0], pair[1]), max_px);
                }
            }
        }
    }
    best.map(|(idx, h, _)| (idx, h))
}

#[allow(clippy::too_many_arguments)]
fn draw_dim_seg_2d(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    da: egui::Pos2,
    db: egui::Pos2,
    label: &str,
    col: egui::Color32,
    width: f32,
) {
    let ext = egui::Stroke::new((width * 0.65).max(0.8), col.gamma_multiply(0.7));
    let main = egui::Stroke::new(width, col);
    painter.line_segment([a, da], ext);
    painter.line_segment([b, db], ext);
    painter.line_segment([da, db], main);
    let d = db - da;
    let len = d.length().max(1e-3);
    let u = d / len;
    let n = egui::vec2(-u.y, u.x);
    let tick = (u + n) * (std::f32::consts::FRAC_1_SQRT_2 * 5.0);
    let tick_stroke = egui::Stroke::new((width * 1.25).max(1.4), col);
    painter.line_segment([da - tick, da + tick], tick_stroke);
    painter.line_segment([db - tick, db + tick], tick_stroke);
    let mid = egui::pos2(0.5 * (da.x + db.x), 0.5 * (da.y + db.y)) + n * 9.0;
    painter.text(
        mid,
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::monospace(10.0),
        col,
    );
}

#[allow(clippy::too_many_arguments)]
fn draw_annotation_2d(
    painter: &egui::Painter,
    camera: &PlanCamera,
    rect: egui::Rect,
    ann: &viz_core::PlanAnnotation,
    proj: PlanProjection,
    is_sel: bool,
    pal: &PlanPalette,
    alpha: f32,
) {
    use viz_core::AnnotationKind;
    let base_col = if is_sel {
        pal.selected_stroke
    } else if !ann.color.trim().is_empty() {
        let rgb = parse_hex_color(&ann.color);
        egui::Color32::from_rgb(
            (rgb[0] * 255.0) as u8,
            (rgb[1] * 255.0) as u8,
            (rgb[2] * 255.0) as u8,
        )
        .gamma_multiply(alpha)
    } else {
        let def = match ann.kind {
            AnnotationKind::CenterLine | AnnotationKind::PlasterLine => {
                if pal.bg.r() > 128 {
                    egui::Color32::from_rgb(15, 118, 110)
                } else {
                    egui::Color32::from_rgb(45, 212, 191)
                }
            }
            AnnotationKind::RefMarker => {
                if pal.bg.r() > 128 {
                    egui::Color32::from_rgb(124, 58, 237)
                } else {
                    egui::Color32::from_rgb(196, 181, 253)
                }
            }
            AnnotationKind::Callout | AnnotationKind::Note => pal.text_primary,
            _ => {
                if pal.bg.r() > 128 {
                    egui::Color32::from_rgb(29, 78, 216)
                } else {
                    egui::Color32::from_rgb(96, 165, 250)
                }
            }
        };
        def.gamma_multiply(alpha)
    };
    let w = if is_sel { 2.0 } else { 1.3 };
    let to_sc = |pt: [f32; 2]| camera.world_to_screen(pt, rect);

    match ann.kind {
        AnnotationKind::DimLinear if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let p1 = ann.points[1];
            let horiz = (p1[0] - p0[0]).abs() >= (p1[1] - p0[1]).abs();
            let (d0, d1, dist) = if horiz {
                let y = if ann.offset >= 0.0 {
                    p0[1].max(p1[1]) + ann.offset
                } else {
                    p0[1].min(p1[1]) + ann.offset
                };
                ([p0[0], y], [p1[0], y], (p1[0] - p0[0]).abs())
            } else {
                let x = if ann.offset >= 0.0 {
                    p0[0].max(p1[0]) + ann.offset
                } else {
                    p0[0].min(p1[0]) + ann.offset
                };
                ([x, p0[1]], [x, p1[1]], (p1[1] - p0[1]).abs())
            };
            let lbl = if ann.text.is_empty() {
                format!("{dist:.2} m")
            } else {
                ann.text.clone()
            };
            draw_dim_seg_2d(painter, to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1), &lbl, base_col, w);
        }
        AnnotationKind::DimAligned if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let p1 = ann.points[1];
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let dist = dx.hypot(dy).max(1e-4);
            let nx = -dy / dist * ann.offset;
            let ny = dx / dist * ann.offset;
            let d0 = [p0[0] + nx, p0[1] + ny];
            let d1 = [p1[0] + nx, p1[1] + ny];
            let lbl = if ann.text.is_empty() {
                format!("{dist:.2} m")
            } else {
                ann.text.clone()
            };
            draw_dim_seg_2d(painter, to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1), &lbl, base_col, w);
        }
        AnnotationKind::DimChain if ann.points.len() >= 2 => {
            let first = ann.points[0];
            let last = *ann.points.last().unwrap();
            let horiz = (last[0] - first[0]).abs() >= (last[1] - first[1]).abs();
            let ref_c = if horiz {
                if ann.offset >= 0.0 {
                    ann.points.iter().map(|p| p[1]).fold(f32::NEG_INFINITY, f32::max) + ann.offset
                } else {
                    ann.points.iter().map(|p| p[1]).fold(f32::INFINITY, f32::min) + ann.offset
                }
            } else if ann.offset >= 0.0 {
                ann.points.iter().map(|p| p[0]).fold(f32::NEG_INFINITY, f32::max) + ann.offset
            } else {
                ann.points.iter().map(|p| p[0]).fold(f32::INFINITY, f32::min) + ann.offset
            };
            for seg in ann.points.windows(2) {
                let (p0, p1) = (seg[0], seg[1]);
                let (d0, d1, dist) = if horiz {
                    ([p0[0], ref_c], [p1[0], ref_c], (p1[0] - p0[0]).abs())
                } else {
                    ([ref_c, p0[1]], [ref_c, p1[1]], (p1[1] - p0[1]).abs())
                };
                draw_dim_seg_2d(
                    painter,
                    to_sc(p0),
                    to_sc(p1),
                    to_sc(d0),
                    to_sc(d1),
                    &format!("{dist:.2} m"),
                    base_col,
                    w,
                );
            }
        }
        AnnotationKind::DimBaseline if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let last = *ann.points.last().unwrap();
            let horiz = (last[0] - p0[0]).abs() >= (last[1] - p0[1]).abs();
            let sign = if ann.offset >= 0.0 { 1.0 } else { -1.0 };
            let step = ann.offset.abs().max(0.45);
            for (idx, &pi) in ann.points.iter().enumerate().skip(1) {
                let off = sign * (ann.offset.abs() + (idx as f32 - 1.0) * step * 0.75);
                let (d0, d1, dist) = if horiz {
                    let y = p0[1] + off;
                    ([p0[0], y], [pi[0], y], (pi[0] - p0[0]).abs())
                } else {
                    let x = p0[0] + off;
                    ([x, p0[1]], [x, pi[1]], (pi[1] - p0[1]).abs())
                };
                draw_dim_seg_2d(
                    painter,
                    to_sc(p0),
                    to_sc(pi),
                    to_sc(d0),
                    to_sc(d1),
                    &format!("{dist:.2} m"),
                    base_col,
                    w,
                );
            }
        }
        AnnotationKind::DimAngular if ann.points.len() == 1 => {
            let vs = to_sc(ann.points[0]);
            let st = egui::Stroke::new(w, base_col);
            painter.circle_filled(vs, 3.0, base_col);
            painter.circle_stroke(vs, 6.5, st);
            painter.text(
                vs + egui::vec2(8.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                "Vertex",
                egui::FontId::monospace(9.5),
                base_col,
            );
        }
        AnnotationKind::DimAngular if ann.points.len() == 2 => {
            let v = ann.points[0];
            let r1 = ann.points[1];
            let vs = to_sc(v);
            let r1s = to_sc(r1);
            let st = egui::Stroke::new(w, base_col);
            painter.circle_filled(vs, 3.0, base_col);
            painter.line_segment([vs, r1s], st);
            let ang = (r1[1] - v[1]).atan2(r1[0] - v[0]).to_degrees();
            painter.text(
                r1s + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                format!("Ray 1 ({ang:.1}°)"),
                egui::FontId::monospace(9.5),
                base_col,
            );
        }
        AnnotationKind::DimAngular if ann.points.len() >= 3 => {
            let v = ann.points[0];
            let r1 = ann.points[1];
            let r2 = ann.points[2];
            let a1 = (r1[1] - v[1]).atan2(r1[0] - v[0]);
            let a2 = (r2[1] - v[1]).atan2(r2[0] - v[0]);
            let mut sweep = a2 - a1;
            while sweep <= -std::f32::consts::PI {
                sweep += std::f32::consts::TAU;
            }
            while sweep > std::f32::consts::PI {
                sweep -= std::f32::consts::TAU;
            }
            let r = ann.offset.abs().max(0.4);
            let d1 = (r1[0] - v[0]).hypot(r1[1] - v[1]).max(r * 1.15);
            let d2 = (r2[0] - v[0]).hypot(r2[1] - v[1]).max(r * 1.15);
            let vs = to_sc(v);
            let st = egui::Stroke::new(w, base_col);
            let ext = egui::Stroke::new((w * 0.7).max(0.8), base_col.gamma_multiply(0.75));
            painter.circle_filled(vs, 2.5, base_col);
            painter.line_segment(
                [vs, to_sc([v[0] + a1.cos() * d1, v[1] + a1.sin() * d1])],
                ext,
            );
            painter.line_segment(
                [vs, to_sc([v[0] + a2.cos() * d2, v[1] + a2.sin() * d2])],
                ext,
            );
            let arc_pts: Vec<egui::Pos2> = (0..=20)
                .map(|i| {
                    let a = a1 + sweep * (i as f32 / 20.0);
                    to_sc([v[0] + a.cos() * r, v[1] + a.sin() * r])
                })
                .collect();
            painter.add(egui::Shape::line(arc_pts, st));
            let mid_a = a1 + sweep * 0.5;
            let lp = to_sc([v[0] + mid_a.cos() * (r * 1.28), v[1] + mid_a.sin() * (r * 1.28)]);
            let lbl = if ann.text.is_empty() {
                format!("{:.1}°", sweep.abs().to_degrees())
            } else {
                ann.text.clone()
            };
            painter.text(lp, egui::Align2::CENTER_CENTER, lbl, egui::FontId::monospace(10.0), base_col);
        }
        AnnotationKind::DimRadial if ann.points.len() >= 2 => {
            let c = ann.points[0];
            let rim = ann.points[1];
            let radius = (rim[0] - c[0]).hypot(rim[1] - c[1]);
            let cs = to_sc(c);
            let rs = to_sc(rim);
            let st = egui::Stroke::new(w, base_col);
            painter.circle_filled(cs, 2.5, base_col);
            if ann.diameter {
                let opp = to_sc([2.0 * c[0] - rim[0], 2.0 * c[1] - rim[1]]);
                painter.line_segment([opp, rs], st);
            } else {
                painter.line_segment([cs, rs], st);
            }
            let lbl = if ann.text.is_empty() {
                if ann.diameter {
                    format!("Ø {:.2} m", radius * 2.0)
                } else {
                    format!("R {:.2} m", radius)
                }
            } else {
                ann.text.clone()
            };
            painter.text(
                rs + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                lbl,
                egui::FontId::monospace(10.0),
                base_col,
            );
        }
        AnnotationKind::DimElevation if !ann.points.is_empty() => {
            let p = ann.points[0];
            let ps = to_sc(p);
            let r = 8.0;
            let st = egui::Stroke::new(w, base_col);
            painter.circle_stroke(ps, r, st);
            painter.line_segment([ps + egui::vec2(-r * 1.4, 0.0), ps + egui::vec2(r * 3.0, 0.0)], st);
            painter.line_segment([ps + egui::vec2(0.0, -r * 1.4), ps + egui::vec2(0.0, r * 1.4)], st);
            // Filled opposite quadrants for classic architectural elevation benchmark
            painter.rect_filled(
                egui::Rect::from_min_max(ps + egui::vec2(-r * 0.65, -r * 0.65), ps),
                0.0,
                base_col,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(ps, ps + egui::vec2(r * 0.65, r * 0.65)),
                0.0,
                base_col,
            );
            let z_val = if proj == PlanProjection::Top {
                ann.elevation_z.unwrap_or(0.0)
            } else {
                p[1]
            };
            let lbl = if ann.text.is_empty() {
                if z_val.abs() < 0.005 {
                    "±0.00 m".to_string()
                } else {
                    format!("{z_val:+.2} m")
                }
            } else {
                ann.text.clone()
            };
            let galley =
                painter.layout_no_wrap(lbl, egui::FontId::monospace(10.0), base_col);
            let box_rect = egui::Rect::from_min_size(
                ps + egui::vec2(r * 1.3, -galley.size().y - 4.0),
                galley.size() + egui::vec2(6.0, 3.0),
            );
            painter.rect_filled(box_rect, 2.5, pal.badge_bg.gamma_multiply(0.88));
            painter.galley(box_rect.min + egui::vec2(3.0, 1.5), galley, base_col);
        }
        AnnotationKind::CenterLine | AnnotationKind::PlasterLine if ann.points.len() >= 2 => {
            let p0 = to_sc(ann.points[0]);
            let p1 = to_sc(ann.points[1]);
            let st = egui::Stroke::new(w, base_col);
            let dash = if ann.kind == AnnotationKind::CenterLine { 14.0 } else { 10.0 };
            draw_dashed_line(painter, p0, p1, st, dash, 5.0);
            let tag = if !ann.text.is_empty() {
                ann.text.as_str()
            } else if ann.kind == AnnotationKind::CenterLine {
                "CL"
            } else {
                "PL"
            };
            for end in [p0, p1] {
                painter.circle_filled(end, 10.0, pal.bg);
                painter.circle_stroke(end, 10.0, st);
                painter.text(end, egui::Align2::CENTER_CENTER, tag, egui::FontId::proportional(9.5), base_col);
            }
        }
        AnnotationKind::RefMarker if ann.points.len() >= 2 => {
            let p0 = to_sc(ann.points[0]);
            let p1 = to_sc(ann.points[1]);
            let st = egui::Stroke::new(w, base_col);
            painter.line_segment([p0, p1], st);
            let d = p1 - p0;
            if d.length() > 8.0 {
                let u = d.normalized();
                let n = egui::vec2(-u.y, u.x);
                let tip = p1;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, tip - u * 9.0 + n * 4.5, tip - u * 9.0 - n * 4.5],
                    base_col,
                    egui::Stroke::NONE,
                ));
            }
            painter.circle_filled(p0, 11.0, pal.bg);
            painter.circle_stroke(p0, 11.0, st);
            let tag = if ann.text.is_empty() { "A-A" } else { ann.text.as_str() };
            painter.text(p0, egui::Align2::CENTER_CENTER, tag, egui::FontId::proportional(9.5), base_col);
        }
        AnnotationKind::Callout if ann.points.len() >= 2 => {
            let p0 = to_sc(ann.points[0]);
            let p1 = to_sc(ann.points[1]);
            let st = egui::Stroke::new(w, base_col);
            painter.line_segment([p0, p1], st);
            let d = p0 - p1;
            if d.length() > 6.0 {
                let u = d.normalized();
                let n = egui::vec2(-u.y, u.x);
                painter.add(egui::Shape::convex_polygon(
                    vec![p0, p0 - u * 8.0 + n * 3.5, p0 - u * 8.0 - n * 3.5],
                    base_col,
                    egui::Stroke::NONE,
                ));
            }
            let lbl = if ann.text.is_empty() { "Note" } else { ann.text.as_str() };
            let galley = painter.layout_no_wrap(lbl.to_string(), egui::FontId::proportional(11.0), base_col);
            let box_rect = egui::Rect::from_min_size(
                p1 + egui::vec2(2.0, -galley.size().y * 0.5 - 3.0),
                galley.size() + egui::vec2(8.0, 6.0),
            );
            painter.rect_filled(box_rect, 3.0, pal.badge_bg.gamma_multiply(0.92));
            painter.rect_stroke(box_rect, 3.0, st, egui::StrokeKind::Inside);
            painter.galley(box_rect.min + egui::vec2(4.0, 3.0), galley, base_col);
        }
        AnnotationKind::Note if !ann.points.is_empty() => {
            let p0 = to_sc(ann.points[0]);
            let lbl = if ann.text.is_empty() { "Note" } else { ann.text.as_str() };
            let galley = painter.layout_no_wrap(
                lbl.to_string(),
                egui::FontId::proportional(11.5),
                base_col,
            );
            let box_rect = egui::Rect::from_min_size(
                p0 + egui::vec2(-3.0, -galley.size().y * 0.5 - 2.0),
                galley.size() + egui::vec2(6.0, 4.0),
            );
            painter.rect_filled(box_rect, 2.5, pal.badge_bg.gamma_multiply(0.86));
            painter.galley(box_rect.min + egui::vec2(3.0, 2.0), galley, base_col);
        }
        _ => {}
    }

    if is_sel {
        for &pt in &ann.points {
            let sp = to_sc(pt);
            let hr = egui::Rect::from_center_size(sp, egui::vec2(7.0, 7.0));
            painter.rect_filled(hr, 1.0, pal.bg);
            painter.rect_stroke(
                hr,
                1.0,
                egui::Stroke::new(1.5, pal.selected_stroke),
                egui::StrokeKind::Middle,
            );
        }
    }
}

fn pick_focus_point_at(
    cursor: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    focus_points: &[viz_core::FocusPoint],
    proj: PlanProjection,
    max_px: f32,
) -> Option<usize> {
    let mut best: Option<(usize, f32)> = None;
    for (idx, fp) in focus_points.iter().enumerate() {
        let sp = camera.world_to_screen(proj.project(fp.pos()), rect);
        let d = (sp - cursor).length();
        if d <= max_px && best.is_none_or(|(_, bd)| d < bd) {
            best = Some((idx, d));
        }
    }
    best.map(|(idx, _)| idx)
}

fn pick_drapery_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    draperies: &[viz_core::Drapery],
    proj: PlanProjection,
) -> Option<(usize, PipeDragHandle)> {
    for (idx, d) in draperies.iter().enumerate() {
        match proj {
            PlanProjection::Top => {
                let p0 = camera.world_to_screen([d.x1, d.y1], rect);
                let p1 = camera.world_to_screen([d.x2, d.y2], rect);
                if p0.distance(p1) < 4.0 {
                    if pos.distance(p0) <= 14.0 {
                        return Some((idx, PipeDragHandle::Body));
                    }
                    continue;
                }
                if pos.distance(p0) <= 12.0 {
                    return Some((idx, PipeDragHandle::LeftEnd));
                }
                if pos.distance(p1) <= 12.0 {
                    return Some((idx, PipeDragHandle::RightEnd));
                }
                if dist_point_to_segment(pos, p0, p1) <= 12.0 {
                    return Some((idx, PipeDragHandle::Body));
                }
            }
            PlanProjection::Front | PlanProjection::Side => {
                let z_bot = d.z_bottom();
                let z_top = d.z_top;
                let a = camera.world_to_screen(proj.project([d.x1, d.y1, z_bot]), rect);
                let b = camera.world_to_screen(proj.project([d.x2, d.y2, z_top]), rect);
                let r = egui::Rect::from_two_pos(a, b).expand(6.0);
                if r.contains(pos) {
                    return Some((idx, PipeDragHandle::Body));
                }
            }
        }
    }
    None
}

/// Snap a 2D Top-view point `[x, y]` onto the nearest explicit lighting pipe within `tol_m`.
/// Returns `(pipe_idx, snapped_xy, z_at_t)`.
pub fn snap_to_explicit_pipe(
    pt: [f32; 2],
    pipes: &[viz_core::LightingPipe],
    tol_m: f32,
) -> Option<(usize, [f32; 2], f32)> {
    let mut best: Option<(usize, [f32; 2], f32, f32)> = None;
    for (idx, pipe) in pipes.iter().enumerate() {
        let (closest, z, dist, _) = pipe.project_point_2d(pt);
        if dist <= tol_m && best.is_none_or(|b| dist < b.3) {
            best = Some((idx, closest, z, dist));
        }
    }
    best.map(|(idx, xy, z, _)| (idx, xy, z))
}

/// Evenly distribute `count` 3D positions from `start` to `end` (inclusive).
pub fn distribute_line_positions(start: [f32; 3], end: [f32; 3], count: usize) -> Vec<[f32; 3]> {
    if count == 0 {
        return Vec::new();
    }
    if count == 1 {
        return vec![start];
    }
    let denom = (count - 1) as f32;
    (0..count)
        .map(|i| {
            let t = i as f32 / denom;
            [
                start[0] + (end[0] - start[0]) * t,
                start[1] + (end[1] - start[1]) * t,
                start[2] + (end[2] - start[2]) * t,
            ]
        })
        .collect()
}

/// Snap a 2D Top-view point `[x, y]` onto the nearest detected lighting pipe within `tol_m`.
/// Returns `(pipe_idx, pipe_y, pipe_z)` when within tolerance and within the pipe's X span (+0.8 m margin).
pub fn snap_to_detected_pipe(
    pt: [f32; 2],
    pipes: &[DetectedPipe],
    tol_m: f32,
) -> Option<(usize, f32, f32)> {
    let mut best: Option<(usize, f32, f32, f32)> = None;
    for (idx, pipe) in pipes.iter().enumerate() {
        if pt[0] < pipe.x_min - 0.8 || pt[0] > pipe.x_max + 0.8 {
            continue;
        }
        let dy = (pt[1] - pipe.y).abs();
        if dy <= tol_m && best.is_none_or(|b| dy < b.3) {
            best = Some((idx, pipe.y, pipe.z, dy));
        }
    }
    best.map(|(idx, y, z, _)| (idx, y, z))
}

/// Compute focus targets for one or more selected fixtures according to `FocusMode`.
///
/// - `Point`: all fixtures converge on `target_a`.
/// - `Parallel`: preserves each fixture's XY offset from the group centroid while aiming at `target_a`.
/// - `Spread`: sorts selected fixtures along the `target_a -> target_b` direction (to prevent beam
///   crossing) and distributes their focus points evenly from `target_a` to `target_b`.
pub fn compute_multi_focus_targets(
    selected: &[(String, [f32; 3])],
    mode: FocusMode,
    target_a: [f32; 3],
    target_b: Option<[f32; 3]>,
) -> Vec<(String, [f32; 3])> {
    if selected.is_empty() {
        return Vec::new();
    }
    match mode {
        FocusMode::Point => selected.iter().map(|(id, _)| (id.clone(), target_a)).collect(),
        FocusMode::Parallel => {
            let n = selected.len() as f32;
            let cx = selected.iter().map(|(_, p)| p[0]).sum::<f32>() / n;
            let cy = selected.iter().map(|(_, p)| p[1]).sum::<f32>() / n;
            let dx = target_a[0] - cx;
            let dy = target_a[1] - cy;
            selected
                .iter()
                .map(|(id, p)| (id.clone(), [p[0] + dx, p[1] + dy, target_a[2]]))
                .collect()
        }
        FocusMode::Spread => {
            let end = target_b.unwrap_or(target_a);
            let vx = end[0] - target_a[0];
            let vy = end[1] - target_a[1];
            let (dir_x, dir_y) = if vx.hypot(vy) > 1e-3 {
                (vx, vy)
            } else {
                (1.0, 0.0)
            };
            let mut ordered: Vec<(String, [f32; 3])> = selected.to_vec();
            ordered.sort_by(|(_, a), (_, b)| {
                let pa = a[0] * dir_x + a[1] * dir_y;
                let pb = b[0] * dir_x + b[1] * dir_y;
                pa.total_cmp(&pb)
            });
            let pts = distribute_line_positions(target_a, end, ordered.len());
            ordered
                .into_iter()
                .zip(pts)
                .map(|((id, _), tgt)| (id, tgt))
                .collect()
        }
    }
}

/// Aggregated row in the Instrument Summary legend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentSummaryRow {
    pub shape: FixtureShape,
    pub name: String,
    pub footprint: Option<u16>,
    pub gdtf: Option<String>,
    pub count: usize,
}

/// Group patch fixtures into an Instrument Summary table sorted by name.
pub fn build_instrument_summary(fixtures: &[Fixture]) -> Vec<InstrumentSummaryRow> {
    struct Acc {
        shape: FixtureShape,
        footprint: Option<u16>,
        gdtf: Option<String>,
        count: usize,
    }
    let mut grouped: BTreeMap<(String, u16), Acc> = BTreeMap::new();
    for f in fixtures {
        let label = if !f.name.trim().is_empty() {
            f.name.trim().to_string()
        } else {
            format!("{:?}", f.fixture_type)
        };
        let fp_key = f.footprint.unwrap_or(0);
        let entry = grouped.entry((label, fp_key)).or_insert(Acc {
            shape: f.shape(),
            footprint: f.footprint,
            gdtf: f.gdtf.clone(),
            count: 0,
        });
        if entry.gdtf.is_none() && f.gdtf.is_some() {
            entry.gdtf = f.gdtf.clone();
        }
        entry.count += 1;
    }
    grouped
        .into_iter()
        .map(|((name, _), acc)| InstrumentSummaryRow {
            shape: acc.shape,
            name,
            footprint: acc.footprint,
            gdtf: acc.gdtf,
            count: acc.count,
        })
        .collect()
}

struct PlanPalette {
    bg: egui::Color32,
    stage_fill: egui::Color32,
    stage_border: egui::Color32,
    grid_minor: egui::Color32,
    axis_x: egui::Color32,
    axis_y: egui::Color32,
    scenery: egui::Color32,
    symbol_fill: egui::Color32,
    symbol_stroke: egui::Color32,
    selected_stroke: egui::Color32,
    text_primary: egui::Color32,
    text_muted: egui::Color32,
    badge_bg: egui::Color32,
    focus_line: egui::Color32,
    pipe: egui::Color32,
    guide: egui::Color32,
    ruler: egui::Color32,
}

impl PlanPalette {
    fn for_theme(paper: bool) -> Self {
        if paper {
            Self {
                bg: egui::Color32::from_rgb(244, 244, 240),
                stage_fill: egui::Color32::from_rgb(252, 252, 250),
                stage_border: egui::Color32::from_rgb(60, 62, 68),
                grid_minor: egui::Color32::from_rgb(220, 222, 226),
                axis_x: egui::Color32::from_rgb(190, 65, 65),
                axis_y: egui::Color32::from_rgb(55, 145, 75),
                scenery: egui::Color32::from_rgb(145, 148, 156),
                symbol_fill: egui::Color32::from_rgb(232, 235, 240),
                symbol_stroke: egui::Color32::from_rgb(28, 30, 36),
                selected_stroke: egui::Color32::from_rgb(20, 110, 220),
                text_primary: egui::Color32::from_rgb(22, 24, 30),
                text_muted: egui::Color32::from_rgb(90, 95, 105),
                badge_bg: egui::Color32::from_rgb(255, 255, 255),
                focus_line: egui::Color32::from_rgb(200, 120, 20),
                pipe: egui::Color32::from_rgb(80, 86, 98),
                guide: egui::Color32::from_rgb(20, 145, 195),
                ruler: egui::Color32::from_rgb(195, 50, 95),
            }
        } else {
            Self {
                bg: egui::Color32::from_rgb(24, 26, 32),
                stage_fill: egui::Color32::from_rgb(32, 35, 43),
                stage_border: egui::Color32::from_rgb(130, 136, 150),
                grid_minor: egui::Color32::from_rgb(48, 52, 62),
                axis_x: egui::Color32::from_rgb(180, 72, 72),
                axis_y: egui::Color32::from_rgb(70, 165, 92),
                scenery: egui::Color32::from_rgb(95, 104, 120),
                symbol_fill: egui::Color32::from_rgb(56, 62, 74),
                symbol_stroke: egui::Color32::from_rgb(220, 224, 232),
                selected_stroke: egui::Color32::from_rgb(90, 180, 255),
                text_primary: egui::Color32::from_rgb(232, 235, 242),
                text_muted: egui::Color32::from_rgb(155, 162, 176),
                badge_bg: egui::Color32::from_rgb(30, 33, 40),
                focus_line: egui::Color32::from_rgb(245, 190, 75),
                pipe: egui::Color32::from_rgb(125, 134, 152),
                guide: egui::Color32::from_rgb(75, 210, 255),
                ruler: egui::Color32::from_rgb(255, 105, 155),
            }
        }
    }
}

/// Compute 2D orientation angle in radians (world-aligned: `+local Y` = front/up,
/// positive angle = counter-clockwise, matching 3D `mat4_rot_z`).
/// Moving heads always reflect their physical base mounting (`orientation.yaw`),
/// never their `focus_point`, so the plot matches real-world truss orientation.
fn fixture_plan_angle(f: &Fixture, proj: PlanProjection) -> f32 {
    if f.fixture_type == viz_core::FixtureType::MovingHead || f.is_atmospheric() {
        return match proj {
            PlanProjection::Top => f.orientation.yaw.to_radians(),
            PlanProjection::Front | PlanProjection::Side => {
                if f.orientation.roll.abs() > 90.0 {
                    std::f32::consts::PI
                } else {
                    0.0
                }
            }
        };
    }
    let p = proj.project([f.position.x, f.position.y, f.position.z]);
    let t = proj.project([f.focus_point.x, f.focus_point.y, f.focus_point.z]);
    let du = t[0] - p[0];
    let dv = t[1] - p[1];
    if du * du + dv * dv > 0.01 {
        dv.atan2(du) - std::f32::consts::FRAC_PI_2
    } else if proj == PlanProjection::Top {
        f.orientation.yaw.to_radians()
    } else {
        0.0
    }
}

/// Transform a world-aligned local 2D point (`+X` right, `+Y` up/front) rotated
/// counter-clockwise by `angle` (matching 3D `mat4_rot_z`) into screen coordinates.
fn rot_pt(center: egui::Pos2, local: [f32; 2], angle: f32, scale: f32) -> egui::Pos2 {
    let (s, c) = angle.sin_cos();
    let wx = local[0] * c - local[1] * s;
    let wy = local[0] * s + local[1] * c;
    egui::pos2(center.x + wx * scale, center.y - wy * scale)
}

/// Unit vectors `(front, back, right_side)` in screen space (Y-down) for a fixture
/// oriented by `angle` radians (`+Y` local = front/lens, `-Y` local = back/rear).
fn fixture_label_axes(angle: f32) -> (egui::Vec2, egui::Vec2, egui::Vec2) {
    let (s, c) = angle.sin_cos();
    let fwd = egui::vec2(-s, -c);
    let back = egui::vec2(s, c);
    let side = egui::vec2(c, -s);
    (fwd, back, side)
}

/// Place a horizontal label of `size` outside `clearance + pad` along unit `dir`
/// using exact box support distance so it never overlaps the fixture at any angle.
fn oriented_label_center(
    pos: egui::Pos2,
    dir: egui::Vec2,
    clearance: f32,
    pad: f32,
    size: egui::Vec2,
) -> egui::Pos2 {
    let dist = clearance + pad + dir.x.abs() * (size.x * 0.5) + dir.y.abs() * (size.y * 0.5);
    pos + dir * dist
}

/// Draw a normalized USITT/DIN 2D fixture symbol centered at `center`, oriented by `angle`.
#[allow(clippy::too_many_arguments)]
fn draw_fixture_symbol(
    painter: &egui::Painter,
    shape: FixtureShape,
    center: egui::Pos2,
    angle: f32,
    size: f32,
    scale_xy: (f32, f32),
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let (body_s, barrel_s) = scale_xy;
    let thin = egui::Stroke::new((stroke.width * 0.65).max(0.7), stroke.color);
    let bold = egui::Stroke::new(stroke.width + 0.8, stroke.color);
    match shape {
        FixtureShape::Par64 => {
            draw_par64_symbol(painter, center, angle, size, beam_ratio, beam_rot_deg, fill, stroke);
        }
        FixtureShape::Pinspot => {
            // Compact F1 (PAR 36 Pinspot): small rounded can (~0.62× PAR 64) + rear 6V transformer block
            let s = size * 0.64;
            let hw = 0.50f32;
            let rear_cy = -0.22f32;
            let front_y = 0.72f32;
            let mut body = Vec::with_capacity(11);
            body.push(rot_pt(center, [-hw, front_y], angle, s));
            for i in 0..=8 {
                let theta = std::f32::consts::PI + (i as f32 / 8.0) * std::f32::consts::PI;
                body.push(rot_pt(
                    center,
                    [theta.cos() * hw, rear_cy + theta.sin() * hw],
                    angle,
                    s,
                ));
            }
            body.push(rot_pt(center, [hw, front_y], angle, s));
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Rear 6V transformer box
            let tx = vec![
                rot_pt(center, [-0.42, -0.96], angle, s),
                rot_pt(center, [0.42, -0.96], angle, s),
                rot_pt(center, [0.42, -0.58], angle, s),
                rot_pt(center, [-0.42, -0.58], angle, s),
            ];
            painter.add(egui::Shape::convex_polygon(tx, fill, thin));
            // Front lens collar
            let f0 = rot_pt(center, [-0.58, front_y], angle, s);
            let f1 = rot_pt(center, [0.58, front_y], angle, s);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Pc => {
            // USITT/DIN PC (scaled by wattage: 500W / 1kW / 2kW)
            let s = size * body_s;
            let body = vec![
                rot_pt(center, [-0.58, -0.78], angle, s),
                rot_pt(center, [0.58, -0.78], angle, s),
                rot_pt(center, [0.66, 0.56], angle, s),
                rot_pt(center, [-0.66, 0.56], angle, s),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            let steps = 8usize;
            let mut prev = rot_pt(center, [-0.54, 0.56], angle, s);
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                let lx = -0.54 + 1.08 * t;
                let ly = 0.56 + (t * std::f32::consts::PI).sin() * 0.24;
                let cur = rot_pt(center, [lx, ly], angle, s);
                painter.line_segment([prev, cur], stroke);
                prev = cur;
            }
            let f0 = rot_pt(center, [-0.76, 0.82], angle, s);
            let f1 = rot_pt(center, [0.76, 0.82], angle, s);
            painter.line_segment([f0, f1], bold);
            let c0 = rot_pt(center, [-0.54, 0.56], angle, s);
            let c1 = rot_pt(center, [0.54, 0.56], angle, s);
            painter.line_segment([c0, c1], thin);
        }
        FixtureShape::Fresnel => {
            // USITT/DIN Fresnel (scaled by wattage: 1kW / 5kW)
            let s = size * body_s;
            let body = vec![
                rot_pt(center, [-0.66, -0.72], angle, s),
                rot_pt(center, [0.66, -0.72], angle, s),
                rot_pt(center, [0.66, 0.62], angle, s),
                rot_pt(center, [-0.66, 0.62], angle, s),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            let rings: &[(f32, f32)] = if body_s > 1.25 {
                &[(0.02, 0.54), (0.20, 0.46), (0.38, 0.36), (0.54, 0.22)]
            } else {
                &[(0.14, 0.50), (0.34, 0.40), (0.52, 0.26)]
            };
            for &(y_off, half_w) in rings {
                let p0 = rot_pt(center, [-half_w, y_off], angle, s);
                let p1 = rot_pt(center, [half_w, y_off], angle, s);
                painter.line_segment([p0, p1], thin);
            }
            let f0 = rot_pt(center, [-0.80, 0.78], angle, s);
            let f1 = rot_pt(center, [0.80, 0.78], angle, s);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Profile => {
            // USITT/DIN Profile / Découpe (613SX/614SX 1kW vs 713SX/714SX 2kW; short vs long barrel)
            let bs = size * body_s;
            let barrel_tip = 0.14 + 0.88 * barrel_s;
            let rear = vec![
                rot_pt(center, [-0.42, -1.05], angle, bs),
                rot_pt(center, [0.42, -1.05], angle, bs),
                rot_pt(center, [0.56, -0.18], angle, bs),
                rot_pt(center, [-0.56, -0.18], angle, bs),
            ];
            painter.add(egui::Shape::convex_polygon(rear, fill, stroke));
            let gate = vec![
                rot_pt(center, [-0.58, -0.18], angle, bs),
                rot_pt(center, [0.58, -0.18], angle, bs),
                rot_pt(center, [0.58, 0.14], angle, bs),
                rot_pt(center, [-0.58, 0.14], angle, bs),
            ];
            painter.add(egui::Shape::convex_polygon(gate, fill, stroke));
            let sl0 = rot_pt(center, [-0.84, -0.02], angle, bs);
            let sl1 = rot_pt(center, [-0.58, -0.02], angle, bs);
            let sr0 = rot_pt(center, [0.58, -0.02], angle, bs);
            let sr1 = rot_pt(center, [0.84, -0.02], angle, bs);
            painter.line_segment([sl0, sl1], stroke);
            painter.line_segment([sr0, sr1], stroke);
            let barrel = vec![
                rot_pt(center, [-0.38, 0.14], angle, bs),
                rot_pt(center, [0.38, 0.14], angle, bs),
                rot_pt(center, [0.34, barrel_tip], angle, bs),
                rot_pt(center, [-0.34, barrel_tip], angle, bs),
            ];
            painter.add(egui::Shape::convex_polygon(barrel, fill, stroke));
            let g0 = rot_pt(center, [-0.54, barrel_tip + 0.06], angle, bs);
            let g1 = rot_pt(center, [0.54, barrel_tip + 0.06], angle, bs);
            painter.line_segment([g0, g1], bold);
        }
        FixtureShape::Cyc => {
            // Pro asymmetric Cycliode (ADB ACP 1001 style): wide trough + curved parabolic rear + asymmetric reflector ribs
            let steps = 8usize;
            let mut body = Vec::with_capacity(steps + 3);
            body.push(rot_pt(center, [-1.05, 0.48], angle, size));
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let lx = -1.05 + 2.10 * t;
                let ly = -0.34 - (t * std::f32::consts::PI).sin() * 0.28;
                body.push(rot_pt(center, [lx, ly], angle, size));
            }
            body.push(rot_pt(center, [1.05, 0.48], angle, size));
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Asymmetric internal reflector lines
            for y_off in [-0.14f32, 0.08, 0.28] {
                let p0 = rot_pt(center, [-0.88, y_off], angle, size);
                let p1 = rot_pt(center, [0.88, y_off], angle, size);
                painter.line_segment([p0, p1], thin);
            }
            // Bold front aperture / gel frame
            let f0 = rot_pt(center, [-1.12, 0.54], angle, size);
            let f1 = rot_pt(center, [1.12, 0.54], angle, size);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Fogger => {
            // Pro Smoke / Fog machine: rectangular chassis + rear fluid tank + front nozzle + 3 wavy plumes
            let body = vec![
                rot_pt(center, [-0.62, -0.92], angle, size),
                rot_pt(center, [0.62, -0.92], angle, size),
                rot_pt(center, [0.62, 0.58], angle, size),
                rot_pt(center, [-0.62, 0.58], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Rear fluid tank compartment
            let tank = vec![
                rot_pt(center, [-0.46, -0.82], angle, size),
                rot_pt(center, [0.46, -0.82], angle, size),
                rot_pt(center, [0.46, -0.28], angle, size),
                rot_pt(center, [-0.46, -0.28], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(tank, fill, thin));
            // Front tapered nozzle
            let nozzle = vec![
                rot_pt(center, [-0.24, 0.58], angle, size),
                rot_pt(center, [0.24, 0.58], angle, size),
                rot_pt(center, [0.14, 0.86], angle, size),
                rot_pt(center, [-0.14, 0.86], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(nozzle, fill, stroke));
            // 3 wavy smoke plumes ahead of nozzle
            for dx in [-0.30f32, 0.0, 0.30] {
                let p0 = rot_pt(center, [dx * 0.5, 0.94], angle, size);
                let p1 = rot_pt(center, [dx + 0.08, 1.12], angle, size);
                let p2 = rot_pt(center, [dx - 0.06, 1.30], angle, size);
                painter.line_segment([p0, p1], thin);
                painter.line_segment([p1, p2], thin);
            }
        }
        FixtureShape::Hazer => {
            // Pro Tour Hazer flight-case: compact square case + angled front vent louver + fine mist lines
            let body = vec![
                rot_pt(center, [-0.76, -0.76], angle, size),
                rot_pt(center, [0.76, -0.76], angle, size),
                rot_pt(center, [0.76, 0.64], angle, size),
                rot_pt(center, [-0.76, 0.64], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Inner flight-case rim / fan grille
            let grille = vec![
                rot_pt(center, [-0.52, -0.10], angle, size),
                rot_pt(center, [0.52, -0.10], angle, size),
                rot_pt(center, [0.52, 0.48], angle, size),
                rot_pt(center, [-0.52, 0.48], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(grille, fill, thin));
            // Angled front air deflector
            let d0 = rot_pt(center, [-0.64, 0.64], angle, size);
            let d1 = rot_pt(center, [0.64, 0.64], angle, size);
            painter.line_segment([d0, d1], bold);
            // 3 parallel fine mist dashes ahead of deflector
            for y_off in [0.84f32, 1.02, 1.20] {
                let w = 0.38 + (y_off - 0.84) * 0.55;
                let m0 = rot_pt(center, [-w, y_off], angle, size);
                let m1 = rot_pt(center, [w, y_off], angle, size);
                painter.line_segment([m0, m1], thin);
            }
        }
        FixtureShape::Blinder4 => {
            // Pro 4-Lite Blinder: wide flat housing divided into 4 PAR-36 cells + thick front face
            let body = vec![
                rot_pt(center, [-1.05, -0.46], angle, size),
                rot_pt(center, [1.05, -0.46], angle, size),
                rot_pt(center, [1.05, 0.46], angle, size),
                rot_pt(center, [-1.05, 0.46], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // 3 vertical cell dividers (4 cells across) + center horizontal seam
            for x in [-0.525f32, 0.0, 0.525] {
                let p0 = rot_pt(center, [x, -0.46], angle, size);
                let p1 = rot_pt(center, [x, 0.46], angle, size);
                painter.line_segment([p0, p1], thin);
            }
            let h0 = rot_pt(center, [-1.05, 0.0], angle, size);
            let h1 = rot_pt(center, [1.05, 0.0], angle, size);
            painter.line_segment([h0, h1], thin);
            let f0 = rot_pt(center, [-1.05, 0.46], angle, size);
            let f1 = rot_pt(center, [1.05, 0.46], angle, size);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::LedBar => {
            // Pro 1m Linear LED Bar: slim elongated batten + 6 circular LED emitter dots + end brackets
            let body = vec![
                rot_pt(center, [-1.55, -0.26], angle, size),
                rot_pt(center, [1.55, -0.26], angle, size),
                rot_pt(center, [1.55, 0.26], angle, size),
                rot_pt(center, [-1.55, 0.26], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            let cell_r = (size * 0.14).max(1.2);
            for i in 0..6 {
                let lx = -1.25 + (i as f32) * 0.50;
                let c = rot_pt(center, [lx, 0.02], angle, size);
                painter.circle_stroke(c, cell_r, thin);
            }
            // Front lens edge
            let f0 = rot_pt(center, [-1.55, 0.26], angle, size);
            let f1 = rot_pt(center, [1.55, 0.26], angle, size);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Strobe => {
            // Pro Strobe: wide rectangular chassis + thick front + centered 3-segment lightning bolt
            let pts = vec![
                rot_pt(center, [-1.05, -0.48], angle, size),
                rot_pt(center, [1.05, -0.48], angle, size),
                rot_pt(center, [1.05, 0.48], angle, size),
                rot_pt(center, [-1.05, 0.48], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let f0 = rot_pt(center, [-1.05, 0.48], angle, size);
            let f1 = rot_pt(center, [1.05, 0.48], angle, size);
            painter.line_segment([f0, f1], bold);
            // Lightning bolt zigzag inside housing
            let z0 = rot_pt(center, [-0.18, -0.32], angle, size);
            let z1 = rot_pt(center, [0.16, -0.02], angle, size);
            let z2 = rot_pt(center, [-0.12, 0.04], angle, size);
            let z3 = rot_pt(center, [0.22, 0.34], angle, size);
            painter.line_segment([z0, z1], stroke);
            painter.line_segment([z1, z2], stroke);
            painter.line_segment([z2, z3], stroke);
        }
        FixtureShape::MovingHead => {
            let b = 0.85;
            let base_pts = vec![
                rot_pt(center, [-b, -b], angle, size),
                rot_pt(center, [b, -b], angle, size),
                rot_pt(center, [b, b], angle, size),
                rot_pt(center, [-b, b], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(base_pts, fill, stroke));
            // Rear LCD / DMX connector bar at -local Y (rigging alignment reference)
            let lcd_pts = vec![
                rot_pt(center, [-0.40, -b], angle, size),
                rot_pt(center, [0.40, -b], angle, size),
                rot_pt(center, [0.40, -b + 0.22], angle, size),
                rot_pt(center, [-0.40, -b + 0.22], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(lcd_pts, fill, thin));
            painter.circle_filled(center, size * 0.56, fill);
            painter.circle_stroke(center, size * 0.56, stroke);
            // Prominent FRONT arrow at +local Y (+Tilt direction)
            let tip = rot_pt(center, [0.0, 1.15], angle, size);
            let l = rot_pt(center, [-0.30, 0.62], angle, size);
            let r = rot_pt(center, [0.30, 0.62], angle, size);
            painter.add(egui::Shape::convex_polygon(vec![l, tip, r], stroke.color, stroke));
        }
        FixtureShape::LedPar => {
            let mut pts = Vec::with_capacity(8);
            for i in 0..8 {
                let a = (i as f32 + 0.5) * std::f32::consts::TAU / 8.0;
                pts.push(rot_pt(center, [a.cos() * 0.85, a.sin() * 0.85], angle, size));
            }
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let p0 = rot_pt(center, [-0.55, 0.65], angle, size);
            let p1 = rot_pt(center, [0.55, 0.65], angle, size);
            painter.line_segment([p0, p1], bold);
        }
        FixtureShape::Laser => {
            let pts = vec![
                rot_pt(center, [-0.75, -0.55], angle, size),
                rot_pt(center, [0.75, -0.55], angle, size),
                rot_pt(center, [0.75, 0.45], angle, size),
                rot_pt(center, [-0.75, 0.45], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let tip = rot_pt(center, [0.0, 1.0], angle, size);
            let l = rot_pt(center, [-0.3, 0.45], angle, size);
            let r = rot_pt(center, [0.3, 0.45], angle, size);
            painter.add(egui::Shape::convex_polygon(vec![l, tip, r], fill, stroke));
        }
        FixtureShape::Generic => {
            let pts = vec![
                rot_pt(center, [-0.45, -0.95], angle, size),
                rot_pt(center, [0.45, -0.95], angle, size),
                rot_pt(center, [0.78, 0.85], angle, size),
                rot_pt(center, [-0.78, 0.85], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
        }
    }
}

/// USITT / Vectorworks Spotlight 2D PAR 64 symbol:
/// rounded semicircular rear cap, parallel barrel sides, protruding flat gel-frame bar,
/// and an optional ovality axis indicator when `beam_ratio > 1.05`.
#[allow(clippy::too_many_arguments)]
fn draw_par64_symbol(
    painter: &egui::Painter,
    center: egui::Pos2,
    angle: f32,
    size: f32,
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let half_w = 0.56f32;
    let rear_cy = -0.36f32;
    let front_y = 0.78f32;

    // 1. Barrel + semicircular rear cap (convex polygon)
    let arc_steps = 10usize;
    let mut body = Vec::with_capacity(arc_steps + 3);
    body.push(rot_pt(center, [-half_w, front_y], angle, size));
    for i in 0..=arc_steps {
        let theta = std::f32::consts::PI + (i as f32 / arc_steps as f32) * std::f32::consts::PI;
        let lx = theta.cos() * half_w;
        let ly = rear_cy + theta.sin() * half_w;
        body.push(rot_pt(center, [lx, ly], angle, size));
    }
    body.push(rot_pt(center, [half_w, front_y], angle, size));
    painter.add(egui::Shape::convex_polygon(body, fill, stroke));

    // 2. Rear cap seam line separating dome from barrel
    let thin = egui::Stroke::new((stroke.width * 0.65).max(0.7), stroke.color);
    let seam_l = rot_pt(center, [-half_w, rear_cy], angle, size);
    let seam_r = rot_pt(center, [half_w, rear_cy], angle, size);
    painter.line_segment([seam_l, seam_r], thin);

    // 3. Protruding square gel-frame holder (wider than barrel, ~245 mm vs 220 mm)
    let frame_w = 0.74f32;
    let frame_pts = vec![
        rot_pt(center, [-frame_w, front_y], angle, size),
        rot_pt(center, [frame_w, front_y], angle, size),
        rot_pt(center, [frame_w, front_y + 0.18], angle, size),
        rot_pt(center, [-frame_w, front_y + 0.18], angle, size),
    ];
    painter.add(egui::Shape::convex_polygon(frame_pts, fill, stroke));

    // 4. Ovality major-axis indicator inside barrel when elliptical
    if beam_ratio > 1.05 && size >= 6.5 {
        let rot_rad = beam_rot_deg.to_radians();
        let (sr, cr) = rot_rad.sin_cos();
        let axis_r = 0.34f32;
        let cy_bar = 0.18f32;
        let a0 = rot_pt(center, [-sr * axis_r, cy_bar + cr * axis_r], angle, size);
        let a1 = rot_pt(center, [sr * axis_r, cy_bar - cr * axis_r], angle, size);
        painter.line_segment([a0, a1], thin);
    }
}

fn format_dmx_address(f: &Fixture) -> Option<String> {
    let addr = f.address?;
    if f.virtual_patch {
        None
    } else {
        Some(format!("{}.{:03}", addr.universe, addr.channel))
    }
}

fn pick_fixture_at(
    pos: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    fixtures: &[Fixture],
    proj: PlanProjection,
    max_dist_px: f32,
) -> Option<(String, [f32; 3])> {
    let mut best: Option<(String, [f32; 3], f32)> = None;
    for f in fixtures {
        let p3 = [f.position.x, f.position.y, f.position.z];
        let sp = camera.world_to_screen(proj.project(p3), rect);
        let d = sp.distance(pos);
        if d < max_dist_px && best.as_ref().is_none_or(|(_, _, bd)| d < *bd) {
            best = Some((f.id.clone(), p3, d));
        }
    }
    best.map(|(id, p, _)| (id, p))
}

fn draw_dashed_line(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    stroke: egui::Stroke,
    dash_px: f32,
    gap_px: f32,
) {
    let delta = b - a;
    let len = delta.length();
    if len < 1.0 {
        return;
    }
    let dir = delta / len;
    let step = (dash_px + gap_px).max(2.0);
    let mut t = 0.0;
    while t < len {
        let t1 = (t + dash_px).min(len);
        painter.line_segment([a + dir * t, a + dir * t1], stroke);
        t += step;
    }
}

fn proj_cache_idx(proj: PlanProjection) -> u8 {
    match proj {
        PlanProjection::Top => 0,
        PlanProjection::Front => 1,
        PlanProjection::Side => 2,
    }
}

/// Minimum `pixels_per_meter` zoom level to draw detailed GDTF SVG polylines.
/// Below this threshold, only the filled outer hull + outline is drawn (LOD).
const GDTF_SVG_LOD_MIN_PPM: f32 = 18.0;
/// Minimum zoom to draw primary channel badges (`18..32` = channel only; `>= 32` = all labels).
const LABEL_PRIMARY_MIN_PPM: f32 = 18.0;
const LABEL_DETAIL_MIN_PPM: f32 = 32.0;

#[inline]
fn should_draw_primary_labels(ppm: f32) -> bool {
    ppm >= LABEL_PRIMARY_MIN_PPM
}

#[inline]
fn should_draw_detail_labels(ppm: f32, is_selected: bool) -> bool {
    ppm >= LABEL_DETAIL_MIN_PPM || (is_selected && ppm >= LABEL_PRIMARY_MIN_PPM)
}

#[inline]
fn paint_cached_galley(
    painter: &egui::Painter,
    anchor: egui::Pos2,
    align: egui::Align2,
    galley: &Arc<egui::Galley>,
    fallback_color: egui::Color32,
) {
    let pos = align.anchor_size(anchor, galley.size()).min;
    painter.galley(pos, Arc::clone(galley), fallback_color);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum GdtfSvgStrokeMode {
    /// Draw full SVG polylines on CPU via `egui::Painter` (selected/dragged fixtures & large previews).
    CpuStrokes,
    /// Draw pre-decimated structural SVG polylines (<=180 segments) for fast, accurate thumbnails.
    ThumbStrokes,
    /// Fill outer hull only; static SVG polylines are rendered by the GPU display list.
    GpuBatched,
    /// Zoomed-out LOD: draw filled outer hull with outer border, skip internal SVG lines.
    LodOutlineOnly,
}

/// Select the optimal CPU SVG stroke mode based on real screen extent in pixels
/// (used by thumbnails, legend icons, and insert ghosts).
fn select_cpu_gdtf_svg_mode(fp: &ModelFootprint2D, ppm: f32) -> GdtfSvgStrokeMode {
    let extent_px = fp.max_extent_m().max(0.05) * ppm;
    if extent_px < 10.0 {
        return GdtfSvgStrokeMode::LodOutlineOnly;
    }
    if extent_px < 48.0 && !fp.thumb_strokes.is_empty() {
        return GdtfSvgStrokeMode::ThumbStrokes;
    }
    GdtfSvgStrokeMode::CpuStrokes
}

/// Resolve and cache a GDTF 2D footprint for `(gdtf_id, proj)` on demand.
fn resolve_cached_footprint<'a>(
    footprint_cache: &'a mut HashMap<(String, u8), Option<ModelFootprint2D>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    gdtf_id: &str,
    model_quality: FixtureModelQuality,
    proj: PlanProjection,
) -> Option<&'a ModelFootprint2D> {
    let cache_key = (gdtf_id.to_string(), proj_cache_idx(proj));
    if !footprint_cache.contains_key(&cache_key) {
        let model = fixture_models
            .get(&(gdtf_id.to_string(), model_quality))
            .or_else(|| fixture_models.get(&(gdtf_id.to_string(), FixtureModelQuality::Standard)));
        if let Some(m) = model {
            footprint_cache.insert(cache_key.clone(), compute_model_footprint(m, proj));
        }
    }
    footprint_cache.get(&cache_key).and_then(|opt| opt.as_ref())
}

fn draw_gdtf_footprint_2d(
    painter: &egui::Painter,
    fp: &ModelFootprint2D,
    center: egui::Pos2,
    angle: f32,
    ppm: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let mode = select_cpu_gdtf_svg_mode(fp, ppm);
    draw_gdtf_footprint_2d_with_mode(painter, fp, center, angle, ppm, fill, stroke, mode);
}

#[allow(clippy::too_many_arguments)]
fn draw_gdtf_footprint_2d_with_mode(
    painter: &egui::Painter,
    fp: &ModelFootprint2D,
    center: egui::Pos2,
    angle: f32,
    ppm: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
    svg_mode: GdtfSvgStrokeMode,
) {
    let to_screen = |uv: [f32; 2]| -> egui::Pos2 { rot_pt(center, uv, angle, ppm) };
    let outer: Vec<egui::Pos2> = fp.outline.iter().copied().map(to_screen).collect();
    if !fp.svg_strokes.is_empty() {
        // Niveau 1: DMX/gel fill on outer hull + official GDTF 2D SVG polylines.
        if outer.len() >= 3 {
            let hull_stroke = if svg_mode == GdtfSvgStrokeMode::LodOutlineOnly {
                stroke
            } else {
                egui::Stroke::NONE
            };
            painter.add(egui::Shape::convex_polygon(outer, fill, hull_stroke));
        }
        let strokes_to_draw = match svg_mode {
            GdtfSvgStrokeMode::CpuStrokes => Some(fp.svg_strokes.as_slice()),
            GdtfSvgStrokeMode::ThumbStrokes => Some(if fp.thumb_strokes.is_empty() {
                fp.svg_strokes.as_slice()
            } else {
                fp.thumb_strokes.as_slice()
            }),
            GdtfSvgStrokeMode::GpuBatched | GdtfSvgStrokeMode::LodOutlineOnly => None,
        };
        if let Some(strokes) = strokes_to_draw {
            // Draw individual segments (instead of Shape::line/closed_line) to avoid
            // unclamped miter-join spikes on 180° hairpin paths from CAD/Illustrator SVGs.
            let svg_stroke = egui::Stroke::new((stroke.width * 0.85).max(0.8), stroke.color);
            for poly in strokes {
                let pts: Vec<egui::Pos2> = poly.points.iter().copied().map(to_screen).collect();
                for seg in pts.windows(2) {
                    painter.line_segment([seg[0], seg[1]], svg_stroke);
                }
                if poly.closed && pts.len() >= 3 {
                    painter.line_segment([pts[pts.len() - 1], pts[0]], svg_stroke);
                }
            }
        }
    } else {
        if outer.len() >= 3 {
            painter.add(egui::Shape::convex_polygon(outer, fill, stroke));
        }
        if fp.head_outline.len() >= 3 && svg_mode != GdtfSvgStrokeMode::LodOutlineOnly {
            let inner: Vec<egui::Pos2> = fp.head_outline.iter().copied().map(to_screen).collect();
            let inner_stroke = egui::Stroke::new((stroke.width * 0.75).max(0.8), stroke.color);
            painter.add(egui::Shape::convex_polygon(
                inner,
                egui::Color32::TRANSPARENT,
                inner_stroke,
            ));
        }
        let front_r = fp.max_v.max(0.10);
        let p0 = rot_pt(center, [0.0, front_r * 0.75], angle, ppm);
        let p1 = rot_pt(center, [0.0, front_r * 1.15], angle, ppm);
        painter.line_segment([p0, p1], stroke);
    }
}

/// Build the world-space 2D GPU line vertex list for all static (unselected, non-dragged)
/// fixtures that have GDTF 2D SVG strokes.
#[allow(clippy::too_many_arguments)]
fn build_fixture_svg_strokes_gpu(
    patch: &Patch,
    proj: PlanProjection,
    settings: &PlanSettings,
    symbol_stroke: egui::Color32,
    footprint_cache: &HashMap<(String, u8), Option<ModelFootprint2D>>,
    selected_fixtures: &[String],
    dragging_group: Option<&DragGroupState>,
) -> Vec<viz_render::PlanLineVertex> {
    let mut verts = Vec::new();
    if !settings.use_gdtf_symbols {
        return verts;
    }
    let proj_idx = proj_cache_idx(proj);
    let plot_only_col = egui::Color32::from_rgb(50, 145, 165);
    for f in &patch.fixtures {
        if selected_fixtures.iter().any(|id| id == &f.id) {
            continue;
        }
        if dragging_group.is_some_and(|g| g.position_of(&f.id).is_some()) {
            continue;
        }
        let fix_st = patch.resolve_layer(
            f.effective_layer(),
            &settings.active_layer,
            settings.layer_options,
        );
        if !fix_st.visible {
            continue;
        }
        let Some(gdtf) = f.gdtf.as_deref() else {
            continue;
        };
        let Some(fp) = footprint_cache
            .get(&(gdtf.to_string(), proj_idx))
            .and_then(|opt| opt.as_ref())
        else {
            continue;
        };
        if fp.svg_strokes.is_empty() {
            continue;
        }
        let mut col = if f.channel.is_none() {
            plot_only_col
        } else {
            symbol_stroke
        };
        if fix_st.alpha < 0.99 {
            col = col.gamma_multiply(fix_st.alpha);
        }
        let rgba = col.to_array();
        let [fu, fv] = proj.project([f.position.x, f.position.y, f.position.z]);
        let angle = fixture_plan_angle(f, proj);
        let (s, c) = angle.sin_cos();
        let to_world = |local: [f32; 2]| -> [f32; 2] {
            [fu + local[0] * c - local[1] * s, fv + local[0] * s + local[1] * c]
        };
        for poly in &fp.svg_strokes {
            for seg in poly.points.windows(2) {
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(seg[0]),
                    rgba,
                ));
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(seg[1]),
                    rgba,
                ));
            }
            if poly.closed && poly.points.len() >= 3 {
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(poly.points[poly.points.len() - 1]),
                    rgba,
                ));
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(poly.points[0]),
                    rgba,
                ));
            }
        }
    }
    verts
}

/// Paint a centered, auto-fitted 2D CAD symbol thumbnail for a catalog entry inside `rect`.
#[allow(clippy::too_many_arguments)]
pub fn draw_fixture_thumbnail(
    painter: &egui::Painter,
    rect: egui::Rect,
    entry: &CatalogEntry,
    footprint_cache: &mut HashMap<(String, u8), Option<ModelFootprint2D>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    use_gdtf_symbols: bool,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let preview = entry.preview_fixture();
    let proj = PlanProjection::Top;
    let angle = fixture_plan_angle(&preview, proj);
    let center = rect.center();
    let clipped = painter.with_clip_rect(rect);

    let gdtf_fp = if use_gdtf_symbols {
        preview.gdtf.as_deref().and_then(|g| {
            resolve_cached_footprint(footprint_cache, fixture_models, g, model_quality, proj)
        })
    } else {
        None
    };

    if let Some(fp) = gdtf_fp {
        let max_ext = fp.max_extent_m().max(0.12);
        let ppm = (rect.size().min_elem() * 0.36) / max_ext;
        draw_gdtf_footprint_2d(&clipped, fp, center, angle, ppm, fill, stroke);
        if preview.fixture_type == viz_core::FixtureType::MovingHead {
            let arrow_r = max_ext * ppm;
            let tip = rot_pt(center, [0.0, 1.20], angle, arrow_r);
            let l = rot_pt(center, [-0.20, 0.90], angle, arrow_r);
            let r = rot_pt(center, [0.20, 0.90], angle, arrow_r);
            clipped.add(egui::Shape::convex_polygon(
                vec![l, tip, r],
                stroke.color,
                stroke,
            ));
        }
    } else {
        let shape = preview.shape();
        let pscale = preview.physical_scale();
        let max_scale = pscale.0.max(pscale.1).max(1.0);
        let base_factor = if matches!(shape, FixtureShape::LedBar) {
            0.22
        } else {
            0.34
        };
        let sym_size = ((rect.size().min_elem() * base_factor) / max_scale).max(4.0);
        draw_fixture_symbol(
            &clipped,
            shape,
            center,
            angle,
            sym_size,
            pscale,
            preview.beam_ratio,
            preview.beam_rotation,
            fill,
            stroke,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_ghost_fixture(
    painter: &egui::Painter,
    preview_fix: Option<&Fixture>,
    gdtf_fp: Option<&ModelFootprint2D>,
    center: egui::Pos2,
    angle: f32,
    ppm: f32,
    sym_size: f32,
    proj: PlanProjection,
) {
    let cyan = egui::Color32::from_rgb(50, 145, 165);
    let fill = egui::Color32::from_rgba_unmultiplied(50, 145, 165, 55);
    let stroke = egui::Stroke::new(1.4, cyan);
    if let Some(fp) = gdtf_fp {
        draw_gdtf_footprint_2d(painter, fp, center, angle, ppm, fill, stroke);
        if preview_fix.is_some_and(|f| f.fixture_type == viz_core::FixtureType::MovingHead)
            && proj == PlanProjection::Top
        {
            let arrow_r = (fp.max_extent_m() * ppm).max(sym_size);
            let tip = rot_pt(center, [0.0, 1.22], angle, arrow_r);
            let l = rot_pt(center, [-0.20, 0.92], angle, arrow_r);
            let r = rot_pt(center, [0.20, 0.92], angle, arrow_r);
            painter.add(egui::Shape::convex_polygon(vec![l, tip, r], cyan, stroke));
        }
    } else if let Some(pf) = preview_fix {
        let pscale = pf.physical_scale();
        draw_fixture_symbol(
            painter,
            pf.shape(),
            center,
            angle,
            sym_size,
            pscale,
            pf.beam_ratio,
            pf.beam_rotation,
            fill,
            stroke,
        );
    } else {
        painter.circle_filled(center, sym_size * 0.85, fill);
        painter.circle_stroke(center, sym_size * 0.85, stroke);
    }
    painter.line_segment(
        [center + egui::vec2(-5.0, 0.0), center + egui::vec2(5.0, 0.0)],
        stroke,
    );
    painter.line_segment(
        [center + egui::vec2(0.0, -5.0), center + egui::vec2(0.0, 5.0)],
        stroke,
    );
}

const RULER_TOP_H: f32 = 22.0;
const RULER_LEFT_W: f32 = 28.0;

/// Choose a clean meter tick interval for CAD rulers based on current zoom (`pixels_per_meter`).
pub fn ruler_step_meters(ppm: f32) -> f32 {
    let target_m = 64.0 / ppm.max(1.0);
    for &step in &[0.25f32, 0.5, 1.0, 2.0, 5.0, 10.0, 20.0] {
        if step >= target_m {
            return step;
        }
    }
    20.0
}

/// Approximate architectural scale denominator (`1:N`) for display in the CAD status bar.
pub fn approx_scale_denominator(ppm: f32) -> u32 {
    // At 96 DPI, 1 real meter = 3779.5 px -> scale = 3779.5 / ppm
    let raw = (3779.5 / ppm.max(1.0)).round() as u32;
    let standards = [10u32, 20, 25, 33, 50, 75, 100, 125, 150, 200, 250, 300, 500];
    standards
        .iter()
        .copied()
        .min_by_key(|&s| s.abs_diff(raw))
        .unwrap_or(raw.max(1))
}

fn draw_plan_rulers(
    painter: &egui::Painter,
    outer_rect: egui::Rect,
    canvas_rect: egui::Rect,
    camera: &PlanCamera,
    proj: PlanProjection,
    hover_world: Option<[f32; 2]>,
    pal: &PlanPalette,
) {
    let top_rect = egui::Rect::from_min_max(
        egui::pos2(canvas_rect.left(), outer_rect.top()),
        egui::pos2(outer_rect.right(), canvas_rect.top()),
    );
    let left_rect = egui::Rect::from_min_max(
        egui::pos2(outer_rect.left(), canvas_rect.top()),
        egui::pos2(canvas_rect.left(), outer_rect.bottom()),
    );
    let corner_rect = egui::Rect::from_min_max(outer_rect.min, canvas_rect.min);

    let bg = pal.badge_bg;
    let border = egui::Stroke::new(1.0, pal.grid_minor);
    let tick_stroke = egui::Stroke::new(1.0, pal.text_muted);
    let sub_stroke = egui::Stroke::new(0.8, pal.grid_minor);
    let cyan = egui::Color32::from_rgb(50, 145, 165);

    painter.rect_filled(top_rect, 0.0, bg);
    painter.rect_filled(left_rect, 0.0, bg);
    painter.rect_filled(corner_rect, 0.0, bg);

    let step = ruler_step_meters(camera.pixels_per_meter);
    let sub_step = step * 0.5;
    let w_tl = camera.screen_to_world(canvas_rect.left_top(), canvas_rect);
    let w_br = camera.screen_to_world(canvas_rect.right_bottom(), canvas_rect);

    // Top horizontal ruler (U axis)
    let top_p = painter.with_clip_rect(top_rect);
    let u_start = (w_tl[0].min(w_br[0]) / sub_step).floor() as i32;
    let u_end = (w_tl[0].max(w_br[0]) / sub_step).ceil() as i32;
    for k in u_start..=u_end {
        let u = k as f32 * sub_step;
        let sx = camera.world_to_screen([u, 0.0], canvas_rect).x;
        let is_major = k % 2 == 0;
        let is_zero = k == 0;
        let tick_h = if is_major { 8.0 } else { 4.5 };
        let st = if is_zero {
            egui::Stroke::new(1.4, pal.axis_x)
        } else if is_major {
            tick_stroke
        } else {
            sub_stroke
        };
        top_p.line_segment(
            [
                egui::pos2(sx, top_rect.bottom() - tick_h),
                egui::pos2(sx, top_rect.bottom()),
            ],
            st,
        );
        if is_major {
            let lbl = if (u.fract()).abs() < 1e-3 {
                format!("{u:.0}")
            } else {
                format!("{u:.1}")
            };
            top_p.text(
                egui::pos2(sx + 2.0, top_rect.top() + 2.0),
                egui::Align2::LEFT_TOP,
                lbl,
                egui::FontId::monospace(8.5),
                if is_zero { pal.axis_x } else { pal.text_muted },
            );
        }
    }
    if let Some(hw) = hover_world {
        let sx = camera.world_to_screen([hw[0], 0.0], canvas_rect).x;
        top_p.line_segment(
            [egui::pos2(sx, top_rect.top()), egui::pos2(sx, top_rect.bottom())],
            egui::Stroke::new(1.5, cyan),
        );
    }

    // Left vertical ruler (V axis)
    let left_p = painter.with_clip_rect(left_rect);
    let v_start = (w_tl[1].min(w_br[1]) / sub_step).floor() as i32;
    let v_end = (w_tl[1].max(w_br[1]) / sub_step).ceil() as i32;
    for k in v_start..=v_end {
        let v = k as f32 * sub_step;
        let sy = camera.world_to_screen([0.0, v], canvas_rect).y;
        let is_major = k % 2 == 0;
        let is_zero = k == 0;
        let tick_w = if is_major { 7.0 } else { 4.0 };
        let st = if is_zero {
            egui::Stroke::new(1.4, pal.axis_y)
        } else if is_major {
            tick_stroke
        } else {
            sub_stroke
        };
        left_p.line_segment(
            [
                egui::pos2(left_rect.right() - tick_w, sy),
                egui::pos2(left_rect.right(), sy),
            ],
            st,
        );
        if is_major {
            let lbl = if (v.fract()).abs() < 1e-3 {
                format!("{v:.0}")
            } else {
                format!("{v:.1}")
            };
            left_p.text(
                egui::pos2(left_rect.left() + 2.0, sy - 1.0),
                egui::Align2::LEFT_BOTTOM,
                lbl,
                egui::FontId::monospace(8.0),
                if is_zero { pal.axis_y } else { pal.text_muted },
            );
        }
    }
    if let Some(hw) = hover_world {
        let sy = camera.world_to_screen([0.0, hw[1]], canvas_rect).y;
        left_p.line_segment(
            [egui::pos2(left_rect.left(), sy), egui::pos2(left_rect.right(), sy)],
            egui::Stroke::new(1.5, cyan),
        );
    }

    // Corner axis badge & ruler separator borders
    let axes_lbl = match proj {
        PlanProjection::Top => "X/Y",
        PlanProjection::Front => "X/Z",
        PlanProjection::Side => "Y/Z",
    };
    painter.text(
        corner_rect.center(),
        egui::Align2::CENTER_CENTER,
        axes_lbl,
        egui::FontId::monospace(8.5),
        pal.text_muted,
    );
    painter.line_segment(
        [
            egui::pos2(outer_rect.left(), canvas_rect.top()),
            egui::pos2(outer_rect.right(), canvas_rect.top()),
        ],
        border,
    );
    painter.line_segment(
        [
            egui::pos2(canvas_rect.left(), outer_rect.top()),
            egui::pos2(canvas_rect.left(), outer_rect.bottom()),
        ],
        border,
    );
}

fn paper_label(paper: Paper) -> &'static str {
    match paper {
        Paper::A4 => "A4",
        Paper::A3 => "A3",
        Paper::A2 => "A2",
        Paper::A1 => "A1",
        Paper::A0 => "A0",
    }
}

/// Compute the 2D export Page Boundary `(center_2d, [sheet_w_m, sheet_h_m], resolved_denom)`
/// matching `viz-export`'s landscape paper sheet and auto-scale rules.
pub fn compute_page_frame_meters(
    paper: Paper,
    scale_denom: Option<u32>,
    stage: &Stage,
    fixtures: &[Fixture],
    proj: PlanProjection,
) -> ([f32; 2], [f32; 2], u32) {
    let (w_mm, h_mm) = paper.size_mm();
    let (mut u_min, mut u_max, mut v_min, mut v_max) = match proj {
        PlanProjection::Top => (
            -stage.width * 0.5,
            stage.width * 0.5,
            -stage.depth * 0.5,
            stage.depth * 0.5,
        ),
        PlanProjection::Front => (-stage.width * 0.5, stage.width * 0.5, 0.0, 7.0),
        PlanProjection::Side => (-stage.depth * 0.5, stage.depth * 0.5, 0.0, 7.0),
    };
    for f in fixtures {
        let p = proj.project([f.position.x, f.position.y, f.position.z]);
        u_min = u_min.min(p[0] - 0.8);
        u_max = u_max.max(p[0] + 0.8);
        v_min = v_min.min(p[1] - 0.8);
        v_max = v_max.max(p[1] + 0.8);
    }
    let center = [(u_min + u_max) * 0.5, (v_min + v_max) * 0.5];
    let denom = match scale_denom {
        Some(d) => d.max(1),
        None => {
            let span_u = (u_max - u_min).max(2.0);
            let span_v = (v_max - v_min).max(2.0);
            let usable_w_mm = (w_mm - 24.0).max(50.0);
            let usable_h_mm = (h_mm - 38.0).max(50.0);
            let needed = (span_u * 1000.0 / usable_w_mm)
                .max(span_v * 1000.0 / usable_h_mm)
                .ceil() as u32;
            let standards = [25u32, 50, 75, 100, 125, 150, 200, 250, 500];
            standards
                .iter()
                .copied()
                .find(|&s| s >= needed)
                .unwrap_or(needed.max(50))
        }
    };
    let sheet_w_m = (w_mm / 1000.0) * denom as f32;
    let sheet_h_m = (h_mm / 1000.0) * denom as f32;
    (center, [sheet_w_m, sheet_h_m], denom)
}

/// Paint a crisp CAD Floating Data Bar (rounded badge with subtle border) near a cursor anchor.
fn draw_cursor_hud(
    painter: &egui::Painter,
    anchor: egui::Pos2,
    text: String,
    accent: egui::Color32,
    pal: &PlanPalette,
) {
    let galley = painter.layout_no_wrap(text, egui::FontId::monospace(10.0), accent);
    let pad = egui::vec2(6.0, 3.0);
    let size = galley.size() + pad * 2.0;
    let rect = egui::Rect::from_min_size(
        egui::pos2(anchor.x, anchor.y - size.y),
        size,
    );
    painter.rect_filled(rect, 3.0, pal.badge_bg.gamma_multiply(0.95));
    painter.rect_stroke(
        rect,
        3.0,
        egui::Stroke::new(1.0, accent.gamma_multiply(0.85)),
        egui::StrokeKind::Inside,
    );
    painter.galley(rect.min + pad, galley, accent);
}

/// Render the interactive 2D lighting plan view into `ui`.
/// Returns an optional `PlanAction` when the user moves or focuses a fixture.
#[allow(clippy::too_many_arguments)]
pub fn show_plan_2d(
    ui: &mut egui::Ui,
    camera: &mut PlanCamera,
    settings: &PlanSettings,
    state: &mut PlanInteractionState,
    patch: &Patch,
    resolved: &[ResolvedFixture],
    scenery: &Arc<Vec<SceneryMesh>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    insert_entry: Option<&CatalogEntry>,
    selected_pipe: Option<&str>,
    selected_drapery: Option<&str>,
    selected_focus_point: Option<&str>,
    selected_annotation: Option<&str>,
    underlay_tex: Option<(egui::TextureId, [u32; 2])>,
    underlay_dxf: Option<&crate::dxf_loader::LoadedDxfPlan>,
    dxf_gpu_cache: Option<(u64, Arc<Vec<viz_render::PlanLineVertex>>)>,
    selected_fixtures: &mut Vec<String>,
    fit_requested: &mut bool,
) -> Option<PlanAction> {
    let proj = settings.projection;
    let avail = ui.available_size();
    let (outer_rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
    let rect = egui::Rect::from_min_max(
        egui::pos2(
            (outer_rect.left() + RULER_LEFT_W).min(outer_rect.right()),
            (outer_rect.top() + RULER_TOP_H).min(outer_rect.bottom()),
        ),
        outer_rect.max,
    );
    state.hover_world = response
        .hover_pos()
        .filter(|p| rect.contains(*p))
        .map(|p| camera.screen_to_world(p, rect));
    if *fit_requested {
        camera.fit_scene(&patch.stage, &patch.fixtures, proj, rect);
        *fit_requested = false;
    }

    if settings.tool != PlanTool::Insert {
        state.insert_anchor = None;
    }
    if settings.tool != PlanTool::InsertPipe {
        state.pipe_insert_anchor = None;
    }
    if settings.tool != PlanTool::InsertDrapery {
        state.drapery_insert_anchor = None;
    }
    if settings.tool != PlanTool::Focus {
        state.focus_spread_anchor = None;
    }

    let (alt_held, shift_held, cmd_held, space_held) = ui.input(|i| {
        (
            i.modifiers.alt,
            i.modifiers.shift,
            i.modifiers.command,
            i.key_down(egui::Key::Space),
        )
    });
    let multi_mod = shift_held || cmd_held;
    let mut action: Option<PlanAction> = None;

    // Resolve DXF/DWG vector object snap (Top view only, bypassed while Alt is held)
    let query_osnap = |cam: &PlanCamera, screen_pos: egui::Pos2| -> Option<crate::osnap::OsnapHit> {
        if alt_held || proj != PlanProjection::Top {
            return None;
        }
        let (Some(dxf), Some(ul)) = (underlay_dxf, patch.underlay.as_ref()) else {
            return None;
        };
        crate::osnap::find_dxf_osnap(
            screen_pos,
            dxf,
            ul,
            cam,
            rect,
            settings.osnap,
            crate::osnap::DEFAULT_OSNAP_RADIUS_PX,
        )
    };
    let resolve_point = |cam: &PlanCamera, screen_pos: egui::Pos2| -> [f32; 2] {
        if let Some(hit) = query_osnap(cam, screen_pos) {
            hit.world
        } else {
            snap_world_point(
                cam.screen_to_world(screen_pos, rect),
                settings.snap,
                alt_held,
            )
        }
    };
    let canvas_hovered = response.hovered();
    let canvas_hover_pos = response.hover_pos();
    let active_pointer_in_rect = response
        .interact_pointer_pos()
        .or(canvas_hover_pos)
        .filter(|p| rect.contains(*p));
    state.last_osnap = active_pointer_in_rect.and_then(|p| query_osnap(camera, p));
    if let Some(hit) = state.last_osnap {
        state.hover_world = Some(hit.world);
    }

    // Resolve all design layers once per frame (stacking order, visibility, gray/opacity, lock, snap)
    let eff_layers = patch.effective_layers();
    let layer_states: HashMap<String, viz_core::EffectiveLayerState> = eff_layers
        .iter()
        .map(|l| {
            (
                l.id.clone(),
                l.resolve(&settings.active_layer, settings.layer_options),
            )
        })
        .collect();
    let layer_order: HashMap<String, i32> = eff_layers
        .iter()
        .map(|l| (l.id.clone(), l.order))
        .collect();
    let default_layer_st = viz_core::EffectiveLayerState {
        visible: true,
        gray: false,
        interactive: true,
        snappable: true,
        alpha: 1.0,
    };
    let get_layer_state = |id: &str| -> viz_core::EffectiveLayerState {
        layer_states
            .get(id)
            .copied()
            .or_else(|| layer_states.get(viz_core::LAYER_LIGHTING).copied())
            .unwrap_or(default_layer_st)
    };
    let underlay_st = get_layer_state(viz_core::LAYER_UNDERLAY);
    let stage_st = get_layer_state(viz_core::LAYER_STAGE);
    let scenery_st = get_layer_state(viz_core::LAYER_SCENERY);
    let rigging_st = get_layer_state(viz_core::LAYER_RIGGING);
    let ann_st = get_layer_state(viz_core::LAYER_ANNOTATIONS);

    let interactive_fixtures: Vec<Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| get_layer_state(f.effective_layer()).interactive)
        .cloned()
        .collect();
    let snappable_fixtures: Vec<Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| get_layer_state(f.effective_layer()).snappable)
        .cloned()
        .collect();
    let interactive_pipes: Vec<viz_core::LightingPipe> = patch
        .pipes
        .iter()
        .filter(|p| get_layer_state(p.effective_layer()).interactive)
        .cloned()
        .collect();
    let snappable_pipes: Vec<viz_core::LightingPipe> = patch
        .pipes
        .iter()
        .filter(|p| get_layer_state(p.effective_layer()).snappable)
        .cloned()
        .collect();
    let interactive_draperies: Vec<viz_core::Drapery> = patch
        .draperies
        .iter()
        .filter(|d| get_layer_state(d.effective_layer()).interactive)
        .cloned()
        .collect();
    let interactive_focus_points: Vec<viz_core::FocusPoint> = patch
        .focus_points
        .iter()
        .filter(|fp| get_layer_state(fp.effective_layer()).interactive)
        .cloned()
        .collect();
    let proj_str = match proj {
        PlanProjection::Top => "top",
        PlanProjection::Front => "front",
        PlanProjection::Side => "side",
    };
    let interactive_annotations: Vec<viz_core::PlanAnnotation> = patch
        .annotations
        .iter()
        .filter(|a| {
            a.matches_projection(proj_str) && get_layer_state(a.effective_layer()).interactive
        })
        .cloned()
        .collect();

    let detected_pipes = if (!patch.fixtures.is_empty() || !patch.pipes.is_empty())
        && (settings.show_pipes
            || matches!(
                settings.tool,
                PlanTool::Insert | PlanTool::SelectMove | PlanTool::Focus | PlanTool::Annotate
            ))
    {
        let mut combined: Vec<DetectedPipe> = patch
            .pipes
            .iter()
            .filter(|p| get_layer_state(p.effective_layer()).snappable)
            .map(|p| DetectedPipe {
                y: p.y,
                z: p.z,
                x_min: p.x_min.min(p.x_max),
                x_max: p.x_min.max(p.x_max),
                count: 0,
            })
            .collect();
        if rigging_st.snappable {
            let mut sh = DefaultHasher::new();
            patch.version.hash(&mut sh);
            settings.active_layer.hash(&mut sh);
            (settings.layer_options as u8).hash(&mut sh);
            let snap_key = sh.finish();
            if state.snappable_pipes_cache_key != Some(snap_key) {
                state.cached_snappable_auto_pipes = detect_lighting_pipes(&snappable_fixtures)
                    .into_iter()
                    .filter(|dp| {
                        !patch
                            .pipes
                            .iter()
                            .any(|p| (p.y - dp.y).abs() <= 0.35 && (p.z - dp.z).abs() <= 0.5)
                    })
                    .collect();
                state.snappable_pipes_cache_key = Some(snap_key);
            }
            combined.extend(state.cached_snappable_auto_pipes.iter().cloned());
        }
        combined
    } else {
        Vec::new()
    };
    let preview_fix = if settings.tool == PlanTool::Insert {
        insert_entry.map(CatalogEntry::preview_fixture)
    } else {
        None
    };

    let snap_plan_object =
        |cam: &PlanCamera, screen_pos: egui::Pos2| -> ([f32; 2], Option<f32>, Option<&'static str>) {
            if !alt_held {
                // 1. Fixtures (exact center + real Z)
                if let Some((_, pos3)) =
                    pick_fixture_at(screen_pos, cam, rect, &snappable_fixtures, proj, 16.0)
                {
                    return (proj.project(pos3), Some(pos3[2]), Some("Fixture"));
                }
                // 2. Named Focus Points (exact center + Z)
                if let Some(fp_idx) = pick_focus_point_at(
                    screen_pos,
                    cam,
                    rect,
                    &interactive_focus_points,
                    proj,
                    14.0,
                ) {
                    let fp = &interactive_focus_points[fp_idx];
                    return (proj.project(fp.pos()), Some(fp.z), Some("Focus Pt"));
                }
                // 3. Explicit lighting pipes (endpoints, midpoint, or closest point + interpolated Z)
                let mut best_pipe: Option<([f32; 2], f32, f32)> = None;
                for p in &snappable_pipes {
                    let p0 = p.p0();
                    let p1 = p.p1();
                    let s0 = cam.world_to_screen(proj.project(p0), rect);
                    let s1 = cam.world_to_screen(proj.project(p1), rect);
                    let ab = s1 - s0;
                    let len_sq = ab.length_sq();
                    let t = if len_sq < 1e-4 {
                        0.0
                    } else {
                        ((screen_pos - s0).dot(ab) / len_sq).clamp(0.0, 1.0)
                    };
                    // Snap cleanly to endpoints or midpoint when close
                    let t_snap = if t < 0.08 {
                        0.0
                    } else if t > 0.92 {
                        1.0
                    } else if (t - 0.5).abs() < 0.06 {
                        0.5
                    } else {
                        t
                    };
                    let w3 = [
                        p0[0] + (p1[0] - p0[0]) * t_snap,
                        p0[1] + (p1[1] - p0[1]) * t_snap,
                        p0[2] + (p1[2] - p0[2]) * t_snap,
                    ];
                    let sp = cam.world_to_screen(proj.project(w3), rect);
                    let d = (sp - screen_pos).length();
                    if d <= 14.0 && best_pipe.is_none_or(|(_, _, bd)| d < bd) {
                        best_pipe = Some((proj.project(w3), w3[2], d));
                    }
                }
                if let Some((uv, z, _)) = best_pipe {
                    return (uv, Some(z), Some("Pipe"));
                }
                // 4. Auto-detected horizontal pipes (Top view)
                if proj == PlanProjection::Top {
                    let raw = cam.screen_to_world(screen_pos, rect);
                    if let Some((_, py, pz)) = snap_to_detected_pipe(raw, &detected_pipes, 0.25) {
                        return ([raw[0], py], Some(pz), Some("Pipe"));
                    }
                }
                // 5. Parametric draperies (endpoints or segment + trim Z)
                if proj == PlanProjection::Top {
                    let mut best_drap: Option<([f32; 2], f32, f32)> = None;
                    for d in &interactive_draperies {
                        let p0 = [d.x1, d.y1];
                        let p1 = [d.x2, d.y2];
                        let s0 = cam.world_to_screen(p0, rect);
                        let s1 = cam.world_to_screen(p1, rect);
                        let ab = s1 - s0;
                        let len_sq = ab.length_sq();
                        let t = if len_sq < 1e-4 {
                            0.0
                        } else {
                            ((screen_pos - s0).dot(ab) / len_sq).clamp(0.0, 1.0)
                        };
                        let t_snap = if t < 0.08 {
                            0.0
                        } else if t > 0.92 {
                            1.0
                        } else {
                            t
                        };
                        let uv = [
                            p0[0] + (p1[0] - p0[0]) * t_snap,
                            p0[1] + (p1[1] - p0[1]) * t_snap,
                        ];
                        let sp = cam.world_to_screen(uv, rect);
                        let dist = (sp - screen_pos).length();
                        if dist <= 13.0 && best_drap.is_none_or(|(_, _, bd)| dist < bd) {
                            best_drap = Some((uv, d.z_top, dist));
                        }
                    }
                    if let Some((uv, z, _)) = best_drap {
                        return (uv, Some(z), Some("Drapery"));
                    }
                }
                // 6. Stage corners & origin (0, 0) in Top view
                if proj == PlanProjection::Top && patch.stage.enabled {
                    let hw = patch.stage.width * 0.5;
                    let hd = patch.stage.depth * 0.5;
                    for corner in [[-hw, -hd], [hw, -hd], [hw, hd], [-hw, hd], [0.0, 0.0]] {
                        let sp = cam.world_to_screen(corner, rect);
                        if (sp - screen_pos).length() <= 12.0 {
                            return (corner, Some(0.0), Some("Stage"));
                        }
                    }
                }
            }
            (resolve_point(cam, screen_pos), None, None)
        };

    // Keyboard shortcuts when not editing a text input (Esc clear, Ctrl+A select all, Ctrl+D duplicate, Del remove plot-only)
    if !ui.ctx().egui_wants_keyboard_input() {
        let (esc_pressed, select_all, dup_pressed, del_pressed) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.modifiers.command && i.key_pressed(egui::Key::A),
                i.modifiers.command && i.key_pressed(egui::Key::D),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
            )
        });
        if esc_pressed {
            if state.underlay_calib.is_some() {
                state.underlay_calib = None;
            } else if state.insert_anchor.is_some() {
                state.insert_anchor = None;
            } else if state.pipe_insert_anchor.is_some() {
                state.pipe_insert_anchor = None;
            } else if state.drapery_insert_anchor.is_some() {
                state.drapery_insert_anchor = None;
            } else if state.focus_spread_anchor.is_some() {
                state.focus_spread_anchor = None;
                state.focus_preview.clear();
            } else if state.focus_create_mode {
                state.focus_create_mode = false;
            } else if !state.annotate_points.is_empty() {
                state.annotate_points.clear();
            } else {
                selected_fixtures.clear();
                state.marquee = None;
                state.focus_preview.clear();
                action = Some(PlanAction::ClearSelection);
            }
        } else if select_all {
            *selected_fixtures = interactive_fixtures.iter().map(|f| f.id.clone()).collect();
            state.focus_spread_anchor = None;
        } else if !selected_fixtures.is_empty() {
            if dup_pressed {
                action = Some(PlanAction::DuplicateSelected {
                    fixture_ids: selected_fixtures.clone(),
                });
            } else if del_pressed {
                let plot_ids: Vec<String> = selected_fixtures
                    .iter()
                    .filter(|id| id.starts_with("plot:"))
                    .cloned()
                    .collect();
                if !plot_ids.is_empty() {
                    action = Some(PlanAction::DeleteSelected {
                        fixture_ids: plot_ids,
                    });
                }
            }
        } else if del_pressed {
            if let Some(duid) = selected_drapery {
                action = Some(PlanAction::DeleteDrapery {
                    uid: duid.to_string(),
                });
            } else if let Some(fp_uid) = selected_focus_point {
                action = Some(PlanAction::DeleteFocusPoint {
                    uid: fp_uid.to_string(),
                });
            } else if let Some(ann_uid) = selected_annotation {
                action = Some(PlanAction::DeleteAnnotation {
                    uid: ann_uid.to_string(),
                });
            }
        }
    }

    // Middle/secondary drag or Space+primary drag always pans
    if response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
        || (space_held && response.dragged_by(egui::PointerButton::Primary))
    {
        camera.pan_px(response.drag_delta());
    } else if let Some(calib) = state.underlay_calib {
        if response.clicked_by(egui::PointerButton::Secondary) {
            state.underlay_calib = None;
        } else if let UnderlayCalibMode::Move {
            grab_world,
            start_origin,
            ..
        } = calib
        {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let grab = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    let orig = patch
                        .underlay
                        .as_ref()
                        .map(|u| u.origin)
                        .unwrap_or([0.0, 0.0]);
                    state.underlay_calib = Some(UnderlayCalibMode::Move {
                        grab_world: Some(grab),
                        start_origin: orig,
                        snap_x: None,
                        snap_y: None,
                    });
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let (Some(grab), Some(pos)) = (grab_world, response.interact_pointer_pos()) {
                    let mut cur = camera.screen_to_world(pos, rect);
                    if shift_held {
                        if (cur[0] - grab[0]).abs() >= (cur[1] - grab[1]).abs() {
                            cur[1] = grab[1];
                        } else {
                            cur[0] = grab[0];
                        }
                    }
                    let (snapped, gx, gy) = snap_underlay_anchor(
                        cur,
                        &patch.stage,
                        settings.snap,
                        camera.pixels_per_meter,
                        alt_held,
                    );
                    let next_origin = [
                        start_origin[0] + (snapped[0] - grab[0]),
                        start_origin[1] + (snapped[1] - grab[1]),
                    ];
                    state.underlay_calib = Some(UnderlayCalibMode::Move {
                        grab_world: Some(grab),
                        start_origin,
                        snap_x: gx,
                        snap_y: gy,
                    });
                    action = Some(PlanAction::UnderlayMove {
                        origin: next_origin,
                        commit: false,
                    });
                }
            } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                if let Some(ul) = patch.underlay.as_ref() {
                    action = Some(PlanAction::UnderlayMove {
                        origin: ul.origin,
                        commit: true,
                    });
                }
                state.underlay_calib = Some(UnderlayCalibMode::Move {
                    grab_world: None,
                    start_origin: [0.0, 0.0],
                    snap_x: None,
                    snap_y: None,
                });
            }
        } else if response.clicked_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let pt = query_osnap(camera, pos)
                    .map(|h| h.world)
                    .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                match calib {
                    UnderlayCalibMode::SetOrigin => {
                        state.underlay_calib = None;
                        action = Some(PlanAction::UnderlaySetOrigin { point: pt });
                    }
                    UnderlayCalibMode::CalibrateScale { p1: None } => {
                        state.underlay_calib =
                            Some(UnderlayCalibMode::CalibrateScale { p1: Some(pt) });
                    }
                    UnderlayCalibMode::CalibrateScale { p1: Some(p1) } => {
                        state.underlay_calib = None;
                        action = Some(PlanAction::UnderlayCalibratePoints { p1, p2: pt });
                    }
                    UnderlayCalibMode::AlignHorizontal { p1: None } => {
                        state.underlay_calib =
                            Some(UnderlayCalibMode::AlignHorizontal { p1: Some(pt) });
                    }
                    UnderlayCalibMode::AlignHorizontal { p1: Some(p1) } => {
                        state.underlay_calib = None;
                        action = Some(PlanAction::UnderlayAlignHorizontal { p1, p2: pt });
                    }
                    UnderlayCalibMode::Move { .. } => {}
                }
            }
        }
    } else {
        match settings.tool {
            PlanTool::SelectMove => {
                if response.drag_started_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some((fid, orig_pos)) =
                            pick_fixture_at(pos, camera, rect, &interactive_fixtures, proj, 22.0)
                        {
                            if !selected_fixtures.contains(&fid) {
                                if !multi_mod {
                                    selected_fixtures.clear();
                                }
                                selected_fixtures.push(fid.clone());
                            }
                            let initial_positions: Vec<(String, [f32; 3])> = selected_fixtures
                                .iter()
                                .filter_map(|id| {
                                    interactive_fixtures
                                        .iter()
                                        .find(|f| f.id == *id)
                                        .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                                })
                                .collect();
                            state.dragging_group = Some(DragGroupState {
                                anchor_id: fid,
                                anchor_start: orig_pos,
                                initial_positions,
                                current_delta: [0.0, 0.0, 0.0],
                            });
                        } else if multi_mod {
                            state.marquee = Some((pos, pos));
                        } else if let Some(fp_idx) = pick_focus_point_at(
                            pos,
                            camera,
                            rect,
                            &interactive_focus_points,
                            proj,
                            18.0,
                        ) {
                            let fp = &interactive_focus_points[fp_idx];
                            selected_fixtures.clear();
                            state.dragging_focus_point = Some(DragFocusPointState {
                                uid: fp.uid.clone(),
                                cur_pos: fp.pos(),
                            });
                            action = Some(PlanAction::SelectFocusPoint {
                                uid: Some(fp.uid.clone()),
                            });
                        } else if let Some((pidx, handle)) =
                            pick_explicit_pipe_at(pos, camera, rect, &interactive_pipes, proj)
                        {
                            let p = &interactive_pipes[pidx];
                            let p0 = p.p0();
                            let p1 = p.p1();
                            let grab_world = camera.screen_to_world(pos, rect);
                            selected_fixtures.clear();
                            state.dragging_pipe = Some(DragPipeState {
                                uid: p.uid.clone(),
                                handle,
                                grab_world,
                                start_p0: p0,
                                start_p1: p1,
                                cur_p0: p0,
                                cur_p1: p1,
                            });
                            action = Some(PlanAction::SelectPipe {
                                uid: Some(p.uid.clone()),
                            });
                        } else if let Some((didx, handle)) =
                            pick_drapery_at(pos, camera, rect, &interactive_draperies, proj)
                        {
                            let d = &interactive_draperies[didx];
                            let p0 = [d.x1, d.y1];
                            let p1 = [d.x2, d.y2];
                            let grab_world = camera.screen_to_world(pos, rect);
                            selected_fixtures.clear();
                            state.dragging_drapery = Some(DragDraperyState {
                                uid: d.uid.clone(),
                                handle,
                                grab_world,
                                start_p0: p0,
                                start_p1: p1,
                                cur_p0: p0,
                                cur_p1: p1,
                            });
                            action = Some(PlanAction::SelectDrapery {
                                uid: Some(d.uid.clone()),
                            });
                        } else if let Some((aidx, handle)) = pick_annotation_at(
                            pos,
                            camera,
                            rect,
                            &interactive_annotations,
                            14.0,
                        ) {
                            let ann = &interactive_annotations[aidx];
                            let grab_world = camera.screen_to_world(pos, rect);
                            selected_fixtures.clear();
                            state.dragging_annotation = Some(DragAnnotationState {
                                uid: ann.uid.clone(),
                                handle,
                                grab_world,
                                start_points: ann.points.clone(),
                                cur_points: ann.points.clone(),
                            });
                            action = Some(PlanAction::SelectAnnotation {
                                uid: Some(ann.uid.clone()),
                            });
                        }
                    }
                }
                if response.dragged_by(egui::PointerButton::Primary) {
                    if let Some(mut grp) = state.dragging_group.clone() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let snapped = resolve_point(camera, pos);
                            let (aligned, gx, gy) = if alt_held {
                                (snapped, None, None)
                            } else {
                                find_alignment_guides(
                                    &grp.anchor_id,
                                    snapped,
                                    &snappable_fixtures,
                                    proj,
                                    0.12,
                                )
                            };
                            let next_anchor = proj.unproject(aligned, grp.anchor_start);
                            grp.current_delta = [
                                next_anchor[0] - grp.anchor_start[0],
                                next_anchor[1] - grp.anchor_start[1],
                                next_anchor[2] - grp.anchor_start[2],
                            ];
                            let updates = grp.current_positions();
                            state.dragging_group = Some(grp);
                            state.align_guides = (gx, gy);
                            action = Some(PlanAction::SetPositions {
                                updates,
                                commit: false,
                            });
                        }
                    } else if let Some(mut dp) = state.dragging_pipe.clone() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let raw = camera.screen_to_world(pos, rect);
                            let delta = [raw[0] - dp.grab_world[0], raw[1] - dp.grab_world[1]];
                            let eff_snap = if alt_held {
                                SnapStep::Off
                            } else {
                                settings.snap
                            };
                            match (proj, dp.handle) {
                                (PlanProjection::Top, PipeDragHandle::Body) => {
                                    let nx0 = snap_coord(dp.start_p0[0] + delta[0], eff_snap);
                                    let ny0 = snap_coord(dp.start_p0[1] + delta[1], eff_snap);
                                    let dx = nx0 - dp.start_p0[0];
                                    let dy = ny0 - dp.start_p0[1];
                                    dp.cur_p0 = [dp.start_p0[0] + dx, dp.start_p0[1] + dy, dp.start_p0[2]];
                                    dp.cur_p1 = [dp.start_p1[0] + dx, dp.start_p1[1] + dy, dp.start_p1[2]];
                                }
                                (PlanProjection::Front, PipeDragHandle::Body) => {
                                    let nx0 = snap_coord(dp.start_p0[0] + delta[0], eff_snap);
                                    let nz0 = snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0);
                                    let dx = nx0 - dp.start_p0[0];
                                    let dz = nz0 - dp.start_p0[2];
                                    dp.cur_p0 = [dp.start_p0[0] + dx, dp.start_p0[1], (dp.start_p0[2] + dz).max(0.0)];
                                    dp.cur_p1 = [dp.start_p1[0] + dx, dp.start_p1[1], (dp.start_p1[2] + dz).max(0.0)];
                                }
                                (PlanProjection::Side, PipeDragHandle::Body) => {
                                    let ny0 = snap_coord(dp.start_p0[1] + delta[0], eff_snap);
                                    let nz0 = snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0);
                                    let dy = ny0 - dp.start_p0[1];
                                    let dz = nz0 - dp.start_p0[2];
                                    dp.cur_p0 = [dp.start_p0[0], dp.start_p0[1] + dy, (dp.start_p0[2] + dz).max(0.0)];
                                    dp.cur_p1 = [dp.start_p1[0], dp.start_p1[1] + dy, (dp.start_p1[2] + dz).max(0.0)];
                                }
                                (_, PipeDragHandle::LeftEnd) => {
                                    let mut np0 = match proj {
                                        PlanProjection::Top => [
                                            snap_coord(dp.start_p0[0] + delta[0], eff_snap),
                                            snap_coord(dp.start_p0[1] + delta[1], eff_snap),
                                            dp.start_p0[2],
                                        ],
                                        PlanProjection::Front => [
                                            snap_coord(dp.start_p0[0] + delta[0], eff_snap),
                                            dp.start_p0[1],
                                            snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0),
                                        ],
                                        PlanProjection::Side => [
                                            dp.start_p0[0],
                                            snap_coord(dp.start_p0[1] + delta[0], eff_snap),
                                            snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0),
                                        ],
                                    };
                                    if shift_held && proj == PlanProjection::Top {
                                        let (sdx, sdy) = snap_angle_45(
                                            np0[0] - dp.start_p1[0],
                                            np0[1] - dp.start_p1[1],
                                        );
                                        np0[0] = dp.start_p1[0] + sdx;
                                        np0[1] = dp.start_p1[1] + sdy;
                                    }
                                    let len3 = ((np0[0] - dp.start_p1[0]).powi(2)
                                        + (np0[1] - dp.start_p1[1]).powi(2)
                                        + (np0[2] - dp.start_p1[2]).powi(2))
                                    .sqrt();
                                    if len3 >= 0.3 {
                                        dp.cur_p0 = np0;
                                    }
                                }
                                (_, PipeDragHandle::RightEnd) => {
                                    let mut np1 = match proj {
                                        PlanProjection::Top => [
                                            snap_coord(dp.start_p1[0] + delta[0], eff_snap),
                                            snap_coord(dp.start_p1[1] + delta[1], eff_snap),
                                            dp.start_p1[2],
                                        ],
                                        PlanProjection::Front => [
                                            snap_coord(dp.start_p1[0] + delta[0], eff_snap),
                                            dp.start_p1[1],
                                            snap_coord(dp.start_p1[2] + delta[1], eff_snap).max(0.0),
                                        ],
                                        PlanProjection::Side => [
                                            dp.start_p1[0],
                                            snap_coord(dp.start_p1[1] + delta[0], eff_snap),
                                            snap_coord(dp.start_p1[2] + delta[1], eff_snap).max(0.0),
                                        ],
                                    };
                                    if shift_held && proj == PlanProjection::Top {
                                        let (sdx, sdy) = snap_angle_45(
                                            np1[0] - dp.start_p0[0],
                                            np1[1] - dp.start_p0[1],
                                        );
                                        np1[0] = dp.start_p0[0] + sdx;
                                        np1[1] = dp.start_p0[1] + sdy;
                                    }
                                    let len3 = ((np1[0] - dp.start_p0[0]).powi(2)
                                        + (np1[1] - dp.start_p0[1]).powi(2)
                                        + (np1[2] - dp.start_p0[2]).powi(2))
                                    .sqrt();
                                    if len3 >= 0.3 {
                                        dp.cur_p1 = np1;
                                    }
                                }
                            }
                            action = Some(PlanAction::MovePipe {
                                uid: dp.uid.clone(),
                                p0: dp.cur_p0,
                                p1: dp.cur_p1,
                                commit: false,
                            });
                            state.dragging_pipe = Some(dp);
                        }
                    } else if let Some(mut dd) = state.dragging_drapery.clone() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            if proj == PlanProjection::Top {
                                let raw = camera.screen_to_world(pos, rect);
                                let delta = [raw[0] - dd.grab_world[0], raw[1] - dd.grab_world[1]];
                                let eff_snap = if alt_held {
                                    SnapStep::Off
                                } else {
                                    settings.snap
                                };
                                match dd.handle {
                                    PipeDragHandle::Body => {
                                        let nx0 = snap_coord(dd.start_p0[0] + delta[0], eff_snap);
                                        let ny0 = snap_coord(dd.start_p0[1] + delta[1], eff_snap);
                                        let dx = nx0 - dd.start_p0[0];
                                        let dy = ny0 - dd.start_p0[1];
                                        dd.cur_p0 = [nx0, ny0];
                                        dd.cur_p1 = [dd.start_p1[0] + dx, dd.start_p1[1] + dy];
                                    }
                                    PipeDragHandle::LeftEnd => {
                                        let mut np0 = [
                                            snap_coord(dd.start_p0[0] + delta[0], eff_snap),
                                            snap_coord(dd.start_p0[1] + delta[1], eff_snap),
                                        ];
                                        if shift_held {
                                            let (sdx, sdy) = snap_angle_45(
                                                np0[0] - dd.start_p1[0],
                                                np0[1] - dd.start_p1[1],
                                            );
                                            np0 = [dd.start_p1[0] + sdx, dd.start_p1[1] + sdy];
                                        }
                                        if (dd.start_p1[0] - np0[0])
                                            .hypot(dd.start_p1[1] - np0[1])
                                            >= 0.25
                                        {
                                            dd.cur_p0 = np0;
                                        }
                                    }
                                    PipeDragHandle::RightEnd => {
                                        let mut np1 = [
                                            snap_coord(dd.start_p1[0] + delta[0], eff_snap),
                                            snap_coord(dd.start_p1[1] + delta[1], eff_snap),
                                        ];
                                        if shift_held {
                                            let (sdx, sdy) = snap_angle_45(
                                                np1[0] - dd.start_p0[0],
                                                np1[1] - dd.start_p0[1],
                                            );
                                            np1 = [dd.start_p0[0] + sdx, dd.start_p0[1] + sdy];
                                        }
                                        if (np1[0] - dd.start_p0[0])
                                            .hypot(np1[1] - dd.start_p0[1])
                                            >= 0.25
                                        {
                                            dd.cur_p1 = np1;
                                        }
                                    }
                                }
                                action = Some(PlanAction::MoveDrapery {
                                    uid: dd.uid.clone(),
                                    x1: dd.cur_p0[0],
                                    y1: dd.cur_p0[1],
                                    x2: dd.cur_p1[0],
                                    y2: dd.cur_p1[1],
                                    commit: false,
                                });
                            }
                            state.dragging_drapery = Some(dd);
                        }
                    } else if let Some(mut dfp) = state.dragging_focus_point.clone() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let snapped = resolve_point(camera, pos);
                            let mut next = proj.unproject(snapped, dfp.cur_pos);
                            next[2] = next[2].max(0.0);
                            dfp.cur_pos = next;
                            action = Some(PlanAction::MoveFocusPoint {
                                uid: dfp.uid.clone(),
                                pos: next,
                                commit: false,
                            });
                            state.dragging_focus_point = Some(dfp);
                        }
                    } else if let Some(mut da) = state.dragging_annotation.clone() {
                        if let Some(pos) = response.interact_pointer_pos() {
                            match da.handle {
                                Some(hi) if hi < da.cur_points.len() => {
                                    let (snapped_pt, _, _) = snap_plan_object(camera, pos);
                                    da.cur_points[hi] = snapped_pt;
                                }
                                _ => {
                                    let cur = resolve_point(camera, pos);
                                    let du = cur[0] - da.grab_world[0];
                                    let dv = cur[1] - da.grab_world[1];
                                    da.cur_points = da
                                        .start_points
                                        .iter()
                                        .map(|&p| [p[0] + du, p[1] + dv])
                                        .collect();
                                }
                            }
                            action = Some(PlanAction::MoveAnnotation {
                                uid: da.uid.clone(),
                                points: da.cur_points.clone(),
                                commit: false,
                            });
                            state.dragging_annotation = Some(da);
                        }
                    } else if let Some((start, _)) = state.marquee {
                        if let Some(pos) = response.interact_pointer_pos() {
                            state.marquee = Some((start, pos));
                        }
                    } else {
                        camera.pan_px(response.drag_delta());
                    }
                }
                if response.drag_stopped_by(egui::PointerButton::Primary) {
                    if let Some(grp) = state.dragging_group.take() {
                        state.align_guides = (None, None);
                        action = Some(PlanAction::SetPositions {
                            updates: grp.current_positions(),
                            commit: true,
                        });
                    } else if let Some(dp) = state.dragging_pipe.take() {
                        action = Some(PlanAction::MovePipe {
                            uid: dp.uid,
                            p0: dp.cur_p0,
                            p1: dp.cur_p1,
                            commit: true,
                        });
                    } else if let Some(dd) = state.dragging_drapery.take() {
                        action = Some(PlanAction::MoveDrapery {
                            uid: dd.uid,
                            x1: dd.cur_p0[0],
                            y1: dd.cur_p0[1],
                            x2: dd.cur_p1[0],
                            y2: dd.cur_p1[1],
                            commit: true,
                        });
                    } else if let Some(dfp) = state.dragging_focus_point.take() {
                        action = Some(PlanAction::MoveFocusPoint {
                            uid: dfp.uid,
                            pos: dfp.cur_pos,
                            commit: true,
                        });
                    } else if let Some(da) = state.dragging_annotation.take() {
                        action = Some(PlanAction::MoveAnnotation {
                            uid: da.uid,
                            points: da.cur_points,
                            commit: true,
                        });
                    } else if let Some((a, b)) = state.marquee.take() {
                        let mrect = egui::Rect::from_two_pos(a, b);
                        let picked =
                            pick_fixtures_in_rect(mrect, camera, rect, &interactive_fixtures, proj);
                        for id in picked {
                            if !selected_fixtures.contains(&id) {
                                selected_fixtures.push(id);
                            }
                        }
                    }
                }
                if response.double_clicked_by(egui::PointerButton::Primary)
                    && proj == PlanProjection::Top
                {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let raw = camera.screen_to_world(pos, rect);
                        if let Some((pidx, _, _)) =
                            snap_to_detected_pipe(raw, &detected_pipes, 0.30)
                        {
                            let pipe = &detected_pipes[pidx];
                            if !multi_mod {
                                selected_fixtures.clear();
                            }
                            for f in &interactive_fixtures {
                                if (f.position.y - pipe.y).abs() <= 0.35
                                    && (f.position.z - pipe.z).abs() <= 0.6
                                    && !selected_fixtures.contains(&f.id)
                                {
                                    selected_fixtures.push(f.id.clone());
                                }
                            }
                        }
                    }
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        match pick_fixture_at(pos, camera, rect, &interactive_fixtures, proj, 22.0) {
                            Some((fid, _)) => {
                                if multi_mod {
                                    if let Some(idx) =
                                        selected_fixtures.iter().position(|id| id == &fid)
                                    {
                                        selected_fixtures.remove(idx);
                                    } else {
                                        selected_fixtures.push(fid);
                                    }
                                } else {
                                    selected_fixtures.clear();
                                    selected_fixtures.push(fid);
                                }
                            }
                            None => {
                                if !multi_mod {
                                    selected_fixtures.clear();
                                    let hit_fp = pick_focus_point_at(
                                        pos,
                                        camera,
                                        rect,
                                        &interactive_focus_points,
                                        proj,
                                        18.0,
                                    )
                                    .map(|i| interactive_focus_points[i].uid.clone());
                                    if hit_fp.is_some() {
                                        action = Some(PlanAction::SelectFocusPoint { uid: hit_fp });
                                    } else {
                                        let hit_explicit = pick_explicit_pipe_at(
                                            pos,
                                            camera,
                                            rect,
                                            &interactive_pipes,
                                            proj,
                                        )
                                        .map(|(pidx, _)| interactive_pipes[pidx].uid.clone());
                                        if hit_explicit.is_some() {
                                            action =
                                                Some(PlanAction::SelectPipe { uid: hit_explicit });
                                        } else {
                                            let hit_drap = pick_drapery_at(
                                                pos,
                                                camera,
                                                rect,
                                                &interactive_draperies,
                                                proj,
                                            )
                                            .map(|(didx, _)| interactive_draperies[didx].uid.clone());
                                            if hit_drap.is_some() {
                                                action = Some(PlanAction::SelectDrapery {
                                                    uid: hit_drap,
                                                });
                                            } else if let Some((aidx, _)) = pick_annotation_at(
                                                pos,
                                                camera,
                                                rect,
                                                &interactive_annotations,
                                                14.0,
                                            ) {
                                                action = Some(PlanAction::SelectAnnotation {
                                                    uid: Some(
                                                        interactive_annotations[aidx].uid.clone(),
                                                    ),
                                                });
                                            } else {
                                                action = Some(PlanAction::ClearSelection);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
            PlanTool::Insert => {
                if response.clicked_by(egui::PointerButton::Secondary) {
                    state.insert_anchor = None;
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let snapped = resolve_point(camera, pos);
                        let (mut aligned, _, _) = if alt_held {
                            (snapped, None, None)
                        } else {
                            find_alignment_guides("", snapped, &patch.fixtures, proj, 0.12)
                        };
                        let mut insert_z = state.insert_height_z;
                        if !alt_held && proj == PlanProjection::Top {
                            if let Some((_, snapped_xy, pz)) =
                                snap_to_explicit_pipe(aligned, &snappable_pipes, 0.25)
                            {
                                aligned = snapped_xy;
                                insert_z = pz;
                            } else if let Some((_, py, pz)) =
                                snap_to_detected_pipe(aligned, &detected_pipes, 0.22)
                            {
                                aligned[1] = py;
                                insert_z = pz;
                            }
                        }
                        let world_pos = proj.unproject(aligned, [0.0, 0.0, insert_z]);
                        match state.insert_mode {
                            InsertMode::Single => {
                                action = Some(PlanAction::InsertFixture {
                                    position: world_pos,
                                    focus_point: None,
                                    orientation: None,
                                });
                            }
                            InsertMode::Orient => {
                                if let Some(anchor) = state.insert_anchor.take() {
                                    let dx = world_pos[0] - anchor[0];
                                    let dy = world_pos[1] - anchor[1];
                                    let (focus_point, orientation) = if dx.hypot(dy) < 0.05 {
                                        (None, None)
                                    } else if preview_fix.as_ref().is_some_and(|f| {
                                        f.fixture_type == viz_core::FixtureType::MovingHead
                                            || f.is_atmospheric()
                                    }) {
                                        let yaw_deg = (dy.atan2(dx)
                                            - std::f32::consts::FRAC_PI_2)
                                            .to_degrees();
                                        (None, Some([yaw_deg, 0.0, 0.0]))
                                    } else {
                                        (
                                            Some([world_pos[0], world_pos[1], state.focus_height_z]),
                                            None,
                                        )
                                    };
                                    action = Some(PlanAction::InsertFixture {
                                        position: anchor,
                                        focus_point,
                                        orientation,
                                    });
                                } else {
                                    state.insert_anchor = Some(world_pos);
                                }
                            }
                            InsertMode::Line => {
                                if let Some(anchor) = state.insert_anchor.take() {
                                    let count = state.insert_line_count.clamp(2, 32);
                                    let positions =
                                        distribute_line_positions(anchor, world_pos, count);
                                    action = Some(PlanAction::InsertFixturesBatch { positions });
                                } else {
                                    state.insert_anchor = Some(world_pos);
                                }
                            }
                        }
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    camera.pan_px(response.drag_delta());
                }
            }
            PlanTool::InsertPipe => {
                if response.clicked_by(egui::PointerButton::Secondary) {
                    state.pipe_insert_anchor = None;
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let snapped = resolve_point(camera, pos);
                        let world_pos = proj.unproject(snapped, [0.0, 0.0, state.insert_height_z]);
                        let use_fixed = state.pipe_insert_mode == PipeInsertMode::Fixed;
                        if use_fixed {
                            let (p0, p1) = compute_pipe_fixed(
                                world_pos,
                                state.pipe_insert_length,
                                state.pipe_insert_angle_deg,
                            );
                            action = Some(PlanAction::InsertPipe { p0, p1 });
                        } else if let Some(anchor) = state.pipe_insert_anchor.take() {
                            let (p0, p1) = compute_pipe_span(
                                anchor,
                                world_pos,
                                shift_held && proj == PlanProjection::Top,
                            );
                            action = Some(PlanAction::InsertPipe { p0, p1 });
                        } else {
                            state.pipe_insert_anchor = Some(world_pos);
                        }
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    camera.pan_px(response.drag_delta());
                }
            }
            PlanTool::InsertDrapery => {
                if response.clicked_by(egui::PointerButton::Secondary) {
                    state.drapery_insert_anchor = None;
                } else if response.clicked_by(egui::PointerButton::Primary)
                    && proj == PlanProjection::Top
                {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let snapped = resolve_point(camera, pos);
                        let (def_color, def_opacity) = match state.drapery_insert_kind {
                            viz_core::DraperyKind::Cyc => ("#e8e8ec".to_string(), 1.0),
                            viz_core::DraperyKind::Scrim => ("#8a92a4".to_string(), 0.45),
                            _ => ("#141418".to_string(), 1.0),
                        };
                        let use_fixed = state.drapery_insert_mode == PipeInsertMode::Fixed;
                        if use_fixed {
                            let (p0, p1) = compute_pipe_fixed(
                                [snapped[0], snapped[1], state.drapery_insert_z_top],
                                state.drapery_insert_length,
                                state.drapery_insert_angle_deg,
                            );
                            action = Some(PlanAction::InsertDrapery {
                                x1: p0[0],
                                y1: p0[1],
                                x2: p1[0],
                                y2: p1[1],
                                kind: state.drapery_insert_kind,
                                z_top: state.drapery_insert_z_top,
                                height: state.drapery_insert_height,
                                pleated: state.drapery_insert_pleated,
                                color: def_color,
                                opacity: def_opacity,
                                mirror_pair: state.drapery_insert_mirror_pair
                                    && state.drapery_insert_kind == viz_core::DraperyKind::Leg,
                            });
                        } else if let Some(anchor) = state.drapery_insert_anchor.take() {
                            let (p0, p1) = compute_pipe_span(
                                [anchor[0], anchor[1], state.drapery_insert_z_top],
                                [snapped[0], snapped[1], state.drapery_insert_z_top],
                                shift_held,
                            );
                            action = Some(PlanAction::InsertDrapery {
                                x1: p0[0],
                                y1: p0[1],
                                x2: p1[0],
                                y2: p1[1],
                                kind: state.drapery_insert_kind,
                                z_top: state.drapery_insert_z_top,
                                height: state.drapery_insert_height,
                                pleated: state.drapery_insert_pleated,
                                color: def_color,
                                opacity: def_opacity,
                                mirror_pair: state.drapery_insert_mirror_pair
                                    && state.drapery_insert_kind == viz_core::DraperyKind::Leg,
                            });
                        } else {
                            state.drapery_insert_anchor = Some(snapped);
                        }
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    camera.pan_px(response.drag_delta());
                }
            }
            PlanTool::Number => {
                if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some((fid, _)) =
                            pick_fixture_at(pos, camera, rect, &interactive_fixtures, proj, 22.0)
                        {
                            if fid.starts_with("plot:") {
                                action = Some(PlanAction::NumberFixture { fixture_id: fid });
                            }
                        }
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    camera.pan_px(response.drag_delta());
                }
            }
            PlanTool::Focus => {
                let selected_items: Vec<(String, [f32; 3])> = selected_fixtures
                    .iter()
                    .filter_map(|id| {
                        patch
                            .fixtures
                            .iter()
                            .find(|f| &f.id == id)
                            .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                    })
                    .collect();
                let focus_world_at = |pt: [f32; 2]| -> [f32; 3] {
                    let base = selected_items
                        .last()
                        .and_then(|(id, _)| patch.fixtures.iter().find(|f| &f.id == id))
                        .map(|f| [f.focus_point.x, f.focus_point.y, state.focus_height_z])
                        .unwrap_or([0.0, 0.0, state.focus_height_z]);
                    proj.unproject(pt, base)
                };
                if response.clicked_by(egui::PointerButton::Secondary) {
                    state.focus_spread_anchor = None;
                    state.focus_preview.clear();
                    state.focus_create_mode = false;
                } else if state.focus_create_mode {
                    if response.clicked_by(egui::PointerButton::Primary) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let raw = camera.screen_to_world(pos, rect);
                            let pt = snap_world_point(raw, settings.snap, alt_held);
                            let mut target = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
                            target[2] = target[2].max(0.0);
                            action = Some(PlanAction::InsertFocusPoint { pos: target });
                        }
                    }
                } else if response.double_clicked_by(egui::PointerButton::Primary)
                    && proj == PlanProjection::Top
                {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let raw = camera.screen_to_world(pos, rect);
                        if let Some((pidx, _, _)) =
                            snap_to_detected_pipe(raw, &detected_pipes, 0.30)
                        {
                            let pipe = &detected_pipes[pidx];
                            if !multi_mod {
                                selected_fixtures.clear();
                            }
                            for f in &interactive_fixtures {
                                if (f.position.y - pipe.y).abs() <= 0.35
                                    && (f.position.z - pipe.z).abs() <= 0.6
                                    && !selected_fixtures.contains(&f.id)
                                {
                                    selected_fixtures.push(f.id.clone());
                                }
                            }
                            state.focus_spread_anchor = None;
                            state.focus_preview.clear();
                        }
                    }
                } else if !selected_items.is_empty() {
                    if state.focus_mode == FocusMode::Spread {
                        if response.clicked_by(egui::PointerButton::Primary) {
                            if let Some(pos) = response.interact_pointer_pos() {
                                if state.focus_spread_anchor.is_none() {
                                    if let Some((picked, _)) = pick_fixture_at(
                                        pos,
                                        camera,
                                        rect,
                                        &interactive_fixtures,
                                        proj,
                                        18.0,
                                    ) {
                                        if multi_mod {
                                            if let Some(i) = selected_fixtures
                                                .iter()
                                                .position(|s| s == &picked)
                                            {
                                                selected_fixtures.remove(i);
                                            } else {
                                                selected_fixtures.push(picked);
                                            }
                                        } else {
                                            selected_fixtures.clear();
                                            selected_fixtures.push(picked);
                                        }
                                        state.focus_preview.clear();
                                    } else {
                                        let raw = camera.screen_to_world(pos, rect);
                                        let pt = snap_world_point(raw, settings.snap, alt_held);
                                        state.focus_spread_anchor = Some(focus_world_at(pt));
                                    }
                                } else if let Some(anchor) = state.focus_spread_anchor.take() {
                                    let raw = camera.screen_to_world(pos, rect);
                                    let pt = snap_world_point(raw, settings.snap, alt_held);
                                    let end = focus_world_at(pt);
                                    let updates = compute_multi_focus_targets(
                                        &selected_items,
                                        FocusMode::Spread,
                                        anchor,
                                        Some(end),
                                    );
                                    state.focus_preview.clear();
                                    action = Some(PlanAction::SetFocus {
                                        updates,
                                        commit: true,
                                    });
                                }
                            }
                        }
                    } else if response.dragged_by(egui::PointerButton::Primary) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            let raw = camera.screen_to_world(pos, rect);
                            let pt = snap_world_point(raw, settings.snap, alt_held);
                            let target = focus_world_at(pt);
                            let updates = compute_multi_focus_targets(
                                &selected_items,
                                state.focus_mode,
                                target,
                                None,
                            );
                            state.focus_preview = updates.clone();
                            action = Some(PlanAction::SetFocus {
                                updates,
                                commit: false,
                            });
                        }
                    } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                        if !state.focus_preview.is_empty() {
                            let updates = std::mem::take(&mut state.focus_preview);
                            action = Some(PlanAction::SetFocus {
                                updates,
                                commit: true,
                            });
                        }
                    } else if response.clicked_by(egui::PointerButton::Primary) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            if let Some((picked, _)) =
                                pick_fixture_at(pos, camera, rect, &interactive_fixtures, proj, 18.0)
                            {
                                if multi_mod {
                                    if let Some(i) =
                                        selected_fixtures.iter().position(|s| s == &picked)
                                    {
                                        selected_fixtures.remove(i);
                                    } else {
                                        selected_fixtures.push(picked);
                                    }
                                } else {
                                    selected_fixtures.clear();
                                    selected_fixtures.push(picked);
                                }
                                state.focus_preview.clear();
                            } else if let Some(fp_idx) = pick_focus_point_at(
                                pos,
                                camera,
                                rect,
                                &interactive_focus_points,
                                proj,
                                18.0,
                            ) {
                                let fp = &interactive_focus_points[fp_idx];
                                state.focus_preview.clear();
                                action = Some(PlanAction::LinkFixturesToFocusPoint {
                                    fixture_ids: selected_items
                                        .iter()
                                        .map(|(id, _)| id.clone())
                                        .collect(),
                                    focus_point_uid: fp.uid.clone(),
                                    focus_pos: fp.pos(),
                                });
                            } else {
                                let raw = camera.screen_to_world(pos, rect);
                                let pt = snap_world_point(raw, settings.snap, alt_held);
                                let target = focus_world_at(pt);
                                let updates = compute_multi_focus_targets(
                                    &selected_items,
                                    state.focus_mode,
                                    target,
                                    None,
                                );
                                state.focus_preview.clear();
                                action = Some(PlanAction::SetFocus {
                                    updates,
                                    commit: true,
                                });
                            }
                        }
                    }
                } else {
                    // Nothing selected yet in Focus tool: allow marquee drag or click to select
                    if response.drag_started_by(egui::PointerButton::Primary) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            state.marquee = Some((pos, pos));
                        }
                    } else if response.dragged_by(egui::PointerButton::Primary) {
                        if let Some((start, _)) = state.marquee {
                            if let Some(pos) = response.interact_pointer_pos() {
                                state.marquee = Some((start, pos));
                            }
                        }
                    } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                        if let Some((a, b)) = state.marquee.take() {
                            let mrect = egui::Rect::from_two_pos(a, b);
                            let picked = pick_fixtures_in_rect(
                                mrect,
                                camera,
                                rect,
                                &interactive_fixtures,
                                proj,
                            );
                            for id in picked {
                                if !selected_fixtures.contains(&id) {
                                    selected_fixtures.push(id);
                                }
                            }
                        }
                    } else if response.clicked_by(egui::PointerButton::Primary) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            if let Some((fid, _)) = pick_fixture_at(
                                pos,
                                camera,
                                rect,
                                &interactive_fixtures,
                                proj,
                                22.0,
                            ) {
                                selected_fixtures.clear();
                                selected_fixtures.push(fid);
                            }
                        }
                    }
                }
            }
            PlanTool::Ruler => {
                let sample_pt = |pos: egui::Pos2| -> [f32; 2] {
                    if !alt_held {
                        if let Some((_, fp)) =
                            pick_fixture_at(pos, camera, rect, &snappable_fixtures, proj, 16.0)
                        {
                            return proj.project(fp);
                        }
                    }
                    resolve_point(camera, pos)
                };
                if response.drag_started_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let p = sample_pt(pos);
                        state.ruler = Some((p, p));
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    if let (Some((start, _)), Some(pos)) =
                        (state.ruler, response.interact_pointer_pos())
                    {
                        state.ruler = Some((start, sample_pt(pos)));
                    }
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    state.ruler = None;
                }
            }
            PlanTool::Annotate => {
                let kind = state.annotate_kind;
                let finish_multi = response.clicked_by(egui::PointerButton::Secondary)
                    || ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape));
                if finish_multi {
                    if kind.is_multi_point() && state.annotate_points.len() >= 2 {
                        let pts = std::mem::take(&mut state.annotate_points);
                        action = Some(PlanAction::InsertAnnotation {
                            kind,
                            points: pts,
                            offset: state.annotate_offset,
                            diameter: state.annotate_diameter,
                            elevation_z: None,
                            text: state.annotate_text.clone(),
                            projection: proj_str.to_string(),
                        });
                    } else {
                        state.annotate_points.clear();
                    }
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let (pt, snapped_z, _) = snap_plan_object(camera, pos);
                        if kind.is_multi_point() {
                            state.annotate_points.push(pt);
                        } else {
                            state.annotate_points.push(pt);
                            if state.annotate_points.len() >= kind.required_clicks() {
                                let pts = std::mem::take(&mut state.annotate_points);
                                let elev_z = (kind == viz_core::AnnotationKind::DimElevation
                                    && proj == PlanProjection::Top)
                                    .then_some(snapped_z.unwrap_or(state.annotate_elevation_z));
                                action = Some(PlanAction::InsertAnnotation {
                                    kind,
                                    points: pts,
                                    offset: state.annotate_offset,
                                    diameter: state.annotate_diameter,
                                    elevation_z: elev_z,
                                    text: state.annotate_text.clone(),
                                    projection: proj_str.to_string(),
                                });
                            }
                        }
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    camera.pan_px(response.drag_delta());
                }
            }
        }
    }

    // Zoom (wheel + touchpad pinch)
    if response.hovered() {
        let (scroll, zoom_delta, modifiers, pointer) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers,
                i.pointer.hover_pos(),
            )
        });
        let anchor = pointer.unwrap_or_else(|| rect.center());
        if (zoom_delta - 1.0).abs() > 1e-4 {
            camera.zoom_at(zoom_delta, anchor, rect);
        } else if scroll.length_sq() > 1e-4 {
            if modifiers.shift {
                camera.pan_px(scroll);
            } else if scroll.y.abs() > 0.01 {
                let factor = (scroll.y * 0.0025).exp();
                camera.zoom_at(factor, anchor, rect);
            }
        }
    }

    let pal = PlanPalette::for_theme(settings.paper_theme);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg);

    // 1. Stage fill & metric grid (drawn beneath underlay so opaque stage_fill never hides DWG/PDF)
    let mut deferred_stage_border: Option<(egui::Rect, f32, f32, f32)> = None;
    if stage_st.visible {
        let half_w = patch.stage.width * 0.5;
        let half_d = patch.stage.depth * 0.5;
        let max_h = patch
            .fixtures
            .iter()
            .map(|f| f.position.z + 1.0)
            .fold(8.0f32, f32::max);
        let (u_min, u_max, v_min, v_max) = match proj {
            PlanProjection::Top => (-half_w, half_w, -half_d, half_d),
            PlanProjection::Front => (-half_w, half_w, 0.0, max_h),
            PlanProjection::Side => (-half_d, half_d, 0.0, max_h),
        };
        let tl = camera.world_to_screen([u_min, v_max], rect);
        let br = camera.world_to_screen([u_max, v_min], rect);
        let stage_rect = egui::Rect::from_two_pos(tl, br);
        let sa = stage_st.alpha;
        if patch.stage.enabled && proj == PlanProjection::Top {
            painter.rect_filled(stage_rect, 0.0, pal.stage_fill.gamma_multiply(sa));
        }

        let spacing = patch.stage.grid_spacing.max(0.25);
        let u0 = (u_min / spacing).floor() as i32;
        let u1 = (u_max / spacing).ceil() as i32;
        let v0 = (v_min / spacing).floor() as i32;
        let v1 = (v_max / spacing).ceil() as i32;

        // GPU-cached metric grid & axes (SLOT_STAGE_GRID)
        let mut gh = DefaultHasher::new();
        u_min.to_bits().hash(&mut gh);
        u_max.to_bits().hash(&mut gh);
        v_min.to_bits().hash(&mut gh);
        v_max.to_bits().hash(&mut gh);
        spacing.to_bits().hash(&mut gh);
        settings.paper_theme.hash(&mut gh);
        let grid_key = gh.finish();
        if state.grid_mesh_key != Some(grid_key) || state.grid_mesh_verts.is_none() {
            let minor_rgba = pal.grid_minor.to_array();
            let axis_x_rgba = pal.axis_x.to_array();
            let axis_y_rgba = pal.axis_y.to_array();
            let cap = ((u1 - u0 + 1).max(0) + (v1 - v0 + 1).max(0)) as usize * 2;
            let mut gverts = Vec::with_capacity(cap);
            for iu in u0..=u1 {
                let u = iu as f32 * spacing;
                let col = if iu == 0 { axis_y_rgba } else { minor_rgba };
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u, v_min], col));
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u, v_max], col));
            }
            for iv in v0..=v1 {
                let v = iv as f32 * spacing;
                let col = if iv == 0 { axis_x_rgba } else { minor_rgba };
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u_min, v], col));
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u_max, v], col));
            }
            state.grid_mesh_key = Some(grid_key);
            state.grid_mesh_verts = Some(Arc::new(gverts));
        }
        if let Some(gverts) = &state.grid_mesh_verts {
            if !gverts.is_empty() {
                painter.add(viz_render::plan_lines_paint_callback(
                    rect,
                    viz_render::PlanLinesScene {
                        slot: viz_render::SLOT_STAGE_GRID,
                        cache_key: grid_key,
                        vertices: Arc::clone(gverts),
                        origin: [0.0, 0.0],
                        scale: [1.0, 1.0],
                        rotation_deg: 0.0,
                        cam_center: camera.center,
                        pixels_per_meter: camera.pixels_per_meter,
                        rect_size: [rect.width(), rect.height()],
                        alpha: sa,
                    },
                ));
            }
        }
        if camera.pixels_per_meter * spacing >= 26.0 {
            for iu in u0..=u1 {
                let u = iu as f32 * spacing;
                let p0 = camera.world_to_screen([u, v_min], rect);
                painter.text(
                    egui::pos2(p0.x, stage_rect.bottom() + 4.0),
                    egui::Align2::CENTER_TOP,
                    format!("{u:.0}m"),
                    egui::FontId::monospace(9.5),
                    pal.text_muted.gamma_multiply(sa),
                );
            }
            for iv in v0..=v1 {
                let v = iv as f32 * spacing;
                let p0 = camera.world_to_screen([u_min, v], rect);
                painter.text(
                    egui::pos2(stage_rect.left() - 4.0, p0.y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{v:.0}m"),
                    egui::FontId::monospace(9.5),
                    pal.text_muted.gamma_multiply(sa),
                );
            }
        }
        if patch.stage.enabled {
            deferred_stage_border = Some((stage_rect, u_min, u_max, sa));
        }
    }

    // 1b. Calibrated background underlay (PDF / PNG / JPG or DXF / DWG vector) above stage fill & grid
    if proj == PlanProjection::Top && underlay_st.visible {
        if let Some(ul) = patch.underlay.as_ref() {
            if let Some((tex_id, [pw, ph])) = underlay_tex {
                let corners = crate::underlay::underlay_corners_world(ul, pw, ph);
                let sc: [egui::Pos2; 4] = [
                    camera.world_to_screen(corners[0], rect),
                    camera.world_to_screen(corners[1], rect),
                    camera.world_to_screen(corners[2], rect),
                    camera.world_to_screen(corners[3], rect),
                ];
                let alpha = (underlay_st.alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                let tint = egui::Color32::from_white_alpha(alpha);
                let uvs = [
                    egui::pos2(0.0, 0.0),
                    egui::pos2(1.0, 0.0),
                    egui::pos2(1.0, 1.0),
                    egui::pos2(0.0, 1.0),
                ];
                let mut mesh = egui::Mesh::with_texture(tex_id);
                for i in 0..4 {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: sc[i],
                        uv: uvs[i],
                        color: tint,
                    });
                }
                mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                painter.add(egui::Shape::mesh(mesh));
            } else if let Some((cache_key, verts)) = dxf_gpu_cache {
                if !verts.is_empty() {
                    painter.add(viz_render::plan_lines_paint_callback(
                        rect,
                        viz_render::PlanLinesScene {
                            slot: viz_render::SLOT_DXF_UNDERLAY,
                            cache_key,
                            vertices: verts,
                            origin: ul.origin,
                            scale: [ul.scale_x.max(1e-6), ul.scale_y.max(1e-6)],
                            rotation_deg: ul.rotation_deg,
                            cam_center: camera.center,
                            pixels_per_meter: camera.pixels_per_meter,
                            rect_size: [rect.width(), rect.height()],
                            alpha: underlay_st.alpha,
                        },
                    ));
                }
            }
        }
    }

    // 1c. Stage border outline drawn above the underlay for clear spatial reference
    if let Some((stage_rect, u_min, u_max, sa)) = deferred_stage_border {
        if proj == PlanProjection::Top {
            painter.rect_stroke(
                stage_rect,
                0.0,
                egui::Stroke::new(1.5, pal.stage_border.gamma_multiply(sa)),
                egui::StrokeKind::Middle,
            );
        } else {
            let fl0 = camera.world_to_screen([u_min, 0.0], rect);
            let fl1 = camera.world_to_screen([u_max, 0.0], rect);
            painter.line_segment(
                [fl0, fl1],
                egui::Stroke::new(2.0, pal.stage_border.gamma_multiply(sa)),
            );
        }
    }

    // 2. Scenery 2D wireframe projection (decoupled 3D edge cache + async worker for >60k tris)
    if settings.show_scenery && scenery_st.visible && !scenery.is_empty() {
        let mut gh = DefaultHasher::new();
        (Arc::as_ptr(scenery) as usize).hash(&mut gh);
        scenery.len().hash(&mut gh);
        for m in scenery.iter() {
            m.layer.hash(&mut gh);
            m.vertices.len().hash(&mut gh);
            m.indices.len().hash(&mut gh);
        }
        let geom_key = gh.finish();

        // Poll any in-flight background edge extraction worker
        if let Some((pend_key, rx)) = &state.scenery_edges_pending {
            match rx.try_recv() {
                Ok((done_key, edges_3d)) => {
                    state.scenery_edges_pending = None;
                    if done_key == geom_key {
                        state.scenery_edges_key = Some(done_key);
                        state.scenery_edges_3d = Some(edges_3d);
                        state.scenery_mesh_key = None;
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    state.scenery_edges_pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if *pend_key != geom_key {
                        state.scenery_edges_pending = None;
                    }
                }
            }
        }

        if state.scenery_edges_key != Some(geom_key) {
            let total_tris: usize = scenery.iter().map(|m| m.indices.len() / 3).sum();
            if total_tris <= SCENERY_EDGES_ASYNC_TRIS {
                state.scenery_edges_pending = None;
                state.scenery_edges_key = Some(geom_key);
                state.scenery_edges_3d = Some(Arc::new(extract_all_scenery_edges(scenery)));
                state.scenery_mesh_key = None;
            } else if state
                .scenery_edges_pending
                .as_ref()
                .is_none_or(|(k, _)| *k != geom_key)
            {
                let (tx, rx) = mpsc::channel();
                let sc_arc = Arc::clone(scenery);
                let ctx = ui.ctx().clone();
                state.scenery_edges_pending = Some((geom_key, rx));
                std::thread::spawn(move || {
                    let edges = Arc::new(extract_all_scenery_edges(&sc_arc));
                    let _ = tx.send((geom_key, edges));
                    ctx.request_repaint();
                });
            }
        }

        let mut sh = DefaultHasher::new();
        geom_key.hash(&mut sh);
        proj_cache_idx(proj).hash(&mut sh);
        settings.paper_theme.hash(&mut sh);
        if let Some(edges_3d) = &state.scenery_edges_3d {
            for (layer_id, _) in edges_3d.iter() {
                let st =
                    patch.resolve_layer(layer_id, &settings.active_layer, settings.layer_options);
                layer_id.hash(&mut sh);
                st.visible.hash(&mut sh);
                st.alpha.to_bits().hash(&mut sh);
            }
        }
        let sc_key = sh.finish();

        if state.scenery_edges_key == Some(geom_key) {
            if let Some(edges_3d) = &state.scenery_edges_3d {
                if state.scenery_mesh_key != Some(sc_key) || state.scenery_mesh_verts.is_none() {
                    let sverts = project_scenery_edges_2d(
                        edges_3d,
                        proj,
                        pal.scenery,
                        patch,
                        &settings.active_layer,
                        settings.layer_options,
                    );
                    state.scenery_mesh_key = Some(sc_key);
                    state.scenery_mesh_verts = Some(Arc::new(sverts));
                }
            }
        }

        if state.scenery_mesh_key == Some(sc_key) {
            if let Some(sverts) = &state.scenery_mesh_verts {
                if !sverts.is_empty() {
                    painter.add(viz_render::plan_lines_paint_callback(
                        rect,
                        viz_render::PlanLinesScene {
                            slot: viz_render::SLOT_MVR_SCENERY,
                            cache_key: sc_key,
                            vertices: Arc::clone(sverts),
                            origin: [0.0, 0.0],
                            scale: [1.0, 1.0],
                            rotation_deg: 0.0,
                            cam_center: camera.center,
                            pixels_per_meter: camera.pixels_per_meter,
                            rect_size: [rect.width(), rect.height()],
                            alpha: scenery_st.alpha,
                        },
                    ));
                }
            }
        } else if state.scenery_edges_pending.is_some() {
            let badge_pos = rect.left_top() + egui::vec2(10.0, 10.0);
            let badge_rect = egui::Rect::from_min_size(badge_pos, egui::vec2(196.0, 20.0));
            painter.rect_filled(badge_rect, 4.0, pal.bg.gamma_multiply(0.90));
            painter.rect_stroke(
                badge_rect,
                4.0,
                egui::Stroke::new(1.0, pal.stage_border.gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
            painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Building 2D scenery wireframe…",
                egui::FontId::proportional(11.0),
                pal.text_muted,
            );
        }
    }

    // 2a. Export Page Boundary (dashed drafting sheet outline)
    if settings.show_page_frame && ann_st.visible {
        let (pc, [sw_m, sh_m], denom) = compute_page_frame_meters(
            settings.page_paper,
            settings.page_scale_denom,
            &patch.stage,
            &patch.fixtures,
            proj,
        );
        let tl = camera.world_to_screen([pc[0] - sw_m * 0.5, pc[1] + sh_m * 0.5], rect);
        let br = camera.world_to_screen([pc[0] + sw_m * 0.5, pc[1] - sh_m * 0.5], rect);
        let sheet_rect = egui::Rect::from_two_pos(tl, br);
        let frame_col = pal.stage_border.gamma_multiply(0.55);
        let f_stroke = egui::Stroke::new(1.1, frame_col);
        draw_dashed_line(&painter, sheet_rect.left_top(), sheet_rect.right_top(), f_stroke, 8.0, 5.0);
        draw_dashed_line(&painter, sheet_rect.right_top(), sheet_rect.right_bottom(), f_stroke, 8.0, 5.0);
        draw_dashed_line(&painter, sheet_rect.right_bottom(), sheet_rect.left_bottom(), f_stroke, 8.0, 5.0);
        draw_dashed_line(&painter, sheet_rect.left_bottom(), sheet_rect.left_top(), f_stroke, 8.0, 5.0);
        // Subtle printable inner margin
        let margin_px = 0.012 * denom as f32 * camera.pixels_per_meter;
        if sheet_rect.width() > margin_px * 3.0 && sheet_rect.height() > margin_px * 4.0 {
            let inner = egui::Rect::from_min_max(
                sheet_rect.min + egui::vec2(margin_px, margin_px),
                sheet_rect.max - egui::vec2(margin_px, margin_px * 2.1),
            );
            painter.rect_stroke(
                inner,
                0.0,
                egui::Stroke::new(0.7, pal.grid_minor.gamma_multiply(0.8)),
                egui::StrokeKind::Inside,
            );
        }
        painter.text(
            sheet_rect.left_top() + egui::vec2(5.0, 3.0),
            egui::Align2::LEFT_TOP,
            format!(
                "{} · 1:{denom} · {sw_m:.1}×{sh_m:.1} m",
                paper_label(settings.page_paper)
            ),
            egui::FontId::monospace(9.0),
            frame_col,
        );
    }

    // 2a. Parametric drapery (legs, borders, curtains, cycs, scrims)
    if settings.show_drapery && !patch.draperies.is_empty() {
        let sel_accent = egui::Color32::from_rgb(215, 130, 235);
        for d in &patch.draperies {
            let d_st = get_layer_state(d.effective_layer());
            if !d_st.visible {
                continue;
            }
            let mut eff = d.clone();
            if let Some(dd) = state.dragging_drapery.as_ref().filter(|dd| dd.uid == d.uid) {
                eff.x1 = dd.cur_p0[0];
                eff.y1 = dd.cur_p0[1];
                eff.x2 = dd.cur_p1[0];
                eff.y2 = dd.cur_p1[1];
            }
            let is_sel = selected_drapery == Some(d.uid.as_str());
            let base_col = if is_sel {
                sel_accent
            } else {
                let rgb = parse_hex_color(&eff.color);
                let lum = rgb[0] * 0.299 + rgb[1] * 0.587 + rgb[2] * 0.114;
                let col = if !settings.paper_theme && lum < 0.25 {
                    egui::Color32::from_rgb(155, 162, 182)
                } else if settings.paper_theme && lum > 0.78 {
                    egui::Color32::from_rgb(90, 102, 122)
                } else {
                    egui::Color32::from_rgb(
                        (rgb[0] * 255.0) as u8,
                        (rgb[1] * 255.0) as u8,
                        (rgb[2] * 255.0) as u8,
                    )
                };
                col.gamma_multiply(d_st.alpha)
            };
            let dashed = matches!(
                eff.kind,
                viz_core::DraperyKind::Border | viz_core::DraperyKind::Scrim
            );
            let width = if is_sel { 2.6 } else { 1.9 };
            let stroke = egui::Stroke::new(width, base_col);
            match proj {
                PlanProjection::Top => {
                    for poly in eff.top_polylines_2d() {
                        let screen_pts: Vec<egui::Pos2> = poly
                            .iter()
                            .map(|&pt| camera.world_to_screen(pt, rect))
                            .collect();
                        if dashed {
                            for pair in screen_pts.windows(2) {
                                draw_dashed_line(&painter, pair[0], pair[1], stroke, 6.0, 4.0);
                            }
                        } else if screen_pts.len() >= 2 {
                            painter.add(egui::Shape::line(screen_pts, stroke));
                        }
                    }
                    let p0 = camera.world_to_screen([eff.x1, eff.y1], rect);
                    let p1 = camera.world_to_screen([eff.x2, eff.y2], rect);
                    if is_sel {
                        for ep in [p0, p1] {
                            let hr = egui::Rect::from_center_size(ep, egui::vec2(7.0, 7.0));
                            painter.rect_filled(hr, 1.0, pal.bg);
                            painter.rect_stroke(
                                hr,
                                1.0,
                                egui::Stroke::new(1.5, sel_accent),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                    if camera.pixels_per_meter >= 18.0 && !eff.name.is_empty() {
                        let mid = camera.world_to_screen(eff.center_2d(), rect);
                        painter.text(
                            mid + egui::vec2(0.0, -9.0),
                            egui::Align2::CENTER_BOTTOM,
                            &eff.name,
                            egui::FontId::proportional(9.5),
                            base_col,
                        );
                    }
                }
                PlanProjection::Front | PlanProjection::Side => {
                    let z_bot = eff.z_bottom();
                    let z_top = eff.z_top;
                    let fill_alpha = (eff.opacity * 0.22 * d_st.alpha).clamp(0.04, 0.35);
                    let fill_col = base_col.gamma_multiply(fill_alpha);
                    for (a, b) in eff.panel_segments_2d() {
                        let s0 = camera.world_to_screen(proj.project([a[0], a[1], z_bot]), rect);
                        let s1 = camera.world_to_screen(proj.project([b[0], b[1], z_top]), rect);
                        let r = egui::Rect::from_two_pos(s0, s1);
                        painter.rect_filled(r, 0.0, fill_col);
                        if dashed {
                            draw_dashed_line(&painter, r.left_top(), r.right_top(), stroke, 6.0, 4.0);
                            draw_dashed_line(&painter, r.right_top(), r.right_bottom(), stroke, 6.0, 4.0);
                            draw_dashed_line(&painter, r.right_bottom(), r.left_bottom(), stroke, 6.0, 4.0);
                            draw_dashed_line(&painter, r.left_bottom(), r.left_top(), stroke, 6.0, 4.0);
                        } else {
                            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
                        }
                    }
                }
            }
        }
    }

    // 2b. Explicit (any orientation / projection) + auto-detected horizontal lighting pipes
    if settings.show_pipes && (!patch.pipes.is_empty() || !detected_pipes.is_empty()) {
        let cyan = egui::Color32::from_rgb(50, 145, 165);
        // Render explicit pipes (respecting each pipe's own layer visibility & alpha)
        for ep in &patch.pipes {
            let p_st = get_layer_state(ep.effective_layer());
            if !p_st.visible {
                continue;
            }
            let drag_ov = state.dragging_pipe.as_ref().filter(|dp| dp.uid == ep.uid);
            let (ep0, ep1) = match drag_ov {
                Some(dp) => (dp.cur_p0, dp.cur_p1),
                None => (ep.p0(), ep.p1()),
            };
            let is_sel_pipe = selected_pipe.is_some_and(|sel| sel == ep.uid);
            let col = if is_sel_pipe || drag_ov.is_some() {
                cyan
            } else {
                pal.stage_border.gamma_multiply(p_st.alpha)
            };
            let bar_stroke = egui::Stroke::new(if is_sel_pipe { 2.6 } else { 2.0 }, col);
            let cap_stroke = egui::Stroke::new(1.5, col);
            let p0 = camera.world_to_screen(proj.project(ep0), rect);
            let p1 = camera.world_to_screen(proj.project(ep1), rect);
            let seg = p1 - p0;
            let seg_len = seg.length();
            if seg_len < 2.0 {
                // Viewed end-on (e.g. X-pipe in Side view or Y-pipe in Front view)
                painter.circle_stroke(p0, 4.5, bar_stroke);
                if is_sel_pipe {
                    painter.circle_filled(p0, 3.0, cyan);
                }
            } else {
                let perp = egui::vec2(-seg.y / seg_len, seg.x / seg_len);
                painter.line_segment([p0 - perp * 1.5, p1 - perp * 1.5], bar_stroke);
                painter.line_segment([p0 + perp * 1.5, p1 + perp * 1.5], bar_stroke);
                painter.line_segment([p0 - perp * 4.5, p0 + perp * 4.5], cap_stroke);
                painter.line_segment([p1 - perp * 4.5, p1 + perp * 4.5], cap_stroke);
                if is_sel_pipe {
                    painter.circle_filled(p0, 3.5, cyan);
                    painter.circle_filled(p1, 3.5, cyan);
                }
            }
            if camera.pixels_per_meter >= 14.0 {
                let z_lbl = if (ep1[2] - ep0[2]).abs() > 0.05 {
                    format!("Z={:.1}..{:.1}m", ep0[2], ep1[2])
                } else {
                    format!("Z={:.2}m", ep0[2])
                };
                let lbl = if !ep.name.is_empty() {
                    format!("{} · {z_lbl}", ep.name)
                } else {
                    z_lbl
                };
                painter.text(
                    p1 + egui::vec2(6.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    lbl,
                    egui::FontId::monospace(9.0),
                    if is_sel_pipe {
                        cyan
                    } else {
                        pal.text_muted.gamma_multiply(p_st.alpha)
                    },
                );
            }
        }
        // Render auto-detected pipes (under the built-in Rigging layer)
        if rigging_st.visible && matches!(proj, PlanProjection::Top | PlanProjection::Front) {
            let col = pal.pipe.gamma_multiply(rigging_st.alpha);
            let bar_stroke = egui::Stroke::new(2.0, col);
            let cap_stroke = egui::Stroke::new(1.5, col);
            for pipe in state.uncovered_auto_pipes_cached(patch) {
                let v = if proj == PlanProjection::Top {
                    pipe.y
                } else {
                    pipe.z
                };
                let p0 = camera.world_to_screen([pipe.x_min, v], rect);
                let p1 = camera.world_to_screen([pipe.x_max, v], rect);
                painter.line_segment(
                    [p0 + egui::vec2(0.0, -1.5), p1 + egui::vec2(0.0, -1.5)],
                    bar_stroke,
                );
                painter.line_segment(
                    [p0 + egui::vec2(0.0, 1.5), p1 + egui::vec2(0.0, 1.5)],
                    bar_stroke,
                );
                painter.line_segment(
                    [p0 + egui::vec2(0.0, -4.5), p0 + egui::vec2(0.0, 4.5)],
                    cap_stroke,
                );
                painter.line_segment(
                    [p1 + egui::vec2(0.0, -4.5), p1 + egui::vec2(0.0, 4.5)],
                    cap_stroke,
                );
                if camera.pixels_per_meter >= 14.0 {
                    painter.text(
                        p1 + egui::vec2(6.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        format!("Z={:.1}m", pipe.z),
                        egui::FontId::monospace(9.0),
                        pal.text_muted.gamma_multiply(rigging_st.alpha),
                    );
                }
            }
        }
    }

    // 2c. Alignment guides during fixture drag
    if state.dragging_group.is_some() {
        let g_stroke = egui::Stroke::new(1.2, pal.guide);
        if let Some(gx) = state.align_guides.0 {
            let sx = camera.world_to_screen([gx, 0.0], rect).x;
            draw_dashed_line(
                &painter,
                egui::pos2(sx, rect.top()),
                egui::pos2(sx, rect.bottom()),
                g_stroke,
                6.0,
                4.0,
            );
        }
        if let Some(gy) = state.align_guides.1 {
            let sy = camera.world_to_screen([0.0, gy], rect).y;
            draw_dashed_line(
                &painter,
                egui::pos2(rect.left(), sy),
                egui::pos2(rect.right(), sy),
                g_stroke,
                6.0,
                4.0,
            );
        }
    }

    // 2c. Named Focus Points (Vectorworks Spotlight crosshair target + label)
    if !patch.focus_points.is_empty() {
        let sel_accent = egui::Color32::from_rgb(245, 190, 65);
        for fp in &patch.focus_points {
            let fp_st = get_layer_state(fp.effective_layer());
            if !fp_st.visible {
                continue;
            }
            let eff_pos = state
                .dragging_focus_point
                .as_ref()
                .filter(|d| d.uid == fp.uid)
                .map(|d| d.cur_pos)
                .unwrap_or_else(|| fp.pos());
            let sp = camera.world_to_screen(proj.project(eff_pos), rect);
            let is_sel = selected_focus_point == Some(fp.uid.as_str());
            let base_col = if is_sel {
                sel_accent
            } else {
                let rgb = parse_hex_color(&fp.color);
                egui::Color32::from_rgb(
                    (rgb[0] * 255.0) as u8,
                    (rgb[1] * 255.0) as u8,
                    (rgb[2] * 255.0) as u8,
                )
                .gamma_multiply(fp_st.alpha)
            };
            let r_px = (fp.radius * camera.pixels_per_meter).clamp(7.0, 22.0);
            let stroke = egui::Stroke::new(if is_sel { 2.2 } else { 1.4 }, base_col);
            painter.circle_filled(sp, r_px, base_col.gamma_multiply(if is_sel { 0.22 } else { 0.10 }));
            painter.circle_stroke(sp, r_px, stroke);
            let arm = r_px * 1.35;
            painter.line_segment(
                [sp + egui::vec2(-arm, 0.0), sp + egui::vec2(arm, 0.0)],
                stroke,
            );
            painter.line_segment(
                [sp + egui::vec2(0.0, -arm), sp + egui::vec2(0.0, arm)],
                stroke,
            );
            painter.circle_filled(sp, 2.2, base_col);
            if !fp.name.is_empty() {
                let lbl = if proj == PlanProjection::Top {
                    fp.name.clone()
                } else {
                    format!("{} · Z={:.1}m", fp.name, eff_pos[2])
                };
                painter.text(
                    sp + egui::vec2(0.0, -(r_px + 4.0)),
                    egui::Align2::CENTER_BOTTOM,
                    lbl,
                    egui::FontId::proportional(if is_sel { 11.0 } else { 10.0 }),
                    base_col,
                );
            }
        }
    }
    if settings.tool == PlanTool::Focus && state.focus_create_mode {
        if let Some(hp) = response.hover_pos().filter(|p| rect.contains(*p)) {
            let raw = camera.screen_to_world(hp, rect);
            let pt = snap_world_point(raw, settings.snap, alt_held);
            let target = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
            let sp = camera.world_to_screen(proj.project(target), rect);
            let ghost_col = egui::Color32::from_rgb(240, 160, 48).gamma_multiply(0.8);
            let gs = egui::Stroke::new(1.4, ghost_col);
            painter.circle_stroke(sp, 11.0, gs);
            painter.line_segment([sp + egui::vec2(-15.0, 0.0), sp + egui::vec2(15.0, 0.0)], gs);
            painter.line_segment([sp + egui::vec2(0.0, -15.0), sp + egui::vec2(0.0, 15.0)], gs);
            painter.text(
                sp + egui::vec2(0.0, -16.0),
                egui::Align2::CENTER_BOTTOM,
                format!("+ FP (Z={:.1}m)", target[2]),
                egui::FontId::monospace(9.5),
                ghost_col,
            );
        }
    }

    // 3. Fixtures: focus lines, 2D symbols, and Vectorworks Label Legend
    let sym_size = (camera.pixels_per_meter * 0.24).clamp(7.0, 22.0);
    let hover_pos = response.hover_pos();
    let mut hovered_fixture: Option<&Fixture> = None;

    // Live Spread-focus preview while moving mouse between click 1 and click 2
    let spread_live_preview: Vec<(String, [f32; 3])> = if settings.tool == PlanTool::Focus
        && state.focus_mode == FocusMode::Spread
    {
        if let (Some(anchor), Some(hp)) = (state.focus_spread_anchor, hover_pos) {
            let selected_items: Vec<(String, [f32; 3])> = selected_fixtures
                .iter()
                .filter_map(|id| {
                    patch
                        .fixtures
                        .iter()
                        .find(|f| &f.id == id)
                        .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                })
                .collect();
            let raw = camera.screen_to_world(hp, rect);
            let pt = snap_world_point(raw, settings.snap, alt_held);
            let end = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
            compute_multi_focus_targets(&selected_items, FocusMode::Spread, anchor, Some(end))
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Pre-shape fixture label galleys once per (patch.version, theme, label toggles)
    if should_draw_primary_labels(camera.pixels_per_meter) && !patch.fixtures.is_empty() {
        let mut lh = DefaultHasher::new();
        patch.version.hash(&mut lh);
        settings.paper_theme.hash(&mut lh);
        (settings.tilt_convention as u8).hash(&mut lh);
        settings.show_channel.hash(&mut lh);
        settings.show_address.hash(&mut lh);
        settings.show_gel.hash(&mut lh);
        settings.show_z_height.hash(&mut lh);
        settings.show_angles.hash(&mut lh);
        let label_key = lh.finish();
        if state.label_cache_key != Some(label_key)
            || state.cached_fixture_labels.len() != patch.fixtures.len()
        {
            let font_ch = egui::FontId::monospace(9.5);
            let font_sub = egui::FontId::monospace(9.0);
            let font_meta = egui::FontId::monospace(8.5);
            state.cached_fixture_labels = patch
                .fixtures
                .iter()
                .map(|f| CachedFixtureLabels {
                    channel: if settings.show_channel {
                        f.channel.map(|ch| {
                            painter.layout_no_wrap(
                                format!("{ch}"),
                                font_ch.clone(),
                                pal.text_primary,
                            )
                        })
                    } else {
                        None
                    },
                    address: if settings.show_address {
                        format_dmx_address(f).map(|addr_str| {
                            painter.layout_no_wrap(addr_str, font_sub.clone(), pal.text_muted)
                        })
                    } else {
                        None
                    },
                    gel: if settings.show_gel && !f.gel.is_empty() {
                        Some(painter.layout_no_wrap(
                            f.gel.clone(),
                            font_sub.clone(),
                            pal.text_primary,
                        ))
                    } else {
                        None
                    },
                    z_height: if settings.show_z_height {
                        Some(painter.layout_no_wrap(
                            format!("Z{:.1}m", f.position.z),
                            font_meta.clone(),
                            pal.text_muted,
                        ))
                    } else {
                        None
                    },
                    angles: if settings.show_angles
                        && f.fixture_type != viz_core::FixtureType::MovingHead
                    {
                        let angles = f.rigging_angles();
                        Some(painter.layout_no_wrap(
                            angles.format_short(settings.tilt_convention),
                            font_meta.clone(),
                            pal.focus_line,
                        ))
                    } else {
                        None
                    },
                })
                .collect();
            state.label_cache_key = Some(label_key);
        }
    }

    let mut fixture_draw_order: Vec<usize> = (0..patch.fixtures.len()).collect();
    fixture_draw_order.sort_by_key(|&i| {
        layer_order
            .get(patch.fixtures[i].effective_layer())
            .copied()
            .unwrap_or(40)
    });

    for idx in fixture_draw_order {
        let f = &patch.fixtures[idx];
        let fix_st = get_layer_state(f.effective_layer());
        if !fix_st.visible {
            continue;
        }
        let eff_pos = state
            .dragging_group
            .as_ref()
            .and_then(|g| g.position_of(&f.id))
            .unwrap_or([f.position.x, f.position.y, f.position.z]);
        let eff_focus = spread_live_preview
            .iter()
            .chain(state.focus_preview.iter())
            .find(|(id, _)| *id == f.id)
            .map(|(_, t)| *t)
            .unwrap_or([f.focus_point.x, f.focus_point.y, f.focus_point.z]);
        let pos = camera.world_to_screen(proj.project(eff_pos), rect);
        if !rect.expand(40.0).contains(pos) {
            continue;
        }
        let is_sel = selected_fixtures.iter().any(|id| id == &f.id);
        if fix_st.interactive {
            if let Some(hp) = hover_pos {
                if pos.distance(hp) < (sym_size + 6.0) {
                    hovered_fixture = Some(f);
                }
            }
        }

        // Focus vector line
        if (settings.show_focus_lines && ann_st.visible) || is_sel {
            let f_pos = camera.world_to_screen(proj.project(eff_focus), rect);
            if pos.distance(f_pos) > 4.0 {
                let f_stroke = egui::Stroke::new(
                    if is_sel { 1.6 } else { 0.9 },
                    pal.focus_line.gamma_multiply(fix_st.alpha * ann_st.alpha),
                );
                painter.line_segment([pos, f_pos], f_stroke);
                let cr = 4.0;
                painter.line_segment(
                    [f_pos + egui::vec2(-cr, 0.0), f_pos + egui::vec2(cr, 0.0)],
                    f_stroke,
                );
                painter.line_segment(
                    [f_pos + egui::vec2(0.0, -cr), f_pos + egui::vec2(0.0, cr)],
                    f_stroke,
                );
            }
        }

        // Symbol fill (live DMX output > gel color > default neutral fill)
        let mut fill = pal.symbol_fill;
        if settings.show_live_fill {
            if let Some(rf) = resolved.get(idx) {
                if rf.intensity > 0.02 {
                    let r = (rf.color[0] * rf.intensity * 255.0).clamp(0.0, 255.0) as u8;
                    let g = (rf.color[1] * rf.intensity * 255.0).clamp(0.0, 255.0) as u8;
                    let b = (rf.color[2] * rf.intensity * 255.0).clamp(0.0, 255.0) as u8;
                    fill = egui::Color32::from_rgb(r, g, b);
                }
            }
        } else if !f.gel_color.is_empty() {
            let rgb = parse_hex_color(&f.gel_color);
            fill = egui::Color32::from_rgb(
                (rgb[0] * 255.0) as u8,
                (rgb[1] * 255.0) as u8,
                (rgb[2] * 255.0) as u8,
            );
        }
        if fix_st.alpha < 0.99 {
            fill = fill.gamma_multiply(fix_st.alpha);
        }

        let mut stroke = if is_sel {
            egui::Stroke::new(2.2, pal.selected_stroke)
        } else if f.channel.is_none() {
            egui::Stroke::new(1.3, egui::Color32::from_rgb(50, 145, 165))
        } else {
            egui::Stroke::new(1.2, pal.symbol_stroke)
        };
        if !is_sel && fix_st.alpha < 0.99 {
            stroke.color = stroke.color.gamma_multiply(fix_st.alpha);
        }
        let angle = fixture_plan_angle(f, proj);
        let clearance;
        let gdtf_fp = if settings.use_gdtf_symbols {
            f.gdtf.as_deref().and_then(|g| {
                let cache_key = (g.to_string(), proj_cache_idx(proj));
                if !state.footprint_cache.contains_key(&cache_key) {
                    let model = fixture_models
                        .get(&(g.to_string(), model_quality))
                        .or_else(|| {
                            fixture_models.get(&(g.to_string(), FixtureModelQuality::Standard))
                        });
                    if let Some(m) = model {
                        state
                            .footprint_cache
                            .insert(cache_key.clone(), compute_model_footprint(m, proj));
                    }
                }
                state.footprint_cache.get(&cache_key).and_then(|opt| opt.as_ref())
            })
        } else {
            None
        };

        if let Some(fp) = gdtf_fp {
            let is_dragged = state
                .dragging_group
                .as_ref()
                .is_some_and(|g| g.position_of(&f.id).is_some());
            let svg_mode = if camera.pixels_per_meter < GDTF_SVG_LOD_MIN_PPM {
                GdtfSvgStrokeMode::LodOutlineOnly
            } else if is_sel || is_dragged {
                GdtfSvgStrokeMode::CpuStrokes
            } else {
                GdtfSvgStrokeMode::GpuBatched
            };
            draw_gdtf_footprint_2d_with_mode(
                &painter,
                fp,
                pos,
                angle,
                camera.pixels_per_meter,
                fill,
                stroke,
                svg_mode,
            );
            clearance = (fp.max_extent_m() * camera.pixels_per_meter).max(sym_size);
            // Clear FRONT mounting arrow on GDTF moving heads in Top view
            if f.fixture_type == viz_core::FixtureType::MovingHead && proj == PlanProjection::Top {
                let arrow_r = clearance;
                let tip = rot_pt(pos, [0.0, 1.22], angle, arrow_r);
                let l = rot_pt(pos, [-0.20, 0.92], angle, arrow_r);
                let r = rot_pt(pos, [0.20, 0.92], angle, arrow_r);
                painter.add(egui::Shape::convex_polygon(vec![l, tip, r], stroke.color, stroke));
            }
        } else {
            let pscale = f.physical_scale();
            clearance = sym_size * pscale.0.max(1.0);
            draw_fixture_symbol(
                &painter,
                f.shape(),
                pos,
                angle,
                sym_size,
                pscale,
                f.beam_ratio,
                f.beam_rotation,
                fill,
                stroke,
            );
        }

        // Subtle "FL" badge for floor-mounted moving heads (roll ≈ 180°)
        if f.fixture_type == viz_core::FixtureType::MovingHead
            && f.orientation.roll.abs() > 90.0
            && camera.pixels_per_meter >= 18.0
        {
            painter.text(
                pos + egui::vec2(-(clearance + 4.0), 0.0),
                egui::Align2::RIGHT_CENTER,
                "FL",
                egui::FontId::monospace(8.5),
                pal.focus_line,
            );
        }

        if is_sel {
            painter.circle_stroke(pos, clearance + 4.5, stroke);
        }

        // Label Legend (2-tier LOD using pre-shaped cached Arc<egui::Galley>)
        // Oriented to fixture: channel badge (+ address) at REAR, gel(s) at FRONT, Z/angles on sides.
        if should_draw_primary_labels(camera.pixels_per_meter) {
            if let Some(labels) = state.cached_fixture_labels.get(idx) {
                let (fwd, back, side) = fixture_label_axes(angle);
                let mut rear_cursor = clearance;
                if let (Some(ch), Some(ch_galley)) = (f.channel, &labels.channel) {
                    let badge_r = if ch >= 100 { 10.0 } else { 8.5 };
                    let ch_pos = pos + back * (rear_cursor + badge_r + 2.0);
                    rear_cursor += badge_r * 2.0 + 3.5;
                    painter.circle_filled(ch_pos, badge_r, pal.badge_bg);
                    painter.circle_stroke(
                        ch_pos,
                        badge_r,
                        egui::Stroke::new(
                            1.0,
                            if is_sel {
                                pal.selected_stroke
                            } else {
                                pal.symbol_stroke
                            },
                        ),
                    );
                    paint_cached_galley(
                        &painter,
                        ch_pos,
                        egui::Align2::CENTER_CENTER,
                        ch_galley,
                        pal.text_primary,
                    );
                }

                if should_draw_detail_labels(camera.pixels_per_meter, is_sel) {
                    if let Some(gel_galley) = &labels.gel {
                        let gel_pos =
                            oriented_label_center(pos, fwd, clearance, 3.0, gel_galley.size());
                        paint_cached_galley(
                            &painter,
                            gel_pos,
                            egui::Align2::CENTER_CENTER,
                            gel_galley,
                            pal.text_primary,
                        );
                    }
                    if let Some(addr_galley) = &labels.address {
                        let addr_pos =
                            oriented_label_center(pos, back, rear_cursor, 2.5, addr_galley.size());
                        paint_cached_galley(
                            &painter,
                            addr_pos,
                            egui::Align2::CENTER_CENTER,
                            addr_galley,
                            pal.text_muted,
                        );
                    }
                    if let Some(z_galley) = &labels.z_height {
                        let z_pos =
                            oriented_label_center(pos, side, clearance, 3.0, z_galley.size());
                        paint_cached_galley(
                            &painter,
                            z_pos,
                            egui::Align2::CENTER_CENTER,
                            z_galley,
                            pal.text_muted,
                        );
                    }
                    if let Some(ang_galley) = &labels.angles {
                        let ang_pos =
                            oriented_label_center(pos, -side, clearance, 3.0, ang_galley.size());
                        paint_cached_galley(
                            &painter,
                            ang_pos,
                            egui::Align2::CENTER_CENTER,
                            ang_galley,
                            pal.focus_line,
                        );
                    }
                }
            }
        }
    }

    // 3b. GPU-batched static GDTF 2D SVG fixture symbol strokes (0 CPU line tessellation)
    if settings.use_gdtf_symbols && camera.pixels_per_meter >= GDTF_SVG_LOD_MIN_PPM {
        let mut fh = DefaultHasher::new();
        patch.version.hash(&mut fh);
        proj_cache_idx(proj).hash(&mut fh);
        settings.paper_theme.hash(&mut fh);
        settings.active_layer.hash(&mut fh);
        (settings.layer_options as u8).hash(&mut fh);
        state.footprint_cache.len().hash(&mut fh);
        selected_fixtures.hash(&mut fh);
        if let Some(dg) = &state.dragging_group {
            dg.initial_positions.len().hash(&mut fh);
            for (id, _) in &dg.initial_positions {
                id.hash(&mut fh);
            }
        }
        let f_key = fh.finish();
        if state.fixture_strokes_key != Some(f_key) || state.fixture_strokes_verts.is_none() {
            let fverts = build_fixture_svg_strokes_gpu(
                patch,
                proj,
                settings,
                pal.symbol_stroke,
                &state.footprint_cache,
                selected_fixtures,
                state.dragging_group.as_ref(),
            );
            state.fixture_strokes_key = Some(f_key);
            state.fixture_strokes_verts = Some(Arc::new(fverts));
        }
        if let Some(fverts) = &state.fixture_strokes_verts {
            if !fverts.is_empty() {
                painter.add(viz_render::plan_lines_paint_callback(
                    rect,
                    viz_render::PlanLinesScene {
                        slot: viz_render::SLOT_FIXTURE_STROKES,
                        cache_key: f_key,
                        vertices: Arc::clone(fverts),
                        origin: [0.0, 0.0],
                        scale: [1.0, 1.0],
                        rotation_deg: 0.0,
                        cam_center: camera.center,
                        pixels_per_meter: camera.pixels_per_meter,
                        rect_size: [rect.width(), rect.height()],
                        alpha: 1.0,
                    },
                ));
            }
        }
    }

    // 3b. Persistent 2D Dimensions, Stage Axes, Reference Markers, Callouts & Notes
    // Drawn AFTER fixtures, pipes, draperies, and scenery so annotations & floating text stay readable.
    if !patch.annotations.is_empty() {
        for ann in &patch.annotations {
            if !ann.matches_projection(proj_str) {
                continue;
            }
            let a_st = get_layer_state(ann.effective_layer());
            if !a_st.visible {
                continue;
            }
            let mut eff = ann.clone();
            if let Some(da) = state
                .dragging_annotation
                .as_ref()
                .filter(|da| da.uid == ann.uid)
            {
                eff.points = da.cur_points.clone();
            }
            let is_sel = selected_annotation == Some(ann.uid.as_str());
            draw_annotation_2d(&painter, camera, rect, &eff, proj, is_sel, &pal, a_st.alpha);
        }
    }
    if settings.tool == PlanTool::Annotate {
        if let Some(hp) = response.hover_pos().filter(|p| rect.contains(*p)) {
            let (cur_pt, snapped_z, snap_tag) = snap_plan_object(camera, hp);
            let mut preview_pts = state.annotate_points.clone();
            preview_pts.push(cur_pt);
            let ghost = viz_core::PlanAnnotation {
                uid: String::new(),
                kind: state.annotate_kind,
                points: preview_pts,
                offset: state.annotate_offset,
                diameter: state.annotate_diameter,
                elevation_z: (state.annotate_kind == viz_core::AnnotationKind::DimElevation
                    && proj == PlanProjection::Top)
                    .then_some(snapped_z.unwrap_or(state.annotate_elevation_z)),
                text: state.annotate_text.clone(),
                projection: proj_str.to_string(),
                color: String::new(),
                layer: viz_core::LAYER_ANNOTATIONS.to_string(),
            };
            draw_annotation_2d(&painter, camera, rect, &ghost, proj, false, &pal, 0.85);
            if let Some(tag) = snap_tag {
                let sp = camera.world_to_screen(cur_pt, rect);
                let snap_col = egui::Color32::from_rgb(56, 189, 248);
                let r = 5.5;
                painter.add(egui::Shape::closed_line(
                    vec![
                        sp + egui::vec2(0.0, -r),
                        sp + egui::vec2(r, 0.0),
                        sp + egui::vec2(0.0, r),
                        sp + egui::vec2(-r, 0.0),
                    ],
                    egui::Stroke::new(1.6, snap_col),
                ));
                let badge = match snapped_z {
                    Some(z) => format!("{tag} · Z={z:.2}m"),
                    None => tag.to_string(),
                };
                draw_cursor_hud(&painter, sp + egui::vec2(10.0, 12.0), badge, snap_col, &pal);
            }
        }
    }

    // 4. Hover tooltip with full fixture details
    if let Some(f) = hovered_fixture {
        response.on_hover_ui_at_pointer(|ui| {
            let ch_str = f
                .channel
                .map(|c| format!("#{c} "))
                .unwrap_or_default();
            ui.strong(format!("{ch_str}{}", f.name));
            if let Some(addr) = format_dmx_address(f) {
                ui.label(format!("DMX: {addr}"));
            }
            if let Some(mode) = &f.mode {
                ui.label(format!("Mode: {mode}"));
            }
            ui.label(format!(
                "Pos: ({:.2}, {:.2}, {:.2}) m",
                f.position.x, f.position.y, f.position.z
            ));
            if f.fixture_type != viz_core::FixtureType::MovingHead {
                let angles = f.rigging_angles();
                ui.label(format!(
                    "Aim: {}",
                    angles.format_detail(settings.tilt_convention)
                ));
            }
            if !f.gel.is_empty() {
                ui.label(format!("Gel: {}", f.gel));
            }
        });
    }

    // 5. Floating Instrument Summary overlay (bottom-right)
    if settings.show_summary && !patch.fixtures.is_empty() {
        if state.summary_cache_version != Some(patch.version) {
            state.cached_instrument_summary = build_instrument_summary(&patch.fixtures);
            state.cached_gel_cut_list = viz_core::gels::build_gel_cut_list_by_fixture(
                patch.fixtures.iter().map(|f| (f.name.trim(), f.gel.as_str())),
            );
            state.summary_cache_version = Some(patch.version);
        }
        let rows = &state.cached_instrument_summary;
        let box_w = 240.0f32.min(rect.width() * 0.4);
        let row_h = 18.0f32;
        let box_h = (26.0 + rows.len().min(12) as f32 * row_h + 8.0).min(rect.height() * 0.45);
        let summary_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - box_w - 10.0, rect.bottom() - box_h - 10.0),
            egui::vec2(box_w, box_h),
        );
        painter.rect_filled(summary_rect, 4.0, pal.badge_bg.gamma_multiply(0.92));
        painter.rect_stroke(
            summary_rect,
            4.0,
            egui::Stroke::new(1.0, pal.stage_border),
            egui::StrokeKind::Middle,
        );
        painter.text(
            summary_rect.left_top() + egui::vec2(8.0, 6.0),
            egui::Align2::LEFT_TOP,
            format!("Instrument Summary ({})", patch.fixtures.len()),
            egui::FontId::proportional(11.0),
            pal.text_primary,
        );
        let mut y = summary_rect.top() + 26.0;
        let icon_stroke = egui::Stroke::new(1.0, pal.symbol_stroke);
        for row in rows.iter().take(12) {
            let icon_c = egui::pos2(summary_rect.left() + 14.0, y + 6.0);
            let legend_fp = if settings.use_gdtf_symbols {
                row.gdtf.as_deref().and_then(|g| {
                    let key = (g.to_string(), proj_cache_idx(proj));
                    state.footprint_cache.get(&key).and_then(|opt| opt.as_ref())
                })
            } else {
                None
            };
            if let Some(fp) = legend_fp {
                let mini_ppm = 5.5 / fp.max_extent_m();
                draw_gdtf_footprint_2d(
                    &painter,
                    fp,
                    icon_c,
                    0.0,
                    mini_ppm,
                    pal.symbol_fill,
                    icon_stroke,
                );
            } else {
                draw_fixture_symbol(
                    &painter,
                    row.shape,
                    icon_c,
                    0.0,
                    5.0,
                    (1.0, 1.0),
                    1.0,
                    0.0,
                    pal.symbol_fill,
                    icon_stroke,
                );
            }
            let fp = row
                .footprint
                .map(|n| format!(" ({n}ch)"))
                .unwrap_or_default();
            painter.text(
                egui::pos2(summary_rect.left() + 26.0, y + 6.0),
                egui::Align2::LEFT_CENTER,
                format!("{}{fp}", row.name),
                egui::FontId::proportional(10.0),
                pal.text_primary,
            );
            painter.text(
                egui::pos2(summary_rect.right() - 8.0, y + 6.0),
                egui::Align2::RIGHT_CENTER,
                format!("×{}", row.count),
                egui::FontId::monospace(10.0),
                pal.text_muted,
            );
            y += row_h;
        }

        // 5b. Floating Gel Cut List overlay (scrollable egui::Area — never truncated)
        let gel_rows = &state.cached_gel_cut_list;
        if !gel_rows.is_empty() {
            let total_sheets: usize = gel_rows.iter().map(|r| r.count).sum();
            let avail_h = (summary_rect.top() - rect.top() - 16.0).max(0.0);
            if avail_h >= 28.0 {
                let desired_body_h = if state.gel_cut_list_collapsed {
                    0.0
                } else {
                    (gel_rows.len() as f32 * 18.0 + 4.0).min((avail_h - 32.0).max(24.0))
                };
                let card_h = if state.gel_cut_list_collapsed {
                    26.0
                } else {
                    (desired_body_h + 30.0).min(avail_h)
                };
                let top_left =
                    egui::pos2(summary_rect.left(), (summary_rect.top() - card_h - 6.0).max(rect.top() + 8.0));
                egui::Area::new(ui.make_persistent_id("plan_gel_cut_list_overlay"))
                    .order(egui::Order::Background)
                    .fixed_pos(top_left)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::NONE
                            .fill(pal.badge_bg.gamma_multiply(0.94))
                            .stroke(egui::Stroke::new(1.0, pal.stage_border))
                            .corner_radius(4.0)
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.set_width((box_w - 16.0).max(140.0));
                                ui.horizontal(|ui| {
                                    let toggle_lbl = if state.gel_cut_list_collapsed {
                                        "▸"
                                    } else {
                                        "▾"
                                    };
                                    if ui
                                        .small_button(toggle_lbl)
                                        .on_hover_text("Collapse / expand Gel Cut List")
                                        .clicked()
                                    {
                                        state.gel_cut_list_collapsed =
                                            !state.gel_cut_list_collapsed;
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Gel Cut List ({total_sheets})"
                                        ))
                                        .size(11.0)
                                        .strong()
                                        .color(pal.text_primary),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .small_button("↗")
                                                .on_hover_text(
                                                    "Open full Gel Cut List window (with fixture breakdown & CSV)",
                                                )
                                                .clicked()
                                            {
                                                state.gel_cut_list_open = true;
                                            }
                                        },
                                    );
                                });
                                if !state.gel_cut_list_collapsed {
                                    ui.add_space(2.0);
                                    let body_h = (card_h - 32.0).max(24.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt("plan_gel_cut_list_scroll")
                                        .min_scrolled_height(body_h)
                                        .max_height(body_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            for row in gel_rows {
                                                ui.horizontal(|ui| {
                                                    let (sw_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(10.0, 10.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    let fill = row
                                                        .rgb
                                                        .map(|rgb| {
                                                            egui::Color32::from_rgb(
                                                                rgb[0], rgb[1], rgb[2],
                                                            )
                                                        })
                                                        .unwrap_or(pal.symbol_fill);
                                                    ui.painter().rect_filled(sw_rect, 2.0, fill);
                                                    ui.painter().rect_stroke(
                                                        sw_rect,
                                                        2.0,
                                                        egui::Stroke::new(0.8, pal.stage_border),
                                                        egui::StrokeKind::Middle,
                                                    );
                                                    let prefix = if row.is_diffusion {
                                                        "░ "
                                                    } else {
                                                        ""
                                                    };
                                                    let short_name: String = if row.name.is_empty()
                                                    {
                                                        String::new()
                                                    } else {
                                                        let clipped: String =
                                                            row.name.chars().take(16).collect();
                                                        format!(" {clipped}")
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "{prefix}{}{short_name}",
                                                            row.code
                                                        ))
                                                        .size(10.0)
                                                        .color(pal.text_primary),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.label(
                                                                egui::RichText::new(format!(
                                                                    "×{}",
                                                                    row.count
                                                                ))
                                                                .monospace()
                                                                .size(10.0)
                                                                .color(pal.text_muted),
                                                            );
                                                        },
                                                    );
                                                });
                                            }
                                        });
                                }
                            });
                    });
            }
        }
    }

    // 6. Live drag / marquee / focus / insert / numbering overlay
    if let Some((a, b)) = state.marquee {
        let mrect = egui::Rect::from_two_pos(a, b);
        painter.rect_filled(
            mrect,
            0.0,
            egui::Color32::from_rgba_unmultiplied(60, 145, 235, 36),
        );
        painter.rect_stroke(
            mrect,
            0.0,
            egui::Stroke::new(1.2, pal.selected_stroke),
            egui::StrokeKind::Middle,
        );
    }
    if let Some(grp) = &state.dragging_group {
        let p = grp.anchor_current();
        let sp = camera.world_to_screen(proj.project(p), rect);
        let suffix = if grp.initial_positions.len() > 1 {
            format!(" ({} fixt.)", grp.initial_positions.len())
        } else {
            String::new()
        };
        draw_cursor_hud(
            &painter,
            sp + egui::vec2(14.0, -14.0),
            format!("({:.2}, {:.2}, {:.2}) m{suffix}", p[0], p[1], p[2]),
            pal.guide,
            &pal,
        );
    } else if let Some(dp) = &state.dragging_pipe {
        let p = [
            0.5 * (dp.cur_p0[0] + dp.cur_p1[0]),
            0.5 * (dp.cur_p0[1] + dp.cur_p1[1]),
            0.5 * (dp.cur_p0[2] + dp.cur_p1[2]),
        ];
        let sp = camera.world_to_screen(proj.project(p), rect);
        let dx = dp.cur_p1[0] - dp.cur_p0[0];
        let dy = dp.cur_p1[1] - dp.cur_p0[1];
        let dz = dp.cur_p1[2] - dp.cur_p0[2];
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        let ang = dy.atan2(dx).to_degrees();
        draw_cursor_hud(
            &painter,
            sp + egui::vec2(12.0, -14.0),
            format!("Pipe L={len:.2}m · {ang:.0}° · Z={:.2}m", p[2]),
            egui::Color32::from_rgb(50, 145, 165),
            &pal,
        );
    } else if let Some((_, t)) = state.focus_preview.last() {
        let sp = camera.world_to_screen(proj.project(*t), rect);
        let count_tag = if state.focus_preview.len() > 1 {
            format!(" {}×", state.focus_preview.len())
        } else {
            String::new()
        };
        draw_cursor_hud(
            &painter,
            sp + egui::vec2(10.0, -10.0),
            format!("Focus{count_tag} ({:.2}, {:.2}, {:.2}) m", t[0], t[1], t[2]),
            pal.focus_line,
            &pal,
        );
    } else if settings.tool == PlanTool::Number {
        if let Some(hf) = hovered_fixture {
            if hf.channel.is_none() {
                let sp = camera.world_to_screen(
                    proj.project([hf.position.x, hf.position.y, hf.position.z]),
                    rect,
                );
                let badge_pos = sp + egui::vec2(0.0, -(sym_size + 12.0));
                painter.circle_filled(badge_pos, 10.0, egui::Color32::from_rgb(50, 145, 165));
                painter.text(
                    badge_pos,
                    egui::Align2::CENTER_CENTER,
                    format!("#{}", state.number_next),
                    egui::FontId::monospace(9.5),
                    egui::Color32::WHITE,
                );
            }
        }
    } else if settings.tool == PlanTool::Insert {
        let preview_gdtf_fp = if settings.use_gdtf_symbols {
            preview_fix
                .as_ref()
                .and_then(|pf| pf.gdtf.as_deref())
                .and_then(|g| {
                    let cache_key = (g.to_string(), proj_cache_idx(proj));
                    if !state.footprint_cache.contains_key(&cache_key) {
                        let model = fixture_models
                            .get(&(g.to_string(), model_quality))
                            .or_else(|| {
                                fixture_models
                                    .get(&(g.to_string(), FixtureModelQuality::Standard))
                            });
                        if let Some(m) = model {
                            state
                                .footprint_cache
                                .insert(cache_key.clone(), compute_model_footprint(m, proj));
                        }
                    }
                    state.footprint_cache.get(&cache_key).and_then(|opt| opt.as_ref())
                })
        } else {
            None
        };
        let default_angle = preview_fix
            .as_ref()
            .map(|pf| fixture_plan_angle(pf, proj))
            .unwrap_or(std::f32::consts::PI);
        let cyan = egui::Color32::from_rgb(50, 145, 165);

        if let Some(hp) = hover_pos {
            let snapped = resolve_point(camera, hp);
            let (mut aligned, gx, mut gy) = if alt_held {
                (snapped, None, None)
            } else {
                find_alignment_guides("", snapped, &patch.fixtures, proj, 0.12)
            };
            let mut insert_z = state.insert_height_z;
            let mut snapped_pipe_seg: Option<([f32; 2], [f32; 2], f32)> = None;
            if !alt_held && proj == PlanProjection::Top {
                if let Some((pidx, snapped_xy, pz)) =
                    snap_to_explicit_pipe(aligned, &snappable_pipes, 0.25)
                {
                    aligned = snapped_xy;
                    insert_z = pz;
                    if let Some(ep) = snappable_pipes.get(pidx) {
                        let ep0 = ep.p0();
                        let ep1 = ep.p1();
                        snapped_pipe_seg = Some(([ep0[0], ep0[1]], [ep1[0], ep1[1]], pz));
                    }
                } else if let Some((pidx, py, pz)) =
                    snap_to_detected_pipe(aligned, &detected_pipes, 0.22)
                {
                    aligned[1] = py;
                    gy = Some(py);
                    insert_z = pz;
                    if let Some(dp) = detected_pipes.get(pidx) {
                        snapped_pipe_seg = Some(([dp.x_min, dp.y], [dp.x_max, dp.y], dp.z));
                    }
                }
            }

            let g_stroke = egui::Stroke::new(1.0, pal.guide);
            if let Some(x) = gx {
                let sx = camera.world_to_screen([x, 0.0], rect).x;
                draw_dashed_line(
                    &painter,
                    egui::pos2(sx, rect.top()),
                    egui::pos2(sx, rect.bottom()),
                    g_stroke,
                    6.0,
                    4.0,
                );
            }
            if let Some(y) = gy {
                let sy = camera.world_to_screen([0.0, y], rect).y;
                draw_dashed_line(
                    &painter,
                    egui::pos2(rect.left(), sy),
                    egui::pos2(rect.right(), sy),
                    g_stroke,
                    6.0,
                    4.0,
                );
            }
            if let Some((sp0, sp1, _)) = snapped_pipe_seg {
                let p0 = camera.world_to_screen(sp0, rect);
                let p1 = camera.world_to_screen(sp1, rect);
                painter.line_segment([p0, p1], egui::Stroke::new(3.0, cyan));
            }

            let sp = camera.world_to_screen(aligned, rect);
            let world_pos = proj.unproject(aligned, [0.0, 0.0, insert_z]);
            let pipe_tag = snapped_pipe_seg
                .map(|(_, _, pz)| format!(" [Pipe Z={pz:.1}m]"))
                .unwrap_or_default();

            match (state.insert_mode, state.insert_anchor) {
                (InsertMode::Orient, Some(anchor)) => {
                    let anchor_sp = camera.world_to_screen(proj.project(anchor), rect);
                    let dx = world_pos[0] - anchor[0];
                    let dy = world_pos[1] - anchor[1];
                    let aim_angle = if dx.hypot(dy) > 0.05 {
                        dy.atan2(dx) - std::f32::consts::FRAC_PI_2
                    } else {
                        default_angle
                    };
                    draw_ghost_fixture(
                        &painter,
                        preview_fix.as_ref(),
                        preview_gdtf_fp,
                        anchor_sp,
                        aim_angle,
                        camera.pixels_per_meter,
                        sym_size,
                        proj,
                    );
                    draw_dashed_line(
                        &painter,
                        anchor_sp,
                        sp,
                        egui::Stroke::new(1.4, cyan),
                        6.0,
                        4.0,
                    );
                    painter.circle_filled(sp, 3.5, cyan);
                    draw_cursor_hud(
                        &painter,
                        sp + egui::vec2(10.0, -10.0),
                        format!(
                            "Aim {:.0}° · ({:.2}, {:.2}) m  [Esc]",
                            aim_angle.to_degrees(),
                            world_pos[0],
                            world_pos[1]
                        ),
                        cyan,
                        &pal,
                    );
                }
                (InsertMode::Line, Some(anchor)) => {
                    let count = state.insert_line_count.clamp(2, 32);
                    let positions = distribute_line_positions(anchor, world_pos, count);
                    let anchor_sp = camera.world_to_screen(proj.project(anchor), rect);
                    draw_dashed_line(
                        &painter,
                        anchor_sp,
                        sp,
                        egui::Stroke::new(1.4, cyan),
                        6.0,
                        4.0,
                    );
                    for p in &positions {
                        let p_sp = camera.world_to_screen(proj.project(*p), rect);
                        draw_ghost_fixture(
                            &painter,
                            preview_fix.as_ref(),
                            preview_gdtf_fp,
                            p_sp,
                            default_angle,
                            camera.pixels_per_meter,
                            sym_size,
                            proj,
                        );
                    }
                    let total_len = ((world_pos[0] - anchor[0]).powi(2)
                        + (world_pos[1] - anchor[1]).powi(2))
                    .sqrt();
                    let spacing = total_len / (count - 1) as f32;
                    draw_cursor_hud(
                        &painter,
                        sp + egui::vec2(12.0, -12.0),
                        format!(
                            "{count}× · L={total_len:.2}m (Δ={spacing:.2}m){pipe_tag}  [Esc]"
                        ),
                        cyan,
                        &pal,
                    );
                }
                _ => {
                    draw_ghost_fixture(
                        &painter,
                        preview_fix.as_ref(),
                        preview_gdtf_fp,
                        sp,
                        default_angle,
                        camera.pixels_per_meter,
                        sym_size,
                        proj,
                    );
                    let mode_hint = match state.insert_mode {
                        InsertMode::Single => String::new(),
                        InsertMode::Orient => " (click 1/2: pos)".to_string(),
                        InsertMode::Line => {
                            format!(" (click 1/2: start · {}×)", state.insert_line_count)
                        }
                    };
                    draw_cursor_hud(
                        &painter,
                        sp + egui::vec2(12.0, -12.0),
                        format!(
                            "+ ({:.2}, {:.2}, {:.2}) m{pipe_tag}{mode_hint}",
                            world_pos[0], world_pos[1], world_pos[2]
                        ),
                        cyan,
                        &pal,
                    );
                }
            }
        }
    } else if settings.tool == PlanTool::InsertPipe {
        let cyan = egui::Color32::from_rgb(50, 145, 165);
        let cyan_soft = egui::Color32::from_rgba_unmultiplied(50, 145, 165, 175);
        if let Some(hp) = hover_pos {
            let snapped = resolve_point(camera, hp);
            let world_pos = proj.unproject(snapped, [0.0, 0.0, state.insert_height_z]);
            let sp = camera.world_to_screen(snapped, rect);
            let use_fixed = state.pipe_insert_mode == PipeInsertMode::Fixed;
            let draw_ghost_pipe = |ep0: [f32; 3], ep1: [f32; 3]| {
                let p0 = camera.world_to_screen(proj.project(ep0), rect);
                let p1 = camera.world_to_screen(proj.project(ep1), rect);
                let seg = p1 - p0;
                let seg_len = seg.length();
                if seg_len < 2.0 {
                    painter.circle_stroke(p0, 5.5, egui::Stroke::new(2.0, cyan));
                    painter.circle_filled(p0, 2.5, cyan_soft);
                } else {
                    let perp = egui::vec2(-seg.y / seg_len, seg.x / seg_len);
                    let bar_stroke = egui::Stroke::new(2.2, cyan_soft);
                    draw_dashed_line(
                        &painter,
                        p0 - perp * 2.0,
                        p1 - perp * 2.0,
                        bar_stroke,
                        8.0,
                        4.0,
                    );
                    draw_dashed_line(
                        &painter,
                        p0 + perp * 2.0,
                        p1 + perp * 2.0,
                        bar_stroke,
                        8.0,
                        4.0,
                    );
                    let cap = egui::Stroke::new(2.0, cyan);
                    painter.line_segment([p0 - perp * 6.0, p0 + perp * 6.0], cap);
                    painter.line_segment([p1 - perp * 6.0, p1 + perp * 6.0], cap);
                }
            };
            if use_fixed {
                let (p0, p1) = compute_pipe_fixed(
                    world_pos,
                    state.pipe_insert_length,
                    state.pipe_insert_angle_deg,
                );
                draw_ghost_pipe(p0, p1);
                painter.circle_filled(sp, 3.0, cyan);
                let len = ((p1[0] - p0[0]).powi(2)
                    + (p1[1] - p0[1]).powi(2)
                    + (p1[2] - p0[2]).powi(2))
                .sqrt();
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe L={len:.2}m · {:.0}° · Z={:.2}m",
                        state.pipe_insert_angle_deg, p0[2]
                    ),
                    cyan,
                    &pal,
                );
            } else if let Some(anchor) = state.pipe_insert_anchor {
                let (p0, p1) = compute_pipe_span(
                    anchor,
                    world_pos,
                    shift_held && proj == PlanProjection::Top,
                );
                draw_ghost_pipe(p0, p1);
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let dz = p1[2] - p0[2];
                let len = (dx * dx + dy * dy + dz * dz).sqrt();
                let ang = dy.atan2(dx).to_degrees();
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe L={len:.2}m · {ang:.0}° · Z={:.2}m  [Shift: 45° · Esc]",
                        p0[2]
                    ),
                    cyan,
                    &pal,
                );
            } else {
                let cap = egui::Stroke::new(2.0, cyan);
                painter.line_segment(
                    [sp + egui::vec2(0.0, -7.0), sp + egui::vec2(0.0, 7.0)],
                    cap,
                );
                painter.line_segment(
                    [sp + egui::vec2(-7.0, 0.0), sp + egui::vec2(7.0, 0.0)],
                    cap,
                );
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe (click 1/2: start · X={:.2}, Y={:.2}, Z={:.2}m)",
                        world_pos[0], world_pos[1], world_pos[2]
                    ),
                    cyan,
                    &pal,
                );
            }
        }
    } else if settings.tool == PlanTool::InsertDrapery && proj == PlanProjection::Top {
        let plum = egui::Color32::from_rgb(185, 105, 210);
        if let Some(hp) = hover_pos {
            let snapped = resolve_point(camera, hp);
            let sp = camera.world_to_screen(snapped, rect);
            let draw_ghost_drap = |x1: f32, y1: f32, x2: f32, y2: f32| {
                let preview = viz_core::Drapery {
                    uid: String::new(),
                    name: String::new(),
                    kind: state.drapery_insert_kind,
                    x1,
                    y1,
                    x2,
                    y2,
                    z_top: state.drapery_insert_z_top,
                    height: state.drapery_insert_height,
                    pleated: state.drapery_insert_pleated,
                    pleat_depth: 0.12,
                    opening: 0.0,
                    color: "#141418".into(),
                    opacity: 1.0,
                    layer: String::new(),
                };
                let stroke = egui::Stroke::new(2.0, plum.gamma_multiply(0.85));
                for poly in preview.top_polylines_2d() {
                    let pts: Vec<egui::Pos2> = poly
                        .iter()
                        .map(|&pt| camera.world_to_screen(pt, rect))
                        .collect();
                    if pts.len() >= 2 {
                        painter.add(egui::Shape::line(pts, stroke));
                    }
                }
            };
            let mirror = state.drapery_insert_mirror_pair
                && state.drapery_insert_kind == viz_core::DraperyKind::Leg;
            if state.drapery_insert_mode == PipeInsertMode::Fixed {
                let (p0, p1) = compute_pipe_fixed(
                    [snapped[0], snapped[1], state.drapery_insert_z_top],
                    state.drapery_insert_length,
                    state.drapery_insert_angle_deg,
                );
                draw_ghost_drap(p0[0], p0[1], p1[0], p1[1]);
                if mirror {
                    draw_ghost_drap(-p1[0], p1[1], -p0[0], p0[1]);
                }
                painter.circle_filled(sp, 3.0, plum);
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ {} {:.1}×{:.1}m{}",
                        state.drapery_insert_kind.label(),
                        state.drapery_insert_length,
                        state.drapery_insert_height,
                        if mirror { " (pair)" } else { "" }
                    ),
                    plum,
                    &pal,
                );
            } else if let Some(anchor) = state.drapery_insert_anchor {
                let (p0, p1) = compute_pipe_span(
                    [anchor[0], anchor[1], state.drapery_insert_z_top],
                    [snapped[0], snapped[1], state.drapery_insert_z_top],
                    shift_held,
                );
                draw_ghost_drap(p0[0], p0[1], p1[0], p1[1]);
                if mirror {
                    draw_ghost_drap(-p1[0], p1[1], -p0[0], p0[1]);
                }
                let len = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "{} span L={len:.2}m (2nd click · R-click cancel)",
                        state.drapery_insert_kind.label()
                    ),
                    plum,
                    &pal,
                );
            } else {
                painter.circle_stroke(sp, 5.5, egui::Stroke::new(1.5, plum));
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "{} start ({:.2}, {:.2})",
                        state.drapery_insert_kind.label(),
                        snapped[0],
                        snapped[1]
                    ),
                    plum,
                    &pal,
                );
            }
        }
    } else if settings.tool == PlanTool::Focus
        && state.focus_mode == FocusMode::Spread
        && !selected_fixtures.is_empty()
    {
        if let Some(hp) = hover_pos {
            let raw = camera.screen_to_world(hp, rect);
            let pt = snap_world_point(raw, settings.snap, alt_held);
            let end = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
            let sp = camera.world_to_screen(pt, rect);
            if let Some(anchor) = state.focus_spread_anchor {
                let anchor_sp = camera.world_to_screen(proj.project(anchor), rect);
                let f_stroke = egui::Stroke::new(1.6, pal.focus_line);
                draw_dashed_line(&painter, anchor_sp, sp, f_stroke, 6.0, 4.0);
                painter.circle_filled(anchor_sp, 3.5, pal.focus_line);
                painter.circle_filled(sp, 3.5, pal.focus_line);
                let len = ((end[0] - anchor[0]).powi(2) + (end[1] - anchor[1]).powi(2)).sqrt();
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -12.0),
                    format!(
                        "Spread {}× · L={len:.2}m (Z={:.1}m)  [Esc]",
                        selected_fixtures.len(),
                        state.focus_height_z
                    ),
                    pal.focus_line,
                    &pal,
                );
            } else {
                painter.circle_stroke(sp, 5.0, egui::Stroke::new(1.2, pal.focus_line));
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(10.0, -10.0),
                    format!(
                        "Spread {}× (click 1/2: start)",
                        selected_fixtures.len()
                    ),
                    pal.focus_line,
                    &pal,
                );
            }
        }
    }

    // 6b. Underlay calibration interactive guide & HUD
    if let Some(calib) = state.underlay_calib {
        let accent = egui::Color32::from_rgb(55, 200, 225);
        if let Some(hp) = hover_pos.filter(|p| rect.contains(*p)) {
            let cur_w = camera.screen_to_world(hp, rect);
            let ch_stroke = egui::Stroke::new(1.2, accent);
            painter.line_segment(
                [hp + egui::vec2(-10.0, 0.0), hp + egui::vec2(10.0, 0.0)],
                ch_stroke,
            );
            painter.line_segment(
                [hp + egui::vec2(0.0, -10.0), hp + egui::vec2(0.0, 10.0)],
                ch_stroke,
            );
            let hud_text = match calib {
                UnderlayCalibMode::SetOrigin => {
                    format!(
                        "Click stage origin (0,0) · ({:.2}, {:.2})  [Esc]",
                        cur_w[0], cur_w[1]
                    )
                }
                UnderlayCalibMode::CalibrateScale { p1: None } => {
                    "Calibrate 1/2: click start of known dimension  [Esc]".to_string()
                }
                UnderlayCalibMode::CalibrateScale { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    draw_dashed_line(&painter, s1, hp, egui::Stroke::new(1.8, accent), 6.0, 4.0);
                    painter.circle_filled(s1, 4.0, accent);
                    let d = (cur_w[0] - p1[0]).hypot(cur_w[1] - p1[1]);
                    format!("Calibrate 2/2: {d:.2} m measured  [Esc]")
                }
                UnderlayCalibMode::AlignHorizontal { p1: None } => {
                    "Align Horiz 1/2: click 1st point on horizontal line  [Esc]".to_string()
                }
                UnderlayCalibMode::AlignHorizontal { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    draw_dashed_line(&painter, s1, hp, egui::Stroke::new(1.8, accent), 6.0, 4.0);
                    painter.circle_filled(s1, 4.0, accent);
                    let ang = (cur_w[1] - p1[1]).atan2(cur_w[0] - p1[0]).to_degrees();
                    format!("Align Horiz 2/2: {ang:+.1}°  [Esc]")
                }
                UnderlayCalibMode::Move {
                    grab_world,
                    start_origin,
                    snap_x,
                    snap_y,
                } => {
                    let g_stroke = egui::Stroke::new(1.2, accent);
                    if let Some(gx) = snap_x {
                        let sx = camera.world_to_screen([gx, 0.0], rect).x;
                        draw_dashed_line(
                            &painter,
                            egui::pos2(sx, rect.top()),
                            egui::pos2(sx, rect.bottom()),
                            g_stroke,
                            6.0,
                            4.0,
                        );
                    }
                    if let Some(gy) = snap_y {
                        let sy = camera.world_to_screen([0.0, gy], rect).y;
                        draw_dashed_line(
                            &painter,
                            egui::pos2(rect.left(), sy),
                            egui::pos2(rect.right(), sy),
                            g_stroke,
                            6.0,
                            4.0,
                        );
                    }
                    if grab_world.is_some() {
                        let cur_orig = patch
                            .underlay
                            .as_ref()
                            .map(|u| u.origin)
                            .unwrap_or(start_origin);
                        let dx = cur_orig[0] - start_origin[0];
                        let dy = cur_orig[1] - start_origin[1];
                        let mut snap_tags = Vec::new();
                        if let Some(gx) = snap_x {
                            snap_tags.push(format!("X={gx:.1}m"));
                        }
                        if let Some(gy) = snap_y {
                            snap_tags.push(format!("Y={gy:.1}m"));
                        }
                        if snap_tags.is_empty() {
                            format!("Move Δ({dx:+.2}, {dy:+.2}) m  [Shift: axis · Alt: free]")
                        } else {
                            format!(
                                "Move Δ({dx:+.2}, {dy:+.2}) m · Snap {}",
                                snap_tags.join(" ")
                            )
                        }
                    } else {
                        "Drag underlay to move (OSnap grab · snaps to X=0, Y=0, stage edges)  [Esc]"
                            .to_string()
                    }
                }
            };
            draw_cursor_hud(&painter, hp + egui::vec2(14.0, -14.0), hud_text, accent, &pal);
        }
    }

    // 7. Ruler / dimension measurement overlay
    if let Some((a, b)) = state.ruler {
        let pa = camera.world_to_screen(a, rect);
        let pb = camera.world_to_screen(b, rect);
        let r_stroke = egui::Stroke::new(1.8, pal.ruler);
        painter.line_segment([pa, pb], r_stroke);
        painter.circle_filled(pa, 3.5, pal.ruler);
        painter.circle_filled(pb, 3.5, pal.ruler);

        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let dist = (dx * dx + dy * dy).sqrt();
        let angle_deg = dy.atan2(dx).to_degrees();
        let mid = egui::pos2((pa.x + pb.x) * 0.5, (pa.y + pb.y) * 0.5);
        let label = format!("{dist:.2} m  (ΔX {dx:+.2}, ΔY {dy:+.2}, {angle_deg:.0}°)");
        let badge = egui::Rect::from_center_size(
            mid + egui::vec2(0.0, -16.0),
            egui::vec2(label.len() as f32 * 6.3 + 12.0, 18.0),
        );
        painter.rect_filled(badge, 3.0, pal.badge_bg.gamma_multiply(0.95));
        painter.rect_stroke(
            badge,
            3.0,
            egui::Stroke::new(1.0, pal.ruler),
            egui::StrokeKind::Middle,
        );
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(10.0),
            pal.ruler,
        );
    }

    // 7b. CAD full-canvas crosshair + pickbox & active DXF/DWG OSnap glyph
    if settings.show_crosshair && canvas_hovered {
        if let Some(hp) = canvas_hover_pos.filter(|p| rect.contains(*p)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            let cx_pos = state
                .last_osnap
                .map(|h| camera.world_to_screen(h.world, rect))
                .unwrap_or(hp);
            let line_col = if settings.paper_theme {
                egui::Color32::from_rgba_unmultiplied(30, 35, 45, 75)
            } else {
                egui::Color32::from_rgba_unmultiplied(210, 220, 235, 70)
            };
            let box_col = if settings.paper_theme {
                egui::Color32::from_rgba_unmultiplied(25, 30, 40, 170)
            } else {
                egui::Color32::from_rgba_unmultiplied(220, 228, 240, 180)
            };
            let hair_stroke = egui::Stroke::new(1.0, line_col);
            let gap = if settings.tool == PlanTool::SelectMove && state.underlay_calib.is_none() {
                4.5
            } else {
                0.0
            };
            // Horizontal crosshair lines
            if cx_pos.x - gap > rect.left() {
                painter.line_segment(
                    [
                        egui::pos2(rect.left(), cx_pos.y),
                        egui::pos2(cx_pos.x - gap, cx_pos.y),
                    ],
                    hair_stroke,
                );
            }
            if cx_pos.x + gap < rect.right() {
                painter.line_segment(
                    [
                        egui::pos2(cx_pos.x + gap, cx_pos.y),
                        egui::pos2(rect.right(), cx_pos.y),
                    ],
                    hair_stroke,
                );
            }
            // Vertical crosshair lines
            if cx_pos.y - gap > rect.top() {
                painter.line_segment(
                    [
                        egui::pos2(cx_pos.x, rect.top()),
                        egui::pos2(cx_pos.x, cx_pos.y - gap),
                    ],
                    hair_stroke,
                );
            }
            if cx_pos.y + gap < rect.bottom() {
                painter.line_segment(
                    [
                        egui::pos2(cx_pos.x, cx_pos.y + gap),
                        egui::pos2(cx_pos.x, rect.bottom()),
                    ],
                    hair_stroke,
                );
            }
            // Pickbox in SelectMove mode
            if gap > 0.0 {
                let pb = egui::Rect::from_center_size(cx_pos, egui::vec2(gap * 2.0, gap * 2.0));
                painter.rect_stroke(
                    pb,
                    0.0,
                    egui::Stroke::new(1.1, box_col),
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
    if let Some(hit) = state.last_osnap {
        let sp = camera.world_to_screen(hit.world, rect);
        if rect.contains(sp) {
            crate::osnap::draw_osnap_marker(&painter, sp, hit.kind, settings.paper_theme);
        }
    }

    // 8. CAD Rulers (top + left with live cursor tracking)
    draw_plan_rulers(
        &ui.painter_at(outer_rect),
        outer_rect,
        rect,
        camera,
        proj,
        state.hover_world,
        &pal,
    );

    action
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{FixtureType, Orientation, Vec3};

    fn make_test_fixture(ch: u32, name: &str, ftype: FixtureType, fp: Option<u16>, pos: [f32; 3]) -> Fixture {
        Fixture {
            id: format!("{name}-{ch}"),
            channel: Some(ch),
            unit: None,
            name: name.into(),
            model: String::new(),
            fixture_type: ftype,
            gdtf: None,
            mode: None,
            address: None,
            footprint: fp,
            position: Vec3::new(pos[0], pos[1], pos[2]),
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation::default(),
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 1.0,
            beam_rotation: 0.0,
            shutters: Default::default(),
            static_gobo: String::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: Vec::new(),
            virtual_patch: false,
            layer: String::new(),
        }
    }

    #[test]
    fn plan_camera_world_screen_roundtrip() {
        let cam = PlanCamera {
            center: [1.5, -2.0],
            pixels_per_meter: 50.0,
        };
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let world = [3.25, 1.75];
        let sp = cam.world_to_screen(world, rect);
        let back = cam.screen_to_world(sp, rect);
        assert!((back[0] - world[0]).abs() < 1e-4);
        assert!((back[1] - world[1]).abs() < 1e-4);
    }

    #[test]
    fn snap_underlay_anchor_snaps_to_axes_stage_edges_and_grid() {
        let stage = Stage {
            enabled: true,
            width: 12.0,
            depth: 10.0,
            ..Default::default()
        };
        // Near origin (0, 0) -> snaps to X=0 and Y=0
        let (pt, gx, gy) = snap_underlay_anchor([0.08, -0.09], &stage, SnapStep::Q25, 50.0, false);
        assert_eq!(gx, Some(0.0));
        assert_eq!(gy, Some(0.0));
        assert!(pt[0].abs() < 1e-5 && pt[1].abs() < 1e-5);

        // Near right stage edge (+6.0) and front edge (-5.0)
        let (pt2, gx2, gy2) =
            snap_underlay_anchor([5.92, -4.93], &stage, SnapStep::Q25, 50.0, false);
        assert_eq!(gx2, Some(6.0));
        assert_eq!(gy2, Some(-5.0));
        assert!((pt2[0] - 6.0).abs() < 1e-5 && (pt2[1] - (-5.0)).abs() < 1e-5);

        // Alt bypasses all snapping
        let (pt3, gx3, gy3) =
            snap_underlay_anchor([0.08, -0.09], &stage, SnapStep::Q25, 50.0, true);
        assert!(gx3.is_none() && gy3.is_none());
        assert!((pt3[0] - 0.08).abs() < 1e-5);
    }

    #[test]
    fn instrument_summary_groups_by_name_and_footprint() {
        let fixtures = vec![
            make_test_fixture(1, "Robin T1", FixtureType::MovingHead, Some(49), [0.0, 0.0, 5.0]),
            make_test_fixture(2, "Robin T1", FixtureType::MovingHead, Some(49), [1.0, 0.0, 5.0]),
            make_test_fixture(3, "PAR LED", FixtureType::LedPar, Some(7), [2.0, 0.0, 5.0]),
        ];
        let summary = build_instrument_summary(&fixtures);
        assert_eq!(summary.len(), 2);
        assert_eq!(summary[0].name, "PAR LED");
        assert_eq!(summary[0].count, 1);
        assert_eq!(summary[1].name, "Robin T1");
        assert_eq!(summary[1].count, 2);
    }

    #[test]
    fn snap_coord_and_alignment_guides() {
        assert!((snap_coord(1.13, SnapStep::Q25) - 1.25).abs() < 1e-5);
        assert!((snap_coord(1.13, SnapStep::Half) - 1.0).abs() < 1e-5);
        assert!((snap_coord(1.13, SnapStep::Off) - 1.13).abs() < 1e-5);
        assert_eq!(snap_world_point([1.13, -0.37], SnapStep::Q25, true), [1.13, -0.37]);

        let fixtures = vec![
            make_test_fixture(1, "A", FixtureType::LedPar, None, [2.0, 3.0, 5.0]),
            make_test_fixture(2, "B", FixtureType::LedPar, None, [-1.5, 3.0, 5.0]),
        ];
        let (aligned, gx, gy) =
            find_alignment_guides("B-2", [0.05, 2.95], &fixtures, PlanProjection::Top, 0.12);
        assert_eq!(gx, Some(0.0));
        assert_eq!(gy, Some(3.0));
        assert_eq!(aligned, [0.0, 3.0]);
    }

    #[test]
    fn detect_lighting_pipes_clusters_elevated_rows() {
        let fixtures = vec![
            make_test_fixture(1, "A", FixtureType::LedPar, None, [-3.0, 2.0, 6.0]),
            make_test_fixture(2, "A", FixtureType::LedPar, None, [0.0, 2.05, 6.0]),
            make_test_fixture(3, "A", FixtureType::LedPar, None, [3.0, 1.98, 6.0]),
            // Floor fixture should be ignored
            make_test_fixture(4, "Floor", FixtureType::LedPar, None, [-2.0, -3.0, 0.2]),
            make_test_fixture(5, "Floor", FixtureType::LedPar, None, [2.0, -3.0, 0.2]),
        ];
        let pipes = detect_lighting_pipes(&fixtures);
        assert_eq!(pipes.len(), 1);
        assert_eq!(pipes[0].count, 3);
        assert!((pipes[0].z - 6.0).abs() < 0.05);
        assert!(pipes[0].x_min < -3.0 && pipes[0].x_max > 3.0);

        let mut patch = Patch {
            fixtures,
            ..Default::default()
        };
        let auto_pipes = uncovered_auto_pipes(&patch);
        assert_eq!(auto_pipes.len(), 1);
        assert_eq!(fixtures_on_detected_pipe(&patch, &auto_pipes[0]).len(), 3);

        // Once covered by an explicit pipe, it disappears from uncovered_auto_pipes
        let mut st = PlanInteractionState::default();
        assert_eq!(st.uncovered_auto_pipes_cached(&patch).len(), 1);
        patch.pipes.push(viz_core::LightingPipe {
            uid: "p1".into(),
            name: "LX 1".into(),
            x_min: -4.0,
            x_max: 4.0,
            y: 2.0,
            z: 6.0,
            y2: None,
            z2: None,
            diameter: 0.05,
            layer: String::new(),
        });
        // Same patch.version hits cache; incrementing patch.version invalidates it
        assert_eq!(st.uncovered_auto_pipes_cached(&patch).len(), 1);
        patch.version += 1;
        assert!(st.uncovered_auto_pipes_cached(&patch).is_empty());
        assert!(uncovered_auto_pipes(&patch).is_empty());
    }

    #[test]
    fn scenery_edges_extract_once_and_project_across_views() {
        let mesh = SceneryMesh {
            vertices: vec![
                [0.0, 0.0, 0.0],
                [4.0, 0.0, 0.0],
                [4.0, 3.0, 0.0],
                [0.0, 3.0, 0.0],
            ],
            indices: vec![0, 1, 2, 0, 2, 3],
            layer: "mvr_draperie".into(),
            ..Default::default()
        };
        let mut patch = Patch::default();
        patch.layers.push(viz_core::PlanLayer {
            id: "mvr_draperie".into(),
            name: "DRAPERIE".into(),
            visibility: viz_core::LayerVisibility::Visible,
            locked: true,
            printable: true,
            opacity: 1.0,
            default_z: Some(0.0),
            order: 21,
            builtin: false,
        });
        let edges = extract_all_scenery_edges(&[mesh]);
        // Coplanar diagonal stripped -> 4 boundary edges in 1 layer bucket
        assert_eq!(edges.len(), 1);
        assert_eq!(edges[0].0, "mvr_draperie");
        assert_eq!(edges[0].1.len(), 4);
        let col = egui::Color32::from_rgba_unmultiplied(200, 200, 200, 255);
        let top_verts = project_scenery_edges_2d(
            &edges,
            PlanProjection::Top,
            col,
            &patch,
            viz_core::LAYER_LIGHTING,
            viz_core::LayerOptions::ShowSnapModifyOthers,
        );
        let front_verts = project_scenery_edges_2d(
            &edges,
            PlanProjection::Front,
            col,
            &patch,
            viz_core::LAYER_LIGHTING,
            viz_core::LayerOptions::ShowSnapModifyOthers,
        );
        assert_eq!(top_verts.len(), 8);
        assert_eq!(front_verts.len(), 8);
        // In Front view (X, Z), all floor vertices have Z = 0
        assert!(front_verts.iter().all(|v| v.pos[1].abs() < 1e-5));

        // Hiding the scenery layer removes its projected edges without re-extracting 3D edges
        patch.layers[0].visibility = viz_core::LayerVisibility::Hidden;
        let hidden_verts = project_scenery_edges_2d(
            &edges,
            PlanProjection::Top,
            col,
            &patch,
            viz_core::LAYER_LIGHTING,
            viz_core::LayerOptions::ShowSnapModifyOthers,
        );
        assert!(hidden_verts.is_empty());
    }

    #[test]
    fn cad_align_distribute_mirror_and_numbering_sort() {
        let items = vec![
            ("a".into(), [-3.0, 2.0, 5.0]),
            ("b".into(), [1.0, 2.5, 6.0]),
            ("c".into(), [3.0, 1.5, 5.5]),
        ];

        // Align Y aligns all to first item's Y (2.0)
        let aligned = align_positions(&items, AlignAxis::Y);
        assert_eq!(aligned.len(), 3);
        for (_, p) in &aligned {
            assert!((p[1] - 2.0).abs() < 1e-5);
        }

        // Distribute X spaces [-3.0, 1.0, 3.0] -> [-3.0, 0.0, 3.0]
        let dist = distribute_positions(&items, DistributeAxis::X);
        assert!((dist[0].1[0] - (-3.0)).abs() < 1e-5);
        assert!((dist[1].1[0] - 0.0).abs() < 1e-5);
        assert!((dist[2].1[0] - 3.0).abs() < 1e-5);

        // Mirror across X=0 flips X, focus X, yaw, roll, and beam_rotation
        let (mp, mf, mo, mrot) =
            mirror_x_transform([-2.5, 1.0, 5.0], [-0.5, 0.0, 0.0], [30.0, 10.0, 15.0], 20.0);
        assert_eq!(mp, [2.5, 1.0, 5.0]);
        assert_eq!(mf, [0.5, 0.0, 0.0]);
        assert_eq!(mo, [-30.0, 10.0, -15.0]);
        assert_eq!(mrot, -20.0);

        // Spotlight Auto-Numbering sort orders
        assert_eq!(
            sort_for_numbering(&items, AutoNumberOrder::LeftToRight),
            vec!["a", "b", "c"]
        );
        assert_eq!(
            sort_for_numbering(&items, AutoNumberOrder::RightToLeft),
            vec!["c", "b", "a"]
        );
        assert_eq!(
            sort_for_numbering(&items, AutoNumberOrder::FrontToBack),
            vec!["c", "a", "b"]
        );
        assert_eq!(
            sort_for_numbering(&items, AutoNumberOrder::SelectionOrder),
            vec!["a", "b", "c"]
        );
    }

    #[test]
    fn moving_head_and_conventional_2d_angles_match_3d_world_axes() {
        let center = egui::pos2(100.0, 100.0);
        // Moving head: local +Y (FRONT arrow) must match 3D mat4_rot_z(yaw) * (0, 1, 0)
        // mapped to screen (+X right, +Y world -> -Y screen / up).
        let cases = [
            (0.0f32, egui::pos2(100.0, 90.0)),   // +Y world = screen UP
            (90.0, egui::pos2(90.0, 100.0)),     // -X world = screen LEFT
            (180.0, egui::pos2(100.0, 110.0)),   // -Y world = screen DOWN
            (-90.0, egui::pos2(110.0, 100.0)),   // +X world = screen RIGHT
        ];
        for (yaw, expected) in cases {
            let mut mh = make_test_fixture(1, "MH", FixtureType::MovingHead, None, [0.0, 0.0, 5.0]);
            mh.orientation.yaw = yaw;
            mh.focus_point = Vec3::new(3.0, -4.0, 0.0); // ignored for MovingHead
            let angle = fixture_plan_angle(&mh, PlanProjection::Top);
            let front = rot_pt(center, [0.0, 1.0], angle, 10.0);
            assert!(
                (front.x - expected.x).abs() < 1e-3 && (front.y - expected.y).abs() < 1e-3,
                "yaw={yaw}: got ({:.2},{:.2}), expected ({:.2},{:.2})",
                front.x,
                front.y,
                expected.x,
                expected.y
            );
        }

        // Conventional fixture: local +Y (lens/gel) must point toward focus_point in screen space
        let focus_cases = [
            ([0.0, 4.0, 0.0], egui::pos2(100.0, 90.0)),  // focus +Y = screen UP
            ([0.0, -4.0, 0.0], egui::pos2(100.0, 110.0)), // focus -Y = screen DOWN
            ([4.0, 0.0, 0.0], egui::pos2(110.0, 100.0)),  // focus +X = screen RIGHT
            ([-4.0, 0.0, 0.0], egui::pos2(90.0, 100.0)),  // focus -X = screen LEFT
        ];
        for (focus, expected) in focus_cases {
            let mut par = make_test_fixture(2, "PAR", FixtureType::Dimmer, None, [0.0, 0.0, 5.0]);
            par.focus_point = Vec3::new(focus[0], focus[1], focus[2]);
            let angle = fixture_plan_angle(&par, PlanProjection::Top);
            let front = rot_pt(center, [0.0, 1.0], angle, 10.0);
            assert!(
                (front.x - expected.x).abs() < 1e-3 && (front.y - expected.y).abs() < 1e-3,
                "focus={focus:?}: got ({:.2},{:.2}), expected ({:.2},{:.2})",
                front.x,
                front.y,
                expected.x,
                expected.y
            );
        }
    }

    #[test]
    fn distribute_line_positions_and_pipe_snap() {
        let pts = distribute_line_positions([-3.0, 2.0, 5.0], [3.0, 2.0, 5.0], 4);
        assert_eq!(pts.len(), 4);
        assert_eq!(pts[0], [-3.0, 2.0, 5.0]);
        assert_eq!(pts[1], [-1.0, 2.0, 5.0]);
        assert_eq!(pts[2], [1.0, 2.0, 5.0]);
        assert_eq!(pts[3], [3.0, 2.0, 5.0]);
        assert_eq!(distribute_line_positions([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 1), vec![[1.0, 2.0, 3.0]]);
        assert!(distribute_line_positions([0.0; 3], [1.0; 3], 0).is_empty());

        let pipes = vec![
            DetectedPipe {
                y: 2.0,
                z: 6.2,
                x_min: -4.0,
                x_max: 4.0,
                count: 4,
            },
            DetectedPipe {
                y: -1.5,
                z: 4.8,
                x_min: -3.0,
                x_max: 3.0,
                count: 3,
            },
        ];
        assert_eq!(snap_to_detected_pipe([0.5, 2.15], &pipes, 0.22), Some((0, 2.0, 6.2)));
        assert_eq!(snap_to_detected_pipe([0.0, -1.4], &pipes, 0.22), Some((1, -1.5, 4.8)));
        assert_eq!(snap_to_detected_pipe([0.0, 0.0], &pipes, 0.22), None);
        assert_eq!(snap_to_detected_pipe([10.0, 2.0], &pipes, 0.22), None);
    }

    #[test]
    fn compute_multi_focus_point_parallel_and_spread() {
        let sel = vec![
            ("f1".to_string(), [-3.0, 2.0, 5.0]),
            ("f2".to_string(), [3.0, 2.0, 5.0]),
            ("f3".to_string(), [0.0, 2.0, 5.0]),
        ];

        // Point: all converge on target_a
        let pts = compute_multi_focus_targets(&sel, FocusMode::Point, [0.5, -1.0, 1.6], None);
        assert_eq!(pts.len(), 3);
        for (_, t) in &pts {
            assert_eq!(*t, [0.5, -1.0, 1.6]);
        }

        // Parallel: centroid is (0.0, 2.0); aiming at (1.0, -2.0, 1.5) shifts each by (+1, -4)
        let par = compute_multi_focus_targets(&sel, FocusMode::Parallel, [1.0, -2.0, 1.5], None);
        assert_eq!(par[0], ("f1".into(), [-2.0, -2.0, 1.5]));
        assert_eq!(par[1], ("f2".into(), [4.0, -2.0, 1.5]));
        assert_eq!(par[2], ("f3".into(), [1.0, -2.0, 1.5]));

        // Spread left->right: f1 (-3) -> -4, f3 (0) -> 0, f2 (+3) -> +4 (no crossing)
        let spr = compute_multi_focus_targets(
            &sel,
            FocusMode::Spread,
            [-4.0, -1.0, 0.0],
            Some([4.0, -1.0, 0.0]),
        );
        assert_eq!(spr[0], ("f1".into(), [-4.0, -1.0, 0.0]));
        assert_eq!(spr[1], ("f3".into(), [0.0, -1.0, 0.0]));
        assert_eq!(spr[2], ("f2".into(), [4.0, -1.0, 0.0]));

        // Spread right->left: f2 (+3) -> +4, f3 (0) -> 0, f1 (-3) -> -4 (still no crossing)
        let spr_rev = compute_multi_focus_targets(
            &sel,
            FocusMode::Spread,
            [4.0, -1.0, 0.0],
            Some([-4.0, -1.0, 0.0]),
        );
        assert_eq!(spr_rev[0], ("f2".into(), [4.0, -1.0, 0.0]));
        assert_eq!(spr_rev[1], ("f3".into(), [0.0, -1.0, 0.0]));
        assert_eq!(spr_rev[2], ("f1".into(), [-4.0, -1.0, 0.0]));
    }

    #[test]
    fn ruler_step_and_approx_scale() {
        assert_eq!(ruler_step_meters(10.0), 10.0);
        assert_eq!(ruler_step_meters(45.0), 2.0);
        assert_eq!(ruler_step_meters(80.0), 1.0);
        assert_eq!(ruler_step_meters(160.0), 0.5);
        assert_eq!(approx_scale_denominator(75.6), 50);
        assert_eq!(approx_scale_denominator(37.8), 100);
    }

    #[test]
    fn page_frame_dimensions_and_auto_scale() {
        let stage = Stage::default(); // 12m x 8m
        let (ctr, size, denom) =
            compute_page_frame_meters(Paper::A3, Some(50), &stage, &[], PlanProjection::Top);
        assert_eq!(ctr, [0.0, 0.0]);
        assert_eq!(denom, 50);
        assert!((size[0] - 21.0).abs() < 0.05);
        assert!((size[1] - 14.85).abs() < 0.05);

        let (_, _, auto_denom) =
            compute_page_frame_meters(Paper::A3, None, &stage, &[], PlanProjection::Top);
        assert_eq!(auto_denom, 50);
    }

    #[test]
    fn pipe_insert_fixed_and_span() {
        // Horizontal 0°
        let (p0, p1) = compute_pipe_fixed([1.5, 2.0, 6.5], 10.0, 0.0);
        assert!((p0[0] - (-3.5)).abs() < 1e-4 && (p1[0] - 6.5).abs() < 1e-4);
        assert!((p0[1] - 2.0).abs() < 1e-4 && (p1[1] - 2.0).abs() < 1e-4);

        // Front-to-back 90°
        let (fp0, fp1) = compute_pipe_fixed([2.0, 1.0, 5.0], 8.0, 90.0);
        assert!((fp0[0] - 2.0).abs() < 1e-4 && (fp1[0] - 2.0).abs() < 1e-4);
        assert!((fp0[1] - (-3.0)).abs() < 1e-4 && (fp1[1] - 5.0).abs() < 1e-4);

        // Diagonal free 2-click span
        let (dp0, dp1) = compute_pipe_span([0.0, 0.0, 6.0], [3.0, 4.0, 7.0], false);
        assert_eq!(dp0, [0.0, 0.0, 6.0]);
        assert_eq!(dp1, [3.0, 4.0, 7.0]);

        // Shift-constrained 45° snap
        let (sp0, sp1) = compute_pipe_span([0.0, 0.0, 6.0], [3.0, 0.2, 6.0], true);
        assert!((sp1[1] - sp0[1]).abs() < 1e-4);

        // Degenerate click enforces minimum 0.5m span
        let (mp0, mp1) = compute_pipe_span([1.0, 0.0, 5.0], [1.1, 0.0, 5.0], false);
        assert!((mp1[0] - mp0[0] - 0.5).abs() < 1e-5);
    }

    #[test]
    fn fixture_svg_strokes_gpu_matches_rot_pt_and_skips_selected_or_dragged() {
        let mut f1 = make_test_fixture(1, "F1", FixtureType::Dimmer, Some(1), [2.0, -1.5, 5.0]);
        f1.id = "f1".into();
        f1.gdtf = Some("gdtf_a".into());
        f1.orientation.yaw = 35.0;
        let mut f2 = make_test_fixture(2, "F2", FixtureType::Dimmer, Some(1), [4.0, 0.0, 5.0]);
        f2.id = "f2".into();
        f2.gdtf = Some("gdtf_a".into());

        let patch = Patch {
            version: 7,
            stage: viz_core::Stage::default(),
            scenery_count: 0,
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlay: None,
            fixtures: vec![f1.clone(), f2],
        };
        let fp = ModelFootprint2D {
            outline: vec![[-0.2, -0.2], [0.2, -0.2], [0.2, 0.2], [-0.2, 0.2]],
            head_outline: Vec::new(),
            svg_strokes: vec![viz_core::SvgPolyline2D {
                points: vec![[0.1, 0.2], [-0.15, 0.05]],
                closed: false,
            }],
            thumb_strokes: Vec::new(),
            min_u: -0.2,
            max_u: 0.2,
            min_v: -0.2,
            max_v: 0.2,
        };
        let mut fp_cache = HashMap::new();
        fp_cache.insert(("gdtf_a".to_string(), 0u8), Some(fp));

        let settings = PlanSettings::default();
        // Select f2 so only f1 is batched to GPU
        let verts = build_fixture_svg_strokes_gpu(
            &patch,
            PlanProjection::Top,
            &settings,
            egui::Color32::WHITE,
            &fp_cache,
            &["f2".to_string()],
            None,
        );
        assert_eq!(verts.len(), 2, "only static f1 should be in GPU batch");

        // Verify world-space projection matches CPU rot_pt + world_to_screen identically
        let cam = PlanCamera {
            center: [0.5, -0.25],
            pixels_per_meter: 40.0,
        };
        let rect = egui::Rect::from_min_size(egui::pos2(10.0, 20.0), egui::vec2(800.0, 600.0));
        let f1_screen = cam.world_to_screen([2.0, -1.5], rect);
        let angle = fixture_plan_angle(&f1, PlanProjection::Top);
        let expected_p0 = rot_pt(f1_screen, [0.1, 0.2], angle, cam.pixels_per_meter);
        let gpu_p0 = cam.world_to_screen(verts[0].pos, rect);
        assert!((expected_p0.x - gpu_p0.x).abs() < 1e-3);
        assert!((expected_p0.y - gpu_p0.y).abs() < 1e-3);
    }

    #[test]
    fn label_lod_thresholds_and_selection_override() {
        // Below 18 ppm: no labels at all (even when selected)
        assert!(!should_draw_primary_labels(12.0));
        assert!(!should_draw_detail_labels(12.0, true));

        // Intermediate zoom (18..32 ppm): primary channel badge only, except selected fixtures
        assert!(should_draw_primary_labels(24.0));
        assert!(!should_draw_detail_labels(24.0, false));
        assert!(should_draw_detail_labels(24.0, true));

        // Zoomed in (>= 32 ppm): all labels
        assert!(should_draw_primary_labels(32.0));
        assert!(should_draw_detail_labels(32.0, false));
    }

    #[test]
    fn fixture_labels_place_gel_at_front_and_channel_at_rear() {
        let pos = egui::pos2(100.0, 100.0);
        let sz = egui::vec2(24.0, 10.0);
        // 1. Face (angle=0, pointing up / -Y_screen): gel above (y<100), channel below (y>100)
        let (fwd0, back0, _) = fixture_label_axes(0.0);
        let gel0 = oriented_label_center(pos, fwd0, 12.0, 3.0, sz);
        let ch0 = pos + back0 * (12.0 + 8.5 + 2.0);
        assert!(gel0.y < pos.y - 15.0 && (gel0.x - pos.x).abs() < 1e-4);
        assert!(ch0.y > pos.y + 15.0 && (ch0.x - pos.x).abs() < 1e-4);

        // 2. Contre (angle=PI, pointing down / +Y_screen): gel below, channel above
        let (fwd180, back180, _) = fixture_label_axes(std::f32::consts::PI);
        let gel180 = oriented_label_center(pos, fwd180, 12.0, 3.0, sz);
        let ch180 = pos + back180 * (12.0 + 8.5 + 2.0);
        assert!(gel180.y > pos.y + 15.0);
        assert!(ch180.y < pos.y - 15.0);

        // 3. Side light (angle=PI/2, pointing left / -X_screen): gel left, channel right
        let (fwd90, back90, _) = fixture_label_axes(std::f32::consts::FRAC_PI_2);
        let gel90 = oriented_label_center(pos, fwd90, 12.0, 3.0, sz);
        let ch90 = pos + back90 * (12.0 + 8.5 + 2.0);
        // Horizontal clearance includes half label width (12.0) so it never overlaps symbol
        assert!(gel90.x < pos.x - 25.0 && (gel90.y - pos.y).abs() < 1e-4);
        assert!(ch90.x > pos.x + 20.0 && (ch90.y - pos.y).abs() < 1e-4);
    }
}
