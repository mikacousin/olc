//! Visualizer data sources: DMX levels and patch.
//!
//! The UI only depends on the [`DmxSource`] trait. Currently the implementation
//! is fed via ZeroMQ ([`zmq`]); later, an in-memory channel (embedded
//! visualizer inside OLC) or sACN (third-party consoles) can feed it without
//! changing the UI.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, RwLock};
use std::time::{Duration, Instant};

use serde::Serialize;
use tokio::sync::mpsc::UnboundedSender;
use viz_core::{
    DmxFrame, FixtureModel3D, FixtureModelQuality, Patch, SceneryMesh, DMX_CHANNELS,
};

/// Command sent from the visualizer to OLC (on `monitor_port + 1`).
fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(tag = "cmd", rename_all = "snake_case")]
pub enum VizCommand {
    SetFocus {
        device_id: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        part: Option<u16>,
        target: [f32; 3],
        commit: bool,
    },
    #[serde(rename = "set_3d")]
    Set3D {
        device_id: u32,
        #[serde(skip_serializing_if = "Option::is_none")]
        part: Option<u16>,
        #[serde(skip_serializing_if = "Option::is_none")]
        position: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        focus_point: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        focus_point_uid: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        orientation: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_angle: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_ratio: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_rotation: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        shutters: Option<viz_core::Shutters>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gel: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        static_gobo: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        static_gobo_rotation: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        static_iris: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_softness: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        accessories: Option<Vec<String>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        placed: Option<bool>,
        commit: bool,
    },
    SetStage {
        #[serde(skip_serializing_if = "Option::is_none")]
        enabled: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        width: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        depth: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        grid_spacing: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        fog_density: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        user_origin: Option<[f32; 2]>,
        commit: bool,
    },
    /// Add a plot-only fixture (without console channel) to OLC's `plot_fixtures`.
    PlotAdd {
        manufacturer: String,
        model: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        position: [f32; 3],
        #[serde(skip_serializing_if = "Option::is_none")]
        focus_point: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        focus_point_uid: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        orientation: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_angle: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_ratio: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_rotation: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gel: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        channel: Option<u32>,
    },
    /// Add multiple plot-only fixtures along a line / pipe atomically in one snapshot.
    PlotAddBatch {
        manufacturer: String,
        model: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        positions: Vec<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_angle: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_ratio: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gel: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
    },
    /// Add an explicit lighting pipe segment to the show.
    PipeAdd {
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        x_min: f32,
        x_max: f32,
        y: f32,
        z: f32,
        #[serde(skip_serializing_if = "Option::is_none")]
        y2: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        z2: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<viz_core::PipeKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        truss_width: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        truss_height: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bay_length: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        arc_radius: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        arc_start_deg: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        arc_sweep_deg: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rung_count: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ladder_height: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
    },
    /// Update an explicit lighting pipe (and optionally move fixtures rigged on it).
    PipeUpdate {
        uid: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x_min: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x_max: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        z: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y2: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        z2: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<viz_core::PipeKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        truss_width: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        truss_height: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        bay_length: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        arc_radius: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        arc_start_deg: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        arc_sweep_deg: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rung_count: Option<u32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ladder_height: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        move_fixtures: bool,
        commit: bool,
    },
    /// Delete an explicit lighting pipe (keeps fixtures in place).
    PipeDelete {
        uid: String,
    },
    /// Add a parametric drapery / soft good to the show.
    DraperyAdd {
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<viz_core::DraperyKind>,
        x1: f32,
        y1: f32,
        x2: f32,
        y2: f32,
        #[serde(skip_serializing_if = "Option::is_none")]
        z_top: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pleated: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pleat_depth: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        opening: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        opacity: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
    },
    /// Update properties of a parametric drapery.
    DraperyUpdate {
        uid: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<viz_core::DraperyKind>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x1: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y1: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x2: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y2: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        z_top: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        height: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pleated: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        pleat_depth: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        opening: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        opacity: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        commit: bool,
    },
    /// Delete a parametric drapery from the show.
    DraperyDelete {
        uid: String,
    },
    /// Add a named 3D focus point to the show.
    FocusPointAdd {
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        x: f32,
        y: f32,
        z: f32,
        #[serde(skip_serializing_if = "Option::is_none")]
        radius: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
    },
    /// Update a named focus point (automatically re-aims all linked fixtures).
    FocusPointUpdate {
        uid: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        x: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        y: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        z: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        radius: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        commit: bool,
    },
    /// Delete a named focus point (detaches linked fixtures while keeping their coordinates).
    FocusPointDelete {
        uid: String,
    },
    /// Add a persistent 2D dimension, stage axis, reference marker, callout, or note.
    AnnotationAdd {
        kind: viz_core::AnnotationKind,
        points: Vec<[f32; 2]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        offset: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        diameter: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        elevation_z: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        projection: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
    },
    /// Update points or properties of a persistent 2D annotation.
    AnnotationUpdate {
        uid: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        points: Option<Vec<[f32; 2]>>,
        #[serde(skip_serializing_if = "Option::is_none")]
        offset: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        diameter: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        elevation_z: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        text: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        commit: bool,
    },
    /// Delete a persistent 2D annotation by UID.
    AnnotationDelete {
        uid: String,
    },
    /// Create or update a plan layer in the show.
    LayerUpsert {
        layer: viz_core::PlanLayer,
    },
    /// Delete a user plan layer (built-in layers cannot be deleted).
    LayerDelete {
        id: String,
    },
    /// Create or update a calibrated 2D/3D background underlay.
    UnderlayUpsert {
        underlay: viz_core::PlanUnderlay,
    },
    /// Delete a background underlay by uid.
    UnderlayDelete {
        uid: String,
    },
    /// Update properties of a plot-only fixture without touching OLC's patch.
    PlotUpdate {
        uid: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        position: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        focus_point: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        focus_point_uid: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        orientation: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_angle: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_ratio: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_rotation: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        shutters: Option<viz_core::Shutters>,
        #[serde(skip_serializing_if = "Option::is_none")]
        label: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        gel: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        manufacturer: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        model: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        mode: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        notes: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        static_gobo: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        static_gobo_rotation: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        static_iris: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        beam_softness: Option<f32>,
        #[serde(skip_serializing_if = "Option::is_none")]
        accessories: Option<Vec<String>>,
        commit: bool,
    },
    /// Delete a plot-only fixture by UID.
    PlotDelete { uid: String },
    /// Unpatch and delete one or more patched OLC devices by channel number (undoable).
    DeviceDelete { channels: Vec<u32> },
    /// Promote a plot-only fixture to an OLC console channel.
    PlotAssignChannel { uid: String, channel: u32 },
    /// Promote multiple plot-only fixtures to sequential OLC console channels atomically.
    PlotAssignBatch {
        uids: Vec<String>,
        start: u32,
        step: u32,
        skip_occupied: bool,
    },
    /// Undo the last reversible action in OLC's ActionRegistry.
    Undo,
    /// Redo the last undone action in OLC's ActionRegistry.
    Redo,
    /// Create a new editable SceneObject (primitive or asset instance).
    CreateSceneObject {
        name: String,
        kind: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        primitive: String,
        #[serde(skip_serializing_if = "String::is_empty")]
        asset_id: String,
        position: [f32; 3],
        rotation: [f32; 3],
        scale: [f32; 3],
        size: [f32; 3],
        color: [f32; 3],
        #[serde(skip_serializing_if = "String::is_empty")]
        layer: String,
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        skirt: bool,
        #[serde(skip_serializing_if = "String::is_empty")]
        railings: String,
        #[serde(skip_serializing_if = "is_zero_u32")]
        step_count: u32,
    },
    /// Update an existing SceneObject by UID.
    UpdateSceneObject {
        uid: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        name: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        kind: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        position: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        rotation: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        scale: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        size: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        color: Option<[f32; 3]>,
        #[serde(skip_serializing_if = "Option::is_none")]
        material: Option<viz_core::SceneryMaterial>,
        #[serde(skip_serializing_if = "Option::is_none")]
        layer: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        visible: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        locked: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        skirt: Option<bool>,
        #[serde(skip_serializing_if = "Option::is_none")]
        railings: Option<String>,
        #[serde(skip_serializing_if = "Option::is_none")]
        step_count: Option<u32>,
        commit: bool,
    },
    /// Delete a SceneObject by UID.
    DeleteSceneObject { uid: String },
    /// Duplicate a SceneObject by UID.
    DuplicateSceneObject {
        uid: String,
        offset: [f32; 3],
    },
    /// Import a 3D model (.glb / .obj / .3ds) into OLC as a SceneAsset + SceneObject.
    ImportSceneModel {
        path: String,
        position: [f32; 3],
    },
    /// Execute a sequence of mutating commands inside a single atomic Undo step.
    Batch {
        label: String,
        commands: Vec<VizCommand>,
    },
    /// Internal visualizer request to fetch GDTF 3D models for the chosen quality.
    #[serde(skip)]
    FetchGdtfModels { quality: FixtureModelQuality },
}

/// What the UI knows about a data source.
pub trait DmxSource: Send + Sync {
    /// Latest received frame for a universe.
    fn universe(&self, id: u16) -> Option<DmxFrame>;
    /// Sorted list of universes that have received at least one frame.
    fn universes(&self) -> Vec<u16>;
    /// Current patch (cheap clone).
    fn patch(&self) -> Arc<Patch>;
    fn patch_version(&self) -> u64;
    fn status(&self) -> SourceStatus;
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SourceStatus {
    pub connected: bool,
    /// Total number of frames received since startup.
    pub frames: u64,
    /// DMX output rate reported by the source (0 if unknown).
    pub hz: f32,
}

#[derive(Default)]
struct Inner {
    universes: HashMap<u16, DmxFrame>,
    patch: Arc<Patch>,
    status: SourceStatus,
    cmd_tx: Option<UnboundedSender<VizCommand>>,
    gobo_images: Arc<HashMap<String, Vec<u8>>>,
    scenery: Arc<Vec<SceneryMesh>>,
    scene_assets: Arc<HashMap<String, viz_core::SceneAsset>>,
    scene_assets_hash: String,
    fixture_models: Arc<HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>>,
    unavailable_models: HashSet<(String, FixtureModelQuality)>,
    model_quality: FixtureModelQuality,
    last_command_error: Option<String>,
    pending_select_id: Option<String>,
    /// Active optimistic fixture edits preserved across stale incoming ZMQ snapshots
    /// until confirmed or the grace window expires (prevents slider/drag bounce-back).
    optimistic_edits: HashMap<String, PendingFixtureOverlay>,
}

/// Grace window during which a freshly-applied local edit resists stale in-flight
/// ZMQ snapshots unless the incoming snapshot already matches the edited value.
const OPTIMISTIC_GRACE: Duration = Duration::from_millis(240);

/// Partial optimistic update for a single fixture's local cached state.
#[derive(Debug, Clone, Default)]
pub struct FixtureLocalEdit {
    pub position: Option<[f32; 3]>,
    pub focus_point: Option<[f32; 3]>,
    pub clear_focus_link: bool,
    pub orientation: Option<[f32; 3]>,
    pub beam_angle: Option<f32>,
    pub beam_ratio: Option<f32>,
    pub beam_rotation: Option<f32>,
    pub shutters: Option<viz_core::Shutters>,
    pub gel: Option<String>,
    pub notes: Option<String>,
    pub static_gobo: Option<String>,
    pub static_gobo_rotation: Option<f32>,
    pub static_iris: Option<f32>,
    pub beam_softness: Option<f32>,
    pub accessories: Option<Vec<String>>,
    pub placed: Option<bool>,
}

#[derive(Default)]
struct PendingFixtureOverlay {
    position: Option<([f32; 3], Instant)>,
    focus_point: Option<([f32; 3], bool, Instant)>,
    orientation: Option<([f32; 3], Instant)>,
    beam_angle: Option<(f32, Instant)>,
    beam_ratio: Option<(f32, Instant)>,
    beam_rotation: Option<(f32, Instant)>,
    shutters: Option<(viz_core::Shutters, Instant)>,
    gel: Option<(String, Instant)>,
    notes: Option<(String, Instant)>,
    static_gobo: Option<(String, Instant)>,
    static_gobo_rotation: Option<(f32, Instant)>,
    static_iris: Option<(f32, Instant)>,
    beam_softness: Option<(f32, Instant)>,
    accessories: Option<(Vec<String>, Instant)>,
    placed: Option<(bool, Instant)>,
}

fn vec3_close(a: viz_core::Vec3, b: [f32; 3]) -> bool {
    (a.x - b[0]).abs() < 1e-3 && (a.y - b[1]).abs() < 1e-3 && (a.z - b[2]).abs() < 1e-3
}

fn ori_close(a: viz_core::Orientation, b: [f32; 3]) -> bool {
    (a.yaw - b[0]).abs() < 1e-2 && (a.pitch - b[1]).abs() < 1e-2 && (a.roll - b[2]).abs() < 1e-2
}

fn shutters_close(a: &viz_core::Shutters, b: &viz_core::Shutters) -> bool {
    (a.rotation - b.rotation).abs() < 1e-2
        && a.blades
            .iter()
            .zip(b.blades.iter())
            .all(|(x, y)| (x[0] - y[0]).abs() < 1e-3 && (x[1] - y[1]).abs() < 1e-2)
}

impl PendingFixtureOverlay {
    /// Re-apply any unexpired, unconfirmed optimistic fields onto an incoming snapshot fixture.
    /// Clears fields that have expired or are already confirmed by the incoming snapshot.
    /// Returns `true` if at least one pending field remains active.
    fn reconcile(&mut self, f: &mut viz_core::Fixture, now: Instant) -> bool {
        if let Some((pos, ts)) = self.position {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || vec3_close(f.position, pos) {
                self.position = None;
            } else {
                f.position = viz_core::Vec3::new(pos[0], pos[1], pos[2]);
            }
        }
        if let Some((fp, clear_link, ts)) = self.focus_point {
            if now.duration_since(ts) > OPTIMISTIC_GRACE
                || (vec3_close(f.focus_point, fp) && (!clear_link || f.focus_point_uid.is_empty()))
            {
                self.focus_point = None;
            } else {
                f.focus_point = viz_core::Vec3::new(fp[0], fp[1], fp[2]);
                if clear_link {
                    f.focus_point_uid.clear();
                }
            }
        }
        if let Some((ori, ts)) = self.orientation {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || ori_close(f.orientation, ori) {
                self.orientation = None;
            } else {
                f.orientation = viz_core::Orientation {
                    yaw: ori[0],
                    pitch: ori[1],
                    roll: ori[2],
                };
            }
        }
        if let Some((ang, ts)) = self.beam_angle {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_angle - ang).abs() < 1e-2 {
                self.beam_angle = None;
            } else {
                f.beam_angle = ang;
            }
        }
        if let Some((ratio, ts)) = self.beam_ratio {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_ratio - ratio).abs() < 1e-3 {
                self.beam_ratio = None;
            } else {
                f.beam_ratio = ratio;
            }
        }
        if let Some((rot, ts)) = self.beam_rotation {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_rotation - rot).abs() < 1e-2 {
                self.beam_rotation = None;
            } else {
                f.beam_rotation = rot;
            }
        }
        if let Some((sh, ts)) = self.shutters {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || shutters_close(&f.shutters, &sh) {
                self.shutters = None;
            } else {
                f.shutters = sh;
            }
        }
        if let Some((ref g, ts)) = self.gel {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.gel == *g {
                self.gel = None;
            } else {
                f.gel = g.clone();
                if g.is_empty() {
                    f.gel_color.clear();
                }
            }
        }
        if let Some((ref n, ts)) = self.notes {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.notes == *n {
                self.notes = None;
            } else {
                f.notes = n.clone();
            }
        }
        if let Some((ref sg, ts)) = self.static_gobo {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.static_gobo == *sg {
                self.static_gobo = None;
            } else {
                f.static_gobo = sg.clone();
            }
        }
        if let Some((rot, ts)) = self.static_gobo_rotation {
            if now.duration_since(ts) > OPTIMISTIC_GRACE
                || (f.static_gobo_rotation - rot).abs() < 1e-2
            {
                self.static_gobo_rotation = None;
            } else {
                f.static_gobo_rotation = rot;
            }
        }
        if let Some((iris, ts)) = self.static_iris {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.static_iris - iris).abs() < 1e-2 {
                self.static_iris = None;
            } else {
                f.static_iris = iris;
            }
        }
        if let Some((soft, ts)) = self.beam_softness {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || (f.beam_softness - soft).abs() < 1e-2
            {
                self.beam_softness = None;
            } else {
                f.beam_softness = soft;
            }
        }
        if let Some((ref accs, ts)) = self.accessories {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.accessories == *accs {
                self.accessories = None;
            } else {
                f.accessories = accs.clone();
            }
        }
        if let Some((pl, ts)) = self.placed {
            if now.duration_since(ts) > OPTIMISTIC_GRACE || f.placed == pl {
                self.placed = None;
            } else {
                f.placed = pl;
            }
        }
        self.position.is_some()
            || self.focus_point.is_some()
            || self.orientation.is_some()
            || self.beam_angle.is_some()
            || self.beam_ratio.is_some()
            || self.beam_rotation.is_some()
            || self.shutters.is_some()
            || self.gel.is_some()
            || self.notes.is_some()
            || self.static_gobo.is_some()
            || self.static_gobo_rotation.is_some()
            || self.static_iris.is_some()
            || self.beam_softness.is_some()
            || self.accessories.is_some()
            || self.placed.is_some()
    }
}

