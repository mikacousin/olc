//! Vectorworks-style 2D orthographic lighting plan view.

use std::collections::{BTreeMap, HashMap, hash_map::DefaultHasher};
use std::hash::{Hash, Hasher};
use std::sync::{Arc, mpsc};

type Edge3D = ([f32; 3], [f32; 3]);
type LayeredSceneryEdges = Vec<(String, Vec<Edge3D>)>;
type SceneryEdges3D = Arc<LayeredSceneryEdges>;
const SCENERY_EDGES_ASYNC_TRIS: usize = 60_000;

use eframe::egui;
use viz_core::{
    CatalogEntry, Fixture, FixtureModel3D, FixtureModelQuality, FixtureShape, Paper, Patch,
    SceneryMesh, Stage, TiltConvention,
};
pub use viz_export::PlanProjection;
use viz_export::{ModelFootprint2D, compute_model_footprint};
use viz_render::dmx_eval::ResolvedFixture;
use viz_render::math::parse_hex_color;

const MIN_PPM: f32 = 8.0;
const MAX_PPM: f32 = 300.0;

mod annotations;
mod chrome;
mod geometry;
mod picking;
mod render;
mod symbols;
mod tools;

use annotations::*;
#[cfg(test)]
use chrome::ruler_step_meters;
use chrome::{RULER_LEFT_W, RULER_TOP_H, draw_cursor_hud, draw_plan_rulers, paper_label};
pub use chrome::{approx_scale_denominator, compute_page_frame_meters};
pub use geometry::{
    DetectedPipe, InstrumentSummaryRow, align_positions, all_3d_pipes, build_instrument_summary,
    compute_multi_focus_targets, compute_pipe_fixed, compute_pipe_span, detect_lighting_pipes,
    distribute_line_positions, distribute_positions, find_alignment_guides,
    fixtures_on_detected_pipe, mirror_x_transform, pick_fixtures_in_rect, proj_user_origin,
    snap_angle_45, snap_coord, snap_to_detected_pipe, snap_to_explicit_pipe, snap_underlay_anchor,
    snap_world_point, snap_world_point_with_origin, sort_for_numbering, uncovered_auto_pipes,
};
use geometry::{extract_all_scenery_edges, project_scenery_edges_2d};
use picking::*;
pub use symbols::draw_fixture_thumbnail;
use symbols::*;
pub use tools::{PlanViewInput, show_plan_2d};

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
    InsertStageDeck,
    InsertScenery,
    InsertAV,
    Focus,
    Number,
    Ruler,
    Annotate,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StageDeckInsertKind {
    #[default]
    Deck,
    Stairs,
    Ramp,
}

