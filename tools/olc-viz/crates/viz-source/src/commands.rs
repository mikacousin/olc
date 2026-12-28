//! Commands sent from the visualizer UI back to OLC over ZeroMQ.

use serde::Serialize;
use viz_core::FixtureModelQuality;

fn is_zero_u32(v: &u32) -> bool {
    *v == 0
}

/// Commands sent from the visualizer back to OLC (REQ/REP on `monitor_port + 1`).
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