/// Shared state between the receiver thread and the UI.
#[derive(Clone, Default)]
pub struct SharedState(Arc<RwLock<Inner>>);

impl SharedState {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_universe(&self, id: u16, frame: DmxFrame) {
        if let Ok(mut s) = self.0.write() {
            s.universes.insert(id, frame);
            s.status.frames += 1;
        }
    }

    pub fn remove_universe(&self, id: u16) {
        if let Ok(mut s) = self.0.write() {
            s.universes.remove(&id);
        }
    }

    /// Retain only universes in the given list (those OLC declares active).
    pub fn retain_universes(&self, keep: &[u16]) {
        if let Ok(mut s) = self.0.write() {
            s.universes.retain(|id, _| keep.contains(id));
        }
    }

    pub fn clear_universes(&self) {
        if let Ok(mut s) = self.0.write() {
            s.universes.clear();
        }
    }

    pub fn set_command_error(&self, err: Option<String>) {
        if let Ok(mut s) = self.0.write() {
            s.last_command_error = err;
        }
    }

    pub fn last_command_error(&self) -> Option<String> {
        self.0.read().ok().and_then(|s| s.last_command_error.clone())
    }

    pub fn set_pending_select_id(&self, id: Option<String>) {
        if let Ok(mut s) = self.0.write() {
            s.pending_select_id = id;
        }
    }

    pub fn take_pending_select_id(&self) -> Option<String> {
        self.0.write().ok().and_then(|mut s| s.pending_select_id.take())
    }

    pub fn set_patch(&self, mut patch: Patch) {
        if let Ok(mut s) = self.0.write() {
            if !s.optimistic_edits.is_empty() {
                let now = Instant::now();
                s.optimistic_edits.retain(|fid, ov| {
                    if let Some(f) = patch.fixtures.iter_mut().find(|f| &f.id == fid) {
                        ov.reconcile(f, now)
                    } else {
                        false
                    }
                });
            }
            s.patch = Arc::new(patch);
        }
    }