impl StageDeckInsertKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Deck => "Deck",
            Self::Stairs => "Stairs",
            Self::Ramp => "Ramp",
        }
    }

    pub fn primitive(self) -> &'static str {
        match self {
            Self::Deck => "stage_deck",
            Self::Stairs => "stairs",
            Self::Ramp => "ramp",
        }
    }

    pub fn kind(self) -> &'static str {
        match self {
            Self::Deck => "riser",
            Self::Stairs | Self::Ramp => "architecture",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SceneryInsertKind {
    #[default]
    Box,
    Wall,
    Cylinder,
    Cone,
    Sphere,
    Plane,
    PersonStanding,
    PersonSeated,
    Chair,
    Table,
}

impl SceneryInsertKind {
    pub const ALL: [Self; 10] = [
        Self::Box,
        Self::Wall,
        Self::Cylinder,
        Self::Cone,
        Self::Sphere,
        Self::Plane,
        Self::PersonStanding,
        Self::PersonSeated,
        Self::Chair,
        Self::Table,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Box => "Box",
            Self::Wall => "Wall",
            Self::Cylinder => "Cyl",
            Self::Cone => "Cone",
            Self::Sphere => "Sphere",
            Self::Plane => "Plane",
            Self::PersonStanding => "Person",
            Self::PersonSeated => "Seated",
            Self::Chair => "Chair",
            Self::Table => "Table",
        }
    }

    pub fn primitive_str(self) -> &'static str {
        match self {
            Self::Box => "box",
            Self::Wall => "wall",
            Self::Cylinder => "cylinder",
            Self::Cone => "cone",
            Self::Sphere => "sphere",
            Self::Plane => "plane",
            Self::PersonStanding => "person_standing",
            Self::PersonSeated => "person_seated",
            Self::Chair => "chair",
            Self::Table => "table",
        }
    }

    pub fn kind_str(self) -> &'static str {
        match self {
            Self::Wall => "architecture",
            Self::PersonStanding | Self::PersonSeated => "person",
            Self::Chair | Self::Table => "prop",
            _ => "primitive",
        }
    }

    pub fn default_size(self) -> [f32; 3] {
        match self {
            Self::Box => [2.0, 2.0, 1.0],
            Self::Wall => [4.0, 0.15, 3.5],
            Self::Cylinder => [1.0, 1.0, 2.0],
            Self::Cone => [1.2, 1.2, 2.0],
            Self::Sphere => [1.0, 1.0, 1.0],
            Self::Plane => [4.0, 4.0, 0.05],
            Self::PersonStanding => [0.5, 0.35, 1.75],
            Self::PersonSeated => [0.5, 0.6, 1.25],
            Self::Chair => [0.5, 0.5, 0.9],
            Self::Table => [1.6, 0.8, 0.75],
        }
    }

    pub fn default_color(self) -> [f32; 3] {
        match self {
            Self::Box | Self::Cylinder | Self::Cone | Self::Sphere => [0.68, 0.68, 0.70],
            Self::Wall => [0.78, 0.77, 0.74],
            Self::Plane => [0.55, 0.55, 0.58],
            Self::PersonStanding | Self::PersonSeated => [0.76, 0.70, 0.65],
            Self::Chair => [0.48, 0.38, 0.30],
            Self::Table => [0.52, 0.42, 0.32],
        }
    }

    pub fn supports_two_point(self) -> bool {
        matches!(
            self,
            Self::Box | Self::Wall | Self::Cylinder | Self::Cone | Self::Sphere | Self::Plane
        )
    }

    pub fn is_round(self) -> bool {
        matches!(self, Self::Cylinder | Self::Cone | Self::Sphere)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SceneryInsertMode {
    #[default]
    Click,
    TwoPoint,
}

impl SceneryInsertMode {
    pub fn label(self) -> &'static str {
        match self {
            Self::Click => "Click",
            Self::TwoPoint => "2-Point",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum AvInsertKind {
    #[default]
    LedWall,
    VideoScreen,
    LineArray,
    Speaker,
    Monitor,
}

impl AvInsertKind {
    pub const ALL: [Self; 5] = [
        Self::LedWall,
        Self::VideoScreen,
        Self::LineArray,
        Self::Speaker,
        Self::Monitor,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::LedWall => "LED Wall",
            Self::VideoScreen => "Screen",
            Self::LineArray => "Line Array",
            Self::Speaker => "Speaker",
            Self::Monitor => "Wedge",
        }
    }

    pub fn primitive_str(self) -> &'static str {
        match self {
            Self::LedWall => "led_wall",
            Self::VideoScreen => "video_screen",
            Self::LineArray => "line_array",
            Self::Speaker => "speaker",
            Self::Monitor => "monitor",
        }
    }

    pub fn kind_str(self) -> &'static str {
        match self {
            Self::LedWall | Self::VideoScreen => "video",
            Self::LineArray | Self::Speaker | Self::Monitor => "audio",
        }
    }

    pub fn default_size(self) -> [f32; 3] {
        match self {
            Self::LedWall => [6.0, 0.15, 3.5],
            Self::VideoScreen => [4.0, 0.12, 2.25],
            Self::LineArray => [1.1, 0.65, 2.8],
            Self::Speaker => [0.6, 0.55, 0.9],
            Self::Monitor => [0.55, 0.45, 0.35],
        }
    }

    pub fn default_color(self) -> [f32; 3] {
        match self {
            Self::LedWall => [0.12, 0.13, 0.16],
            Self::VideoScreen => [0.82, 0.84, 0.86],
            Self::LineArray | Self::Speaker | Self::Monitor => [0.14, 0.15, 0.17],
        }
    }

    pub fn default_z(self) -> f32 {
        match self {
            Self::LedWall => 1.0,
            Self::VideoScreen => 1.5,
            Self::LineArray => 5.0,
            Self::Speaker | Self::Monitor => 0.0,
        }
    }

    pub fn supports_two_point(self) -> bool {
        matches!(self, Self::LedWall | Self::VideoScreen)
    }

    pub fn supports_mirror(self) -> bool {
        matches!(self, Self::LineArray | Self::Speaker | Self::Monitor)
    }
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

/// Prepared 2D GPU resources for one `PlanUnderlay` in the current frame.
#[derive(Clone)]
pub struct PlanUnderlayDrawItem {
    pub uid: String,
    pub raster: Option<(egui::TextureId, [u32; 2])>,
    pub dxf_gpu: Option<(u64, Arc<Vec<viz_render::PlanLineVertex>>)>,
}

/// Return true when a `PlanUnderlay` anchored on `plane` belongs to `proj`.
pub fn plane_matches_proj(plane: viz_core::UnderlayPlane, proj: PlanProjection) -> bool {
    matches!(
        (plane, proj),
        (viz_core::UnderlayPlane::Top, PlanProjection::Top)
            | (viz_core::UnderlayPlane::Front, PlanProjection::Front)
            | (viz_core::UnderlayPlane::Side, PlanProjection::Side)
    )
}

/// Interactive calibration workflow for the 2D background underlay.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum UnderlayCalibMode {
    CalibrateScale {
        p1: Option<[f32; 2]>,
    },
    AlignHorizontal {
        p1: Option<[f32; 2]>,
    },
    SetOrigin,
    ExtractSectionCrop {
        p1: Option<[f32; 2]>,
    },
    ExcludeArea {
        p1: Option<[f32; 2]>,
    },
    SelectFixtureExample {
        p1: Option<[f32; 2]>,
    },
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

#[derive(Debug, Clone)]
pub struct DragSceneObjectState {
    pub uid: String,
    pub grab_world: [f32; 2],
    pub start_pos: [f32; 3],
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
    pub dragging_scene_object: Option<DragSceneObjectState>,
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
    pub pipe_insert_kind: viz_core::PipeKind,
    pub pipe_truss_width: f32,
    pub pipe_arc_radius: f32,
    pub pipe_arc_start_deg: f32,
    pub pipe_arc_sweep_deg: f32,
    pub pipe_ladder_height: f32,
    pub pipe_rung_count: u32,
    pub pipe_color: String,
    pub drapery_insert_kind: viz_core::DraperyKind,
    pub drapery_insert_mode: PipeInsertMode,
    pub drapery_insert_length: f32,
    pub drapery_insert_angle_deg: f32,
    pub drapery_insert_z_top: f32,
    pub drapery_insert_height: f32,
    pub drapery_insert_pleated: bool,
    pub drapery_insert_mirror_pair: bool,
    pub drapery_insert_anchor: Option<[f32; 2]>,
    pub deck_kind: StageDeckInsertKind,
    pub deck_size: [f32; 3],
    pub deck_angle_deg: f32,
    pub deck_skirt: bool,
    pub deck_grid_nx: usize,
    pub deck_grid_ny: usize,
    pub scenery_kind: SceneryInsertKind,
    pub scenery_mode: SceneryInsertMode,
    pub scenery_size: [f32; 3],
    pub scenery_z: f32,
    pub scenery_yaw_deg: f32,
    pub scenery_color: [f32; 3],
    pub scenery_anchor: Option<[f32; 2]>,
    pub av_kind: AvInsertKind,
    pub av_mode: SceneryInsertMode,
    pub av_size: [f32; 3],
    pub av_z: f32,
    pub av_yaw_deg: f32,
    pub av_boxes: u32,
    pub av_mirror_pair: bool,
    pub av_anchor: Option<[f32; 2]>,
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
    /// True while waiting for the user to click a new Plan User Origin `(0, 0)`.
    pub setting_user_origin: bool,
    /// Cached 2D GDTF footprints keyed by `(gdtf_id, projection_idx)`.
    pub footprint_cache: HashMap<(String, u8), Option<ModelFootprint2D>>,
    /// Cached 3D feature edges of MVR scenery (independent of 2D projection & theme).
    pub scenery_edges_key: Option<u64>,
    pub scenery_edges_3d: Option<SceneryEdges3D>,
    pub scenery_edges_pending: Option<(u64, mpsc::Receiver<(u64, SceneryEdges3D)>)>,
    /// Cached GPU display list for MVR 2D scenery wireframes (per projection: Top/Front/Side).
    pub scenery_mesh_key: [Option<u64>; 3],
    pub scenery_mesh_verts: [Option<Arc<Vec<viz_render::PlanLineVertex>>>; 3],
    /// Cached GPU display list for the stage metric grid & axes (per projection).
    pub grid_mesh_key: [Option<u64>; 3],
    pub grid_mesh_verts: [Option<Arc<Vec<viz_render::PlanLineVertex>>>; 3],
    /// Cached GPU display list for static GDTF 2D SVG fixture symbol strokes (per projection).
    pub fixture_strokes_key: [Option<u64>; 3],
    pub fixture_strokes_verts: [Option<Arc<Vec<viz_render::PlanLineVertex>>>; 3],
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
            dragging_scene_object: None,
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
            pipe_insert_kind: viz_core::PipeKind::Pipe,
            pipe_truss_width: 0.29,
            pipe_arc_radius: 2.0,
            pipe_arc_start_deg: 0.0,
            pipe_arc_sweep_deg: 180.0,
            pipe_ladder_height: 2.5,
            pipe_rung_count: 4,
            pipe_color: String::new(),
            drapery_insert_kind: viz_core::DraperyKind::Leg,
            drapery_insert_mode: PipeInsertMode::Fixed,
            drapery_insert_length: 2.0,
            drapery_insert_angle_deg: 0.0,
            drapery_insert_z_top: 7.0,
            drapery_insert_height: 7.0,
            drapery_insert_pleated: true,
            drapery_insert_mirror_pair: false,
            drapery_insert_anchor: None,
            deck_kind: StageDeckInsertKind::Deck,
            deck_size: [2.0, 1.0, 0.40],
            deck_angle_deg: 0.0,
            deck_skirt: false,
            deck_grid_nx: 1,
            deck_grid_ny: 1,
            scenery_kind: SceneryInsertKind::Box,
            scenery_mode: SceneryInsertMode::Click,
            scenery_size: SceneryInsertKind::Box.default_size(),
            scenery_z: 0.0,
            scenery_yaw_deg: 0.0,
            scenery_color: SceneryInsertKind::Box.default_color(),
            scenery_anchor: None,
            av_kind: AvInsertKind::LedWall,
            av_mode: SceneryInsertMode::Click,
            av_size: AvInsertKind::LedWall.default_size(),
            av_z: AvInsertKind::LedWall.default_z(),
            av_yaw_deg: 0.0,
            av_boxes: 8,
            av_mirror_pair: false,
            av_anchor: None,
            number_next: 1,
            number_step: 1,
            number_skip_occupied: true,
            number_order: AutoNumberOrder::LeftToRight,
            hover_world: None,
            last_osnap: None,
            underlay_calib: None,
            setting_user_origin: false,
            footprint_cache: HashMap::new(),
            scenery_edges_key: None,
            scenery_edges_3d: None,
            scenery_edges_pending: None,
            scenery_mesh_key: [None, None, None],
            scenery_mesh_verts: [None, None, None],
            grid_mesh_key: [None, None, None],
            grid_mesh_verts: [None, None, None],
            fixture_strokes_key: [None, None, None],
            fixture_strokes_verts: [None, None, None],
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
        kind: viz_core::PipeKind,
        truss_width: f32,
        arc_radius: f32,
        arc_start_deg: f32,
        arc_sweep_deg: f32,
        ladder_height: f32,
        rung_count: u32,
        color: String,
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
    SelectSceneObject {
        uid: Option<String>,
    },
    MoveSceneObject {
        uid: String,
        position: [f32; 3],
        commit: bool,
    },
    DeleteSceneObject {
        uid: String,
    },
    InsertStageDeck {
        kind: StageDeckInsertKind,
        position: [f32; 3],
        size: [f32; 3],
        rotation_z: f32,
        skirt: bool,
        grid_nx: usize,
        grid_ny: usize,
    },
    InsertScenery {
        name: String,
        kind: String,
        primitive: String,
        position: [f32; 3],
        rotation: [f32; 3],
        size: [f32; 3],
        color: [f32; 3],
        layer: String,
    },
    InsertAV {
        name: String,
        kind: String,
        primitive: String,
        position: [f32; 3],
        rotation: [f32; 3],
        size: [f32; 3],
        color: [f32; 3],
        step_count: u32,
        mirror_pair: bool,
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
    UnderlayExtractCrop {
        p1: [f32; 2],
        p2: [f32; 2],
    },
    UnderlayExcludeArea {
        p1: [f32; 2],
        p2: [f32; 2],
    },
    UnderlayDetectShapeExample {
        p1: [f32; 2],
        p2: [f32; 2],
    },
    SetUserOrigin {
        origin: [f32; 2],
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
    pub show_beam_footprints: bool,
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
            show_beam_footprints: false,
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

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{FixtureType, Orientation, Vec3};

    fn make_test_fixture(
        ch: u32,
        name: &str,
        ftype: FixtureType,
        fp: Option<u16>,
        pos: [f32; 3],
    ) -> Fixture {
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
    fn pick_fixture_resolves_overlapping_fixtures_with_selection() {
        let cam = PlanCamera {
            center: [0.0, 0.0],
            pixels_per_meter: 50.0,
        };
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let proj = PlanProjection::Top;
        let mt = FixtureType::MovingHead;
        // Three fixtures hung at the same (x, y) at different heights: they overlap
        // exactly in the top view. A fourth sits 0.3 m (15 px) to the side.
        let fixtures = vec![
            make_test_fixture(1, "PC", mt, None, [0.0, 0.0, 8.0]),
            make_test_fixture(2, "PC", mt, None, [0.0, 0.0, 6.0]),
            make_test_fixture(3, "PC", mt, None, [0.0, 0.0, 4.0]),
            make_test_fixture(4, "PC", mt, None, [0.3, 0.0, 6.0]),
        ];
        let cursor = cam.world_to_screen([0.0, 0.0], rect);
        let pick = |preferred: &[&str]| {
            let preferred: Vec<String> = preferred.iter().map(|s| s.to_string()).collect();
            pick_fixture_at_preferring(cursor, &cam, rect, &fixtures, proj, 22.0, &preferred)
                .map(|(id, _)| id)
        };

        // Nothing selected: the fixture drawn on top (last in the list) wins.
        assert_eq!(pick(&[]).as_deref(), Some("PC-3"));
        // Selecting any overlapping fixture makes it the one picked (and dragged).
        assert_eq!(pick(&["PC-1"]).as_deref(), Some("PC-1"));
        assert_eq!(pick(&["PC-2"]).as_deref(), Some("PC-2"));
        assert_eq!(pick(&["PC-2", "PC-3"]).as_deref(), Some("PC-3"));
        // A selected fixture clearly farther away does not steal the pick.
        assert_eq!(pick(&["PC-4"]).as_deref(), Some("PC-3"));
        // Out of range: nothing.
        let far = egui::pos2(cursor.x + 200.0, cursor.y);
        assert!(pick_fixture_at_preferring(far, &cam, rect, &fixtures, proj, 22.0, &[]).is_none());
        // The plain picker follows the same top-most rule.
        assert_eq!(
            pick_fixture_at(cursor, &cam, rect, &fixtures, proj, 22.0).map(|(id, _)| id),
            Some("PC-3".to_string())
        );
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
            make_test_fixture(
                1,
                "Robin T1",
                FixtureType::MovingHead,
                Some(49),
                [0.0, 0.0, 5.0],
            ),
            make_test_fixture(
                2,
                "Robin T1",
                FixtureType::MovingHead,
                Some(49),
                [1.0, 0.0, 5.0],
            ),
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
        assert_eq!(
            snap_world_point([1.13, -0.37], SnapStep::Q25, true),
            [1.13, -0.37]
        );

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
            ..Default::default()
        });
        // Same patch.version hits cache; incrementing patch.version invalidates it
        assert_eq!(st.uncovered_auto_pipes_cached(&patch).len(), 1);
        patch.version += 1;
        assert!(st.uncovered_auto_pipes_cached(&patch).is_empty());
        assert!(uncovered_auto_pipes(&patch).is_empty());
    }

    #[test]
    fn fixtures_on_cerce_truss_or_ladder_do_not_spawn_auto_pipes() {
        let make_fix = |ch: u32, x: f32, y: f32, z: f32| {
            make_test_fixture(ch, "F", FixtureType::LedPar, None, [x, y, z])
        };

        // 1. Symmetric fixtures on a CurvedPipe (cerce) at same Y & Z
        let mut patch = Patch {
            fixtures: vec![make_fix(1, -2.5, 1.0, 7.0), make_fix(2, 2.5, 1.0, 7.0)],
            pipes: vec![viz_core::LightingPipe {
                uid: "cerce".into(),
                kind: viz_core::PipeKind::CurvedPipe,
                x_min: 0.0,
                x_max: 0.0,
                y: 1.0,
                z: 7.0,
                arc_radius: 2.5,
                arc_start_deg: 0.0,
                arc_sweep_deg: 360.0,
                ..Default::default()
            }],
            ..Default::default()
        };
        assert!(uncovered_auto_pipes(&patch).is_empty());

        // 2. Fixtures on two Ladders at same Y & Z
        patch.fixtures = vec![make_fix(1, -4.0, 0.0, 4.5), make_fix(2, 4.0, 0.0, 4.5)];
        patch.pipes = vec![
            viz_core::LightingPipe {
                uid: "lad1".into(),
                kind: viz_core::PipeKind::Ladder,
                x_min: -4.0,
                x_max: -4.0,
                y: 0.0,
                z: 6.0,
                ladder_height: 3.0,
                ..Default::default()
            },
            viz_core::LightingPipe {
                uid: "lad2".into(),
                kind: viz_core::PipeKind::Ladder,
                x_min: 4.0,
                x_max: 4.0,
                y: 0.0,
                z: 6.0,
                ladder_height: 3.0,
                ..Default::default()
            },
        ];
        assert!(uncovered_auto_pipes(&patch).is_empty());

        // 3. Fixtures snapped to the front chord of a wide TrussBox
        patch.fixtures = vec![make_fix(1, -2.0, 2.2, 6.0), make_fix(2, 2.0, 2.2, 6.0)];
        patch.pipes = vec![viz_core::LightingPipe {
            uid: "tr1".into(),
            kind: viz_core::PipeKind::TrussBox,
            x_min: -3.0,
            x_max: 3.0,
            y: 2.0,
            z: 6.0,
            truss_width: 0.40,
            truss_height: 0.40,
            ..Default::default()
        }];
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
        // In Front view (X, Z), the 2 Y-parallel edges degenerate to points and are skipped
        assert_eq!(front_verts.len(), 4);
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
            (0.0f32, egui::pos2(100.0, 90.0)), // +Y world = screen UP
            (90.0, egui::pos2(90.0, 100.0)),   // -X world = screen LEFT
            (180.0, egui::pos2(100.0, 110.0)), // -Y world = screen DOWN
            (-90.0, egui::pos2(110.0, 100.0)), // +X world = screen RIGHT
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
            ([0.0, 4.0, 0.0], egui::pos2(100.0, 90.0)), // focus +Y = screen UP
            ([0.0, -4.0, 0.0], egui::pos2(100.0, 110.0)), // focus -Y = screen DOWN
            ([4.0, 0.0, 0.0], egui::pos2(110.0, 100.0)), // focus +X = screen RIGHT
            ([-4.0, 0.0, 0.0], egui::pos2(90.0, 100.0)), // focus -X = screen LEFT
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
        assert_eq!(
            distribute_line_positions([1.0, 2.0, 3.0], [4.0, 5.0, 6.0], 1),
            vec![[1.0, 2.0, 3.0]]
        );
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
        assert_eq!(
            snap_to_detected_pipe([0.5, 2.15], &pipes, 0.22),
            Some((0, 2.0, 6.2))
        );
        assert_eq!(
            snap_to_detected_pipe([0.0, -1.4], &pipes, 0.22),
            Some((1, -1.5, 4.8))
        );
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
            scene_objects: Vec::new(),
            scene_assets_count: 0,
            scene_assets_hash: String::new(),
            catalog: Vec::new(),
            pipes: Vec::new(),
            draperies: Vec::new(),
            focus_points: Vec::new(),
            annotations: Vec::new(),
            layers: Vec::new(),
            underlays: Vec::new(),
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

    #[test]
    fn quad_gpu_slots_are_disjoint_per_projection() {
        let mut slots = std::collections::HashSet::new();
        for proj in [
            PlanProjection::Top,
            PlanProjection::Front,
            PlanProjection::Side,
        ] {
            let off = (proj_cache_idx(proj) as u32) * 1000;
            assert!(slots.insert(viz_render::SLOT_STAGE_GRID + off));
            assert!(slots.insert(viz_render::SLOT_MVR_SCENERY + off));
            assert!(slots.insert(viz_render::SLOT_FIXTURE_STROKES + off));
            assert!(slots.insert(viz_render::SLOT_DXF_UNDERLAY_BASE + off));
        }
    }
}