    /// Optimistically create or update a 2D/3D background underlay locally.
    pub fn apply_underlay_upsert_local(&self, underlay: viz_core::PlanUnderlay) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(existing) = next.underlays.iter_mut().find(|u| u.uid == underlay.uid) {
                *existing = underlay;
            } else {
                next.underlays.push(underlay);
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically delete a background underlay locally by uid.
    pub fn apply_underlay_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            next.underlays.retain(|u| u.uid != uid);
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update `stage.user_origin` in the local cached `Patch`.
    pub fn apply_user_origin_local(&self, origin: [f32; 2]) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            next.stage.user_origin = origin;
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update fixture properties in the local cached `Patch`
    /// and record an anti-bounce overlay so in-flight stale ZMQ snapshots never
    /// snap sliders or 3D/2D previews back during continuous edits.
    pub fn apply_fixture_edit_local(&self, fixture_id: &str, edit: FixtureLocalEdit) {
        if let Ok(mut s) = self.0.write() {
            let now = Instant::now();
            let mut next = (*s.patch).clone();
            if let Some(f) = next.fixtures.iter_mut().find(|f| f.id == fixture_id) {
                let ov = s.optimistic_edits.entry(fixture_id.to_string()).or_default();
                if let Some(pos) = edit.position {
                    f.position = viz_core::Vec3::new(pos[0], pos[1], pos[2]);
                    ov.position = Some((pos, now));
                    if edit.placed.is_none() {
                        f.placed = true;
                        ov.placed = Some((true, now));
                    }
                }
                if let Some(pl) = edit.placed {
                    f.placed = pl;
                    ov.placed = Some((pl, now));
                }
                if let Some(fp) = edit.focus_point {
                    f.focus_point = viz_core::Vec3::new(fp[0], fp[1], fp[2]);
                    if edit.clear_focus_link {
                        f.focus_point_uid.clear();
                    }
                    ov.focus_point = Some((fp, edit.clear_focus_link, now));
                }
                if let Some(ori) = edit.orientation {
                    f.orientation = viz_core::Orientation {
                        yaw: ori[0],
                        pitch: ori[1],
                        roll: ori[2],
                    };
                    ov.orientation = Some((ori, now));
                }
                if let Some(ang) = edit.beam_angle {
                    f.beam_angle = ang;
                    ov.beam_angle = Some((ang, now));
                }
                if let Some(ratio) = edit.beam_ratio {
                    f.beam_ratio = ratio;
                    ov.beam_ratio = Some((ratio, now));
                }
                if let Some(rot) = edit.beam_rotation {
                    f.beam_rotation = rot;
                    ov.beam_rotation = Some((rot, now));
                }
                if let Some(sh) = edit.shutters {
                    f.shutters = sh;
                    ov.shutters = Some((sh, now));
                }
                if let Some(gel) = edit.gel {
                    if gel.is_empty() {
                        f.gel_color.clear();
                    }
                    f.gel = gel.clone();
                    ov.gel = Some((gel, now));
                }
                if let Some(notes) = edit.notes {
                    f.notes = notes.clone();
                    ov.notes = Some((notes, now));
                }
                if let Some(sg) = edit.static_gobo {
                    f.static_gobo = sg.clone();
                    ov.static_gobo = Some((sg, now));
                }
                if let Some(rot) = edit.static_gobo_rotation {
                    f.static_gobo_rotation = rot;
                    ov.static_gobo_rotation = Some((rot, now));
                }
                if let Some(iris) = edit.static_iris {
                    f.static_iris = iris;
                    ov.static_iris = Some((iris, now));
                }
                if let Some(soft) = edit.beam_softness {
                    f.beam_softness = soft;
                    ov.beam_softness = Some((soft, now));
                }
                if let Some(accs) = edit.accessories {
                    f.accessories = accs.clone();
                    ov.accessories = Some((accs, now));
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update fixture 3D positions in the local cached `Patch`
    /// so drag-drop never snaps back while waiting for the async ZMQ snapshot.
    pub fn apply_fixture_positions_local(&self, updates: &[(String, [f32; 3])]) {
        if updates.is_empty() {
            return;
        }
        if let Ok(mut s) = self.0.write() {
            let now = Instant::now();
            let mut next = (*s.patch).clone();
            for (fid, pos) in updates {
                if let Some(f) = next.fixtures.iter_mut().find(|f| &f.id == fid) {
                    f.position = viz_core::Vec3::new(pos[0], pos[1], pos[2]);
                    f.placed = true;
                    let ov = s.optimistic_edits.entry(fid.clone()).or_default();
                    ov.position = Some((*pos, now));
                    ov.placed = Some((true, now));
                }
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update fixture focus points in the local cached `Patch`.
    pub fn apply_fixture_focus_local(&self, updates: &[(String, [f32; 3])]) {
        if updates.is_empty() {
            return;
        }
        if let Ok(mut s) = self.0.write() {
            let now = Instant::now();
            let mut next = (*s.patch).clone();
            for (fid, fp) in updates {
                if let Some(f) = next.fixtures.iter_mut().find(|f| &f.id == fid) {
                    f.focus_point = viz_core::Vec3::new(fp[0], fp[1], fp[2]);
                    f.focus_point_uid.clear();
                    let ov = s.optimistic_edits.entry(fid.clone()).or_default();
                    ov.focus_point = Some((*fp, true, now));
                }
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically upsert a plan layer in the local cached `Patch`.
    pub fn apply_layer_local(&self, layer: viz_core::PlanLayer) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if next.layers.is_empty() {
                next.layers = viz_core::default_plan_layers();
            }
            if let Some(existing) = next.layers.iter_mut().find(|l| l.id == layer.id) {
                *existing = layer;
            } else {
                next.layers.push(layer);
            }
            next.layers.sort_by_key(|l| l.order);
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically remove a user plan layer and reassign its fixtures/pipes locally.
    pub fn apply_layer_delete_local(&self, id: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            next.layers.retain(|l| l.id != id || l.builtin);
            for f in &mut next.fixtures {
                if f.layer == id {
                    f.layer.clear();
                }
            }
            for p in &mut next.pipes {
                if p.layer == id {
                    p.layer.clear();
                }
            }
            for d in &mut next.draperies {
                if d.layer == id {
                    d.layer.clear();
                }
            }
            s.patch = Arc::new(next);
        }
    }

    /// Optimistically update a fixture's assigned layer locally.
    pub fn apply_fixture_layer_local(&self, fixture_id: &str, layer: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(f) = next.fixtures.iter_mut().find(|f| f.id == fixture_id) {
                f.layer = layer.to_string();
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a pipe's assigned layer locally.
    pub fn apply_pipe_layer_local(&self, uid: &str, layer: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(p) = next.pipes.iter_mut().find(|p| p.uid == uid) {
                p.layer = layer.to_string();
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a drapery locally so 2D/3D UI never snaps back while waiting for ZMQ.
    pub fn apply_drapery_local(&self, updated: viz_core::Drapery) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(d) = next.draperies.iter_mut().find(|d| d.uid == updated.uid) {
                *d = updated;
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update an existing `SceneObject` locally.
    pub fn apply_scene_object_local(&self, updated: viz_core::SceneObject) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(o) = next.scene_objects.iter_mut().find(|o| o.uid == updated.uid) {
                *o = updated;
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically delete a `SceneObject` locally.
    pub fn apply_scene_object_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.scene_objects.len();
            next.scene_objects.retain(|o| o.uid != uid);
            if next.scene_objects.len() != before {
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically remove a drapery locally.
    pub fn apply_drapery_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.draperies.len();
            next.draperies.retain(|d| d.uid != uid);
            if next.draperies.len() != before {
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a named focus point and re-aim all linked fixtures locally.
    pub fn apply_focus_point_local(&self, updated: viz_core::FocusPoint) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(fp) = next.focus_points.iter_mut().find(|fp| fp.uid == updated.uid) {
                let new_pos = viz_core::Vec3::new(updated.x, updated.y, updated.z);
                let uid = updated.uid.clone();
                *fp = updated;
                for f in &mut next.fixtures {
                    if f.focus_point_uid == uid {
                        f.focus_point = new_pos;
                    }
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically delete a named focus point and detach linked fixtures locally.
    pub fn apply_focus_point_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.focus_points.len();
            next.focus_points.retain(|fp| fp.uid != uid);
            if next.focus_points.len() != before {
                for f in &mut next.fixtures {
                    if f.focus_point_uid == uid {
                        f.focus_point_uid.clear();
                    }
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update a persistent 2D annotation locally for smooth dragging.
    pub fn apply_annotation_local(&self, updated: viz_core::PlanAnnotation) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(a) = next.annotations.iter_mut().find(|a| a.uid == updated.uid) {
                *a = updated;
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically remove a persistent 2D annotation locally.
    pub fn apply_annotation_delete_local(&self, uid: &str) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let before = next.annotations.len();
            next.annotations.retain(|a| a.uid != uid);
            if next.annotations.len() != before {
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically link or unlink a fixture to a named focus point locally.
    pub fn apply_fixture_focus_link_local(
        &self,
        fixture_id: &str,
        focus_point_uid: &str,
        focus_pos: Option<[f32; 3]>,
    ) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            if let Some(f) = next.fixtures.iter_mut().find(|f| f.id == fixture_id) {
                f.focus_point_uid = focus_point_uid.to_string();
                if let Some(p) = focus_pos {
                    f.focus_point = viz_core::Vec3::new(p[0], p[1], p[2]);
                }
                s.patch = Arc::new(next);
            }
        }
    }

    /// Optimistically update an explicit lighting pipe (and optionally rigged fixtures)
    /// in the local cached `Patch` so 2D/3D UI never snaps back while waiting for ZMQ.
    pub fn apply_pipe_local(
        &self,
        uid: &str,
        p0: [f32; 3],
        p1: [f32; 3],
        move_fixtures: bool,
    ) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.patch).clone();
            let Some(pipe) = next.pipes.iter_mut().find(|p| p.uid == uid) else {
                return;
            };
            let old_pipe = pipe.clone();
            let old_p0 = old_pipe.p0();
            let old_p1 = old_pipe.p1();

            let np0 = [p0[0], p0[1], p0[2].max(0.0)];
            let np1 = [p1[0], p1[1], p1[2].max(0.0)];
            pipe.x_min = np0[0];
            pipe.x_max = np1[0];
            pipe.y = np0[1];
            pipe.z = np0[2];
            pipe.y2 = ((np1[1] - np0[1]).abs() > 1e-4).then_some(np1[1]);
            pipe.z2 = ((np1[2] - np0[2]).abs() > 1e-4).then_some(np1[2]);

            let d0 = [np0[0] - old_p0[0], np0[1] - old_p0[1], np0[2] - old_p0[2]];
            let d1 = [np1[0] - old_p1[0], np1[1] - old_p1[1], np1[2] - old_p1[2]];
            let is_pure_translation = (d0[0] - d1[0]).abs() <= 1e-3
                && (d0[1] - d1[1]).abs() <= 1e-3
                && (d0[2] - d1[2]).abs() <= 1e-3;
            let [dx, dy, dz] = if is_pure_translation {
                d0
            } else {
                [0.0, 0.0, 0.0]
            };
            if move_fixtures && (dx.abs() > 1e-5 || dy.abs() > 1e-5 || dz.abs() > 1e-5) {
                for f in &mut next.fixtures {
                    let (_, cz, dist_xy, _) = old_pipe.project_point_2d([f.position.x, f.position.y]);
                    if dist_xy <= 0.40 && (f.position.z - cz).abs() <= 0.45 {
                        f.position.x += dx;
                        f.position.y += dy;
                        f.position.z = (f.position.z + dz).max(0.0);
                    }
                }
            }
            s.patch = Arc::new(next);
        }
    }

    pub fn set_connected(&self, connected: bool) {
        if let Ok(mut s) = self.0.write() {
            s.status.connected = connected;
        }
    }

    pub fn set_hz(&self, hz: f32) {
        if let Ok(mut s) = self.0.write() {
            s.status.hz = hz;
        }
    }

    pub fn set_command_sender(&self, tx: Option<UnboundedSender<VizCommand>>) {
        if let Ok(mut s) = self.0.write() {
            s.cmd_tx = tx;
        }
    }

    /// Asynchronously send a command to OLC. `false` if no active transport.
    pub fn send_command(&self, cmd: VizCommand) -> bool {
        let tx = self.0.read().ok().and_then(|s| s.cmd_tx.clone());
        match tx {
            Some(tx) => tx.send(cmd).is_ok(),
            None => false,
        }
    }

    pub fn gobo_images(&self) -> Arc<HashMap<String, Vec<u8>>> {
        self.0
            .read()
            .map(|s| s.gobo_images.clone())
            .unwrap_or_default()
    }

    pub fn scenery(&self) -> Arc<Vec<SceneryMesh>> {
        self.0
            .read()
            .map(|s| s.scenery.clone())
            .unwrap_or_default()
    }

    pub fn scene_assets(&self) -> Arc<HashMap<String, viz_core::SceneAsset>> {
        self.0
            .read()
            .map(|s| s.scene_assets.clone())
            .unwrap_or_default()
    }

    pub fn scene_assets_hash(&self) -> String {
        self.0
            .read()
            .map(|s| s.scene_assets_hash.clone())
            .unwrap_or_default()
    }

    pub fn set_scene_assets(&self, hash: String, assets: HashMap<String, viz_core::SceneAsset>) {
        if let Ok(mut s) = self.0.write() {
            s.scene_assets_hash = hash;
            s.scene_assets = Arc::new(assets);
        }
    }

    pub fn set_scenery(&self, meshes: Vec<SceneryMesh>) {
        if let Ok(mut s) = self.0.write() {
            s.scenery = Arc::new(meshes);
        }
    }

    pub fn has_gobo_image(&self, gobo_id: &str) -> bool {
        self.0
            .read()
            .map(|s| s.gobo_images.contains_key(gobo_id))
            .unwrap_or(false)
    }

    pub fn insert_gobo_image(&self, gobo_id: String, bytes: Vec<u8>) {
        if let Ok(mut s) = self.0.write() {
            let mut next = (*s.gobo_images).clone();
            next.insert(gobo_id, bytes);
            s.gobo_images = Arc::new(next);
        }
    }

    pub fn fixture_models(
        &self,
    ) -> Arc<HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>> {
        self.0
            .read()
            .map(|s| s.fixture_models.clone())
            .unwrap_or_default()
    }

    pub fn has_or_failed_fixture_model(
        &self,
        gdtf_id: &str,
        quality: FixtureModelQuality,
    ) -> bool {
        self.0
            .read()
            .map(|s| {
                let key = (gdtf_id.to_string(), quality);
                s.fixture_models.contains_key(&key) || s.unavailable_models.contains(&key)
            })
            .unwrap_or(false)
    }

    pub fn insert_fixture_model(
        &self,
        gdtf_id: String,
        quality: FixtureModelQuality,
        model: FixtureModel3D,
    ) {
        if let Ok(mut s) = self.0.write() {
            let key = (gdtf_id, quality);
            s.unavailable_models.remove(&key);
            let mut next = (*s.fixture_models).clone();
            next.insert(key, Arc::new(model));
            s.fixture_models = Arc::new(next);
        }
    }

    pub fn mark_fixture_model_unavailable(
        &self,
        gdtf_id: String,
        quality: FixtureModelQuality,
    ) {
        if let Ok(mut s) = self.0.write() {
            s.unavailable_models.insert((gdtf_id, quality));
        }
    }

    pub fn clear_unavailable_models(&self) {
        if let Ok(mut s) = self.0.write() {
            s.unavailable_models.clear();
        }
    }

    pub fn model_quality(&self) -> FixtureModelQuality {
        self.0
            .read()
            .map(|s| s.model_quality)
            .unwrap_or_default()
    }

    pub fn set_model_quality(&self, quality: FixtureModelQuality) {
        if let Ok(mut s) = self.0.write() {
            s.model_quality = quality;
        }
        if quality != FixtureModelQuality::Procedural {
            self.send_command(VizCommand::FetchGdtfModels { quality });
        }
    }

    /// Generate a demo signal (moving heads + 3D patch on universe 1)
    /// for developing the UI without OLC.
    pub fn spawn_demo(&self) -> std::thread::JoinHandle<()> {
        use viz_core::{DmxAddress, DmxChannel, Fixture, FixtureType, Orientation, Stage, Vec3};

        let demo_patch = Patch {
            version: 1,
            stage: Stage::default(),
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
            fixtures: vec![
                Fixture {
                    id: "demo:1".into(),
                    channel: Some(1),
                    unit: Some(1),
                    name: "Moving Head SL".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 1 }),
                    footprint: Some(6),
                    position: Vec3::new(-3.5, 2.0, 5.0),
                    focus_point: Vec3::new(-1.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 22.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    channels: vec![
                        DmxChannel { channel_type: "intensity".into(), universe: 1, address: 1, ..Default::default() },
                        DmxChannel { channel_type: "red".into(), universe: 1, address: 2, ..Default::default() },
                        DmxChannel { channel_type: "green".into(), universe: 1, address: 3, ..Default::default() },
                        DmxChannel { channel_type: "blue".into(), universe: 1, address: 4, ..Default::default() },
                        DmxChannel { channel_type: "pan".into(), universe: 1, address: 5, physical_min: Some(-90.0), physical_max: Some(90.0), ..Default::default() },
                        DmxChannel { channel_type: "tilt".into(), universe: 1, address: 6, physical_min: Some(0.0), physical_max: Some(75.0), ..Default::default() },
                        DmxChannel {
                            channel_type: "gobo_wheel".into(),
                            label: "Gobo_Select".into(),
                            universe: 1,
                            address: 18,
                            ranges: vec![
                                viz_core::ChannelRange { label: "Stars".into(), min: 0, max: 63, gobo_id: "builtin:stars".into(), ..Default::default() },
                                viz_core::ChannelRange { label: "Radial".into(), min: 64, max: 127, gobo_id: "builtin:radial".into(), ..Default::default() },
                                viz_core::ChannelRange { label: "Grid".into(), min: 128, max: 191, gobo_id: "builtin:grid".into(), ..Default::default() },
                                viz_core::ChannelRange { label: "Breakup".into(), min: 192, max: 255, gobo_id: "builtin:breakup".into(), ..Default::default() },
                            ],
                            ..Default::default()
                        },
                        DmxChannel { channel_type: "generic".into(), label: "gobo_index/speed".into(), universe: 1, address: 19, ..Default::default() },
                        DmxChannel { channel_type: "frost".into(), label: "Frost".into(), universe: 1, address: 20, ..Default::default() },
                    ],
                    static_gobo: String::new(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "demo:2".into(),
                    channel: Some(2),
                    unit: Some(2),
                    name: "Moving Head SR".into(),
                    model: String::new(),
                    fixture_type: FixtureType::MovingHead,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 7 }),
                    footprint: Some(6),
                    position: Vec3::new(3.5, 2.0, 5.0),
                    focus_point: Vec3::new(1.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 22.0,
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
                    channels: vec![
                        DmxChannel { channel_type: "intensity".into(), universe: 1, address: 7, ..Default::default() },
                        DmxChannel { channel_type: "red".into(), universe: 1, address: 8, ..Default::default() },
                        DmxChannel { channel_type: "green".into(), universe: 1, address: 9, ..Default::default() },
                        DmxChannel { channel_type: "blue".into(), universe: 1, address: 10, ..Default::default() },
                        DmxChannel { channel_type: "pan".into(), universe: 1, address: 11, physical_min: Some(-90.0), physical_max: Some(90.0), ..Default::default() },
                        DmxChannel { channel_type: "tilt".into(), universe: 1, address: 12, physical_min: Some(0.0), physical_max: Some(75.0), ..Default::default() },
                    ],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "demo:3".into(),
                    channel: Some(3),
                    unit: Some(3),
                    name: "Front Center".into(),
                    model: String::new(),
                    fixture_type: FixtureType::LedPar,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 13 }),
                    footprint: Some(4),
                    position: Vec3::new(0.0, -4.0, 4.5),
                    focus_point: Vec3::new(0.0, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 32.0,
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
                    channels: vec![
                        DmxChannel { channel_type: "intensity".into(), universe: 1, address: 13, ..Default::default() },
                        DmxChannel { channel_type: "red".into(), universe: 1, address: 14, ..Default::default() },
                        DmxChannel { channel_type: "green".into(), universe: 1, address: 15, ..Default::default() },
                        DmxChannel { channel_type: "blue".into(), universe: 1, address: 16, ..Default::default() },
                    ],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
                Fixture {
                    id: "demo:4".into(),
                    channel: Some(4),
                    unit: Some(4),
                    name: "Douche Jardin".into(),
                    model: String::new(),
                    fixture_type: FixtureType::Dimmer,
                    gdtf: None,
                    mode: None,
                    address: Some(DmxAddress { universe: 1, channel: 17 }),
                    footprint: Some(1),
                    position: Vec3::new(-2.5, 0.0, 5.5),
                    focus_point: Vec3::new(-2.5, 0.0, 0.0),
                    focus_point_uid: String::new(),
                    orientation: Orientation::default(),
                    beam_angle: 28.0,
                    beam_angle_min: None,
                    beam_angle_max: None,
                    luminous_flux: None,
                    beam_ratio: 1.0,
                    beam_rotation: 0.0,
                    shutters: Default::default(),
                    static_gobo: "builtin:breakup".into(),
                    static_gobo_rotation: 0.0,
                    static_iris: 100.0,
                    beam_softness: 0.0,
                    accessories: Vec::new(),
                    gel: String::new(),
                    gel_color: String::new(),
                    channels: vec![DmxChannel { channel_type: "intensity".into(), universe: 1, address: 17, ..Default::default() }],
                    virtual_patch: false,
                    placed: true,
                    layer: String::new(),
                    notes: String::new(),
                },
            ],
        };
        self.set_patch(demo_patch);

        let state = self.clone();
        std::thread::spawn(move || {
            state.set_connected(true);
            state.set_hz(44.0);
            let mut t: f32 = 0.0;
            loop {
                let mut frame = [0u8; DMX_CHANNELS];
                // Lyre 1 : bleu/cyan oscillant
                frame[0] = 240;
                frame[1] = 40;
                frame[2] = 180;
                frame[3] = 255;
                frame[4] = (128.0 + 40.0 * t.sin()) as u8;
                frame[5] = (140.0 + 35.0 * (t * 0.7).cos()) as u8;
                // Lyre 2 : magenta/ambre oscillant
                frame[6] = 240;
                frame[7] = 255;
                frame[8] = 60;
                frame[9] = 170;
                frame[10] = (128.0 - 40.0 * t.sin()) as u8;
                frame[11] = (140.0 + 35.0 * (t * 0.7).cos()) as u8;
                // Front center: warm white
                frame[12] = 220;
                frame[13] = 255;
                frame[14] = 230;
                frame[15] = 200;
                // Wash
                frame[16] = (140.0 + 110.0 * (t * 0.5).sin().abs()) as u8;
                // Moving Head 1 gobo wheel: slow cycle over 4 gobos + continuous rotation + light frost
                frame[17] = (((t * 0.25) as u32 % 4) * 64 + 20) as u8;
                frame[18] = 175;
                frame[19] = (30.0 * (t * 0.4).sin().abs()) as u8;

                state.set_universe(1, frame);
                t += 0.04;
                std::thread::sleep(std::time::Duration::from_millis(23));
            }
        })
    }
}

impl DmxSource for SharedState {
    fn universe(&self, id: u16) -> Option<DmxFrame> {
        self.0.read().ok()?.universes.get(&id).copied()
    }

    fn universes(&self) -> Vec<u16> {
        let mut ids: Vec<u16> = self
            .0
            .read()
            .map(|s| s.universes.keys().copied().collect())
            .unwrap_or_default();
        ids.sort_unstable();
        ids
    }

    fn patch(&self) -> Arc<Patch> {
        self.0.read().map(|s| s.patch.clone()).unwrap_or_default()
    }

    fn patch_version(&self) -> u64 {
        self.0.read().map(|s| s.patch.version).unwrap_or(0)
    }

    fn status(&self) -> SourceStatus {
        self.0.read().map(|s| s.status).unwrap_or_default()
    }
}

/// ZeroMQ receiver from OLC.
///
/// **DMX levels**: OLC publishes (PUB, `monitor_port`) multipart messages
/// `[topic, JSON metadata, DMX bytes]`:
/// - topic `universe:<id>`, 512-byte payload;
/// - metadata: `hz`, `frames`, `protocols`, `active_universes`, and
///   `patch_version` (added for the visualizer);
/// - a deleted universe is announced with `deleted: true` and an empty payload;
/// - on shutdown, a message on topic `system` with `status: "shutdown"`.
///
/// **Patch**: OLC does not publish the patch continuously. When
/// `patch_version` changes in metadata, the visualizer requests a full
/// snapshot over REQ/REP (port `monitor_port + 1`, request `patch`, JSON
/// reply). A patch is only a few KB and changes rarely: a full snapshot
/// avoids any delta or gap logic.
pub mod zmq {
    use super::*;
    use serde::Deserialize;
    use std::time::{Duration, Instant};
    use tokio::sync::mpsc::{self, UnboundedReceiver};
    use tokio::sync::watch;
    use viz_core::{DmxAddress, DmxChannel, Fixture, FixtureType, Orientation, Stage, Vec3};

    /// Default `monitor_port` endpoint used by the OLC application.
    pub const DEFAULT_ENDPOINT: &str = "tcp://127.0.0.1:5555";

    #[derive(Debug, Clone)]
    pub struct ZmqConfig {
        /// OLC PUB endpoint (DMX levels).
        pub endpoint: String,
        /// OLC REP endpoint (patch snapshot). `None` disables patch reading.
        pub patch_endpoint: Option<String>,
    }

    impl ZmqConfig {
        /// Patch endpoint is inferred: same host, port + 1.
        pub fn new(endpoint: impl Into<String>) -> Self {
            let endpoint = endpoint.into();
            let patch_endpoint = derive_patch_endpoint(&endpoint);
            Self {
                endpoint,
                patch_endpoint,
            }
        }
    }

    impl Default for ZmqConfig {
        fn default() -> Self {
            Self::new(DEFAULT_ENDPOINT)
        }
    }

    /// `tcp://h:5555` becomes `tcp://h:5556`.
    pub fn derive_patch_endpoint(endpoint: &str) -> Option<String> {
        let (head, port) = endpoint.rsplit_once(':')?;
        let port: u16 = port.parse().ok()?;
        Some(format!("{head}:{}", port.checked_add(1)?))
    }

    /// Metadata published by OLC with each frame.
    #[derive(Debug, Clone, PartialEq, Default, Deserialize)]
    pub struct Meta {
        #[serde(default)]
        pub hz: f32,
        #[serde(default)]
        pub frames: u64,
        #[serde(default)]
        pub deleted: bool,
        #[serde(default)]
        pub status: Option<String>,
        #[serde(default)]
        pub active_universes: Vec<u16>,
        #[serde(default)]
        pub virtual_universes: Vec<u16>,
        #[serde(default)]
        pub patch_version: Option<u64>,
    }

    /// A decoded message.
    #[derive(Debug, PartialEq)]
    pub enum Message {
        Frame {
            universe: u16,
            frame: Box<DmxFrame>,
            meta: Meta,
        },
        UniverseDeleted {
            universe: u16,
        },
        Shutdown,
    }

    /// Decode the three frames of an OLC message.
    pub fn parse(topic: &[u8], meta: &[u8], data: &[u8]) -> Option<Message> {
        let topic = std::str::from_utf8(topic).ok()?;
        let meta: Meta = serde_json::from_slice(meta).ok()?;
        if topic == "system" {
            return (meta.status.as_deref() == Some("shutdown")).then_some(Message::Shutdown);
        }
        let universe: u16 = topic
            .strip_prefix("universe:")
            .or_else(|| topic.strip_prefix("viz_universe:"))?
            .parse()
            .ok()?;
        if meta.deleted {
            return Some(Message::UniverseDeleted { universe });
        }
        let frame: DmxFrame = data.try_into().ok()?;
        Some(Message::Frame {
            universe,
            frame: Box::new(frame),
            meta,
        })
    }

    #[derive(Debug, Deserialize)]
    struct PatchWire {
        version: u64,
        #[serde(default)]
        stage: Option<Stage>,
        #[serde(default)]
        devices: Vec<DeviceWire>,
        #[serde(default)]
        scenery_count: usize,
        #[serde(default)]
        scene_objects: Vec<viz_core::SceneObject>,
        #[serde(default)]
        scene_assets_count: usize,
        #[serde(default)]
        scene_assets_hash: String,
        #[serde(default)]
        plot_fixtures: Vec<PlotFixtureWire>,
        #[serde(default)]
        catalog: Vec<viz_core::CatalogEntry>,
        #[serde(default)]
        lighting_pipes: Vec<viz_core::LightingPipe>,
        #[serde(default)]
        draperies: Vec<viz_core::Drapery>,
        #[serde(default)]
        focus_points: Vec<viz_core::FocusPoint>,
        #[serde(default)]
        annotations: Vec<viz_core::PlanAnnotation>,
        #[serde(default)]
        layers: Vec<viz_core::PlanLayer>,
        #[serde(default)]
        underlays: Vec<viz_core::PlanUnderlay>,
    }

    #[derive(Debug, Deserialize)]
    struct PlotFixtureWire {
        uid: String,
        #[serde(default)]
        label: String,
        #[serde(default)]
        manufacturer: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        mode: String,
        #[serde(default)]
        gdtf: String,
        #[serde(default)]
        fixture_type: FixtureType,
        #[serde(default = "default_position")]
        position: [f32; 3],
        #[serde(default)]
        focus_point: [f32; 3],
        #[serde(default)]
        focus_point_uid: String,
        #[serde(default)]
        orientation: [f32; 3],
        #[serde(default = "default_beam_angle")]
        beam_angle: f32,
        #[serde(default)]
        beam_angle_min: Option<f32>,
        #[serde(default)]
        beam_angle_max: Option<f32>,
        #[serde(default)]
        luminous_flux: Option<f32>,
        #[serde(default = "default_beam_ratio")]
        beam_ratio: f32,
        #[serde(default)]
        beam_rotation: f32,
        #[serde(default)]
        shutters: Option<viz_core::Shutters>,
        #[serde(default)]
        static_gobo: String,
        #[serde(default)]
        static_gobo_rotation: f32,
        #[serde(default = "default_static_iris_wire")]
        static_iris: f32,
        #[serde(default)]
        beam_softness: f32,
        #[serde(default)]
        accessories: Vec<String>,
        #[serde(default)]
        gel: String,
        #[serde(default)]
        gel_color: String,
        #[serde(default)]
        layer: String,
        #[serde(default)]
        notes: String,
    }

    #[derive(Debug, Deserialize)]
    struct DeviceWire {
        id: u32,
        #[serde(default)]
        label: String,
        #[serde(default)]
        manufacturer: String,
        #[serde(default)]
        model: String,
        #[serde(default)]
        mode: String,
        #[serde(default)]
        gdtf: String,
        #[serde(default)]
        fixture_type: FixtureType,
        universe: u16,
        address: u16,
        #[serde(default)]
        footprint: u16,
        #[serde(default = "default_position")]
        position: [f32; 3],
        #[serde(default)]
        focus_point: [f32; 3],
        #[serde(default)]
        focus_point_uid: String,
        #[serde(default)]
        orientation: [f32; 3],
        #[serde(default = "default_beam_angle")]
        beam_angle: f32,
        #[serde(default)]
        beam_angle_min: Option<f32>,
        #[serde(default)]
        beam_angle_max: Option<f32>,
        #[serde(default)]
        luminous_flux: Option<f32>,
        #[serde(default = "default_beam_ratio")]
        beam_ratio: f32,
        #[serde(default)]
        beam_rotation: f32,
        #[serde(default)]
        shutters: Option<viz_core::Shutters>,
        #[serde(default)]
        static_gobo: String,
        #[serde(default)]
        static_gobo_rotation: f32,
        #[serde(default = "default_static_iris_wire")]
        static_iris: f32,
        #[serde(default)]
        beam_softness: f32,
        #[serde(default)]
        accessories: Vec<String>,
        #[serde(default)]
        gel: String,
        #[serde(default)]
        gel_color: String,
        #[serde(default)]
        channels: Vec<DmxChannel>,
        #[serde(default)]
        virtual_patch: bool,
        #[serde(default = "default_true_wire")]
        placed: bool,
        #[serde(default)]
        layer: String,
        #[serde(default)]
        notes: String,
        #[serde(default)]
        part: Option<u16>,
    }

    fn default_position() -> [f32; 3] {
        [0.0, 0.0, 4.0]
    }

    fn default_beam_angle() -> f32 {
        25.0
    }

    fn default_beam_ratio() -> f32 {
        1.0
    }

    fn default_true_wire() -> bool {
        true
    }

    fn default_static_iris_wire() -> f32 {
        100.0
    }

    fn non_empty(s: String) -> Option<String> {
        (!s.is_empty()).then_some(s)
    }

    /// Decode a patch snapshot.
    pub fn parse_patch(bytes: &[u8]) -> Option<Patch> {
        let wire: PatchWire = serde_json::from_slice(bytes).ok()?;
        let mut fixtures: Vec<Fixture> = wire
            .devices
            .into_iter()
            .map(|d| {
                let name = if d.label.is_empty() {
                    format!("{} {}", d.manufacturer, d.model).trim().to_string()
                } else {
                    d.label
                };
                let fid = match d.part {
                    Some(p) if p >= 2 => format!("olc:{}:p{p}", d.id),
                    _ => format!("olc:{}", d.id),
                };
                Fixture {
                    id: fid,
                    channel: Some(d.id),
                    unit: None,
                    name,
                    model: d.model,
                    fixture_type: d.fixture_type,
                    gdtf: non_empty(d.gdtf),
                    mode: non_empty(d.mode),
                    address: (d.universe > 0 && d.address > 0).then_some(DmxAddress {
                        universe: d.universe,
                        channel: d.address,
                    }),
                    footprint: (d.footprint > 0).then_some(d.footprint),
                    position: Vec3::new(d.position[0], d.position[1], d.position[2]),
                    focus_point: Vec3::new(
                        d.focus_point[0],
                        d.focus_point[1],
                        d.focus_point[2],
                    ),
                    focus_point_uid: d.focus_point_uid,
                    orientation: Orientation {
                        yaw: d.orientation[0],
                        pitch: d.orientation[1],
                        roll: d.orientation[2],
                    },
                    beam_angle: d.beam_angle,
                    beam_angle_min: d.beam_angle_min,
                    beam_angle_max: d.beam_angle_max,
                    luminous_flux: d.luminous_flux,
                    beam_ratio: d.beam_ratio.clamp(1.0, 4.0),
                    beam_rotation: d.beam_rotation.clamp(-180.0, 180.0),
                    shutters: d.shutters.unwrap_or_default(),
                    static_gobo: d.static_gobo,
                    static_gobo_rotation: d.static_gobo_rotation.clamp(-180.0, 180.0),
                    static_iris: d.static_iris.clamp(5.0, 100.0),
                    beam_softness: d.beam_softness.clamp(0.0, 1.0),
                    accessories: d.accessories,
                    gel: d.gel,
                    gel_color: d.gel_color,
                    channels: d.channels,
                    virtual_patch: d.virtual_patch,
                    placed: d.placed,
                    layer: d.layer,
                    notes: d.notes,
                }
            })
            .collect();
        for pf in wire.plot_fixtures {
            let name = if pf.label.is_empty() {
                format!("{} {}", pf.manufacturer, pf.model).trim().to_string()
            } else {
                pf.label
            };
            fixtures.push(Fixture {
                id: format!("plot:{}", pf.uid),
                channel: None,
                unit: None,
                name,
                model: pf.model,
                fixture_type: pf.fixture_type,
                gdtf: non_empty(pf.gdtf),
                mode: non_empty(pf.mode),
                address: None,
                footprint: None,
                position: Vec3::new(pf.position[0], pf.position[1], pf.position[2]),
                focus_point: Vec3::new(
                    pf.focus_point[0],
                    pf.focus_point[1],
                    pf.focus_point[2],
                ),
                focus_point_uid: pf.focus_point_uid,
                orientation: Orientation {
                    yaw: pf.orientation[0],
                    pitch: pf.orientation[1],
                    roll: pf.orientation[2],
                },
                beam_angle: pf.beam_angle,
                beam_angle_min: pf.beam_angle_min,
                beam_angle_max: pf.beam_angle_max,
                luminous_flux: pf.luminous_flux,
                beam_ratio: pf.beam_ratio.clamp(1.0, 4.0),
                beam_rotation: pf.beam_rotation.clamp(-180.0, 180.0),
                shutters: pf.shutters.unwrap_or_default(),
                static_gobo: pf.static_gobo,
                static_gobo_rotation: pf.static_gobo_rotation.clamp(-180.0, 180.0),
                static_iris: pf.static_iris.clamp(5.0, 100.0),
                beam_softness: pf.beam_softness.clamp(0.0, 1.0),
                accessories: pf.accessories,
                gel: pf.gel,
                gel_color: pf.gel_color,
                channels: Vec::new(),
                virtual_patch: false,
                placed: true,
                layer: pf.layer,
                notes: pf.notes,
            });
        }
        Some(Patch {
            version: wire.version,
            stage: wire.stage.unwrap_or_default(),
            fixtures,
            scenery_count: wire.scenery_count,
            scene_objects: wire.scene_objects,
            scene_assets_count: wire.scene_assets_count,
            scene_assets_hash: wire.scene_assets_hash,
            catalog: wire.catalog,
            pipes: wire.lighting_pipes,
            draperies: wire.draperies,
            focus_points: wire.focus_points,
            annotations: wire.annotations,
            layers: wire.layers,
            underlays: wire.underlays,
        })
    }

    /// Start the receiver thread; reconnects automatically on error.
    ///
    /// DMX reception (`SUB`) and patch/asset/command RPCs (`REQ/REP`) run in
    /// separate Tokio tasks so slow or timed-out `REQ/REP` exchanges (patch,
    /// gobos, GDTF models, scenery, UI commands) never stall incoming DMX levels.
    pub fn spawn(state: SharedState, cfg: ZmqConfig) -> std::thread::JoinHandle<()> {
        let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
        state.set_command_sender(Some(cmd_tx));
        std::thread::spawn(move || {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .expect("runtime tokio");
            rt.block_on(async move {
                let (patch_ver_tx, patch_ver_rx) = watch::channel::<Option<u64>>(None);
                if let Some(patch_endpoint) = cfg.patch_endpoint.clone() {
                    let req_state = state.clone();
                    tokio::spawn(async move {
                        req_worker(req_state, patch_endpoint, cmd_rx, patch_ver_rx).await;
                    });
                } else {
                    drop(cmd_rx);
                }
                loop {
                    if let Err(e) = dmx_session(&state, &cfg.endpoint, &patch_ver_tx).await {
                        eprintln!("zeromq: {e}");
                    }
                    state.set_connected(false);
                    let _ = patch_ver_tx.send(None);
                    tokio::time::sleep(Duration::from_secs(1)).await;
                }
            });
        })
    }

    /// Request the patch snapshot. `None` if OLC does not reply within 2 s.
    async fn fetch_patch(endpoint: &str) -> Option<Patch> {
        use ::zeromq::{ReqSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

        let attempt = async {
            let mut req = ReqSocket::new();
            req.connect(endpoint).await.ok()?;
            req.send(ZmqMessage::from("patch")).await.ok()?;
            let reply = req.recv().await.ok()?;
            parse_patch(reply.get(0)?)
        };
        tokio::time::timeout(Duration::from_secs(2), attempt)
            .await
            .ok()
            .flatten()
    }

    #[derive(Debug, Deserialize)]
    struct SceneryReply {
        #[serde(default)]
        scenery: Vec<viz_core::SceneryMesh>,
    }

    #[derive(serde::Deserialize)]
    struct SceneryMeta {
        #[serde(default)]
        name: String,
        #[serde(default)]
        layer: String,
        #[serde(default)]
        color: [f32; 3],
        #[serde(default)]
        material: Option<viz_core::SceneryMaterial>,
    }

    /// Decode compact little-endian `OLCS` v1 binary scenery payload from OLC.
    pub fn decode_scenery_bin(data: &[u8]) -> Option<Vec<viz_core::SceneryMesh>> {
        if data.len() < 12 || &data[0..4] != b"OLCS" {
            return None;
        }
        let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
        if version != 1 {
            return None;
        }
        let mesh_count = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
        let mut pos = 12usize;
        let read_u32 = |pos: &mut usize| -> Option<u32> {
            let end = pos.checked_add(4)?;
            if end > data.len() {
                return None;
            }
            let v = u32::from_le_bytes(data[*pos..end].try_into().ok()?);
            *pos = end;
            Some(v)
        };
        let read_vec3s = |pos: &mut usize, count: usize| -> Option<Vec<[f32; 3]>> {
            let byte_len = count.checked_mul(12)?;
            let end = pos.checked_add(byte_len)?;
            if end > data.len() {
                return None;
            }
            let slice = &data[*pos..end];
            *pos = end;
            let mut out = Vec::with_capacity(count);
            for c in slice.chunks_exact(12) {
                out.push([
                    f32::from_le_bytes([c[0], c[1], c[2], c[3]]),
                    f32::from_le_bytes([c[4], c[5], c[6], c[7]]),
                    f32::from_le_bytes([c[8], c[9], c[10], c[11]]),
                ]);
            }
            Some(out)
        };
        let read_u32s = |pos: &mut usize, count: usize| -> Option<Vec<u32>> {
            let byte_len = count.checked_mul(4)?;
            let end = pos.checked_add(byte_len)?;
            if end > data.len() {
                return None;
            }
            let slice = &data[*pos..end];
            *pos = end;
            let mut out = Vec::with_capacity(count);
            for c in slice.chunks_exact(4) {
                out.push(u32::from_le_bytes([c[0], c[1], c[2], c[3]]));
            }
            Some(out)
        };

        let mut meshes = Vec::with_capacity(mesh_count.min(4096));
        for _ in 0..mesh_count {
            let meta_len = read_u32(&mut pos)? as usize;
            let meta_end = pos.checked_add(meta_len)?;
            if meta_end > data.len() {
                return None;
            }
            let meta: SceneryMeta = serde_json::from_slice(&data[pos..meta_end]).ok()?;
            pos = meta_end;

            let v_cnt = read_u32(&mut pos)? as usize;
            let vertices = read_vec3s(&mut pos, v_cnt)?;
            let n_cnt = read_u32(&mut pos)? as usize;
            let normals = read_vec3s(&mut pos, n_cnt)?;
            let i_cnt = read_u32(&mut pos)? as usize;
            let indices = read_u32s(&mut pos, i_cnt)?;
            meshes.push(viz_core::SceneryMesh {
                name: meta.name,
                layer: meta.layer,
                color: meta.color,
                material: meta.material,
                vertices,
                normals,
                indices,
            });
        }
        Some(meshes)
    }

    /// Decode compact little-endian `OLCA` v1 binary `SceneAsset` map from OLC.
    pub fn decode_scene_assets_bin(data: &[u8]) -> Option<HashMap<String, viz_core::SceneAsset>> {
        #[derive(Deserialize)]
        struct AssetMetaWire {
            asset_id: String,
            #[serde(default)]
            name: String,
            #[serde(default)]
            default_color: [f32; 3],
            #[serde(default)]
            default_material: Option<viz_core::SceneryMaterial>,
        }

        if data.len() < 12 || &data[0..4] != b"OLCA" {
            return None;
        }
        let version = u32::from_le_bytes(data[4..8].try_into().ok()?);
        if version != 1 {
            return None;
        }
        let count = u32::from_le_bytes(data[8..12].try_into().ok()?) as usize;
        let mut pos = 12usize;

        let read_u32 = |p: &mut usize| -> Option<u32> {
            let end = p.checked_add(4)?;
            let slice = data.get(*p..end)?;
            *p = end;
            Some(u32::from_le_bytes(slice.try_into().ok()?))
        };
        let read_vec3s = |p: &mut usize, n: usize| -> Option<Vec<[f32; 3]>> {
            let byte_len = n.checked_mul(12)?;
            let end = p.checked_add(byte_len)?;
            let slice = data.get(*p..end)?;
            *p = end;
            let mut out = Vec::with_capacity(n);
            for chunk in slice.chunks_exact(12) {
                out.push([
                    f32::from_le_bytes(chunk[0..4].try_into().ok()?),
                    f32::from_le_bytes(chunk[4..8].try_into().ok()?),
                    f32::from_le_bytes(chunk[8..12].try_into().ok()?),
                ]);
            }
            Some(out)
        };
        let read_u32s = |p: &mut usize, n: usize| -> Option<Vec<u32>> {
            let byte_len = n.checked_mul(4)?;
            let end = p.checked_add(byte_len)?;
            let slice = data.get(*p..end)?;
            *p = end;
            let mut out = Vec::with_capacity(n);
            for chunk in slice.chunks_exact(4) {
                out.push(u32::from_le_bytes(chunk.try_into().ok()?));
            }
            Some(out)
        };

        let mut assets = HashMap::with_capacity(count);
        for _ in 0..count {
            let meta_len = read_u32(&mut pos)? as usize;
            let meta_end = pos.checked_add(meta_len)?;
            let meta_bytes = data.get(pos..meta_end)?;
            pos = meta_end;
            let meta: AssetMetaWire = serde_json::from_slice(meta_bytes).ok()?;
            let v_cnt = read_u32(&mut pos)? as usize;
            let vertices = read_vec3s(&mut pos, v_cnt)?;
            let n_cnt = read_u32(&mut pos)? as usize;
            let normals = read_vec3s(&mut pos, n_cnt)?;
            let i_cnt = read_u32(&mut pos)? as usize;
            let indices = read_u32s(&mut pos, i_cnt)?;
            assets.insert(
                meta.asset_id.clone(),
                viz_core::SceneAsset {
                    asset_id: meta.asset_id,
                    name: meta.name,
                    default_color: meta.default_color,
                    default_material: meta.default_material,
                    vertices,
                    normals,
                    indices,
                },
            );
        }
        Some(assets)
    }

    async fn fetch_scene_assets(endpoint: &str) -> Option<HashMap<String, viz_core::SceneAsset>> {
        use ::zeromq::{ReqSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

        let req_bin = serde_json::json!({ "cmd": "get_scene_assets_bin" }).to_string();
        let attempt = async {
            let mut req = ReqSocket::new();
            req.connect(endpoint).await.ok()?;
            req.send(ZmqMessage::from(req_bin)).await.ok()?;
            let reply = req.recv().await.ok()?;
            let raw = reply.get(0)?.to_vec();
            tokio::task::spawn_blocking(move || decode_scene_assets_bin(&raw))
                .await
                .ok()
                .flatten()
        };
        tokio::time::timeout(Duration::from_secs(30), attempt)
            .await
            .ok()
            .flatten()
    }

    async fn fetch_scenery(endpoint: &str) -> Option<Vec<viz_core::SceneryMesh>> {
        use ::zeromq::{ReqSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

        // Prefer compact binary `OLCS` v1 payload (~10x faster than JSON on large MVR scenes),
        // with transparent fallback to legacy JSON `get_scenery`.
        let req_bin = serde_json::json!({ "cmd": "get_scenery_bin" }).to_string();
        let attempt = async {
            let mut req = ReqSocket::new();
            req.connect(endpoint).await.ok()?;
            req.send(ZmqMessage::from(req_bin)).await.ok()?;
            let reply = req.recv().await.ok()?;
            let raw = reply.get(0)?.to_vec();
            if let Some(meshes) = tokio::task::spawn_blocking(move || decode_scenery_bin(&raw))
                .await
                .ok()
                .flatten()
            {
                return Some(meshes);
            }
            // Fallback for older OLC instances that do not implement `get_scenery_bin`
            let req_json = serde_json::json!({ "cmd": "get_scenery" }).to_string();
            req.send(ZmqMessage::from(req_json)).await.ok()?;
            let reply2 = req.recv().await.ok()?;
            let raw2 = reply2.get(0)?.to_vec();
            let parsed: SceneryReply =
                tokio::task::spawn_blocking(move || serde_json::from_slice(&raw2).ok())
                    .await
                    .ok()
                    .flatten()?;
            Some(parsed.scenery)
        };
        tokio::time::timeout(Duration::from_secs(30), attempt)
            .await
            .ok()
            .flatten()
    }

    /// Request the PNG bytes of a custom gobo from OLC.
    async fn fetch_gobo_image(endpoint: &str, gobo_id: &str) -> Option<Vec<u8>> {
        use ::zeromq::{ReqSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

        let req_json = serde_json::json!({ "cmd": "get_gobo", "id": gobo_id }).to_string();
        let attempt = async {
            let mut req = ReqSocket::new();
            req.connect(endpoint).await.ok()?;
            req.send(ZmqMessage::from(req_json)).await.ok()?;
            let reply = req.recv().await.ok()?;
            let bytes = reply.get(0)?.to_vec();
            bytes.starts_with(b"\x89PNG").then_some(bytes)
        };
        tokio::time::timeout(Duration::from_secs(2), attempt)
            .await
            .ok()
            .flatten()
    }

    async fn fetch_missing_gobos(state: &SharedState, endpoint: &str, patch: &Patch) {
        let mut ids: Vec<String> = Vec::new();
        for f in &patch.fixtures {
            if !f.static_gobo.is_empty() && !f.static_gobo.starts_with("builtin:") {
                ids.push(f.static_gobo.clone());
            }
            for ch in &f.channels {
                for r in &ch.ranges {
                    if !r.gobo_id.is_empty() && !r.gobo_id.starts_with("builtin:") {
                        ids.push(r.gobo_id.clone());
                    }
                }
            }
        }
        ids.sort();
        ids.dedup();
        for gid in ids {
            if !state.has_gobo_image(&gid) {
                if let Some(bytes) = fetch_gobo_image(endpoint, &gid).await {
                    state.insert_gobo_image(gid, bytes);
                }
            }
        }
    }

    #[derive(Debug, Deserialize)]
    struct GdtfGeometryReply {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        description_xml: String,
        #[serde(default)]
        models_glb: HashMap<String, String>,
        #[serde(default)]
        models_svg: HashMap<String, String>,
        #[serde(default)]
        thumbnail_svg: Option<String>,
    }

    const GDTF_FETCH_TIMEOUT: Duration = Duration::from_secs(12);
    const GDTF_RETRY_BASE_DELAY: Duration = Duration::from_secs(3);
    const GDTF_MAX_RETRIES: u32 = 4;

    #[derive(Debug)]
    pub(crate) enum GdtfFetchResult {
        Loaded(Box<FixtureModel3D>),
        /// Server confirmed the model does not exist or its geometry is invalid.
        Unavailable,
        /// Timeout, ZMQ transport error, or temporary unavailability — worth retrying.
        TransientError,
    }

    /// Request a GDTF 3D geometry bundle from OLC and parse it into a [`FixtureModel3D`].
    async fn fetch_gdtf_model(
        endpoint: &str,
        gdtf_id: &str,
        quality: FixtureModelQuality,
        timeout: Duration,
    ) -> GdtfFetchResult {
        use ::zeromq::{ReqSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

        let req_json = serde_json::json!({
            "cmd": "get_gdtf_geometry",
            "gdtf_id": gdtf_id,
            "quality": quality.as_str(),
        })
        .to_string();
        let attempt = async {
            let mut req = ReqSocket::new();
            if req.connect(endpoint).await.is_err() {
                return GdtfFetchResult::TransientError;
            }
            if req.send(ZmqMessage::from(req_json)).await.is_err() {
                return GdtfFetchResult::TransientError;
            }
            let Ok(reply) = req.recv().await else {
                return GdtfFetchResult::TransientError;
            };
            let Some(frame) = reply.get(0) else {
                return GdtfFetchResult::TransientError;
            };
            let raw = frame.to_vec();
            match tokio::task::spawn_blocking(move || {
                let Ok(parsed) = serde_json::from_slice::<GdtfGeometryReply>(&raw) else {
                    return GdtfFetchResult::Unavailable;
                };
                if !parsed.ok || parsed.description_xml.is_empty() {
                    return GdtfFetchResult::Unavailable;
                }
                let mut blobs = HashMap::with_capacity(parsed.models_glb.len());
                for (stem, b64) in parsed.models_glb {
                    if let Some(bytes) = viz_gdtf::decode_base64(&b64) {
                        blobs.insert(stem, bytes);
                    }
                }
                match viz_gdtf::parse_gdtf_model_with_svg(
                    &parsed.description_xml,
                    &blobs,
                    &parsed.models_svg,
                    parsed.thumbnail_svg.as_deref(),
                    viz_gdtf::MAX_TRIANGLES_PER_FIXTURE,
                ) {
                    Ok(model) => GdtfFetchResult::Loaded(Box::new(model)),
                    Err(_) => GdtfFetchResult::Unavailable,
                }
            })
            .await
            {
                Ok(res) => res,
                Err(_) => GdtfFetchResult::TransientError,
            }
        };
        match tokio::time::timeout(timeout, attempt).await {
            Ok(res) => res,
            Err(_) => GdtfFetchResult::TransientError,
        }
    }

    fn schedule_gdtf_retry(
        retries: &mut HashMap<(String, FixtureModelQuality), (u32, Instant)>,
        gdtf_id: String,
        quality: FixtureModelQuality,
        base_delay: Duration,
    ) {
        let key = (gdtf_id, quality);
        let next_attempt = retries.get(&key).map(|&(a, _)| a + 1).unwrap_or(1);
        if next_attempt <= GDTF_MAX_RETRIES {
            let factor = 1u32 << (next_attempt - 1).min(4);
            let due = Instant::now() + base_delay * factor;
            retries.insert(key, (next_attempt, due));
        } else {
            retries.remove(&key);
        }
    }

    async fn fetch_missing_gdtf_models(
        state: &SharedState,
        endpoint: &str,
        patch: &Patch,
        quality: FixtureModelQuality,
        retries: &mut HashMap<(String, FixtureModelQuality), (u32, Instant)>,
    ) {
        if quality == FixtureModelQuality::Procedural {
            return;
        }
        let mut ids: Vec<String> = patch
            .fixtures
            .iter()
            .filter_map(|f| f.gdtf.as_ref().filter(|s| !s.is_empty()).cloned())
            .collect();
        ids.sort();
        ids.dedup();
        let now = Instant::now();
        for gdtf_id in ids {
            if state.has_or_failed_fixture_model(&gdtf_id, quality) {
                continue;
            }
            let key = (gdtf_id.clone(), quality);
            if retries.get(&key).is_some_and(|&(_, due)| due > now) {
                continue;
            }
            match fetch_gdtf_model(endpoint, &gdtf_id, quality, GDTF_FETCH_TIMEOUT).await {
                GdtfFetchResult::Loaded(model) => {
                    retries.remove(&key);
                    state.insert_fixture_model(gdtf_id, quality, *model);
                }
                GdtfFetchResult::Unavailable => {
                    retries.remove(&key);
                    state.mark_fixture_model_unavailable(gdtf_id, quality);
                }
                GdtfFetchResult::TransientError => {
                    schedule_gdtf_retry(retries, gdtf_id, quality, GDTF_RETRY_BASE_DELAY);
                }
            }
        }
    }

    #[derive(Debug, Deserialize)]
    struct CmdReply {
        #[serde(default)]
        ok: bool,
        #[serde(default)]
        error: Option<String>,
        #[serde(default)]
        uid: Option<String>,
        #[serde(default)]
        channel: Option<u32>,
    }

    const CMD_TIMEOUT: Duration = Duration::from_millis(3500);

    /// Send a JSON command over REQ/REP (port `monitor_port + 1`).
    ///
    /// Returns `Err(message)` on timeout, transport failure, or malformed reply so
    /// the UI always surfaces an explicit error instead of failing silently.
    async fn send_viz_command(
        endpoint: &str,
        cmd: &VizCommand,
        timeout: Duration,
    ) -> Result<CmdReply, String> {
        use ::zeromq::{ReqSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

        let json = serde_json::to_string(cmd)
            .map_err(|_| "Failed to serialize command".to_string())?;
        let attempt = async {
            let mut req = ReqSocket::new();
            req.connect(endpoint)
                .await
                .map_err(|_| "Cannot connect to OLC command socket".to_string())?;
            req.send(ZmqMessage::from(json))
                .await
                .map_err(|_| "Failed to send command to OLC".to_string())?;
            let reply = req
                .recv()
                .await
                .map_err(|_| "Failed to receive command reply from OLC".to_string())?;
            let frame = reply
                .get(0)
                .ok_or_else(|| "Empty command reply from OLC".to_string())?;
            serde_json::from_slice::<CmdReply>(frame)
                .map_err(|_| "Invalid command reply from OLC".to_string())
        };
        match tokio::time::timeout(timeout, attempt).await {
            Ok(res) => res,
            Err(_) => Err("Command timed out (OLC did not reply)".to_string()),
        }
    }

    /// Dedicated REQ/REP worker: handles UI commands and coalesced patch/asset
    /// synchronization without ever blocking the DMX `SUB` receiver loop.
    async fn req_worker(
        state: SharedState,
        endpoint: String,
        mut cmd_rx: UnboundedReceiver<VizCommand>,
        mut patch_ver_rx: watch::Receiver<Option<u64>>,
    ) {
        let mut patch_seen: Option<u64> = None;
        let mut last_patch_try: Option<Instant> = None;
        let mut gdtf_retries: HashMap<(String, FixtureModelQuality), (u32, Instant)> =
            HashMap::new();

        loop {
            let wanted = *patch_ver_rx.borrow();
            let need_sync = wanted.is_some() && patch_seen != wanted;
            let retry_sleep = async {
                if !need_sync {
                    std::future::pending::<()>().await;
                } else if let Some(last) = last_patch_try {
                    let elapsed = last.elapsed();
                    if elapsed < Duration::from_secs(2) {
                        tokio::time::sleep(Duration::from_secs(2) - elapsed).await;
                    }
                }
            };
            let next_gdtf_due = gdtf_retries.values().map(|&(_, due)| due).min();
            let gdtf_retry_sleep = async {
                match next_gdtf_due {
                    None => std::future::pending::<()>().await,
                    Some(due) => {
                        let now = Instant::now();
                        if due > now {
                            tokio::time::sleep(due - now).await;
                        }
                    }
                }
            };

            tokio::select! {
                biased;
                maybe_cmd = cmd_rx.recv() => {
                    let Some(cmd) = maybe_cmd else {
                        break;
                    };
                    match cmd {
                        VizCommand::FetchGdtfModels { quality } => {
                            let patch = state.patch();
                            fetch_missing_gdtf_models(&state, &endpoint, &patch, quality, &mut gdtf_retries).await;
                        }
                        other => {
                            let is_plot_cmd = matches!(
                                other,
                                VizCommand::PlotAdd { .. }
                                    | VizCommand::PlotAddBatch { .. }
                                    | VizCommand::PlotUpdate { .. }
                                    | VizCommand::PlotDelete { .. }
                                    | VizCommand::DeviceDelete { .. }
                                    | VizCommand::PlotAssignChannel { .. }
                                    | VizCommand::PlotAssignBatch { .. }
                                    | VizCommand::PipeAdd { .. }
                                    | VizCommand::PipeUpdate { .. }
                                    | VizCommand::PipeDelete { .. }
                                    | VizCommand::DraperyAdd { .. }
                                    | VizCommand::DraperyUpdate { .. }
                                    | VizCommand::DraperyDelete { .. }
                                    | VizCommand::FocusPointAdd { .. }
                                    | VizCommand::FocusPointUpdate { .. }
                                    | VizCommand::FocusPointDelete { .. }
                                    | VizCommand::AnnotationAdd { .. }
                                    | VizCommand::AnnotationUpdate { .. }
                                    | VizCommand::AnnotationDelete { .. }
                                    | VizCommand::LayerUpsert { .. }
                                    | VizCommand::LayerDelete { .. }
                                    | VizCommand::UnderlayUpsert { .. }
                                    | VizCommand::UnderlayDelete { .. }
                                    | VizCommand::CreateSceneObject { .. }
                                    | VizCommand::UpdateSceneObject { .. }
                                    | VizCommand::DeleteSceneObject { .. }
                                    | VizCommand::DuplicateSceneObject { .. }
                                    | VizCommand::ImportSceneModel { .. }
                                    | VizCommand::Batch { .. }
                                    | VizCommand::Undo
                                    | VizCommand::Redo
                            );
                            match send_viz_command(&endpoint, &other, CMD_TIMEOUT).await {
                                Ok(reply) if !reply.ok => {
                                    state.set_command_error(Some(
                                        reply
                                            .error
                                            .unwrap_or_else(|| "Command failed".to_string()),
                                    ));
                                }
                                Ok(reply) => {
                                    state.set_command_error(None);
                                    if let Some(ch) = reply.channel {
                                        state.set_pending_select_id(Some(format!("olc:{ch}")));
                                    } else if matches!(other, VizCommand::PlotAdd { .. }) {
                                        if let Some(uid) = reply.uid {
                                            state.set_pending_select_id(Some(format!("plot:{uid}")));
                                        }
                                    }
                                    if is_plot_cmd {
                                        if let Some(patch) = fetch_patch(&endpoint).await {
                                            patch_seen = Some(patch.version);
                                            let quality = state.model_quality();
                                            state.set_patch(patch.clone());
                                            fetch_missing_gdtf_models(&state, &endpoint, &patch, quality, &mut gdtf_retries).await;
                                            let assets_hash = patch.scene_assets_hash.clone();
                                            if patch.scene_assets_count > 0 && !assets_hash.is_empty() {
                                                if state.scene_assets_hash() != assets_hash {
                                                    if let Some(assets) = fetch_scene_assets(&endpoint).await {
                                                        state.set_scene_assets(assets_hash, assets);
                                                    }
                                                }
                                            } else if !state.scene_assets_hash().is_empty() {
                                                state.set_scene_assets(String::new(), HashMap::new());
                                            }
                                        }
                                    }
                                }
                                Err(err_msg) => {
                                    state.set_command_error(Some(err_msg));
                                }
                            }
                        }
                    }
                }
                changed = patch_ver_rx.changed() => {
                    if changed.is_err() {
                        break;
                    }
                    if patch_ver_rx.borrow_and_update().is_none() {
                        patch_seen = None;
                        last_patch_try = None;
                        gdtf_retries.clear();
                        state.clear_unavailable_models();
                    }
                }
                _ = retry_sleep => {
                    last_patch_try = Some(Instant::now());
                    if let Some(patch) = fetch_patch(&endpoint).await {
                        patch_seen = Some(patch.version);
                        let scenery_count = patch.scenery_count;
                        // Publish patch immediately so UI updates before heavy asset fetches complete.
                        state.set_patch(patch.clone());
                        fetch_missing_gobos(&state, &endpoint, &patch).await;
                        let quality = state.model_quality();
                        fetch_missing_gdtf_models(&state, &endpoint, &patch, quality, &mut gdtf_retries).await;
                        if scenery_count > 0 {
                            if let Some(meshes) = fetch_scenery(&endpoint).await {
                                state.set_scenery(meshes);
                            }
                        } else {
                            state.set_scenery(Vec::new());
                        }
                        let assets_hash = patch.scene_assets_hash.clone();
                        if patch.scene_assets_count > 0 && !assets_hash.is_empty() {
                            if state.scene_assets_hash() != assets_hash {
                                if let Some(assets) = fetch_scene_assets(&endpoint).await {
                                    state.set_scene_assets(assets_hash, assets);
                                }
                            }
                        } else if !state.scene_assets_hash().is_empty() {
                            state.set_scene_assets(String::new(), HashMap::new());
                        }
                    }
                }
                _ = gdtf_retry_sleep => {
                    let now = Instant::now();
                    let due_key = gdtf_retries
                        .iter()
                        .filter(|(_, (_, due))| *due <= now)
                        .min_by_key(|(_, (_, due))| *due)
                        .map(|(k, _)| k.clone());
                    if let Some((gdtf_id, quality)) = due_key {
                        if state.has_or_failed_fixture_model(&gdtf_id, quality) {
                            gdtf_retries.remove(&(gdtf_id, quality));
                        } else {
                            match fetch_gdtf_model(&endpoint, &gdtf_id, quality, GDTF_FETCH_TIMEOUT).await {
                                GdtfFetchResult::Loaded(model) => {
                                    gdtf_retries.remove(&(gdtf_id.clone(), quality));
                                    state.insert_fixture_model(gdtf_id, quality, *model);
                                }
                                GdtfFetchResult::Unavailable => {
                                    gdtf_retries.remove(&(gdtf_id.clone(), quality));
                                    state.mark_fixture_model_unavailable(gdtf_id, quality);
                                }
                                GdtfFetchResult::TransientError => {
                                    schedule_gdtf_retry(&mut gdtf_retries, gdtf_id, quality, GDTF_RETRY_BASE_DELAY);
                                }
                            }
                        }
                    }
                }
            }
        }
    }

    /// Dedicated DMX `SUB` receiver loop: never awaits any REQ/REP call.
    async fn dmx_session(
        state: &SharedState,
        endpoint: &str,
        patch_ver_tx: &watch::Sender<Option<u64>>,
    ) -> Result<(), ::zeromq::ZmqError> {
        use ::zeromq::{Socket, SocketRecv};

        let mut sock = ::zeromq::SubSocket::new();
        sock.connect(endpoint).await?;
        sock.subscribe("universe:").await?;
        sock.subscribe("viz_universe:").await?;
        sock.subscribe("system").await?;

        loop {
            let msg = match tokio::time::timeout(Duration::from_secs(3), sock.recv()).await {
                Ok(received) => received?,
                Err(_) => {
                    state.set_connected(false);
                    patch_ver_tx.send_if_modified(|cur| {
                        if cur.is_some() {
                            *cur = None;
                            true
                        } else {
                            false
                        }
                    });
                    continue;
                }
            };
            let (Some(topic), Some(meta), Some(data)) = (msg.get(0), msg.get(1), msg.get(2)) else {
                continue;
            };

            match parse(topic, meta, data) {
                Some(Message::Frame {
                    universe,
                    frame,
                    meta,
                }) => {
                    state.set_connected(true);
                    state.set_hz(meta.hz);
                    state.set_universe(universe, *frame);
                    if !meta.active_universes.is_empty() || !meta.virtual_universes.is_empty() {
                        let mut keep = meta.active_universes.clone();
                        keep.extend_from_slice(&meta.virtual_universes);
                        state.retain_universes(&keep);
                    }
                    if let Some(version) = meta.patch_version {
                        patch_ver_tx.send_if_modified(|cur| {
                            if *cur != Some(version) {
                                *cur = Some(version);
                                true
                            } else {
                                false
                            }
                        });
                    }
                }
                Some(Message::UniverseDeleted { universe }) => state.remove_universe(universe),
                Some(Message::Shutdown) => {
                    state.set_connected(false);
                    state.clear_universes();
                    patch_ver_tx.send_if_modified(|cur| {
                        if cur.is_some() {
                            *cur = None;
                            true
                        } else {
                            false
                        }
                    });
                }
                None => {}
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn meta_json(extra: &str) -> Vec<u8> {
            format!(r#"{{"hz": 44.0, "frames": 10, "protocols": ["Art-Net"]{extra}}}"#).into_bytes()
        }

        #[test]
        fn parse_frame() {
            let data = [7u8; DMX_CHANNELS];
            let meta = meta_json(r#", "active_universes": [1, 3], "patch_version": 4"#);
            let Some(Message::Frame {
                universe,
                frame,
                meta,
            }) = parse(b"universe:3", &meta, &data)
            else {
                panic!("trame attendue");
            };
            assert_eq!(universe, 3);
            assert_eq!(frame[0], 7);
            assert_eq!(meta.hz, 44.0);
            assert_eq!(meta.active_universes, vec![1, 3]);
            assert_eq!(meta.patch_version, Some(4));
        }

        #[test]
        fn parse_frame_without_patch_version() {
            let data = [0u8; DMX_CHANNELS];
            let Some(Message::Frame { meta, .. }) = parse(b"universe:1", &meta_json(""), &data)
            else {
                panic!("trame attendue");
            };
            assert_eq!(meta.patch_version, None);
        }

        #[test]
        fn parse_deleted_universe_has_empty_payload() {
            let meta = meta_json(r#", "deleted": true"#);
            assert_eq!(
                parse(b"universe:2", &meta, b""),
                Some(Message::UniverseDeleted { universe: 2 })
            );
        }

        #[test]
        fn parse_shutdown() {
            let meta = meta_json(r#", "deleted": true, "status": "shutdown""#);
            assert_eq!(parse(b"system", &meta, b""), Some(Message::Shutdown));
            // A system message without shutdown status is ignored.
            assert_eq!(parse(b"system", &meta_json(""), b""), None);
        }

        #[test]
        fn reject_bad_messages() {
            let data = [0u8; DMX_CHANNELS];
            assert!(parse(b"patch", &meta_json(""), &data).is_none());
            assert!(parse(b"universe:x", &meta_json(""), &data).is_none());
            assert!(parse(b"universe:1", b"pas du json", &data).is_none());
            assert!(parse(b"universe:1", &meta_json(""), &data[..100]).is_none());
        }

        #[test]
        fn parse_viz_virtual_universe_and_patch() {
            let data = [42u8; DMX_CHANNELS];
            let meta = meta_json(r#", "active_universes": [1], "virtual_universes": [60001]"#);
            let Some(Message::Frame { universe, frame, meta }) =
                parse(b"viz_universe:60001", &meta, &data)
            else {
                panic!("trame virtuelle attendue");
            };
            assert_eq!(universe, 60001);
            assert_eq!(frame[0], 42);
            assert_eq!(meta.virtual_universes, vec![60001]);

            let snap = br#"{
                "version": 1,
                "devices": [{
                    "id": 701,
                    "label": "Spot Unpatched",
                    "universe": 60001,
                    "address": 1,
                    "footprint": 1,
                    "virtual_patch": true,
                    "channels": [{"type": "intensity", "universe": 60001, "address": 1}]
                }]
            }"#;
            let patch = parse_patch(snap).expect("patch valide");
            assert_eq!(patch.fixtures.len(), 1);
            assert!(patch.fixtures[0].virtual_patch);
            assert_eq!(patch.fixtures[0].address.unwrap().universe, 60001);
        }

        #[test]
        fn patch_endpoint_is_next_port() {
            assert_eq!(
                derive_patch_endpoint("tcp://127.0.0.1:5555").as_deref(),
                Some("tcp://127.0.0.1:5556")
            );
            assert_eq!(derive_patch_endpoint("tcp://hote:65535"), None);
            assert_eq!(derive_patch_endpoint("pas-un-endpoint"), None);
        }

        #[test]
        fn parse_patch_snapshot() {
            let json = br#"{
                "version": 7,
                "devices": [
                    {"id": 101, "label": "Face jardin", "manufacturer": "Robe",
                     "model": "Robin 600", "mode": "Mode 1", "gdtf": "Robe@Robin600",
                     "universe": 2, "address": 17, "footprint": 24},
                    {"id": 5, "label": "", "manufacturer": "Generic", "model": "Dimmer",
                     "universe": 1, "address": 5}
                ]
            }"#;
            let patch = parse_patch(json).expect("patch");
            assert_eq!(patch.version, 7);
            assert_eq!(patch.fixtures.len(), 2);

            let f = &patch.fixtures[0];
            assert_eq!(f.channel, Some(101));
            assert_eq!(f.name, "Face jardin");
            assert_eq!(f.gdtf.as_deref(), Some("Robe@Robin600"));
            assert_eq!(f.address.map(|a| (a.universe, a.channel)), Some((2, 17)));
            assert_eq!(f.footprint, Some(24));

            let g = &patch.fixtures[1];
            assert_eq!(g.name, "Generic Dimmer");
            assert_eq!(g.gdtf, None);
            assert_eq!(g.mode, None);
            assert_eq!(g.footprint, None);
        }

        #[test]
        fn parse_patch_rejects_garbage() {
            assert!(parse_patch(b"{}").is_none());
            assert!(parse_patch(b"nope").is_none());
        }

        #[test]
        fn serialize_set_3d_command() {
            let cmd = VizCommand::Set3D {
                device_id: 12,
                part: None,
                position: Some([1.5, -2.0, 5.5]),
                focus_point: None,
                focus_point_uid: None,
                orientation: Some([45.0, 0.0, 0.0]),
                beam_angle: None,
                beam_ratio: Some(2.18),
                beam_rotation: Some(30.0),
                shutters: None,
                gel: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: None,
                commit: true,
            };
            let json = serde_json::to_string(&cmd).expect("serialize");
            assert!(json.contains("\"cmd\":\"set_3d\""));
            assert!(json.contains("\"device_id\":12"));
            assert!(json.contains("\"position\":[1.5,-2.0,5.5]"));
            assert!(json.contains("\"orientation\":[45.0,0.0,0.0]"));
            assert!(json.contains("\"beam_ratio\":2.18"));
            assert!(json.contains("\"beam_rotation\":30.0"));
            assert!(!json.contains("focus_point"));
            assert!(!json.contains("beam_angle"));
        }

        #[test]
        fn parse_plot_fixtures_catalog_and_serialize_plot_commands() {
            let snap = br##"{
                "version": 7,
                "devices": [],
                "plot_fixtures": [{
                    "uid": "abc123",
                    "label": "Face Jardin",
                    "manufacturer": "Generic",
                    "model": "PAR 64 CP62 (MFL)",
                    "fixture_type": "dimmer",
                    "position": [-2.0, -3.0, 5.0],
                    "focus_point": [0.0, 0.0, 0.0],
                    "orientation": [0.0, 0.0, 0.0],
                    "beam_angle": 11.0,
                    "beam_ratio": 2.18,
                    "beam_rotation": 15.0,
                    "gel": "L201",
                    "gel_color": "#88bbff"
                }],
                "catalog": [{
                    "manufacturer": "Generic",
                    "model": "PAR 64 CP62 (MFL)",
                    "mode": "8-bit",
                    "fixture_type": "dimmer",
                    "beam_angle": 11.0,
                    "beam_ratio": 2.18
                }]
            }"##;
            let patch = parse_patch(snap).expect("parse plot snapshot");
            assert_eq!(patch.fixtures.len(), 1);
            assert_eq!(patch.catalog.len(), 1);
            let f = &patch.fixtures[0];
            assert_eq!(f.id, "plot:abc123");
            assert_eq!(f.channel, None);
            assert_eq!(f.plot_uid(), Some("abc123"));
            assert!(f.is_par64());
            assert!((f.beam_ratio - 2.18).abs() < 1e-4);

            let add = serde_json::to_string(&VizCommand::PlotAdd {
                manufacturer: "Generic".into(),
                model: "PAR 64 CP62 (MFL)".into(),
                mode: Some("8-bit".into()),
                label: None,
                position: [1.0, 2.0, 5.0],
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: Some(11.0),
                beam_ratio: Some(2.18),
                beam_rotation: None,
                gel: None,
                layer: None,
                channel: Some(12),
            })
            .expect("serialize PlotAdd");
            assert!(add.contains("\"cmd\":\"plot_add\""));
            assert!(add.contains("\"channel\":12"));

            let assign = serde_json::to_string(&VizCommand::PlotAssignChannel {
                uid: "abc123".into(),
                channel: 12,
            })
            .expect("serialize PlotAssignChannel");
            assert!(assign.contains("\"cmd\":\"plot_assign_channel\""));
            assert!(assign.contains("\"channel\":12"));

            let batch = serde_json::to_string(&VizCommand::PlotAssignBatch {
                uids: vec!["u1".into(), "u2".into()],
                start: 10,
                step: 2,
                skip_occupied: true,
            })
            .expect("serialize PlotAssignBatch");
            assert!(batch.contains("\"cmd\":\"plot_assign_batch\""));
            assert!(batch.contains("\"start\":10"));
            assert!(batch.contains("\"step\":2"));

            let add_batch = serde_json::to_string(&VizCommand::PlotAddBatch {
                manufacturer: "Generic".into(),
                model: "PC 1kW".into(),
                mode: Some("8-bit".into()),
                positions: vec![[-3.0, 2.0, 5.5], [0.0, 2.0, 5.5], [3.0, 2.0, 5.5]],
                beam_angle: Some(25.0),
                beam_ratio: Some(1.0),
                gel: Some("L201".into()),
                layer: Some("face".into()),
            })
            .expect("serialize PlotAddBatch");
            assert!(add_batch.contains("\"cmd\":\"plot_add_batch\""));
            assert!(add_batch.contains("\"positions\""));
            assert!(add_batch.contains("\"gel\":\"L201\""));
            assert!(add_batch.contains("\"layer\":\"face\""));

            let upsert = serde_json::to_string(&VizCommand::LayerUpsert {
                layer: viz_core::PlanLayer {
                    id: "face".into(),
                    name: "Face".into(),
                    visibility: viz_core::LayerVisibility::Gray,
                    locked: false,
                    printable: true,
                    opacity: 0.8,
                    default_z: Some(7.0),
                    order: 45,
                    builtin: false,
                },
            })
            .expect("serialize LayerUpsert");
            assert!(upsert.contains("\"cmd\":\"layer_upsert\""));
            assert!(upsert.contains("\"visibility\":\"gray\""));

            let ul = serde_json::to_string(&VizCommand::UnderlayUpsert {
                underlay: viz_core::PlanUnderlay {
                    uid: "ul_1".into(),
                    name: "Floorplan".into(),
                    path: "/tmp/theatre.pdf".into(),
                    page: 2,
                    dpi: 200,
                    plane: viz_core::UnderlayPlane::Top,
                    elevation: 0.0,
                    origin: [1.5, -0.5],
                    scale_x: 0.008,
                    scale_y: 0.008,
                    rotation_deg: -1.5,
                    flip_x: false,
                    crop: None,
                    exclude_crops: Vec::new(),
                    invert: true,
                    grayscale: true,
                    hidden_dxf_layers: vec!["COTES".into()],
                    visible: true,
                    visible_in_3d: true,
                    opacity_3d: 0.55,
                },
            })
            .expect("serialize UnderlayUpsert");
            assert!(ul.contains("\"cmd\":\"underlay_upsert\""));
            assert!(ul.contains("\"page\":2"));
            assert!(ul.contains("\"COTES\""));

            let ul_del = serde_json::to_string(&VizCommand::UnderlayDelete {
                uid: "ul_1".into(),
            })
            .expect("serialize UnderlayDelete");
            assert!(ul_del.contains("\"cmd\":\"underlay_delete\""));
        }

        #[test]
        fn decode_scenery_bin_roundtrips_meshes() {
            let meta = br#"{"name":"DRAPERIE","layer":"mvr_draperie","color":[0.13,0.13,0.13]}"#;
            let mut buf = Vec::new();
            buf.extend_from_slice(b"OLCS");
            buf.extend_from_slice(&1u32.to_le_bytes());
            buf.extend_from_slice(&1u32.to_le_bytes());
            buf.extend_from_slice(&(meta.len() as u32).to_le_bytes());
            buf.extend_from_slice(meta);
            buf.extend_from_slice(&3u32.to_le_bytes());
            for v in [[0.0f32, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]] {
                for c in v {
                    buf.extend_from_slice(&c.to_le_bytes());
                }
            }
            buf.extend_from_slice(&3u32.to_le_bytes());
            for _ in 0..3 {
                for c in [0.0f32, 0.0, 1.0] {
                    buf.extend_from_slice(&c.to_le_bytes());
                }
            }
            buf.extend_from_slice(&3u32.to_le_bytes());
            for idx in [0u32, 1, 2] {
                buf.extend_from_slice(&idx.to_le_bytes());
            }

            let meshes = decode_scenery_bin(&buf).expect("valid OLCS payload");
            assert_eq!(meshes.len(), 1);
            assert_eq!(meshes[0].name, "DRAPERIE");
            assert_eq!(meshes[0].layer, "mvr_draperie");
            assert_eq!(meshes[0].effective_layer(), "mvr_draperie");
            assert_eq!(meshes[0].vertices.len(), 3);
            assert_eq!(meshes[0].normals.len(), 3);
            assert_eq!(meshes[0].indices, vec![0, 1, 2]);
            assert!(decode_scenery_bin(b"BAD!").is_none());
        }

        #[test]
        fn parse_draperies_and_serialize_drapery_commands() {
            let raw = r##"{
                "version": 9,
                "devices": [],
                "draperies": [{
                    "uid": "dr1",
                    "name": "Frise 1",
                    "kind": "border",
                    "x1": -6.0, "y1": 2.0, "x2": 6.0, "y2": 2.0,
                    "z_top": 7.5, "height": 1.5,
                    "pleated": true, "pleat_depth": 0.1,
                    "opening": 0.0, "color": "#141418", "opacity": 1.0
                }]
            }"##;
            let patch = parse_patch(raw.as_bytes()).expect("valid patch");
            assert_eq!(patch.draperies.len(), 1);
            assert_eq!(patch.draperies[0].uid, "dr1");
            assert_eq!(patch.draperies[0].kind, viz_core::DraperyKind::Border);
            assert_eq!(patch.draperies[0].effective_layer(), viz_core::LAYER_DRAPERY);

            let add = serde_json::to_string(&VizCommand::DraperyAdd {
                name: Some("Cyclo".into()),
                kind: Some(viz_core::DraperyKind::Cyc),
                x1: -7.0,
                y1: 5.0,
                x2: 7.0,
                y2: 5.0,
                z_top: Some(7.0),
                height: Some(7.0),
                pleated: Some(false),
                pleat_depth: None,
                opening: None,
                color: Some("#e8e8ec".into()),
                opacity: None,
                layer: None,
            })
            .expect("serialize DraperyAdd");
            assert!(add.contains("\"cmd\":\"drapery_add\""));
            assert!(add.contains("\"kind\":\"cyc\""));

            let del = serde_json::to_string(&VizCommand::DraperyDelete {
                uid: "dr1".into(),
            })
            .expect("serialize DraperyDelete");
            assert!(del.contains("\"cmd\":\"drapery_delete\""));
        }

        #[test]
        fn gdtf_fetch_distinguishes_timeout_from_unavailable_and_schedules_backoff() {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();

            rt.block_on(async {
                use ::zeromq::{RepSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

                const TEST_REP: &str = "tcp://127.0.0.1:55579";
                let mut rep = RepSocket::new();
                rep.bind(TEST_REP).await.expect("bind rep");
                tokio::spawn(async move {
                    // 1st request: stall 250 ms -> triggers 80 ms client timeout (TransientError)
                    if let Ok(_req) = rep.recv().await {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        let _ = rep.send(ZmqMessage::from(r#"{"ok":false}"#)).await;
                    }
                    // 2nd request: immediate {"ok":false} -> permanent Unavailable
                    if let Ok(_req) = rep.recv().await {
                        let _ = rep
                            .send(ZmqMessage::from(
                                r#"{"ok":false,"error":"No GDTF geometry"}"#,
                            ))
                            .await;
                    }
                });

                let res1 = fetch_gdtf_model(
                    TEST_REP,
                    "Robe@Slow",
                    FixtureModelQuality::Standard,
                    Duration::from_millis(80),
                )
                .await;
                assert!(matches!(res1, GdtfFetchResult::TransientError));

                // Wait for server to finish sending its late reply and move to 2nd recv
                tokio::time::sleep(Duration::from_millis(220)).await;

                let res2 = fetch_gdtf_model(
                    TEST_REP,
                    "Robe@Missing",
                    FixtureModelQuality::Standard,
                    Duration::from_millis(500),
                )
                .await;
                assert!(matches!(res2, GdtfFetchResult::Unavailable));
            });

            // Verify exponential backoff scheduling and max-retry cap
            let mut retries = HashMap::new();
            let q = FixtureModelQuality::Standard;
            for attempt in 1..=GDTF_MAX_RETRIES {
                let before = Instant::now();
                schedule_gdtf_retry(&mut retries, "Robe@Slow".into(), q, Duration::from_millis(10));
                let &(count, due) = retries.get(&("Robe@Slow".into(), q)).unwrap();
                assert_eq!(count, attempt);
                let expected_min = Duration::from_millis(10 * (1u64 << (attempt - 1)));
                assert!(due >= before + expected_min);
            }
            // One more failure beyond GDTF_MAX_RETRIES stops retrying without banning permanently
            schedule_gdtf_retry(&mut retries, "Robe@Slow".into(), q, Duration::from_millis(10));
            assert!(!retries.contains_key(&("Robe@Slow".into(), q)));

            // Reconnect clears unavailable models
            let state = SharedState::new();
            state.mark_fixture_model_unavailable("Robe@Missing".into(), q);
            assert!(state.has_or_failed_fixture_model("Robe@Missing", q));
            state.clear_unavailable_models();
            assert!(!state.has_or_failed_fixture_model("Robe@Missing", q));
        }

        #[test]
        fn send_viz_command_reports_explicit_error_on_timeout_and_malformed_reply() {
            let rt = tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
                .unwrap();

            rt.block_on(async {
                use ::zeromq::{RepSocket, Socket, SocketRecv, SocketSend, ZmqMessage};

                const TEST_CMD_REP: &str = "tcp://127.0.0.1:55581";
                let mut rep = RepSocket::new();
                rep.bind(TEST_CMD_REP).await.expect("bind rep");
                tokio::spawn(async move {
                    // 1st request: stall 250 ms -> triggers 60 ms timeout
                    if let Ok(_req) = rep.recv().await {
                        tokio::time::sleep(Duration::from_millis(250)).await;
                        let _ = rep.send(ZmqMessage::from(r#"{"ok":true}"#)).await;
                    }
                    // 2nd request: invalid JSON
                    if let Ok(_req) = rep.recv().await {
                        let _ = rep.send(ZmqMessage::from("not-json")).await;
                    }
                });

                let cmd = VizCommand::SetFocus {
                    device_id: 1,
                    part: None,
                    target: [0.0, 0.0, 0.0],
                    commit: true,
                };
                let err1 = send_viz_command(TEST_CMD_REP, &cmd, Duration::from_millis(60))
                    .await
                    .expect_err("timeout must return explicit Err");
                assert!(err1.contains("timed out"), "unexpected error: {err1}");

                tokio::time::sleep(Duration::from_millis(230)).await;

                let err2 = send_viz_command(TEST_CMD_REP, &cmd, Duration::from_millis(500))
                    .await
                    .expect_err("malformed JSON must return explicit Err");
                assert!(err2.contains("Invalid"), "unexpected error: {err2}");
            });
        }

        #[test]
        fn optimistic_edit_resists_stale_snapshot_and_clears_when_confirmed() {
            let state = SharedState::new();
            let mk_patch = |beam_angle: f32, blade0_insert: f32| -> Patch {
                let mut f: viz_core::Fixture = serde_json::from_str(
                    r#"{"id":"olc:1","name":"BT 1","model":"BT 250W","position":{"x":0,"y":0,"z":5},"orientation":{"yaw":0,"pitch":0,"roll":0}}"#,
                )
                .unwrap();
                f.beam_angle = beam_angle;
                f.shutters.blades[0][0] = blade0_insert;
                Patch {
                    fixtures: vec![f],
                    ..Default::default()
                }
            };

            state.set_patch(mk_patch(10.0, 0.0));

            // Optimistic zoom + shutter edit
            let mut sh = viz_core::Shutters::default();
            sh.blades[0][0] = 0.45;
            state.apply_fixture_edit_local(
                "olc:1",
                FixtureLocalEdit {
                    beam_angle: Some(22.0),
                    shutters: Some(sh),
                    ..Default::default()
                },
            );
            assert!((state.patch().fixtures[0].beam_angle - 22.0).abs() < 1e-4);
            assert!((state.patch().fixtures[0].shutters.blades[0][0] - 0.45).abs() < 1e-4);

            // Stale in-flight snapshot with old values must NOT snap back
            state.set_patch(mk_patch(14.0, 0.15));
            assert!((state.patch().fixtures[0].beam_angle - 22.0).abs() < 1e-4);
            assert!((state.patch().fixtures[0].shutters.blades[0][0] - 0.45).abs() < 1e-4);

            // Matching snapshot confirms the edit and clears the overlay
            state.set_patch(mk_patch(22.0, 0.45));
            assert!((state.patch().fixtures[0].beam_angle - 22.0).abs() < 1e-4);

            // Subsequent Undo snapshot is applied immediately (overlay was cleared on confirm)
            state.set_patch(mk_patch(10.0, 0.0));
            assert!((state.patch().fixtures[0].beam_angle - 10.0).abs() < 1e-4);
            assert!((state.patch().fixtures[0].shutters.blades[0][0] - 0.0).abs() < 1e-4);
        }

        #[test]
        fn parse_patch_decodes_multi_part_fixtures_and_set_3d_serializes_part() {
            let raw = br#"{
                "version": 1,
                "devices": [
                    {"id": 1, "label": "BT Left", "model": "BT 250W", "universe": 1, "address": 10, "footprint": 1, "position": [-1.0, 0.0, 5.0]},
                    {"id": 1, "part": 2, "label": "BT Right", "model": "BT 250W", "universe": 1, "address": 10, "footprint": 1, "position": [1.0, 0.0, 5.0]}
                ]
            }"#;
            let patch = zmq::parse_patch(raw).expect("valid multi-part patch");
            assert_eq!(patch.fixtures.len(), 2);
            assert_eq!(patch.fixtures[0].id, "olc:1");
            assert_eq!(patch.fixtures[0].channel, Some(1));
            assert_eq!(patch.fixtures[0].patch_part(), None);
            assert_eq!(patch.fixtures[1].id, "olc:1:p2");
            assert_eq!(patch.fixtures[1].channel, Some(1));
            assert_eq!(patch.fixtures[1].patch_part(), Some(2));

            let cmd = VizCommand::Set3D {
                device_id: 1,
                part: Some(2),
                position: Some([1.5, 0.0, 5.0]),
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: Some(18.0),
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: None,
                commit: true,
            };
            let v: serde_json::Value = serde_json::to_value(&cmd).unwrap();
            assert_eq!(v["device_id"], 1);
            assert_eq!(v["part"], 2);
        }

        #[test]
        fn decode_scene_assets_bin_and_scene_commands() {
            let mut raw = Vec::new();
            raw.extend_from_slice(b"OLCA");
            raw.extend_from_slice(&1u32.to_le_bytes()); // version 1
            raw.extend_from_slice(&1u32.to_le_bytes()); // 1 asset
            let meta_json = br#"{"asset_id":"box1","name":"Box Asset","default_color":[0.5,0.5,0.5]}"#;
            raw.extend_from_slice(&(meta_json.len() as u32).to_le_bytes());
            raw.extend_from_slice(meta_json);
            raw.extend_from_slice(&3u32.to_le_bytes()); // 3 vertices
            for f in [0.0f32, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 1.0, 0.0] {
                raw.extend_from_slice(&f.to_le_bytes());
            }
            raw.extend_from_slice(&3u32.to_le_bytes()); // 3 normals
            for f in [0.0f32, 0.0, 1.0, 0.0, 0.0, 1.0, 0.0, 0.0, 1.0] {
                raw.extend_from_slice(&f.to_le_bytes());
            }
            raw.extend_from_slice(&3u32.to_le_bytes()); // 3 indices
            for idx in [0u32, 1, 2] {
                raw.extend_from_slice(&idx.to_le_bytes());
            }

            let assets = zmq::decode_scene_assets_bin(&raw).expect("valid OLCA v1 payload");
            assert_eq!(assets.len(), 1);
            let asset = assets.get("box1").expect("box1 asset");
            assert_eq!(asset.name, "Box Asset");
            assert_eq!(asset.vertices.len(), 3);
            assert_eq!(asset.normals.len(), 3);
            assert_eq!(asset.indices, vec![0, 1, 2]);

            let c_cmd = VizCommand::CreateSceneObject {
                name: "Riser".to_string(),
                kind: "platform".to_string(),
                primitive: "box".to_string(),
                asset_id: String::new(),
                position: [0.0, 0.0, 0.0],
                rotation: [0.0, 0.0, 0.0],
                scale: [1.0, 1.0, 1.0],
                size: [2.0, 1.0, 0.5],
                color: [0.7, 0.7, 0.7],
                layer: String::new(),
                skirt: false,
                railings: String::new(),
                step_count: 0,
            };
            let cv: serde_json::Value = serde_json::to_value(&c_cmd).unwrap();
            assert_eq!(cv["cmd"], "create_scene_object");
            assert_eq!(cv["primitive"], "box");

            let u_cmd = VizCommand::UpdateSceneObject {
                uid: "u1".to_string(),
                name: None,
                kind: None,
                position: Some([1.0, 2.0, 0.0]),
                rotation: None,
                scale: None,
                size: None,
                color: None,
                material: None,
                layer: None,
                visible: None,
                locked: None,
                skirt: None,
                railings: None,
                step_count: None,
                commit: true,
            };
            let uv: serde_json::Value = serde_json::to_value(&u_cmd).unwrap();
            assert_eq!(uv["cmd"], "update_scene_object");
            assert_eq!(uv["uid"], "u1");
            assert_eq!(uv["commit"], true);

            let d_cmd = VizCommand::DeleteSceneObject {
                uid: "u1".to_string(),
            };
            let dv: serde_json::Value = serde_json::to_value(&d_cmd).unwrap();
            assert_eq!(dv["cmd"], "delete_scene_object");
            assert_eq!(dv["uid"], "u1");
        }

        #[test]
        fn placed_flag_deserializes_and_optimistic_edit_updates_it() {
            let json_bytes = br#"{
                "version": 1,
                "devices": [
                    {
                        "id": 1,
                        "label": "Unplaced",
                        "fixture_type": "dimmer",
                        "universe": 1,
                        "address": 1,
                        "footprint": 1,
                        "position": [0.0, 0.0, 4.0],
                        "placed": false
                    },
                    {
                        "id": 2,
                        "label": "Placed",
                        "fixture_type": "dimmer",
                        "universe": 1,
                        "address": 2,
                        "footprint": 1,
                        "position": [1.0, 2.0, 5.0],
                        "placed": true
                    }
                ]
            }"#;
            let patch = parse_patch(json_bytes).expect("parse_patch");
            assert_eq!(patch.fixtures.len(), 2);
            assert!(!patch.fixtures[0].placed);
            assert!(patch.fixtures[1].placed);

            let state = SharedState::new();
            state.set_patch(patch);
            state.apply_fixture_edit_local(
                "olc:1",
                FixtureLocalEdit {
                    position: Some([2.0, 3.0, 5.0]),
                    ..Default::default()
                },
            );
            let updated = state.patch();
            assert!(updated.fixtures[0].placed);
            assert_eq!(updated.fixtures[0].position.x, 2.0);
        }
    }
}
