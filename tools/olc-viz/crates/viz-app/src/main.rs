mod dxf_loader;
mod osnap;
mod plan_view;
mod symbol_picker;
mod theme;
mod underlay;
mod viewcube;

use std::path::PathBuf;
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use eframe::egui;
use plan_view::{
    align_positions, all_3d_pipes, approx_scale_denominator, compute_multi_focus_targets,
    distribute_positions, mirror_x_transform, show_plan_2d, sort_for_numbering, AlignAxis,
    AutoNumberOrder, DistributeAxis, FocusMode, InsertMode, PipeInsertMode, PlanAction, PlanCamera,
    PlanInteractionState, PlanProjection, PlanSettings, PlanTool, SnapStep, UnderlayCalibMode,
};
use symbol_picker::{show_active_symbol_button, show_symbol_picker_contents, SymbolPickerState};
use underlay::{
    align_horizontal_from_two_points, calibrate_scale_from_two_points, initial_scale_for_stage,
    is_cad_vector_path, shift_origin_to_world_zero, wrap_deg_180, CalibrateAxis, UnderlayLoadInfo,
    UnderlayRuntime,
};
use viz_core::gels::{filter_gels as filter_gel_catalog, lookup_gel, GEL_MANUFACTURERS};
use viz_core::{
    focus_point_from_rigging_angles, FixtureModelQuality, FixtureShape, Paper, Shutters,
    TiltConvention, DMX_CHANNELS,
};
use viz_export::{
    render_plan_pdf, render_plan_pdf_pages, render_plan_svg, ExportOptions, ExportScale,
    GelCutListMode, TitleBlock,
};
use viz_render::camera::{ray_plane_z, OrbitCamera};
use viz_render::dmx_eval::evaluate_fixtures;
use viz_render::math::project_world_to_screen;
use viz_render::mesh::clip_polygon_half_plane;
use viz_render::{paint_callback, RenderScene};
use viz_source::{zmq, DmxSource, SharedState, VizCommand};

const COLUMNS: usize = 32;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Stage3D,
    Plan2D,
    DmxGrid,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Fixtures,
    Pipes,
    Drapery,
    FocusPoints,
    Layers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ToolSet {
    Lighting,
    Rigging,
    Stage,
}

impl ToolSet {
    const ALL: [Self; 3] = [Self::Lighting, Self::Rigging, Self::Stage];

    fn short_label(self) -> &'static str {
        match self {
            Self::Lighting => "Light",
            Self::Rigging => "Rig",
            Self::Stage => "Stage",
        }
    }

    fn tooltip(self) -> &'static str {
        match self {
            Self::Lighting => "Lighting Tool Set (Insert Fixture, Focus, Auto-Number)",
            Self::Rigging => "Rigging Tool Set (Lighting Pipes)",
            Self::Stage => "Stage / Soft Goods Tool Set (Drapery, Black Box)",
        }
    }

    fn for_tool(tool: PlanTool) -> Option<Self> {
        match tool {
            PlanTool::Insert | PlanTool::Focus | PlanTool::Number => Some(Self::Lighting),
            PlanTool::InsertPipe => Some(Self::Rigging),
            PlanTool::InsertDrapery => Some(Self::Stage),
            PlanTool::SelectMove | PlanTool::Ruler | PlanTool::Annotate => None,
        }
    }
}

/// Cycle the primary Tool Mode Bar group for the active Plan 2D tool (Vectorworks `U` shortcut).
fn cycle_primary_tool_mode(tool: PlanTool, state: &mut PlanInteractionState) -> bool {
    match tool {
        PlanTool::Insert => {
            state.insert_mode = match state.insert_mode {
                InsertMode::Single => InsertMode::Orient,
                InsertMode::Orient => InsertMode::Line,
                InsertMode::Line => InsertMode::Single,
            };
            state.insert_anchor = None;
            true
        }
        PlanTool::InsertPipe => {
            state.pipe_insert_mode = match state.pipe_insert_mode {
                PipeInsertMode::Fixed => PipeInsertMode::Span,
                PipeInsertMode::Span => PipeInsertMode::Fixed,
            };
            state.pipe_insert_anchor = None;
            true
        }
        PlanTool::InsertDrapery => {
            let next = match state.drapery_insert_kind {
                viz_core::DraperyKind::Leg => viz_core::DraperyKind::Border,
                viz_core::DraperyKind::Border => viz_core::DraperyKind::Curtain,
                viz_core::DraperyKind::Curtain => viz_core::DraperyKind::Cyc,
                viz_core::DraperyKind::Cyc => viz_core::DraperyKind::Scrim,
                viz_core::DraperyKind::Scrim => viz_core::DraperyKind::Leg,
            };
            state.apply_drapery_preset(next);
            true
        }
        PlanTool::Focus => {
            state.focus_mode = match state.focus_mode {
                FocusMode::Point => FocusMode::Parallel,
                FocusMode::Parallel => FocusMode::Spread,
                FocusMode::Spread => FocusMode::Point,
            };
            state.focus_spread_anchor = None;
            true
        }
        PlanTool::Annotate => {
            state.annotate_kind = state.annotate_kind.next();
            state.annotate_points.clear();
            true
        }
        PlanTool::SelectMove | PlanTool::Number | PlanTool::Ruler => false,
    }
}

/// Cycle the secondary Tool Mode Bar group / contextual action (Vectorworks `O` shortcut).
fn cycle_secondary_tool_mode(
    tool: PlanTool,
    state: &mut PlanInteractionState,
    symbol_picker_open: &mut bool,
) -> bool {
    match tool {
        PlanTool::Insert => {
            *symbol_picker_open = !*symbol_picker_open;
            true
        }
        PlanTool::InsertDrapery => {
            state.drapery_insert_mode = match state.drapery_insert_mode {
                PipeInsertMode::Fixed => PipeInsertMode::Span,
                PipeInsertMode::Span => PipeInsertMode::Fixed,
            };
            state.drapery_insert_anchor = None;
            true
        }
        PlanTool::Focus => {
            state.focus_height_z = if (state.focus_height_z - 1.6).abs() < 0.05 {
                0.0
            } else {
                1.6
            };
            true
        }
        PlanTool::Annotate => {
            if state.annotate_kind == viz_core::AnnotationKind::DimRadial {
                state.annotate_diameter = !state.annotate_diameter;
                true
            } else if state.annotate_kind.uses_offset() {
                state.annotate_offset = -state.annotate_offset;
                true
            } else {
                false
            }
        }
        PlanTool::SelectMove | PlanTool::InsertPipe | PlanTool::Number | PlanTool::Ruler => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavMode {
    Mouse,
    Touchpad,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ExportFormat {
    Pdf,
    Svg,
}

struct VizApp {
    source: SharedState,
    selected_universe: u16,
    endpoint: String,
    view_mode: ViewMode,
    nav_mode: NavMode,
    camera: OrbitCamera,
    camera_transition: Option<viewcube::CameraTransition>,
    plan_camera: PlanCamera,
    plan_settings: PlanSettings,
    plan_state: PlanInteractionState,
    plan_fit_requested: bool,
    export_dialog_open: bool,
    export_format: ExportFormat,
    export_all_views: bool,
    export_paper: Paper,
    export_scale: ExportScale,
    export_gel_cut_list: GelCutListMode,
    export_title_block: TitleBlock,
    export_last_dir: Option<PathBuf>,
    export_save_rx: Option<mpsc::Receiver<Result<Option<PathBuf>, String>>>,
    export_status: Option<(bool, String)>,
    gel_picker_open: bool,
    gel_picker_query: String,
    gel_picker_mfg: String,
    selected_fixtures: Vec<String>,
    insert_catalog_idx: usize,
    symbol_picker: SymbolPickerState,
    oip_synced_id: Option<String>,
    oip_label_buf: String,
    oip_gel_buf: String,
    oip_channel_buf: String,
    oip_shutter_blade: usize,
    batch_z: f32,
    batch_synced_key: Vec<String>,
    batch_gel_buf: String,
    batch_zoom: f32,
    batch_ratio: f32,
    batch_rot: f32,
    batch_tilt: f32,
    batch_yaw: f32,
    batch_shutters: Shutters,
    selected_pipe_uid: Option<String>,
    pipe_synced_uid: Option<String>,
    pipe_name_buf: String,
    pipe_move_fixtures: bool,
    selected_drapery_uid: Option<String>,
    drapery_synced_uid: Option<String>,
    drapery_name_buf: String,
    drapery_color_buf: String,
    selected_focus_point_uid: Option<String>,
    fp_synced_uid: Option<String>,
    fp_name_buf: String,
    fp_color_buf: String,
    selected_annotation_uid: Option<String>,
    ann_synced_uid: Option<String>,
    ann_text_buf: String,
    ann_color_buf: String,
    black_box_open: bool,
    black_box_pairs: usize,
    black_box_leg_w: f32,
    black_box_trim_z: f32,
    black_box_border_drop: f32,
    black_box_backdrop: bool,
    black_box_cyc: bool,
    show_nav_panel: bool,
    show_oip_panel: bool,
    active_tool_set: ToolSet,
    nav_tab: NavTab,
    nav_filter: String,
    selected_layer_id: String,
    layer_synced_id: Option<String>,
    layer_name_buf: String,
    new_layer_name_buf: String,
    underlay_rt: UnderlayRuntime,
    underlay_pick_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    underlay_auto_fit_pending: bool,
    underlay_calib_dialog: Option<([f32; 2], [f32; 2])>,
    underlay_calib_dist_m: f32,
    underlay_calib_axis: CalibrateAxis,
    dxf_layer_filter: String,
    show_labels: bool,
    show_scenery: bool,
    scenery_3d_cache: Option<(u64, Arc<Vec<viz_core::SceneryMesh>>)>,
    model_quality: FixtureModelQuality,
    shadow_quality: viz_render::ShadowQuality,
    local_stage_enabled: bool,
    focus_mode: bool,
    focus_height_z: f32,
    local_fog: f32,
    last_patch_version: u64,
    last_cmd_sent: Instant,
    start_time: Instant,
    focus_preview: Vec<(String, [f32; 3])>,
}

impl VizApp {
    fn new(source: SharedState, endpoint: String) -> Self {
        let now = Instant::now();
        Self {
            source,
            selected_universe: 1,
            endpoint,
            view_mode: ViewMode::Stage3D,
            nav_mode: NavMode::Mouse,
            camera: OrbitCamera::iso(),
            camera_transition: None,
            plan_camera: PlanCamera::default(),
            plan_settings: PlanSettings::default(),
            plan_state: PlanInteractionState::default(),
            plan_fit_requested: true,
            export_dialog_open: false,
            export_format: ExportFormat::Pdf,
            export_all_views: false,
            export_paper: Paper::A3,
            export_scale: ExportScale::Auto,
            export_gel_cut_list: GelCutListMode::Auto,
            export_title_block: TitleBlock::default(),
            export_last_dir: None,
            export_save_rx: None,
            export_status: None,
            gel_picker_open: false,
            gel_picker_query: String::new(),
            gel_picker_mfg: "All".to_string(),
            selected_fixtures: Vec::new(),
            insert_catalog_idx: 0,
            symbol_picker: SymbolPickerState::default(),
            oip_synced_id: None,
            oip_label_buf: String::new(),
            oip_gel_buf: String::new(),
            oip_channel_buf: String::new(),
            oip_shutter_blade: 0,
            batch_z: 5.0,
            batch_synced_key: Vec::new(),
            batch_gel_buf: String::new(),
            batch_zoom: 25.0,
            batch_ratio: 1.0,
            batch_rot: 0.0,
            batch_tilt: 45.0,
            batch_yaw: 0.0,
            batch_shutters: Shutters::default(),
            selected_pipe_uid: None,
            pipe_synced_uid: None,
            pipe_name_buf: String::new(),
            pipe_move_fixtures: true,
            selected_drapery_uid: None,
            drapery_synced_uid: None,
            drapery_name_buf: String::new(),
            drapery_color_buf: String::new(),
            selected_focus_point_uid: None,
            fp_synced_uid: None,
            fp_name_buf: String::new(),
            fp_color_buf: String::new(),
            selected_annotation_uid: None,
            ann_synced_uid: None,
            ann_text_buf: String::new(),
            ann_color_buf: String::new(),
            black_box_open: false,
            black_box_pairs: 3,
            black_box_leg_w: 2.0,
            black_box_trim_z: 7.0,
            black_box_border_drop: 1.5,
            black_box_backdrop: true,
            black_box_cyc: false,
            show_nav_panel: true,
            show_oip_panel: true,
            active_tool_set: ToolSet::Lighting,
            nav_tab: NavTab::Fixtures,
            nav_filter: String::new(),
            selected_layer_id: viz_core::LAYER_LIGHTING.to_string(),
            layer_synced_id: None,
            layer_name_buf: String::new(),
            new_layer_name_buf: String::new(),
            underlay_rt: UnderlayRuntime::default(),
            underlay_pick_rx: None,
            underlay_auto_fit_pending: false,
            underlay_calib_dialog: None,
            underlay_calib_dist_m: 10.0,
            underlay_calib_axis: CalibrateAxis::Uniform,
            dxf_layer_filter: String::new(),
            show_labels: true,
            show_scenery: true,
            scenery_3d_cache: None,
            model_quality: FixtureModelQuality::Standard,
            shadow_quality: viz_render::ShadowQuality::Low,
            local_stage_enabled: true,
            focus_mode: false,
            focus_height_z: 0.0,
            local_fog: 0.35,
            last_patch_version: 0,
            last_cmd_sent: now - Duration::from_secs(1),
            start_time: now,
            focus_preview: Vec::new(),
        }
    }

    fn sync_from_source(&mut self) {
        let universes = self.source.universes();
        if !universes.is_empty() && !universes.contains(&self.selected_universe) {
            self.selected_universe = universes[0];
        }
        if let Some(next_id) = self.source.take_pending_select_id() {
            self.selected_fixtures.clear();
            self.selected_fixtures.push(next_id);
            self.oip_synced_id = None;
        }
        let patch = self.source.patch();
        if patch.version != self.last_patch_version {
            self.last_patch_version = patch.version;
            self.local_fog = patch.stage.fog_density;
            self.local_stage_enabled = patch.stage.enabled;
            self.focus_preview.clear();
            self.selected_fixtures
                .retain(|sel| patch.fixtures.iter().any(|f| f.id == *sel));
        }
    }

    fn send_throttled(&mut self, cmd: VizCommand, force: bool) {
        if force || self.last_cmd_sent.elapsed() >= Duration::from_millis(50) {
            self.last_cmd_sent = Instant::now();
            self.source.send_command(cmd);
        }
    }

    fn header(&mut self, ui: &mut egui::Ui) {
        let status = self.source.status();
        let patch = self.source.patch();
        ui.horizontal(|ui| {
            let (color, label) = if status.connected {
                (theme::DARK.success, "connected")
            } else {
                (theme::DARK.danger, "disconnected")
            };
            ui.colored_label(color, label);
            ui.separator();
            ui.label(&self.endpoint);
            ui.separator();
            if status.hz > 0.0 {
                ui.label(format!("{:.0} Hz", status.hz));
                ui.separator();
            }
            ui.label(format!("{} frames", status.frames));
            ui.separator();
            ui.label(format!(
                "patch v{} · {} fixtures",
                patch.version,
                patch.fixtures.len()
            ));

            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if matches!(self.view_mode, ViewMode::Stage3D | ViewMode::Plan2D) {
                    ui.toggle_value(&mut self.show_oip_panel, "OIP")
                        .on_hover_text("Toggle Object Info Palette (right panel)");
                    ui.toggle_value(&mut self.show_nav_panel, "Nav")
                        .on_hover_text("Toggle Navigation panel (Fixtures & Pipes)");
                    ui.separator();
                }
                ui.selectable_value(&mut self.view_mode, ViewMode::DmxGrid, "DMX");
                ui.selectable_value(&mut self.view_mode, ViewMode::Plan2D, "Plan");
                ui.selectable_value(&mut self.view_mode, ViewMode::Stage3D, "3D");
            });
        });

        if self.view_mode == ViewMode::Stage3D {
            ui.horizontal(|ui| {
                ui.label("Camera:");
                if ui.button("Iso").clicked() {
                    self.camera_transition = None;
                    self.camera = OrbitCamera::iso();
                }
                if ui.button("Front").clicked() {
                    self.camera_transition = None;
                    self.camera = OrbitCamera::front();
                }
                if ui.button("Top").clicked() {
                    self.camera_transition = None;
                    self.camera = OrbitCamera::top();
                }
                if ui.button("Side").clicked() {
                    self.camera_transition = None;
                    self.camera = OrbitCamera::side();
                }
                ui.separator();
                ui.checkbox(&mut self.show_labels, "Labels #id");
                ui.checkbox(&mut self.show_scenery, "Scenery");
                ui.checkbox(&mut self.plan_settings.show_drapery, "Drapery");
                ui.separator();
                ui.label("Models:");
                let prev_q = self.model_quality;
                ui.selectable_value(
                    &mut self.model_quality,
                    FixtureModelQuality::Procedural,
                    "Proc",
                );
                ui.selectable_value(
                    &mut self.model_quality,
                    FixtureModelQuality::Standard,
                    "GDTF",
                );
                ui.selectable_value(
                    &mut self.model_quality,
                    FixtureModelQuality::High,
                    "High",
                );
                if self.model_quality != prev_q {
                    self.source.set_model_quality(self.model_quality);
                }
                ui.separator();
                ui.label("Shadows:");
                for sq in [
                    viz_render::ShadowQuality::Off,
                    viz_render::ShadowQuality::Low,
                    viz_render::ShadowQuality::High,
                ] {
                    let tip = match sq {
                        viz_render::ShadowQuality::Off => "Disable real-time shadows",
                        viz_render::ShadowQuality::Low => "256×256 shadow maps (fast)",
                        viz_render::ShadowQuality::High => "512×512 shadow maps (sharper)",
                    };
                    ui.selectable_value(&mut self.shadow_quality, sq, sq.label())
                        .on_hover_text(tip);
                }
                ui.separator();
                ui.selectable_value(&mut self.nav_mode, NavMode::Mouse, "Mouse")
                    .on_hover_text("Wheel: zoom · Drag: orbit · Right/Shift+Drag: pan");
                ui.selectable_value(&mut self.nav_mode, NavMode::Touchpad, "Pad")
                    .on_hover_text("2-finger: orbit · Shift+2-finger: pan · Pinch/Ctrl+2-finger: zoom");
                if ui.checkbox(&mut self.local_stage_enabled, "Stage").changed() {
                    self.send_throttled(
                        VizCommand::SetStage {
                            enabled: Some(self.local_stage_enabled),
                            width: None,
                            depth: None,
                            color: None,
                            grid_spacing: None,
                            fog_density: None,
                            commit: true,
                        },
                        true,
                    );
                }
                ui.separator();

                ui.label("Fog:");
                let fog_resp = ui.add(
                    egui::Slider::new(&mut self.local_fog, 0.0..=1.0)
                        .fixed_decimals(2)
                        .show_value(true),
                );
                if fog_resp.changed() {
                    self.send_throttled(
                        VizCommand::SetStage {
                            enabled: None,
                            width: None,
                            depth: None,
                            color: None,
                            grid_spacing: None,
                            fog_density: Some(self.local_fog),
                            commit: false,
                        },
                        false,
                    );
                }
                if fog_resp.drag_stopped() || (fog_resp.lost_focus() && fog_resp.changed()) {
                    self.send_throttled(
                        VizCommand::SetStage {
                            enabled: None,
                            width: None,
                            depth: None,
                            color: None,
                            grid_spacing: None,
                            fog_density: Some(self.local_fog),
                            commit: true,
                        },
                        true,
                    );
                }

                ui.separator();
                ui.toggle_value(&mut self.focus_mode, "Focus 3D")
                    .on_hover_text("Click/drag on stage to aim the selected fixture(s)");
                if self.focus_mode {
                    let cur_3d = match self.plan_state.focus_mode {
                        FocusMode::Parallel => FocusMode::Parallel,
                        _ => FocusMode::Point,
                    };
                    for mode in [FocusMode::Point, FocusMode::Parallel] {
                        let tip = match mode {
                            FocusMode::Point => "All selected fixtures converge on one point",
                            FocusMode::Parallel => {
                                "Selected fixtures stay parallel relative to their centroid"
                            }
                            FocusMode::Spread => "",
                        };
                        if ui
                            .selectable_label(cur_3d == mode, mode.label())
                            .on_hover_text(tip)
                            .clicked()
                        {
                            self.plan_state.focus_mode = mode;
                        }
                    }
                    ui.label("Z:");
                    ui.add(
                        egui::DragValue::new(&mut self.focus_height_z)
                            .speed(0.05)
                            .range(0.0..=4.0)
                            .suffix(" m"),
                    );
                    if ui.button("Floor").clicked() {
                        self.focus_height_z = 0.0;
                    }
                    if ui.button("Face").clicked() {
                        self.focus_height_z = 1.6;
                    }
                }
            });
        } else if self.view_mode == ViewMode::Plan2D {
            ui.horizontal_wrapped(|ui| {
                let prev_proj = self.plan_settings.projection;
                for proj in [
                    PlanProjection::Top,
                    PlanProjection::Front,
                    PlanProjection::Side,
                ] {
                    ui.selectable_value(
                        &mut self.plan_settings.projection,
                        proj,
                        proj.label(),
                    );
                }
                if self.plan_settings.projection != prev_proj {
                    self.plan_fit_requested = true;
                    self.plan_state.ruler = None;
                }
                if ui
                    .button("Fit")
                    .on_hover_text("Frame stage and all fixtures in view")
                    .clicked()
                {
                    self.plan_fit_requested = true;
                }
                ui.separator();
                ui.selectable_value(&mut self.plan_settings.paper_theme, true, "Paper")
                    .on_hover_text("Drafting sheet theme");
                ui.selectable_value(&mut self.plan_settings.paper_theme, false, "Dark")
                    .on_hover_text("Dark technical theme");
                ui.separator();
                ui.menu_button("Display ▾", |ui| {
                    ui.horizontal(|ui| {
                        ui.label("Symbols:");
                        ui.selectable_value(
                            &mut self.plan_settings.use_gdtf_symbols,
                            false,
                            "Schem",
                        )
                        .on_hover_text("Normalized schematic symbols");
                        ui.selectable_value(&mut self.plan_settings.use_gdtf_symbols, true, "GDTF")
                            .on_hover_text("Real-scale 2D footprints projected from GDTF 3D models");
                    });
                    ui.separator();
                    ui.strong("Labels");
                    ui.checkbox(&mut self.plan_settings.show_channel, "Channel (#id)");
                    ui.checkbox(&mut self.plan_settings.show_address, "DMX Address");
                    ui.checkbox(&mut self.plan_settings.show_gel, "Gel / Color");
                    ui.checkbox(&mut self.plan_settings.show_z_height, "Trim Height (Z)");
                    ui.checkbox(&mut self.plan_settings.show_angles, "Rigging Tilt Angle");
                    ui.separator();
                    ui.strong("Overlays");
                    ui.checkbox(&mut self.plan_settings.show_focus_lines, "Focus Vectors");
                    ui.checkbox(&mut self.plan_settings.show_pipes, "Lighting Pipes");
                    ui.checkbox(&mut self.plan_settings.show_drapery, "Drapery");
                    ui.checkbox(&mut self.plan_settings.show_live_fill, "Live DMX Fill");
                    ui.checkbox(&mut self.plan_settings.show_scenery, "Scenery Wireframe");
                    ui.checkbox(&mut self.plan_settings.show_summary, "Instrument Summary");
                    if ui.button("Gel Cut List…").clicked() {
                        self.plan_state.gel_cut_list_open = true;
                        ui.close();
                    }
                    ui.checkbox(&mut self.plan_settings.show_page_frame, "Page Boundary");
                });
                ui.separator();
                if ui
                    .button("Underlay…")
                    .on_hover_text("Import & calibrate PDF / DXF / DWG / PNG / JPG floorplan")
                    .clicked()
                {
                    self.show_nav_panel = true;
                    self.nav_tab = NavTab::Layers;
                    self.selected_layer_id = viz_core::LAYER_UNDERLAY.to_string();
                    self.layer_synced_id = None;
                }
                if ui
                    .button("Export…")
                    .on_hover_text("Export scaled PDF or SVG lighting plot with title block")
                    .clicked()
                {
                    self.export_dialog_open = true;
                    self.export_status = None;
                }
            });

            // Dedicated contextual sub-bar for Insert / InsertPipe / InsertDrapery / Number / Focus (never clipped)
            if matches!(
                self.plan_settings.tool,
                PlanTool::Insert
                    | PlanTool::InsertPipe
                    | PlanTool::InsertDrapery
                    | PlanTool::Number
                    | PlanTool::Focus
                    | PlanTool::Annotate
            ) {
                ui.horizontal(|ui| match self.plan_settings.tool {
                    PlanTool::Insert => {
                        ui.label("Symbol:");
                        if !patch.catalog.is_empty() && self.insert_catalog_idx >= patch.catalog.len()
                        {
                            self.insert_catalog_idx = 0;
                        }
                        let active_entry = patch.catalog.get(self.insert_catalog_idx);
                        let fixture_models = self.source.fixture_models();
                        if show_active_symbol_button(
                            ui,
                            active_entry,
                            self.symbol_picker.open,
                            &mut self.plan_state.footprint_cache,
                            &fixture_models,
                            self.model_quality,
                            self.plan_settings.use_gdtf_symbols,
                        )
                        .clicked()
                        {
                            self.symbol_picker.open = !self.symbol_picker.open;
                            ui.ctx().request_repaint();
                        }
                        ui.separator();
                        ui.label("Mode:");
                        for mode in [InsertMode::Single, InsertMode::Orient, InsertMode::Line] {
                            let tip = match mode {
                                InsertMode::Single => "1 click places a single fixture",
                                InsertMode::Orient => {
                                    "2 clicks: 1st fixes position, 2nd aims orientation / focus"
                                }
                                InsertMode::Line => {
                                    "2 clicks: distributes N fixtures evenly along a line / pipe"
                                }
                            };
                            if ui
                                .selectable_label(self.plan_state.insert_mode == mode, mode.label())
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.plan_state.insert_mode = mode;
                                self.plan_state.insert_anchor = None;
                            }
                        }
                        if self.plan_state.insert_mode == InsertMode::Line {
                            ui.label("Qty:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.insert_line_count)
                                    .speed(0.2)
                                    .range(2..=32),
                            );
                        }
                        ui.separator();
                        ui.label("Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.insert_height_z)
                                .speed(0.1)
                                .range(0.0..=15.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                    }
                    PlanTool::InsertPipe => {
                        ui.label("Pipe Mode:");
                        for mode in [PipeInsertMode::Fixed, PipeInsertMode::Span] {
                            let tip = match mode {
                                PipeInsertMode::Fixed => {
                                    "1 click places a horizontal pipe of fixed length centered on cursor"
                                }
                                PipeInsertMode::Span => {
                                    "2 clicks: 1st fixes one end, 2nd fixes the opposite end"
                                }
                            };
                            if ui
                                .selectable_label(
                                    self.plan_state.pipe_insert_mode == mode,
                                    mode.label(),
                                )
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.plan_state.pipe_insert_mode = mode;
                                self.plan_state.pipe_insert_anchor = None;
                            }
                        }
                        if self.plan_state.pipe_insert_mode == PipeInsertMode::Fixed {
                            ui.separator();
                            ui.label("Length:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.pipe_insert_length)
                                    .speed(0.25)
                                    .range(1.0..=40.0)
                                    .fixed_decimals(1)
                                    .suffix(" m"),
                            );
                            ui.label("Angle:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.pipe_insert_angle_deg)
                                    .speed(1.0)
                                    .range(-180.0..=180.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                            if ui
                                .selectable_label(
                                    self.plan_state.pipe_insert_angle_deg.abs() < 0.5,
                                    "0°",
                                )
                                .on_hover_text("Cour-Jardin (X)")
                                .clicked()
                            {
                                self.plan_state.pipe_insert_angle_deg = 0.0;
                            }
                            if ui
                                .selectable_label(
                                    (self.plan_state.pipe_insert_angle_deg.abs() - 90.0).abs()
                                        < 0.5,
                                    "90°",
                                )
                                .on_hover_text("Face-Lointain (Y)")
                                .clicked()
                            {
                                self.plan_state.pipe_insert_angle_deg = 90.0;
                            }
                        }
                        ui.separator();
                        ui.label("Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.insert_height_z)
                                .speed(0.1)
                                .range(0.0..=25.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                    }
                    PlanTool::InsertDrapery => {
                        ui.label("Type:");
                        for kind in [
                            viz_core::DraperyKind::Leg,
                            viz_core::DraperyKind::Border,
                            viz_core::DraperyKind::Curtain,
                            viz_core::DraperyKind::Cyc,
                            viz_core::DraperyKind::Scrim,
                        ] {
                            if ui
                                .selectable_label(
                                    self.plan_state.drapery_insert_kind == kind,
                                    kind.label(),
                                )
                                .clicked()
                            {
                                self.plan_state.apply_drapery_preset(kind);
                            }
                        }
                        ui.separator();
                        for mode in [PipeInsertMode::Fixed, PipeInsertMode::Span] {
                            if ui
                                .selectable_label(
                                    self.plan_state.drapery_insert_mode == mode,
                                    mode.label(),
                                )
                                .clicked()
                            {
                                self.plan_state.drapery_insert_mode = mode;
                                self.plan_state.drapery_insert_anchor = None;
                            }
                        }
                        if self.plan_state.drapery_insert_mode == PipeInsertMode::Fixed {
                            ui.label("L:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.drapery_insert_length)
                                    .speed(0.25)
                                    .range(0.5..=40.0)
                                    .fixed_decimals(1)
                                    .suffix(" m"),
                            );
                            ui.label("Ang:");
                            ui.add(
                                egui::DragValue::new(
                                    &mut self.plan_state.drapery_insert_angle_deg,
                                )
                                .speed(1.0)
                                .range(-180.0..=180.0)
                                .fixed_decimals(0)
                                .suffix("°"),
                            );
                        }
                        ui.separator();
                        ui.label("Trim Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.drapery_insert_z_top)
                                .speed(0.1)
                                .range(0.5..=25.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.label("Drop:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.drapery_insert_height)
                                .speed(0.1)
                                .range(0.2..=25.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.checkbox(&mut self.plan_state.drapery_insert_pleated, "Pleated");
                        if self.plan_state.drapery_insert_kind == viz_core::DraperyKind::Leg {
                            ui.checkbox(
                                &mut self.plan_state.drapery_insert_mirror_pair,
                                "Mirror Pair",
                            )
                            .on_hover_text("Place symmetric SL & SR leg pair around X = 0");
                        }
                        ui.separator();
                        if ui
                            .button("Black Box…")
                            .on_hover_text("Generate a complete legs + borders + backdrop/cyc masking kit")
                            .clicked()
                        {
                            self.black_box_open = true;
                        }
                    }
                    PlanTool::Number => {
                        ui.label("Next Ch:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.number_next)
                                .speed(1)
                                .range(1..=9999),
                        );
                        ui.label("Step:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.number_step)
                                .speed(1)
                                .range(1..=100),
                        );
                        ui.checkbox(&mut self.plan_state.number_skip_occupied, "Skip used");
                    }
                    PlanTool::Focus => {
                        ui.label("Mode:");
                        for mode in [FocusMode::Point, FocusMode::Parallel, FocusMode::Spread] {
                            let tip = match mode {
                                FocusMode::Point => {
                                    "Click/drag: all selected fixtures converge on one point"
                                }
                                FocusMode::Parallel => {
                                    "Click/drag: selected fixtures stay parallel (ideal for a pipe)"
                                }
                                FocusMode::Spread => {
                                    "2 clicks (start -> end): spread focus points evenly along a line"
                                }
                            };
                            if ui
                                .selectable_label(self.plan_state.focus_mode == mode, mode.label())
                                .on_hover_text(tip)
                                .clicked()
                            {
                                self.plan_state.focus_mode = mode;
                                self.plan_state.focus_spread_anchor = None;
                            }
                        }
                        ui.separator();
                        ui.label("Focus Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.plan_state.focus_height_z)
                                .speed(0.05)
                                .range(0.0..=6.0)
                                .suffix(" m"),
                        );
                        if ui.button("Floor").clicked() {
                            self.plan_state.focus_height_z = 0.0;
                        }
                        if ui.button("Face").clicked() {
                            self.plan_state.focus_height_z = 1.6;
                        }
                        ui.separator();
                        if ui
                            .selectable_label(
                                self.plan_state.focus_create_mode,
                                "+ New Focus Point",
                            )
                            .on_hover_text(
                                "Click on the 2D plan to place a named Focus Point at Focus Z",
                            )
                            .clicked()
                        {
                            self.plan_state.focus_create_mode = !self.plan_state.focus_create_mode;
                            self.plan_state.focus_spread_anchor = None;
                        }
                        if !self.selected_fixtures.is_empty() {
                            ui.separator();
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} sel",
                                    self.selected_fixtures.len()
                                ))
                                .small()
                                .weak(),
                            );
                        }
                    }
                    PlanTool::Annotate => {
                        use viz_core::AnnotationKind;
                        for (idx, kind) in AnnotationKind::ALL.into_iter().enumerate() {
                            if idx == 7 || idx == 10 {
                                ui.separator();
                            }
                            if ui
                                .selectable_label(
                                    self.plan_state.annotate_kind == kind,
                                    kind.short_label(),
                                )
                                .on_hover_text(format!("{} (U: cycle)", kind.full_label()))
                                .clicked()
                            {
                                self.plan_state.annotate_kind = kind;
                                self.plan_state.annotate_points.clear();
                            }
                        }
                        ui.separator();
                        let k = self.plan_state.annotate_kind;
                        if k.uses_offset() {
                            ui.label("Offset:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.annotate_offset)
                                    .speed(0.05)
                                    .range(-10.0..=10.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if ui
                                .small_button("Flip")
                                .on_hover_text("Flip dimension offset side (O)")
                                .clicked()
                            {
                                self.plan_state.annotate_offset = -self.plan_state.annotate_offset;
                            }
                        } else if k == AnnotationKind::DimRadial {
                            ui.checkbox(&mut self.plan_state.annotate_diameter, "Ø Diameter")
                                .on_hover_text("Toggle Radius (R) vs Diameter (Ø) (O)");
                        } else if k == AnnotationKind::DimElevation
                            && self.plan_settings.projection == PlanProjection::Top
                        {
                            ui.label("Z:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.annotate_elevation_z)
                                    .speed(0.1)
                                    .range(-10.0..=30.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                        }
                        if matches!(
                            k,
                            AnnotationKind::CenterLine
                                | AnnotationKind::PlasterLine
                                | AnnotationKind::RefMarker
                                | AnnotationKind::Callout
                                | AnnotationKind::Note
                        ) {
                            ui.label("Text:");
                            let hint = match k {
                                AnnotationKind::CenterLine => "CL",
                                AnnotationKind::PlasterLine => "PL",
                                AnnotationKind::RefMarker => "A-A",
                                _ => "Note…",
                            };
                            ui.add(
                                egui::TextEdit::singleline(&mut self.plan_state.annotate_text)
                                    .hint_text(hint)
                                    .desired_width(110.0),
                            );
                        }
                    }
                    _ => {}
                });
            }
        } else {
            ui.horizontal(|ui| {
                ui.label("Universes:");
                let universes = self.source.universes();
                if universes.is_empty() {
                    ui.label("none");
                }
                for u in universes {
                    ui.selectable_value(&mut self.selected_universe, u, u.to_string());
                }
            });
        }
    }

    fn clear_object_selection(&mut self) {
        self.selected_pipe_uid = None;
        self.pipe_synced_uid = None;
        self.selected_drapery_uid = None;
        self.drapery_synced_uid = None;
        self.selected_focus_point_uid = None;
        self.fp_synced_uid = None;
        self.selected_annotation_uid = None;
        self.ann_synced_uid = None;
    }

    fn send_fixture_focus_link(
        &mut self,
        f: &viz_core::Fixture,
        focus_point_uid: String,
        focus_pos: Option<[f32; 3]>,
    ) {
        self.source
            .apply_fixture_focus_link_local(&f.id, &focus_point_uid, focus_pos);
        if let Some(ch) = f.channel {
            self.source.send_command(VizCommand::Set3D {
                device_id: ch,
                position: None,
                focus_point: focus_pos,
                focus_point_uid: Some(focus_point_uid),
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: None,
                layer: None,
                commit: true,
            });
        } else if let Some(uid) = f.plot_uid() {
            self.source.send_command(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position: None,
                focus_point: focus_pos,
                focus_point_uid: Some(focus_point_uid),
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                label: None,
                gel: None,
                manufacturer: None,
                model: None,
                mode: None,
                layer: None,
                commit: true,
            });
        }
    }

    fn batch_throttle_ok(&mut self, commit: bool) -> bool {
        let now = Instant::now();
        if !commit && now.duration_since(self.last_cmd_sent) < Duration::from_millis(33) {
            return false;
        }
        self.last_cmd_sent = now;
        true
    }

    #[allow(clippy::too_many_arguments)]
    fn send_fixture_update_raw(
        &self,
        f: &viz_core::Fixture,
        position: Option<[f32; 3]>,
        focus_point: Option<[f32; 3]>,
        orientation: Option<[f32; 3]>,
        beam_angle: Option<f32>,
        beam_ratio: Option<f32>,
        beam_rotation: Option<f32>,
        shutters: Option<Shutters>,
        commit: bool,
    ) {
        if let Some(ch) = f.channel {
            self.source.send_command(VizCommand::Set3D {
                device_id: ch,
                position,
                focus_point,
                focus_point_uid: None,
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
                shutters,
                gel: None,
                layer: None,
                commit,
            });
        } else if let Some(uid) = f.plot_uid() {
            self.source.send_command(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position,
                focus_point,
                focus_point_uid: None,
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
                shutters,
                label: None,
                gel: None,
                manufacturer: None,
                model: None,
                mode: None,
                layer: None,
                commit,
            });
        }
    }

    fn send_z_batch(&mut self, fixtures: &[viz_core::Fixture], z: f32, commit: bool) {
        if fixtures.is_empty() || !self.batch_throttle_ok(commit) {
            return;
        }
        for f in fixtures {
            let pos = [f.position.x, f.position.y, z];
            self.send_fixture_update_raw(
                f,
                Some(pos),
                None,
                None,
                None,
                None,
                None,
                None,
                commit,
            );
        }
    }

    fn send_focus_batch(
        &mut self,
        patch: &viz_core::Patch,
        updates: &[(String, [f32; 3])],
        commit: bool,
    ) {
        if updates.is_empty() {
            return;
        }
        let now = Instant::now();
        if !commit && now.duration_since(self.last_cmd_sent) < Duration::from_millis(33) {
            return;
        }
        self.last_cmd_sent = now;
        for (fixture_id, target) in updates {
            if let Some(f) = patch.fixtures.iter().find(|f| &f.id == fixture_id) {
                if let Some(ch) = f.channel {
                    self.source.send_command(VizCommand::SetFocus {
                        device_id: ch,
                        target: *target,
                        commit,
                    });
                } else if let Some(uid) = f.plot_uid() {
                    self.source.send_command(VizCommand::PlotUpdate {
                        uid: uid.to_string(),
                        position: None,
                        focus_point: Some(*target),
                        focus_point_uid: None,
                        orientation: None,
                        beam_angle: None,
                        beam_ratio: None,
                        beam_rotation: None,
                        shutters: None,
                        label: None,
                        gel: None,
                        manufacturer: None,
                        model: None,
                        mode: None,
                        layer: None,
                        commit,
                    });
                }
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn send_fixture_transform(
        &mut self,
        f: &viz_core::Fixture,
        position: Option<[f32; 3]>,
        focus_point: Option<[f32; 3]>,
        orientation: Option<[f32; 3]>,
        beam_angle: Option<f32>,
        beam_ratio: Option<f32>,
        beam_rotation: Option<f32>,
        commit: bool,
    ) {
        if let Some(ch) = f.channel {
            if let (None, Some(target), None, None, None, None) = (
                position,
                focus_point,
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
            ) {
                self.send_throttled(
                    VizCommand::SetFocus {
                        device_id: ch,
                        target,
                        commit,
                    },
                    commit,
                );
            } else {
                self.send_throttled(
                    VizCommand::Set3D {
                        device_id: ch,
                        position,
                        focus_point,
                        focus_point_uid: None,
                        orientation,
                        beam_angle,
                        beam_ratio,
                        beam_rotation,
                        shutters: None,
                        gel: None,
                        layer: None,
                        commit,
                    },
                    commit,
                );
            }
        } else if let Some(uid) = f.plot_uid() {
            self.send_throttled(
                VizCommand::PlotUpdate {
                    uid: uid.to_string(),
                    position,
                    focus_point,
                    focus_point_uid: None,
                    orientation,
                    beam_angle,
                    beam_ratio,
                    beam_rotation,
                    shutters: None,
                    label: None,
                    gel: None,
                    manufacturer: None,
                    model: None,
                    mode: None,
                    layer: None,
                    commit,
                },
                commit,
            );
        }
    }

    fn send_fixture_shutters(
        &mut self,
        f: &viz_core::Fixture,
        shutters: Shutters,
        commit: bool,
    ) {
        if let Some(ch) = f.channel {
            self.send_throttled(
                VizCommand::Set3D {
                    device_id: ch,
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: Some(shutters),
                    gel: None,
                    layer: None,
                    commit,
                },
                commit,
            );
        } else if let Some(uid) = f.plot_uid() {
            self.send_throttled(
                VizCommand::PlotUpdate {
                    uid: uid.to_string(),
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: Some(shutters),
                    label: None,
                    gel: None,
                    manufacturer: None,
                    model: None,
                    mode: None,
                    layer: None,
                    commit,
                },
                commit,
            );
        }
    }

    fn send_fixture_gel(&mut self, f: &viz_core::Fixture, gel: String) {
        if let Some(ch) = f.channel {
            self.source.send_command(VizCommand::Set3D {
                device_id: ch,
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: Some(gel),
                layer: None,
                commit: true,
            });
        } else if let Some(uid) = f.plot_uid() {
            self.source.send_command(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                label: None,
                gel: Some(gel),
                manufacturer: None,
                model: None,
                mode: None,
                layer: None,
                commit: true,
            });
        }
    }

    fn send_fixture_layer(&self, f: &viz_core::Fixture, layer: String) {
        self.source.apply_fixture_layer_local(&f.id, &layer);
        if let Some(ch) = f.channel {
            self.source.send_command(VizCommand::Set3D {
                device_id: ch,
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: None,
                layer: Some(layer),
                commit: true,
            });
        } else if let Some(uid) = f.plot_uid() {
            self.source.send_command(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                label: None,
                gel: None,
                manufacturer: None,
                model: None,
                mode: None,
                layer: Some(layer),
                commit: true,
            });
        }
    }

    fn upsert_layer(&self, layer: viz_core::PlanLayer) {
        self.source.apply_layer_local(layer.clone());
        self.source.send_command(VizCommand::LayerUpsert { layer });
    }

    fn delete_layer(&mut self, id: &str) {
        self.source.apply_layer_delete_local(id);
        self.source
            .send_command(VizCommand::LayerDelete { id: id.to_string() });
        if self.plan_settings.active_layer == id {
            self.plan_settings.active_layer = viz_core::LAYER_LIGHTING.to_string();
        }
        if self.selected_layer_id == id {
            self.selected_layer_id = viz_core::LAYER_LIGHTING.to_string();
            self.layer_synced_id = None;
        }
    }

    fn set_underlay(&self, underlay: Option<viz_core::PlanUnderlay>) {
        self.source.apply_underlay_local(underlay.clone());
        self.source.send_command(VizCommand::UnderlaySet { underlay });
    }

    fn open_underlay_file_picker(&mut self) {
        if self.underlay_pick_rx.is_some() {
            return;
        }
        let initial_dir = self.export_last_dir.clone();
        let (tx, rx) = mpsc::channel();
        self.underlay_pick_rx = Some(rx);
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Import Floorplan Underlay (PDF / DXF / DWG / PNG / JPG)")
                .add_filter("Floorplans", &["pdf", "dxf", "dwg", "png", "jpg", "jpeg"]);
            if let Some(dir) = initial_dir {
                dialog = dialog.set_directory(dir);
            }
            let _ = tx.send(dialog.pick_file());
        });
    }

    fn active_layer_for_new_fixture(&self) -> Option<String> {
        let id = self.plan_settings.active_layer.as_str();
        if matches!(
            id,
            "" | viz_core::LAYER_LIGHTING
                | viz_core::LAYER_UNDERLAY
                | viz_core::LAYER_STAGE
                | viz_core::LAYER_SCENERY
                | viz_core::LAYER_RIGGING
                | viz_core::LAYER_ANNOTATIONS
        ) {
            None
        } else {
            Some(id.to_string())
        }
    }

    fn duplicate_fixture_as_plot(&mut self, f: &viz_core::Fixture) {
        let mfr = if f.model.is_empty() {
            "Generic".to_string()
        } else {
            self.source
                .patch()
                .catalog
                .iter()
                .find(|c| c.model == f.model)
                .map(|c| c.manufacturer.clone())
                .unwrap_or_else(|| "Generic".to_string())
        };
        let model = if f.model.is_empty() {
            "Dimmer".to_string()
        } else {
            f.model.clone()
        };
        self.source.send_command(VizCommand::PlotAdd {
            manufacturer: mfr,
            model,
            mode: f.mode.clone(),
            label: Some(f.name.clone()),
            position: [f.position.x + 0.5, f.position.y, f.position.z],
            focus_point: Some([f.focus_point.x + 0.5, f.focus_point.y, f.focus_point.z]),
            focus_point_uid: None,
            orientation: Some([f.orientation.yaw, f.orientation.pitch, f.orientation.roll]),
            beam_angle: Some(f.beam_angle),
            beam_ratio: Some(f.beam_ratio),
            beam_rotation: Some(f.beam_rotation),
            gel: (!f.gel.is_empty()).then(|| f.gel.clone()),
            layer: (!f.layer.is_empty()).then(|| f.layer.clone()),
        });
    }

    fn mirror_fixture_x_as_plot(&mut self, f: &viz_core::Fixture) {
        let mfr = if f.model.is_empty() {
            "Generic".to_string()
        } else {
            self.source
                .patch()
                .catalog
                .iter()
                .find(|c| c.model == f.model)
                .map(|c| c.manufacturer.clone())
                .unwrap_or_else(|| "Generic".to_string())
        };
        let model = if f.model.is_empty() {
            "Dimmer".to_string()
        } else {
            f.model.clone()
        };
        let (m_pos, m_focus, m_ori, m_rot) = mirror_x_transform(
            [f.position.x, f.position.y, f.position.z],
            [f.focus_point.x, f.focus_point.y, f.focus_point.z],
            [f.orientation.yaw, f.orientation.pitch, f.orientation.roll],
            f.beam_rotation,
        );
        self.source.send_command(VizCommand::PlotAdd {
            manufacturer: mfr,
            model,
            mode: f.mode.clone(),
            label: Some(f.name.clone()),
            position: m_pos,
            focus_point: Some(m_focus),
            focus_point_uid: None,
            orientation: Some(m_ori),
            beam_angle: Some(f.beam_angle),
            beam_ratio: Some(f.beam_ratio),
            beam_rotation: Some(m_rot),
            gel: (!f.gel.is_empty()).then(|| f.gel.clone()),
            layer: (!f.layer.is_empty()).then(|| f.layer.clone()),
        });
    }

    fn navigation_sidebar(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();
        ui.horizontal(|ui| {
            ui.strong("Navigation");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Hide Navigation panel")
                    .clicked()
                {
                    self.show_nav_panel = false;
                }
                if self.nav_tab == NavTab::Fixtures {
                    if !self.selected_fixtures.is_empty()
                        && ui
                            .small_button("None")
                            .on_hover_text("Clear selection (Esc)")
                            .clicked()
                    {
                        self.selected_fixtures.clear();
                        self.oip_synced_id = None;
                    }
                    if !patch.fixtures.is_empty()
                        && ui
                            .small_button("All")
                            .on_hover_text("Select all interactive fixtures (Ctrl+A)")
                            .clicked()
                    {
                        self.selected_fixtures = patch
                            .fixtures
                            .iter()
                            .filter(|f| {
                                patch
                                    .resolve_layer(
                                        f.effective_layer(),
                                        &self.plan_settings.active_layer,
                                        self.plan_settings.layer_options,
                                    )
                                    .interactive
                            })
                            .map(|f| f.id.clone())
                            .collect();
                        self.selected_pipe_uid = None;
                        self.oip_synced_id = None;
                    }
                }
            });
        });

        let layers = patch.effective_layers();
        let auto_pipes: Vec<plan_view::DetectedPipe> =
            self.plan_state.uncovered_auto_pipes_cached(&patch).to_vec();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.0;
            ui.selectable_value(
                &mut self.nav_tab,
                NavTab::Fixtures,
                format!("Fix ({})", patch.fixtures.len()),
            );
            ui.selectable_value(
                &mut self.nav_tab,
                NavTab::Pipes,
                format!("Pipes ({})", patch.pipes.len() + auto_pipes.len()),
            );
            ui.selectable_value(
                &mut self.nav_tab,
                NavTab::Drapery,
                format!("Drapes ({})", patch.draperies.len()),
            );
            ui.selectable_value(
                &mut self.nav_tab,
                NavTab::FocusPoints,
                format!("Focus ({})", patch.focus_points.len()),
            );
            ui.selectable_value(
                &mut self.nav_tab,
                NavTab::Layers,
                format!("Layers ({})", layers.len()),
            );
        });
        ui.separator();

        match self.nav_tab {
            NavTab::Fixtures => {
                ui.horizontal(|ui| {
                    let w = (ui.available_width() - 24.0).max(80.0);
                    ui.add(
                        egui::TextEdit::singleline(&mut self.nav_filter)
                            .hint_text("Filter fixtures…")
                            .desired_width(w),
                    );
                    if !self.nav_filter.is_empty() && ui.small_button("×").clicked() {
                        self.nav_filter.clear();
                    }
                });
                ui.add_space(2.0);
                if self.focus_mode && self.selected_fixtures.is_empty() {
                    ui.colored_label(
                        egui::Color32::from_rgb(245, 190, 80),
                        "Select a fixture to use Focus 3D",
                    );
                    ui.separator();
                }
                let q = self.nav_filter.trim().to_ascii_lowercase();
                let (shift_held, cmd_held) =
                    ui.input(|i| (i.modifiers.shift, i.modifiers.command));
                egui::ScrollArea::vertical()
                    .id_salt("nav_fixtures_scroll")
                    .show(ui, |ui| {
                        if patch.fixtures.is_empty() {
                            ui.label("No fixtures");
                        }
                        for (row_idx, f) in patch.fixtures.iter().enumerate() {
                            let text = match f.channel {
                                Some(ch) => format!("#{ch} {}", f.name),
                                None => format!("[Plan] {}", f.name),
                            };
                            if !q.is_empty() && !text.to_ascii_lowercase().contains(&q) {
                                continue;
                            }
                            let selected = self.selected_fixtures.iter().any(|id| id == &f.id);
                            if ui.selectable_label(selected, text).clicked() {
                                self.selected_pipe_uid = None;
                                if shift_held {
                                    let anchor_idx = self
                                        .selected_fixtures
                                        .last()
                                        .and_then(|last_id| {
                                            patch.fixtures.iter().position(|x| &x.id == last_id)
                                        })
                                        .unwrap_or(row_idx);
                                    let (lo, hi) = if anchor_idx <= row_idx {
                                        (anchor_idx, row_idx)
                                    } else {
                                        (row_idx, anchor_idx)
                                    };
                                    for item in &patch.fixtures[lo..=hi] {
                                        if !self.selected_fixtures.contains(&item.id) {
                                            self.selected_fixtures.push(item.id.clone());
                                        }
                                    }
                                } else if cmd_held {
                                    if let Some(pos) =
                                        self.selected_fixtures.iter().position(|id| id == &f.id)
                                    {
                                        self.selected_fixtures.remove(pos);
                                    } else {
                                        self.selected_fixtures.push(f.id.clone());
                                    }
                                } else if selected && self.selected_fixtures.len() == 1 {
                                    self.selected_fixtures.clear();
                                } else {
                                    self.selected_fixtures.clear();
                                    self.selected_fixtures.push(f.id.clone());
                                }
                                self.oip_synced_id = None;
                            }
                        }
                    });
            }
            NavTab::Pipes => {
                ui.horizontal(|ui| {
                    if ui
                        .small_button("+ Add Pipe")
                        .on_hover_text("Activate interactive pipe placement tool (P)")
                        .clicked()
                    {
                        self.view_mode = ViewMode::Plan2D;
                        self.activate_insert_pipe_tool();
                    }
                    if !auto_pipes.is_empty()
                        && ui
                            .small_button("Convert all")
                            .on_hover_text(
                                "Convert all auto-detected pipes into editable explicit pipes",
                            )
                            .clicked()
                    {
                        let base = patch.pipes.len();
                        for (idx, dp) in auto_pipes.iter().enumerate() {
                            self.source.send_command(VizCommand::PipeAdd {
                                name: Some(format!("LX {}", base + idx + 1)),
                                x_min: dp.x_min,
                                x_max: dp.x_max,
                                y: dp.y,
                                z: dp.z,
                                y2: None,
                                z2: None,
                                layer: Some(viz_core::LAYER_RIGGING.to_string()),
                            });
                        }
                    }
                });
                ui.add_space(2.0);
                egui::ScrollArea::vertical()
                    .id_salt("nav_pipes_scroll")
                    .show(ui, |ui| {
                        if patch.pipes.is_empty() && auto_pipes.is_empty() {
                            ui.weak("No pipes");
                        }
                        for p in &patch.pipes {
                            let is_sel = self.selected_pipe_uid.as_deref() == Some(p.uid.as_str());
                            let lbl = format!("{}  (Y={:.1}m, Z={:.2}m)", p.name, p.y, p.z);
                            if ui.selectable_label(is_sel, lbl).clicked() {
                                self.selected_fixtures.clear();
                                self.selected_pipe_uid = Some(p.uid.clone());
                                self.pipe_synced_uid = None;
                                self.oip_synced_id = None;
                            }
                        }
                        if !auto_pipes.is_empty() {
                            if !patch.pipes.is_empty() {
                                ui.separator();
                            }
                            ui.weak(format!("Auto-detected ({})", auto_pipes.len()));
                            for (idx, dp) in auto_pipes.iter().enumerate() {
                                ui.horizontal(|ui| {
                                    let lbl = format!(
                                        "Auto #{}  (Y={:.1}m, Z={:.2}m · {} fix)",
                                        idx + 1,
                                        dp.y,
                                        dp.z,
                                        dp.count
                                    );
                                    if ui
                                        .selectable_label(false, lbl)
                                        .on_hover_text("Click to select fixtures on this auto pipe")
                                        .clicked()
                                    {
                                        self.selected_pipe_uid = None;
                                        self.selected_fixtures =
                                            plan_view::fixtures_on_detected_pipe(&patch, dp);
                                        self.oip_synced_id = None;
                                    }
                                    if ui
                                        .small_button("Convert")
                                        .on_hover_text(
                                            "Convert to an editable explicit pipe saved in the show",
                                        )
                                        .clicked()
                                    {
                                        self.source.send_command(VizCommand::PipeAdd {
                                            name: Some(format!(
                                                "LX {}",
                                                patch.pipes.len() + idx + 1
                                            )),
                                            x_min: dp.x_min,
                                            x_max: dp.x_max,
                                            y: dp.y,
                                            z: dp.z,
                                            y2: None,
                                            z2: None,
                                            layer: Some(viz_core::LAYER_RIGGING.to_string()),
                                        });
                                    }
                                });
                            }
                        }
                    });
            }
            NavTab::Drapery => {
                ui.horizontal(|ui| {
                    if ui
                        .small_button("+ Add Drapery")
                        .on_hover_text("Activate interactive drapery placement tool (D)")
                        .clicked()
                    {
                        self.view_mode = ViewMode::Plan2D;
                        self.activate_insert_drapery_tool();
                    }
                    if ui
                        .small_button("Black Box…")
                        .on_hover_text("Generate symmetric legs, borders & backdrop/cyc kit")
                        .clicked()
                    {
                        self.black_box_open = true;
                    }
                });
                ui.add_space(2.0);
                let mut sorted_drapes: Vec<&viz_core::Drapery> = patch.draperies.iter().collect();
                sorted_drapes.sort_by(|a, b| {
                    let rank = |k: viz_core::DraperyKind| match k {
                        viz_core::DraperyKind::Leg => 0u8,
                        viz_core::DraperyKind::Border => 1,
                        viz_core::DraperyKind::Curtain => 2,
                        viz_core::DraperyKind::Cyc => 3,
                        viz_core::DraperyKind::Scrim => 4,
                    };
                    rank(a.kind)
                        .cmp(&rank(b.kind))
                        .then_with(|| a.name.to_ascii_lowercase().cmp(&b.name.to_ascii_lowercase()))
                });
                let mut delete_uid: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt("nav_drapery_scroll")
                    .show(ui, |ui| {
                        if sorted_drapes.is_empty() {
                            ui.weak("No drapery");
                        }
                        for d in sorted_drapes {
                            let is_sel =
                                self.selected_drapery_uid.as_deref() == Some(d.uid.as_str());
                            ui.horizontal(|ui| {
                                let rgb = viz_render::math::parse_hex_color(&d.color);
                                let swatch = egui::Color32::from_rgb(
                                    (rgb[0] * 255.0) as u8,
                                    (rgb[1] * 255.0) as u8,
                                    (rgb[2] * 255.0) as u8,
                                );
                                let (sr, _) = ui.allocate_exact_size(
                                    egui::vec2(10.0, 10.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().rect(
                                    sr,
                                    2.0,
                                    swatch,
                                    egui::Stroke::new(0.8, ui.visuals().weak_text_color()),
                                    egui::StrokeKind::Inside,
                                );
                                let display = if d.name.trim().is_empty() {
                                    d.kind.label().to_string()
                                } else {
                                    d.name.clone()
                                };
                                let lbl = format!(
                                    "{}  ({:.1}×{:.1}m · Z={:.1}m)",
                                    display,
                                    d.length(),
                                    d.height,
                                    d.z_top
                                );
                                let avail = (ui.available_width() - 22.0).max(80.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(avail, 18.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .selectable_label(is_sel, lbl)
                                            .on_hover_text(format!(
                                                "{} · Layer: {}",
                                                d.kind.label(),
                                                d.effective_layer()
                                            ))
                                            .clicked()
                                        {
                                            self.selected_fixtures.clear();
                                            self.selected_pipe_uid = None;
                                            self.selected_drapery_uid = Some(d.uid.clone());
                                            self.drapery_synced_uid = None;
                                            self.oip_synced_id = None;
                                        }
                                    },
                                );
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Delete drapery")
                                    .clicked()
                                {
                                    delete_uid = Some(d.uid.clone());
                                }
                            });
                        }
                    });
                if let Some(uid) = delete_uid {
                    self.source.apply_drapery_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::DraperyDelete { uid: uid.clone() });
                    if self.selected_drapery_uid.as_deref() == Some(uid.as_str()) {
                        self.selected_drapery_uid = None;
                        self.drapery_synced_uid = None;
                    }
                }
            }
            NavTab::FocusPoints => {
                ui.horizontal(|ui| {
                    if ui
                        .small_button("+ Add Focus Point")
                        .on_hover_text("Activate Focus tool in + New Focus Point placement mode")
                        .clicked()
                    {
                        self.view_mode = ViewMode::Plan2D;
                        self.select_plan_tool(PlanTool::Focus);
                        self.plan_state.focus_create_mode = true;
                    }
                });
                ui.add_space(2.0);
                let mut sorted_fps: Vec<&viz_core::FocusPoint> =
                    patch.focus_points.iter().collect();
                sorted_fps.sort_by(|a, b| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                });
                let mut delete_uid: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt("nav_focus_points_scroll")
                    .show(ui, |ui| {
                        if sorted_fps.is_empty() {
                            ui.weak("No named focus points");
                        }
                        for fp in sorted_fps {
                            let is_sel =
                                self.selected_focus_point_uid.as_deref() == Some(fp.uid.as_str());
                            let linked_cnt = patch
                                .fixtures
                                .iter()
                                .filter(|f| f.focus_point_uid == fp.uid)
                                .count();
                            ui.horizontal(|ui| {
                                let rgb = viz_render::math::parse_hex_color(&fp.color);
                                let swatch = egui::Color32::from_rgb(
                                    (rgb[0] * 255.0) as u8,
                                    (rgb[1] * 255.0) as u8,
                                    (rgb[2] * 255.0) as u8,
                                );
                                let (sr, _) = ui.allocate_exact_size(
                                    egui::vec2(10.0, 10.0),
                                    egui::Sense::hover(),
                                );
                                ui.painter().circle_filled(sr.center(), 4.5, swatch);
                                let lbl = format!(
                                    "{}  (Z={:.1}m · {} fix)",
                                    fp.name, fp.z, linked_cnt
                                );
                                let avail = (ui.available_width() - 22.0).max(80.0);
                                ui.allocate_ui_with_layout(
                                    egui::vec2(avail, 18.0),
                                    egui::Layout::left_to_right(egui::Align::Center),
                                    |ui| {
                                        if ui
                                            .selectable_label(is_sel, lbl)
                                            .on_hover_text(format!(
                                                "({:.2}, {:.2}, {:.2}) m · Layer: {}",
                                                fp.x,
                                                fp.y,
                                                fp.z,
                                                fp.effective_layer()
                                            ))
                                            .clicked()
                                        {
                                            self.selected_fixtures.clear();
                                            self.selected_pipe_uid = None;
                                            self.selected_drapery_uid = None;
                                            self.selected_focus_point_uid = Some(fp.uid.clone());
                                            self.fp_synced_uid = None;
                                            self.oip_synced_id = None;
                                        }
                                    },
                                );
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Delete focus point (detaches linked fixtures)")
                                    .clicked()
                                {
                                    delete_uid = Some(fp.uid.clone());
                                }
                            });
                        }
                    });
                if let Some(uid) = delete_uid {
                    self.source.apply_focus_point_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::FocusPointDelete { uid: uid.clone() });
                    if self.selected_focus_point_uid.as_deref() == Some(uid.as_str()) {
                        self.selected_focus_point_uid = None;
                        self.fp_synced_uid = None;
                    }
                }
            }
            NavTab::Layers => {
                ui.horizontal(|ui| {
                    ui.label("Options:");
                    egui::ComboBox::from_id_salt("nav_layer_options")
                        .selected_text(self.plan_settings.layer_options.label())
                        .width(128.0)
                        .show_ui(ui, |ui| {
                            for opt in [
                                viz_core::LayerOptions::ActiveOnly,
                                viz_core::LayerOptions::GraySnapOthers,
                                viz_core::LayerOptions::ShowSnapOthers,
                                viz_core::LayerOptions::ShowSnapModifyOthers,
                            ] {
                                ui.selectable_value(
                                    &mut self.plan_settings.layer_options,
                                    opt,
                                    opt.label(),
                                );
                            }
                        });
                });
                ui.add_space(3.0);

                // Display layers top-to-bottom (highest stacking order first)
                let mut rev_layers = layers.clone();
                rev_layers.reverse();
                let mut layer_to_upsert: Option<viz_core::PlanLayer> = None;
                let mut swap_orders: Option<(viz_core::PlanLayer, viz_core::PlanLayer)> = None;

                egui::ScrollArea::vertical()
                    .id_salt("nav_layers_scroll")
                    .max_height((ui.available_height() - 155.0).max(110.0))
                    .show(ui, |ui| {
                        for l in &rev_layers {
                            let is_active = self.plan_settings.active_layer == l.id;
                            let is_selected = self.selected_layer_id == l.id;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 3.0;
                                // Active layer indicator
                                let act_lbl = if is_active { "✓" } else { "·" };
                                if ui
                                    .selectable_label(is_active, act_lbl)
                                    .on_hover_text("Set as Active Layer")
                                    .clicked()
                                {
                                    self.plan_settings.active_layer = l.id.clone();
                                    if let Some(dz) = l.default_z {
                                        self.plan_state.insert_height_z = dz;
                                    }
                                }
                                // 3-state visibility cycle: V / G / H
                                let vis_col = match l.visibility {
                                    viz_core::LayerVisibility::Visible => {
                                        egui::Color32::from_rgb(100, 210, 130)
                                    }
                                    viz_core::LayerVisibility::Gray => {
                                        egui::Color32::from_rgb(235, 185, 80)
                                    }
                                    viz_core::LayerVisibility::Hidden => {
                                        egui::Color32::from_rgb(150, 85, 85)
                                    }
                                };
                                if ui
                                    .small_button(
                                        egui::RichText::new(l.visibility.short_label())
                                            .monospace()
                                            .color(vis_col),
                                    )
                                    .on_hover_text(
                                        "Cycle visibility: Visible (V) → Gray (G) → Hidden (H)",
                                    )
                                    .clicked()
                                {
                                    let mut updated = l.clone();
                                    updated.visibility = updated.visibility.cycle();
                                    layer_to_upsert = Some(updated);
                                }
                                // Lock toggle
                                let lock_col = if l.locked {
                                    egui::Color32::from_rgb(235, 130, 80)
                                } else {
                                    egui::Color32::from_gray(115)
                                };
                                if ui
                                    .small_button(
                                        egui::RichText::new("L").monospace().color(lock_col),
                                    )
                                    .on_hover_text("Lock / Unlock layer")
                                    .clicked()
                                {
                                    let mut updated = l.clone();
                                    updated.locked = !updated.locked;
                                    layer_to_upsert = Some(updated);
                                }
                                // Print toggle
                                let print_col = if l.printable {
                                    egui::Color32::from_rgb(120, 185, 235)
                                } else {
                                    egui::Color32::from_gray(100)
                                };
                                if ui
                                    .small_button(
                                        egui::RichText::new("P").monospace().color(print_col),
                                    )
                                    .on_hover_text("Include / Exclude in PDF/SVG Export")
                                    .clicked()
                                {
                                    let mut updated = l.clone();
                                    updated.printable = !updated.printable;
                                    layer_to_upsert = Some(updated);
                                }
                                if ui.selectable_label(is_selected, &l.name).clicked() {
                                    self.selected_layer_id = l.id.clone();
                                    self.layer_synced_id = None;
                                }
                            });
                        }
                    });

                // Selected layer properties editor
                if let Some(sel_idx) = layers.iter().position(|l| l.id == self.selected_layer_id) {
                    let sel = layers[sel_idx].clone();
                    if self.layer_synced_id.as_deref() != Some(sel.id.as_str()) {
                        self.layer_synced_id = Some(sel.id.clone());
                        self.layer_name_buf = sel.name.clone();
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        ui.strong(&sel.name);
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if !sel.builtin
                                && ui
                                    .small_button("Del")
                                    .on_hover_text("Delete user layer (reassigns objects)")
                                    .clicked()
                            {
                                self.delete_layer(&sel.id);
                            }
                            if sel_idx > 0
                                && ui
                                    .small_button("↓")
                                    .on_hover_text("Send layer lower in stacking order")
                                    .clicked()
                            {
                                let mut a = sel.clone();
                                let mut b = layers[sel_idx - 1].clone();
                                if a.order == b.order {
                                    a.order -= 1;
                                } else {
                                    std::mem::swap(&mut a.order, &mut b.order);
                                }
                                swap_orders = Some((a, b));
                            }
                            if sel_idx + 1 < layers.len()
                                && ui
                                    .small_button("↑")
                                    .on_hover_text("Bring layer higher in stacking order")
                                    .clicked()
                            {
                                let mut a = sel.clone();
                                let mut b = layers[sel_idx + 1].clone();
                                if a.order == b.order {
                                    a.order += 1;
                                } else {
                                    std::mem::swap(&mut a.order, &mut b.order);
                                }
                                swap_orders = Some((a, b));
                            }
                        });
                    });
                    if !sel.builtin {
                        ui.horizontal(|ui| {
                            ui.label("Name:");
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut self.layer_name_buf)
                                    .desired_width(120.0),
                            );
                            if (r.lost_focus()
                                || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                                && !self.layer_name_buf.trim().is_empty()
                                && self.layer_name_buf.trim() != sel.name
                            {
                                let mut updated = sel.clone();
                                updated.name = self.layer_name_buf.trim().to_string();
                                layer_to_upsert = Some(updated);
                            }
                        });
                    }
                    let mut op_pct = (sel.opacity * 100.0).round();
                    ui.horizontal(|ui| {
                        ui.label("Opacity:");
                        let r = ui.add(
                            egui::Slider::new(&mut op_pct, 10.0..=100.0)
                                .fixed_decimals(0)
                                .suffix("%"),
                        );
                        if r.changed() {
                            let mut updated = sel.clone();
                            updated.opacity = (op_pct / 100.0).clamp(0.1, 1.0);
                            layer_to_upsert = Some(updated);
                        }
                    });
                    let mut has_z = sel.default_z.is_some();
                    let mut dz = sel.default_z.unwrap_or(self.plan_state.insert_height_z);
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut has_z, "Default Z:").changed() {
                            let mut updated = sel.clone();
                            updated.default_z = has_z.then_some(dz);
                            layer_to_upsert = Some(updated);
                        }
                        if has_z {
                            let r = ui.add(
                                egui::DragValue::new(&mut dz)
                                    .speed(0.1)
                                    .range(0.0..=15.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if r.changed() {
                                let mut updated = sel.clone();
                                updated.default_z = Some(dz);
                                if self.plan_settings.active_layer == sel.id {
                                    self.plan_state.insert_height_z = dz;
                                }
                                layer_to_upsert = Some(updated);
                            }
                        }
                    });

                    // Dedicated Underlay controls when the Underlay layer is selected
                    if sel.id == viz_core::LAYER_UNDERLAY {
                        ui.separator();
                        ui.strong("Floorplan Underlay");
                        ui.horizontal(|ui| {
                            if ui
                                .button("Import Plan…")
                                .on_hover_text("Load a theatre floorplan (PDF, DXF, DWG, PNG or JPEG)")
                                .clicked()
                            {
                                self.open_underlay_file_picker();
                            }
                            if patch.underlay.is_some()
                                && ui
                                    .small_button("Clear")
                                    .on_hover_text("Remove background underlay")
                                    .clicked()
                            {
                                self.plan_state.underlay_calib = None;
                                self.underlay_calib_dialog = None;
                                self.underlay_rt.clear();
                                self.set_underlay(None);
                            }
                        });
                        if self.underlay_rt.is_loading() {
                            ui.label(egui::RichText::new("Loading floorplan…").small().weak());
                        }
                        if let Some(err) = &self.underlay_rt.last_error {
                            ui.colored_label(egui::Color32::from_rgb(230, 95, 95), err);
                        }
                        if let Some(mut ul) = patch.underlay.clone() {
                            let fname = std::path::Path::new(&ul.path)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(&ul.path);
                            ui.label(egui::RichText::new(fname).small().weak());
                            let mut ul_changed = false;

                            // PDF page & DPI selectors
                            if ul.path.to_ascii_lowercase().ends_with(".pdf") {
                                ui.horizontal(|ui| {
                                    let max_p = self.underlay_rt.page_count.max(1);
                                    if max_p > 1 {
                                        ui.label("Page:");
                                        if ui
                                            .add(
                                                egui::DragValue::new(&mut ul.page)
                                                    .speed(0.1)
                                                    .range(1..=max_p),
                                            )
                                            .changed()
                                        {
                                            ul_changed = true;
                                        }
                                        ui.weak(format!("/ {max_p}"));
                                    }
                                    ui.label("DPI:");
                                    for d in [150u32, 200, 300] {
                                        if ui.selectable_label(ul.dpi == d, format!("{d}")).clicked()
                                            && ul.dpi != d
                                        {
                                            ul.dpi = d;
                                            ul_changed = true;
                                        }
                                    }
                                });
                            }

                            // Interactive calibration buttons
                            ui.horizontal(|ui| {
                                let cal_active = matches!(
                                    self.plan_state.underlay_calib,
                                    Some(UnderlayCalibMode::CalibrateScale { .. })
                                );
                                if ui
                                    .selectable_label(cal_active, "Calibrate 2 pts")
                                    .on_hover_text(
                                        "Click 2 points of a known dimension to set exact scale",
                                    )
                                    .clicked()
                                {
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.plan_state.underlay_calib = (!cal_active).then_some(
                                        UnderlayCalibMode::CalibrateScale { p1: None },
                                    );
                                }
                                let ah_active = matches!(
                                    self.plan_state.underlay_calib,
                                    Some(UnderlayCalibMode::AlignHorizontal { .. })
                                );
                                if ui
                                    .selectable_label(ah_active, "Align Horiz")
                                    .on_hover_text(
                                        "Click 2 points along stage edge/pipe to level a skewed scan",
                                    )
                                    .clicked()
                                {
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.plan_state.underlay_calib = (!ah_active).then_some(
                                        UnderlayCalibMode::AlignHorizontal { p1: None },
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                let orig_active = matches!(
                                    self.plan_state.underlay_calib,
                                    Some(UnderlayCalibMode::SetOrigin)
                                );
                                if ui
                                    .selectable_label(orig_active, "Origin (0,0)")
                                    .on_hover_text("Click stage center point to align with (0, 0)")
                                    .clicked()
                                {
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.plan_state.underlay_calib =
                                        (!orig_active).then_some(UnderlayCalibMode::SetOrigin);
                                }
                                let move_active = matches!(
                                    self.plan_state.underlay_calib,
                                    Some(UnderlayCalibMode::Move { .. })
                                );
                                if ui
                                    .selectable_label(move_active, "Move")
                                    .on_hover_text(
                                        "Drag underlay with mouse · OSnap grab · snaps to X=0, Y=0, stage edges & grid",
                                    )
                                    .clicked()
                                {
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.plan_state.underlay_calib = (!move_active).then_some(
                                        UnderlayCalibMode::Move {
                                            grab_world: None,
                                            start_origin: [0.0, 0.0],
                                            snap_x: None,
                                            snap_y: None,
                                        },
                                    );
                                }
                                if ui.small_button("-90°").clicked() {
                                    ul.rotation_deg = wrap_deg_180(ul.rotation_deg - 90.0);
                                    ul_changed = true;
                                }
                                if ui.small_button("+90°").clicked() {
                                    ul.rotation_deg = wrap_deg_180(ul.rotation_deg + 90.0);
                                    ul_changed = true;
                                }
                            });

                            // Fine transform & visual filters
                            ui.horizontal(|ui| {
                                ui.label("X:");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut ul.origin[0])
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix("m"),
                                    )
                                    .changed()
                                {
                                    ul_changed = true;
                                }
                                ui.label("Y:");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut ul.origin[1])
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix("m"),
                                    )
                                    .changed()
                                {
                                    ul_changed = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Rot:");
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut ul.rotation_deg)
                                            .speed(0.2)
                                            .range(-180.0..=180.0)
                                            .fixed_decimals(1)
                                            .suffix("°"),
                                    )
                                    .changed()
                                {
                                    ul_changed = true;
                                }
                                if ui.checkbox(&mut ul.invert, "Invert").changed() {
                                    ul_changed = true;
                                }
                                if ui.checkbox(&mut ul.grayscale, "Gray").changed() {
                                    ul_changed = true;
                                }
                            });

                            // Collapsible DXF/DWG sub-layers panel (toggle individual CAD layers)
                            if let Some(dxf) = self.underlay_rt.dxf_plan().cloned() {
                                ui.add_space(3.0);
                                // 1-click CAD unit presets + live world span readout
                                ui.horizontal(|ui| {
                                    ui.label(egui::RichText::new("Units:").small().weak());
                                    for (lbl, factor) in [
                                        ("mm", 0.001f32),
                                        ("cm", 0.01),
                                        ("m", 1.0),
                                        ("in", 0.0254),
                                        ("ft", 0.3048),
                                    ] {
                                        let active = (ul.scale_x - factor).abs() / factor < 0.02
                                            && (ul.scale_y - factor).abs() / factor < 0.02;
                                        if ui
                                            .selectable_label(active, egui::RichText::new(lbl).small())
                                            .on_hover_text(format!(
                                                "Set underlay scale to 1 CAD unit = 1 {lbl} ({factor} m)"
                                            ))
                                            .clicked()
                                        {
                                            ul.scale_x = factor;
                                            ul.scale_y = factor;
                                            ul_changed = true;
                                        }
                                    }
                                });
                                let span_m_x = dxf.span_native[0] * ul.scale_x;
                                let span_m_y = dxf.span_native[1] * ul.scale_y;
                                ui.label(
                                    egui::RichText::new(format!(
                                        "Span: {span_m_x:.1} × {span_m_y:.1} m  (file: {})",
                                        dxf.units_label
                                    ))
                                    .monospace()
                                    .small()
                                    .weak(),
                                );
                                ui.add_space(2.0);
                                let vis_cnt = dxf
                                    .layers
                                    .iter()
                                    .filter(|g| !ul.hidden_dxf_layers.contains(&g.name))
                                    .count();
                                egui::CollapsingHeader::new(format!(
                                    "DXF Layers ({vis_cnt}/{}) · {} seg · {}",
                                    dxf.layers.len(),
                                    dxf.total_segments,
                                    dxf.units_label
                                ))
                                .id_salt("underlay_dxf_layers_hdr")
                                .default_open(true)
                                .show(ui, |ui| {
                                    if !dxf.skipped_entities.is_empty() {
                                        let skipped_total: usize =
                                            dxf.skipped_entities.iter().map(|(_, c)| *c).sum();
                                        let tip = dxf
                                            .skipped_entities
                                            .iter()
                                            .map(|(k, c)| format!("{k}: {c}"))
                                            .collect::<Vec<_>>()
                                            .join("\n");
                                        ui.colored_label(
                                            theme::DARK.warning,
                                            format!("⚠ {skipped_total} skipped entities"),
                                        )
                                        .on_hover_text(format!(
                                            "Non-segment CAD entities ignored:\n{tip}"
                                        ));
                                    }
                                    ui.horizontal(|ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut self.dxf_layer_filter)
                                                .hint_text("Filter…")
                                                .desired_width(82.0),
                                        );
                                        if ui.small_button("All").clicked() {
                                            ul.hidden_dxf_layers.clear();
                                            ul_changed = true;
                                        }
                                        if ui.small_button("None").clicked() {
                                            ul.hidden_dxf_layers =
                                                dxf.layers.iter().map(|g| g.name.clone()).collect();
                                            ul_changed = true;
                                        }
                                        if ui
                                            .small_button("CAD")
                                            .on_hover_text(
                                                "Restore original DWG/DXF layer visibility (off/frozen)",
                                            )
                                            .clicked()
                                        {
                                            ul.hidden_dxf_layers = dxf.default_hidden_layers();
                                            ul_changed = true;
                                        }
                                    });
                                    let q = self.dxf_layer_filter.trim().to_ascii_lowercase();
                                    egui::ScrollArea::vertical()
                                        .id_salt("underlay_dxf_layers_scroll")
                                        .max_height(130.0)
                                        .show(ui, |ui| {
                                            for grp in &dxf.layers {
                                                if !q.is_empty()
                                                    && !grp.name.to_ascii_lowercase().contains(&q)
                                                {
                                                    continue;
                                                }
                                                let mut shown =
                                                    !ul.hidden_dxf_layers.contains(&grp.name);
                                                let lbl = if grp.locked {
                                                    format!(
                                                        "{} ({}) [L]",
                                                        grp.name,
                                                        grp.segments.len()
                                                    )
                                                } else {
                                                    format!(
                                                        "{} ({})",
                                                        grp.name,
                                                        grp.segments.len()
                                                    )
                                                };
                                                let cb = ui.checkbox(&mut shown, lbl);
                                                let cb = if grp.locked {
                                                    cb.on_hover_text("Locked in source CAD file")
                                                } else {
                                                    cb
                                                };
                                                if cb.changed() {
                                                    if shown {
                                                        ul.hidden_dxf_layers
                                                            .retain(|h| h != &grp.name);
                                                    } else if !ul
                                                        .hidden_dxf_layers
                                                        .contains(&grp.name)
                                                    {
                                                        ul.hidden_dxf_layers
                                                            .push(grp.name.clone());
                                                    }
                                                    ul_changed = true;
                                                }
                                            }
                                        });
                                });
                            }

                            if ul_changed {
                                self.set_underlay(Some(ul));
                            }
                        }
                    }
                }

                if let Some(updated) = layer_to_upsert {
                    self.upsert_layer(updated);
                }
                if let Some((a, b)) = swap_orders {
                    self.upsert_layer(a);
                    self.upsert_layer(b);
                }

                ui.separator();
                ui.horizontal(|ui| {
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.new_layer_name_buf)
                            .hint_text("New layer (Face, Sol…)")
                            .desired_width((ui.available_width() - 34.0).max(80.0)),
                    );
                    let create = (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                        || ui.small_button("+").on_hover_text("Create user layer").clicked();
                    if create {
                        let clean = self.new_layer_name_buf.trim().to_string();
                        if !clean.is_empty() {
                            let base_slug: String = clean
                                .to_ascii_lowercase()
                                .chars()
                                .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                                .collect::<String>()
                                .trim_matches('_')
                                .to_string();
                            let mut slug = if base_slug.is_empty() {
                                "layer".to_string()
                            } else {
                                base_slug
                            };
                            let mut suffix = 2u32;
                            while layers.iter().any(|l| l.id == slug) {
                                slug = format!("{slug}_{suffix}");
                                suffix += 1;
                            }
                            let max_ord = layers.iter().map(|l| l.order).max().unwrap_or(40);
                            let new_layer = viz_core::PlanLayer {
                                id: slug.clone(),
                                name: clean,
                                visibility: viz_core::LayerVisibility::Visible,
                                locked: false,
                                printable: true,
                                opacity: 1.0,
                                default_z: None,
                                order: max_ord + 5,
                                builtin: false,
                            };
                            self.upsert_layer(new_layer);
                            self.plan_settings.active_layer = slug.clone();
                            self.selected_layer_id = slug;
                            self.layer_synced_id = None;
                            self.new_layer_name_buf.clear();
                        }
                    }
                });
            }
        }
    }

    fn oip_sidebar(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();
        ui.horizontal(|ui| {
            ui.strong("Object Info");
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text("Hide Object Info Palette")
                    .clicked()
                {
                    self.show_oip_panel = false;
                }
            });
        });
        ui.separator();

        let selected_list: Vec<viz_core::Fixture> = self
            .selected_fixtures
            .iter()
            .filter_map(|sel| patch.fixtures.iter().find(|f| f.id == *sel).cloned())
            .collect();
        let oip_active = matches!(self.view_mode, ViewMode::Plan2D | ViewMode::Stage3D);

        if selected_list.is_empty()
            && self.selected_pipe_uid.is_none()
            && self.selected_drapery_uid.is_none()
            && self.selected_focus_point_uid.is_none()
            && self.selected_annotation_uid.is_none()
        {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new("No selection")
                    .italics()
                    .weak(),
            );
            ui.label(
                egui::RichText::new(format!(
                    "{} fixtures · {} pipes · {} focus pts",
                    patch.fixtures.len(),
                    patch.pipes.len(),
                    patch.focus_points.len()
                ))
                .small()
                .weak(),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Click a fixture, pipe, drapery or focus point to inspect.")
                    .small()
                    .weak(),
            );
            return;
        }

        // Annotation OIP (when a persistent dimension / axis / callout / note is selected)
        if oip_active && selected_list.is_empty() {
            if let Some(sel_ann_uid) = self.selected_annotation_uid.clone() {
                if let Some(ann) = patch
                    .annotations
                    .iter()
                    .find(|item| item.uid == sel_ann_uid)
                    .cloned()
                {
                    if self.ann_synced_uid.as_deref() != Some(ann.uid.as_str()) {
                        self.ann_text_buf = ann.text.clone();
                        self.ann_color_buf = ann.color.clone();
                        self.ann_synced_uid = Some(ann.uid.clone());
                    }
                    ui.strong(ann.kind.full_label());
                    ui.separator();
                    let mut offset = ann.offset;
                    let mut diameter = ann.diameter;
                    let mut elev_z = ann.elevation_z.unwrap_or(0.0);
                    let mut changed = false;
                    let mut commit = false;
                    ui.horizontal(|ui| {
                        ui.label("Text:");
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.ann_text_buf)
                                .hint_text("(auto)")
                                .desired_width(145.0),
                        );
                        if r.lost_focus()
                            && (ui.input(|i| i.key_pressed(egui::Key::Enter))
                                || self.ann_text_buf != ann.text)
                        {
                            changed = true;
                            commit = true;
                        }
                    });
                    if ann.kind.uses_offset() {
                        ui.horizontal(|ui| {
                            ui.label("Offset:");
                            let ro = ui.add(
                                egui::DragValue::new(&mut offset)
                                    .speed(0.05)
                                    .range(-10.0..=10.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if ro.changed() {
                                changed = true;
                            }
                            if ro.drag_stopped() || ro.lost_focus() {
                                commit = true;
                            }
                            if ui.small_button("Flip").clicked() {
                                offset = -offset;
                                changed = true;
                                commit = true;
                            }
                        });
                    }
                    if ann.kind == viz_core::AnnotationKind::DimRadial
                        && ui.checkbox(&mut diameter, "Ø Diameter").changed()
                    {
                        changed = true;
                        commit = true;
                    }
                    if ann.kind == viz_core::AnnotationKind::DimElevation {
                        ui.horizontal(|ui| {
                            ui.label("Elev Z:");
                            let rz = ui.add(
                                egui::DragValue::new(&mut elev_z)
                                    .speed(0.1)
                                    .range(-10.0..=30.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if rz.changed() {
                                changed = true;
                            }
                            if rz.drag_stopped() || rz.lost_focus() {
                                commit = true;
                            }
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.label("Color:");
                        let rc = ui.add(
                            egui::TextEdit::singleline(&mut self.ann_color_buf)
                                .hint_text("(auto)")
                                .desired_width(82.0),
                        );
                        if rc.lost_focus() && self.ann_color_buf.trim() != ann.color {
                            changed = true;
                            commit = true;
                        }
                    });
                    let mut next_layer: Option<String> = None;
                    let layers = patch.effective_layers();
                    let cur_layer = ann.effective_layer();
                    let cur_layer_name = layers
                        .iter()
                        .find(|l| l.id == cur_layer)
                        .map(|l| l.name.as_str())
                        .unwrap_or(cur_layer);
                    ui.horizontal(|ui| {
                        ui.label("Layer:");
                        egui::ComboBox::from_id_salt("oip_ann_layer")
                            .selected_text(cur_layer_name)
                            .width(145.0)
                            .show_ui(ui, |ui| {
                                for l in &layers {
                                    if ui
                                        .selectable_label(cur_layer == l.id, &l.name)
                                        .clicked()
                                    {
                                        next_layer = Some(l.id.clone());
                                    }
                                }
                            });
                    });
                    if next_layer.is_some() {
                        changed = true;
                        commit = true;
                    }
                    if changed {
                        let new_text = self.ann_text_buf.clone();
                        let new_color = self.ann_color_buf.trim().to_string();
                        let mut updated = ann.clone();
                        updated.text = new_text.clone();
                        updated.offset = offset;
                        updated.diameter = diameter;
                        if ann.kind == viz_core::AnnotationKind::DimElevation {
                            updated.elevation_z = Some(elev_z);
                        }
                        updated.color = new_color.clone();
                        if let Some(ref lid) = next_layer {
                            updated.layer = lid.clone();
                        }
                        self.source.apply_annotation_local(updated);
                        self.send_throttled(
                            VizCommand::AnnotationUpdate {
                                uid: ann.uid.clone(),
                                points: None,
                                offset: Some(offset),
                                diameter: Some(diameter),
                                elevation_z: (ann.kind
                                    == viz_core::AnnotationKind::DimElevation)
                                    .then_some(elev_z),
                                text: Some(new_text),
                                color: Some(new_color),
                                layer: next_layer,
                                commit,
                            },
                            commit,
                        );
                    }
                    ui.add_space(6.0);
                    if ui.button("Delete Annotation").clicked() {
                        let uid = ann.uid.clone();
                        self.source.apply_annotation_delete_local(&uid);
                        self.source
                            .send_command(VizCommand::AnnotationDelete { uid });
                        self.selected_annotation_uid = None;
                        self.ann_synced_uid = None;
                    }
                    return;
                }
            }
        }

        // Focus Point OIP (when a named Focus Point is selected)
        if oip_active && selected_list.is_empty() {
            if let Some(sel_fp_uid) = self.selected_focus_point_uid.clone() {
                if let Some(fp) = patch
                    .focus_points
                    .iter()
                    .find(|item| item.uid == sel_fp_uid)
                    .cloned()
                {
                    if self.fp_synced_uid.as_deref() != Some(fp.uid.as_str()) {
                        self.fp_name_buf = fp.name.clone();
                        self.fp_color_buf = fp.color.clone();
                        self.fp_synced_uid = Some(fp.uid.clone());
                    }
                    ui.strong(format!("Focus Point: {}", fp.name));
                    ui.separator();
                    let mut x = fp.x;
                    let mut y = fp.y;
                    let mut z = fp.z;
                    let mut radius = fp.radius;
                    let mut changed = false;
                    let mut commit = false;
                    ui.horizontal(|ui| {
                        ui.label("Name:");
                        let r = ui.add(
                            egui::TextEdit::singleline(&mut self.fp_name_buf)
                                .desired_width(140.0),
                        );
                        if r.lost_focus()
                            && (ui.input(|i| i.key_pressed(egui::Key::Enter))
                                || self.fp_name_buf.trim() != fp.name)
                        {
                            changed = true;
                            commit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("X:");
                        let rx = ui.add(
                            egui::DragValue::new(&mut x)
                                .speed(0.05)
                                .fixed_decimals(2)
                                .suffix(" m"),
                        );
                        ui.label("Y:");
                        let ry = ui.add(
                            egui::DragValue::new(&mut y)
                                .speed(0.05)
                                .fixed_decimals(2)
                                .suffix(" m"),
                        );
                        if rx.changed() || ry.changed() {
                            changed = true;
                        }
                        if rx.drag_stopped() || ry.drag_stopped() || rx.lost_focus() || ry.lost_focus() {
                            commit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Z:");
                        let rz = ui.add(
                            egui::DragValue::new(&mut z)
                                .speed(0.05)
                                .range(0.0..=12.0)
                                .fixed_decimals(2)
                                .suffix(" m"),
                        );
                        if rz.changed() {
                            changed = true;
                        }
                        if rz.drag_stopped() || rz.lost_focus() {
                            commit = true;
                        }
                        if ui.small_button("Floor").clicked() {
                            z = 0.0;
                            changed = true;
                            commit = true;
                        }
                        if ui.small_button("Face").clicked() {
                            z = 1.6;
                            changed = true;
                            commit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Radius:");
                        let rr = ui.add(
                            egui::DragValue::new(&mut radius)
                                .speed(0.02)
                                .range(0.15..=3.0)
                                .fixed_decimals(2)
                                .suffix(" m"),
                        );
                        if rr.changed() {
                            changed = true;
                        }
                        if rr.drag_stopped() || rr.lost_focus() {
                            commit = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Color:");
                        let rc = ui.add(
                            egui::TextEdit::singleline(&mut self.fp_color_buf)
                                .desired_width(82.0),
                        );
                        if rc.lost_focus() && self.fp_color_buf.trim() != fp.color {
                            changed = true;
                            commit = true;
                        }
                    });
                    let mut next_layer: Option<String> = None;
                    let layers = patch.effective_layers();
                    let cur_layer = fp.effective_layer();
                    let cur_layer_name = layers
                        .iter()
                        .find(|l| l.id == cur_layer)
                        .map(|l| l.name.as_str())
                        .unwrap_or(cur_layer);
                    ui.horizontal(|ui| {
                        ui.label("Layer:");
                        egui::ComboBox::from_id_salt("oip_fp_layer")
                            .selected_text(cur_layer_name)
                            .width(145.0)
                            .show_ui(ui, |ui| {
                                for l in &layers {
                                    if ui
                                        .selectable_label(cur_layer == l.id, &l.name)
                                        .clicked()
                                    {
                                        next_layer = Some(l.id.clone());
                                    }
                                }
                            });
                    });
                    if next_layer.is_some() {
                        changed = true;
                        commit = true;
                    }
                    if changed {
                        let new_name = self.fp_name_buf.trim().to_string();
                        let new_color = self.fp_color_buf.trim().to_string();
                        let mut updated = fp.clone();
                        if !new_name.is_empty() {
                            updated.name = new_name.clone();
                        }
                        updated.x = x;
                        updated.y = y;
                        updated.z = z.max(0.0);
                        updated.radius = radius.clamp(0.15, 3.0);
                        if !new_color.is_empty() {
                            updated.color = new_color.clone();
                        }
                        if let Some(ref lid) = next_layer {
                            updated.layer = lid.clone();
                        }
                        self.source.apply_focus_point_local(updated);
                        self.send_throttled(
                            VizCommand::FocusPointUpdate {
                                uid: fp.uid.clone(),
                                name: (!new_name.is_empty()).then_some(new_name),
                                x: Some(x),
                                y: Some(y),
                                z: Some(z.max(0.0)),
                                radius: Some(radius.clamp(0.15, 3.0)),
                                color: (!new_color.is_empty()).then_some(new_color),
                                layer: next_layer,
                                commit,
                            },
                            commit,
                        );
                    }
                    ui.separator();
                    let linked_ids: Vec<String> = patch
                        .fixtures
                        .iter()
                        .filter(|f| f.focus_point_uid == fp.uid)
                        .map(|f| f.id.clone())
                        .collect();
                    ui.horizontal(|ui| {
                        ui.label(format!("Linked: {} fixtures", linked_ids.len()));
                        if !linked_ids.is_empty()
                            && ui.small_button("Select Linked").clicked()
                        {
                            self.selected_focus_point_uid = None;
                            self.fp_synced_uid = None;
                            self.selected_fixtures = linked_ids;
                            self.oip_synced_id = None;
                        }
                    });
                    ui.add_space(4.0);
                    if ui.button("Delete Focus Point").clicked() {
                        let uid = fp.uid.clone();
                        self.source.apply_focus_point_delete_local(&uid);
                        self.source
                            .send_command(VizCommand::FocusPointDelete { uid });
                        self.selected_focus_point_uid = None;
                        self.fp_synced_uid = None;
                    }
                    return;
                }
            }
        }

        // Object Info Palette (OIP) in Plan 2D and 3D modes
        if oip_active && selected_list.is_empty() && !patch.pipes.is_empty() {
            if let Some(sel_uid) = self.selected_pipe_uid.clone() {
                if let Some(pipe) = patch.pipes.iter().find(|p| p.uid == sel_uid).cloned() {
                    if self.pipe_synced_uid.as_deref() != Some(pipe.uid.as_str()) {
                        self.pipe_name_buf = pipe.name.clone();
                        self.pipe_synced_uid = Some(pipe.uid.clone());
                    }
                    ui.strong(format!("Pipe: {}", pipe.name));
                    ui.add_space(4.0);
                    let mut p0 = pipe.p0();
                    let mut p1 = pipe.p1();
                    let orig_center = pipe.center();
                    let mut cx = orig_center[0];
                    let mut cy = orig_center[1];
                    let mut len_2d = pipe.length_2d().max(0.1);
                    let mut ang_deg = pipe.angle_deg();
                    let mut z1 = p0[2];
                    let mut z2 = p1[2];
                    let z_was_flat = (z2 - z1).abs() <= 1e-3;
                    let mut geom_changed = false;
                    let mut changed = false;
                    let mut commit = false;
                    egui::Grid::new("pipe_oip_grid")
                        .num_columns(2)
                        .spacing([6.0, 4.0])
                        .show(ui, |ui| {
                            ui.label("Name:");
                            let nr = ui.add(
                                egui::TextEdit::singleline(&mut self.pipe_name_buf)
                                    .desired_width(120.0),
                            );
                            if nr.lost_focus() && self.pipe_name_buf.trim() != pipe.name {
                                commit = true;
                                changed = true;
                            }
                            ui.end_row();

                            ui.label("Center:");
                            ui.horizontal(|ui| {
                                let rx = ui.add(
                                    egui::DragValue::new(&mut cx)
                                        .speed(0.05)
                                        .range(-40.0..=40.0)
                                        .fixed_decimals(2)
                                        .prefix("X:"),
                                );
                                let ry = ui.add(
                                    egui::DragValue::new(&mut cy)
                                        .speed(0.05)
                                        .range(-40.0..=40.0)
                                        .fixed_decimals(2)
                                        .prefix("Y:"),
                                );
                                if rx.changed() || ry.changed() {
                                    geom_changed = true;
                                    changed = true;
                                }
                                if rx.drag_stopped()
                                    || rx.lost_focus()
                                    || ry.drag_stopped()
                                    || ry.lost_focus()
                                {
                                    commit = true;
                                }
                            });
                            ui.end_row();

                            ui.label("Length:");
                            let lr = ui.add(
                                egui::DragValue::new(&mut len_2d)
                                    .speed(0.1)
                                    .range(0.3..=60.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if lr.changed() {
                                geom_changed = true;
                                changed = true;
                            }
                            if lr.drag_stopped() || lr.lost_focus() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Angle:");
                            ui.horizontal(|ui| {
                                let ar = ui.add(
                                    egui::DragValue::new(&mut ang_deg)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(1)
                                        .suffix("°"),
                                );
                                if ar.changed() {
                                    geom_changed = true;
                                    changed = true;
                                }
                                if ar.drag_stopped() || ar.lost_focus() {
                                    commit = true;
                                }
                                for (lbl, preset) in [("0°", 0.0_f32), ("90°", 90.0), ("45°", 45.0)]
                                {
                                    if ui.small_button(lbl).clicked() {
                                        ang_deg = preset;
                                        geom_changed = true;
                                        changed = true;
                                        commit = true;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label("Z / Z2:");
                            ui.horizontal(|ui| {
                                let zr1 = ui.add(
                                    egui::DragValue::new(&mut z1)
                                        .speed(0.05)
                                        .range(0.0..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if zr1.changed() {
                                    if z_was_flat {
                                        z2 = z1;
                                    }
                                    changed = true;
                                }
                                let zr2 = ui.add(
                                    egui::DragValue::new(&mut z2)
                                        .speed(0.05)
                                        .range(0.0..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if zr2.changed() {
                                    changed = true;
                                }
                                if zr1.drag_stopped()
                                    || zr1.lost_focus()
                                    || zr2.drag_stopped()
                                    || zr2.lost_focus()
                                {
                                    commit = true;
                                }
                            });
                            ui.end_row();

                            let eff_layers = patch.effective_layers();
                            let cur_pipe_layer = pipe.effective_layer();
                            let cur_layer_name = eff_layers
                                .iter()
                                .find(|l| l.id == cur_pipe_layer)
                                .map(|l| l.name.as_str())
                                .unwrap_or(cur_pipe_layer);
                            ui.label("Layer:");
                            let mut new_pipe_layer: Option<String> = None;
                            egui::ComboBox::from_id_salt("pipe_oip_layer")
                                .selected_text(cur_layer_name)
                                .width(120.0)
                                .show_ui(ui, |ui| {
                                    for l in &eff_layers {
                                        if (l.id == viz_core::LAYER_RIGGING || !l.builtin)
                                            && ui
                                                .selectable_label(l.id == cur_pipe_layer, &l.name)
                                                .clicked()
                                            && l.id != cur_pipe_layer
                                        {
                                            new_pipe_layer = Some(l.id.clone());
                                        }
                                    }
                                });
                            if let Some(nl) = new_pipe_layer {
                                let stored = if nl == viz_core::LAYER_RIGGING {
                                    String::new()
                                } else {
                                    nl
                                };
                                self.source.apply_pipe_layer_local(&pipe.uid, &stored);
                                self.source.send_command(VizCommand::PipeUpdate {
                                    uid: pipe.uid.clone(),
                                    name: None,
                                    x_min: None,
                                    x_max: None,
                                    y: None,
                                    z: None,
                                    y2: None,
                                    z2: None,
                                    layer: Some(stored),
                                    move_fixtures: false,
                                    commit: true,
                                });
                            }
                            ui.end_row();
                        });
                    ui.checkbox(&mut self.pipe_move_fixtures, "Move rigged fixtures");
                    ui.horizontal(|ui| {
                        if ui.small_button("Select fixtures").clicked() {
                            self.selected_fixtures = patch
                                .fixtures
                                .iter()
                                .filter(|f| {
                                    let (_, cz, dist_xy, _) =
                                        pipe.project_point_2d([f.position.x, f.position.y]);
                                    dist_xy <= 0.40 && (f.position.z - cz).abs() <= 0.45
                                })
                                .map(|f| f.id.clone())
                                .collect();
                        }
                        if ui.small_button("Delete").clicked() {
                            self.source
                                .send_command(VizCommand::PipeDelete { uid: pipe.uid.clone() });
                            self.selected_pipe_uid = None;
                            self.pipe_synced_uid = None;
                        }
                    });
                    if geom_changed {
                        let rad = ang_deg.to_radians();
                        let half = len_2d * 0.5;
                        let dx = half * rad.cos();
                        let dy = half * rad.sin();
                        p0 = [cx - dx, cy - dy, z1];
                        p1 = [cx + dx, cy + dy, z2];
                    } else {
                        p0[2] = z1;
                        p1[2] = z2;
                    }
                    if changed || commit {
                        self.source
                            .apply_pipe_local(&pipe.uid, p0, p1, self.pipe_move_fixtures);
                        self.send_throttled(
                            VizCommand::PipeUpdate {
                                uid: pipe.uid,
                                name: Some(self.pipe_name_buf.clone()),
                                x_min: Some(p0[0]),
                                x_max: Some(p1[0]),
                                y: Some(p0[1]),
                                z: Some(p0[2]),
                                y2: Some(p1[1]),
                                z2: Some(p1[2]),
                                layer: None,
                                move_fixtures: self.pipe_move_fixtures,
                                commit,
                            },
                            commit,
                        );
                    }
                }
            }
        }
        if oip_active && selected_list.is_empty() && self.selected_pipe_uid.is_none() {
            if let Some(sel_uid) = self.selected_drapery_uid.clone() {
                if let Some(drap) = patch
                    .draperies
                    .iter()
                    .find(|d| d.uid == sel_uid)
                    .cloned()
                {
                    if self.drapery_synced_uid.as_deref() != Some(drap.uid.as_str()) {
                        self.drapery_name_buf = drap.name.clone();
                        self.drapery_color_buf = drap.color.clone();
                        self.drapery_synced_uid = Some(drap.uid.clone());
                    }
                    ui.strong(format!("Drapery: {}", drap.name));
                    ui.add_space(4.0);
                    let mut updated = drap.clone();
                    let [mut cx, mut cy] = drap.center_2d();
                    let mut len = drap.length().max(0.2);
                    let mut ang = drap.angle_deg();
                    let mut geom_changed = false;
                    let mut changed = false;
                    let mut commit = false;
                    egui::Grid::new("drapery_oip_grid")
                        .num_columns(2)
                        .spacing([6.0, 4.0])
                        .show(ui, |ui| {
                            ui.label("Name:");
                            let nr = ui.add(
                                egui::TextEdit::singleline(&mut self.drapery_name_buf)
                                    .desired_width(120.0),
                            );
                            if nr.lost_focus() && self.drapery_name_buf.trim() != drap.name {
                                updated.name = self.drapery_name_buf.trim().to_string();
                                changed = true;
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Type:");
                            egui::ComboBox::from_id_salt("drapery_oip_kind")
                                .selected_text(updated.kind.label())
                                .show_ui(ui, |ui| {
                                    for k in [
                                        viz_core::DraperyKind::Curtain,
                                        viz_core::DraperyKind::Leg,
                                        viz_core::DraperyKind::Border,
                                        viz_core::DraperyKind::Cyc,
                                        viz_core::DraperyKind::Scrim,
                                    ] {
                                        if ui
                                            .selectable_value(&mut updated.kind, k, k.label())
                                            .clicked()
                                        {
                                            changed = true;
                                            commit = true;
                                        }
                                    }
                                });
                            ui.end_row();

                            ui.label("Center:");
                            ui.horizontal(|ui| {
                                let rx = ui.add(
                                    egui::DragValue::new(&mut cx)
                                        .speed(0.05)
                                        .range(-40.0..=40.0)
                                        .fixed_decimals(2)
                                        .prefix("X:"),
                                );
                                let ry = ui.add(
                                    egui::DragValue::new(&mut cy)
                                        .speed(0.05)
                                        .range(-40.0..=40.0)
                                        .fixed_decimals(2)
                                        .prefix("Y:"),
                                );
                                if rx.changed() || ry.changed() {
                                    geom_changed = true;
                                    changed = true;
                                }
                                if rx.drag_stopped() || ry.drag_stopped() {
                                    commit = true;
                                }
                            });
                            ui.end_row();

                            ui.label("Length:");
                            let rl = ui.add(
                                egui::DragValue::new(&mut len)
                                    .speed(0.05)
                                    .range(0.2..=40.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if rl.changed() {
                                geom_changed = true;
                                changed = true;
                            }
                            if rl.drag_stopped() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Angle:");
                            let ra = ui.add(
                                egui::DragValue::new(&mut ang)
                                    .speed(1.0)
                                    .range(-180.0..=180.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                            if ra.changed() {
                                geom_changed = true;
                                changed = true;
                            }
                            if ra.drag_stopped() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Trim Z:");
                            let rz = ui.add(
                                egui::DragValue::new(&mut updated.z_top)
                                    .speed(0.05)
                                    .range(0.2..=25.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if rz.changed() {
                                changed = true;
                            }
                            if rz.drag_stopped() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Drop:");
                            let rh = ui.add(
                                egui::DragValue::new(&mut updated.height)
                                    .speed(0.05)
                                    .range(0.1..=25.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if rh.changed() {
                                changed = true;
                            }
                            if rh.drag_stopped() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Pleats:");
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut updated.pleated, "Pleated").changed() {
                                    changed = true;
                                    commit = true;
                                }
                                if updated.pleated {
                                    let rp = ui.add(
                                        egui::DragValue::new(&mut updated.pleat_depth)
                                            .speed(0.01)
                                            .range(0.0..=0.5)
                                            .fixed_decimals(2)
                                            .suffix(" m"),
                                    );
                                    if rp.changed() {
                                        changed = true;
                                    }
                                    if rp.drag_stopped() {
                                        commit = true;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label("Opening:");
                            let mut open_pct = updated.opening * 100.0;
                            let ro = ui.add(
                                egui::Slider::new(&mut open_pct, 0.0..=95.0)
                                    .fixed_decimals(0)
                                    .suffix("%"),
                            );
                            if ro.changed() {
                                updated.opening = (open_pct / 100.0).clamp(0.0, 0.98);
                                changed = true;
                            }
                            if ro.drag_stopped() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Color:");
                            let rc = ui.add(
                                egui::TextEdit::singleline(&mut self.drapery_color_buf)
                                    .desired_width(80.0),
                            );
                            if rc.lost_focus() && self.drapery_color_buf.trim() != drap.color {
                                updated.color = self.drapery_color_buf.trim().to_string();
                                changed = true;
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Opacity:");
                            let rop = ui.add(
                                egui::Slider::new(&mut updated.opacity, 0.1..=1.0)
                                    .fixed_decimals(2),
                            );
                            if rop.changed() {
                                changed = true;
                            }
                            if rop.drag_stopped() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label("Layer:");
                            let cur_layer = updated.effective_layer().to_string();
                            let layers = patch.effective_layers();
                            let cur_name = layers
                                .iter()
                                .find(|l| l.id == cur_layer)
                                .map(|l| l.name.clone())
                                .unwrap_or_else(|| cur_layer.clone());
                            egui::ComboBox::from_id_salt("drapery_oip_layer")
                                .selected_text(cur_name)
                                .show_ui(ui, |ui| {
                                    for ly in &layers {
                                        if ui
                                            .selectable_label(cur_layer == ly.id, &ly.name)
                                            .clicked()
                                        {
                                            updated.layer = if ly.id == viz_core::LAYER_DRAPERY {
                                                String::new()
                                            } else {
                                                ly.id.clone()
                                            };
                                            changed = true;
                                            commit = true;
                                        }
                                    }
                                });
                            ui.end_row();
                        });
                    ui.add_space(4.0);
                    if ui.small_button("Delete").clicked() {
                        self.source.apply_drapery_delete_local(&drap.uid);
                        self.source.send_command(VizCommand::DraperyDelete {
                            uid: drap.uid.clone(),
                        });
                        self.selected_drapery_uid = None;
                        self.drapery_synced_uid = None;
                    } else if changed || commit {
                        if geom_changed {
                            let rad = ang.to_radians();
                            let half = len * 0.5;
                            let dx = half * rad.cos();
                            let dy = half * rad.sin();
                            updated.x1 = cx - dx;
                            updated.y1 = cy - dy;
                            updated.x2 = cx + dx;
                            updated.y2 = cy + dy;
                        }
                        self.source.apply_drapery_local(updated.clone());
                        self.send_throttled(
                            VizCommand::DraperyUpdate {
                                uid: updated.uid,
                                name: Some(updated.name),
                                kind: Some(updated.kind),
                                x1: Some(updated.x1),
                                y1: Some(updated.y1),
                                x2: Some(updated.x2),
                                y2: Some(updated.y2),
                                z_top: Some(updated.z_top),
                                height: Some(updated.height),
                                pleated: Some(updated.pleated),
                                pleat_depth: Some(updated.pleat_depth),
                                opening: Some(updated.opening),
                                color: Some(updated.color),
                                opacity: Some(updated.opacity),
                                layer: Some(updated.layer),
                                commit,
                            },
                            commit,
                        );
                    }
                }
            }
        }
        if oip_active && selected_list.len() >= 2 {
            let is_elliptical = |f: &viz_core::Fixture| {
                let s = f.shape();
                matches!(
                    s,
                    FixtureShape::Par64 | FixtureShape::LedBar | FixtureShape::Blinder4
                ) || f.beam_ratio > 1.01
            };
            let is_conventional = |f: &viz_core::Fixture| {
                f.shape() != FixtureShape::MovingHead && !f.is_atmospheric()
            };

            if self.selected_fixtures != self.batch_synced_key {
                let conv = self.plan_settings.tilt_convention;
                let avg_z = selected_list.iter().map(|f| f.position.z).sum::<f32>()
                    / selected_list.len() as f32;
                self.batch_z = (avg_z * 100.0).round() / 100.0;

                // Prefill Gel only if every selected fixture shares the same value
                let first_gel = selected_list[0].gel.as_str();
                if selected_list.iter().all(|f| f.gel == first_gel) {
                    self.batch_gel_buf = first_gel.to_string();
                } else {
                    self.batch_gel_buf.clear();
                }

                // Mean Zoom across zoomable fixtures
                let mut z_sum = 0.0f32;
                let mut z_cnt = 0usize;
                for f in &selected_list {
                    if !beam_angle_bounds(f).2 {
                        z_sum += f.beam_angle;
                        z_cnt += 1;
                    }
                }
                if z_cnt > 0 {
                    self.batch_zoom = (z_sum / z_cnt as f32 * 10.0).round() / 10.0;
                }

                // Mean Ratio & Rot across PAR / elliptical fixtures
                let mut r_sum = 0.0f32;
                let mut rot_sum = 0.0f32;
                let mut e_cnt = 0usize;
                for f in &selected_list {
                    if is_elliptical(f) {
                        r_sum += f.beam_ratio;
                        rot_sum += f.beam_rotation;
                        e_cnt += 1;
                    }
                }
                if e_cnt > 0 {
                    self.batch_ratio = (r_sum / e_cnt as f32 * 100.0).round() / 100.0;
                    self.batch_rot = (rot_sum / e_cnt as f32).round();
                }

                // Mean Tilt across conventional fixtures
                let mut t_sum = 0.0f32;
                let mut t_cnt = 0usize;
                for f in &selected_list {
                    if is_conventional(f) {
                        t_sum += f.rigging_angles().display_tilt(conv);
                        t_cnt += 1;
                    }
                }
                if t_cnt > 0 {
                    self.batch_tilt = (t_sum / t_cnt as f32).round();
                }

                // Mean Yaw across moving heads
                let mut y_sum = 0.0f32;
                let mut y_cnt = 0usize;
                for f in &selected_list {
                    if f.shape() == FixtureShape::MovingHead {
                        y_sum += f.orientation.yaw;
                        y_cnt += 1;
                    }
                }
                if y_cnt > 0 {
                    self.batch_yaw = (y_sum / y_cnt as f32).round();
                }

                // Shutters from first Profile fixture in selection
                if let Some(pf) = selected_list
                    .iter()
                    .find(|f| f.shape() == FixtureShape::Profile)
                {
                    self.batch_shutters = pf.shutters;
                } else {
                    self.batch_shutters = Shutters::default();
                }

                self.batch_synced_key = self.selected_fixtures.clone();
            }
            let plot_items: Vec<(String, [f32; 3])> = selected_list
                .iter()
                .filter_map(|f| {
                    f.plot_uid()
                        .map(|u| (u.to_string(), [f.position.x, f.position.y, f.position.z]))
                })
                .collect();
            let all_items: Vec<(String, [f32; 3])> = selected_list
                .iter()
                .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                .collect();

            ui.separator();
            ui.strong(format!(
                "{} selected ({} plot-only)",
                selected_list.len(),
                plot_items.len()
            ));

            egui::ScrollArea::vertical()
                .id_salt("batch_oip_scroll")
                .show(ui, |ui| {
                    // Named Focus Point batch link
                    if !patch.focus_points.is_empty() {
                        let common_uid = selected_list
                            .first()
                            .map(|f| f.focus_point_uid.as_str())
                            .filter(|u| {
                                !u.is_empty()
                                    && selected_list.iter().all(|f| f.focus_point_uid == *u)
                            });
                        let cur_lbl = common_uid
                            .and_then(|u| patch.focus_points.iter().find(|fp| fp.uid == u))
                            .map(|fp| fp.name.as_str())
                            .unwrap_or("None (Free)");
                        ui.horizontal(|ui| {
                            ui.label("Focus Pt:");
                            egui::ComboBox::from_id_salt("batch_oip_focus_pt")
                                .selected_text(cur_lbl)
                                .width(150.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(common_uid.is_none(), "None (Free)")
                                        .clicked()
                                    {
                                        for f in &selected_list {
                                            self.send_fixture_focus_link(f, String::new(), None);
                                        }
                                    }
                                    for fp in &patch.focus_points {
                                        if ui
                                            .selectable_label(
                                                common_uid == Some(fp.uid.as_str()),
                                                format!("{} (Z={:.1}m)", fp.name, fp.z),
                                            )
                                            .clicked()
                                        {
                                            for f in &selected_list {
                                                self.send_fixture_focus_link(
                                                    f,
                                                    fp.uid.clone(),
                                                    Some(fp.pos()),
                                                );
                                            }
                                        }
                                    }
                                });
                        });
                    }
                    // CAD Align & Distribute
                    ui.horizontal(|ui| {
                        ui.label("Align:");
                        for (lbl, axis) in
                            [("X", AlignAxis::X), ("Y", AlignAxis::Y), ("Z", AlignAxis::Z)]
                        {
                            if ui.button(lbl).clicked() {
                                for (fid, pos) in align_positions(&all_items, axis) {
                                    if let Some(f) = selected_list.iter().find(|f| f.id == fid) {
                                        self.send_fixture_update_raw(
                                            f,
                                            Some(pos),
                                            None,
                                            None,
                                            None,
                                            None,
                                            None,
                                            None,
                                            true,
                                        );
                                    }
                                }
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label("Dist:");
                        let can_dist = selected_list.len() >= 3;
                        ui.add_enabled_ui(can_dist, |ui| {
                            for (lbl, axis) in [("X", DistributeAxis::X), ("Y", DistributeAxis::Y)]
                            {
                                if ui.button(lbl).clicked() {
                                    for (fid, pos) in distribute_positions(&all_items, axis) {
                                        if let Some(f) = selected_list.iter().find(|f| f.id == fid)
                                        {
                                            self.send_fixture_update_raw(
                                                f,
                                                Some(pos),
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                                true,
                                            );
                                        }
                                    }
                                }
                            }
                        });
                        if ui
                            .button("Mirror X=0")
                            .on_hover_text(
                                "Duplicate selection mirrored across center axis X=0 (plot-only)",
                            )
                            .clicked()
                        {
                            for f in &selected_list {
                                self.mirror_fixture_x_as_plot(f);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button("Dup all").clicked() {
                            for f in &selected_list {
                                self.duplicate_fixture_as_plot(f);
                            }
                        }
                        if !plot_items.is_empty() && ui.button("Del plot").clicked() {
                            for (uid, _) in &plot_items {
                                self.source
                                    .send_command(VizCommand::PlotDelete { uid: uid.clone() });
                            }
                            self.selected_fixtures.retain(|id| !id.starts_with("plot:"));
                        }
                    });

                    // Common group properties (Z, Gel)
                    ui.separator();
                    egui::Grid::new("plan_batch_grid")
                        .num_columns(3)
                        .spacing([4.0, 3.0])
                        .show(ui, |ui| {
                            ui.label("Z:");
                            let z_resp = ui.add(
                                egui::DragValue::new(&mut self.batch_z)
                                    .speed(0.05)
                                    .range(0.0..=15.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if z_resp.changed() {
                                self.send_z_batch(&selected_list, self.batch_z, false);
                            }
                            if z_resp.drag_stopped()
                                || z_resp.lost_focus()
                                || ui.button("Set").clicked()
                            {
                                self.send_z_batch(&selected_list, self.batch_z, true);
                            }
                            ui.end_row();

                            ui.label("Gel:");
                            let gel_r = ui.add(
                                egui::TextEdit::singleline(&mut self.batch_gel_buf)
                                    .hint_text("L201 + R119")
                                    .desired_width(86.0),
                            );
                            ui.horizontal(|ui| {
                                let gel_enter = gel_r.has_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if ui.button("Set").clicked() || gel_enter {
                                    for f in &selected_list {
                                        self.send_fixture_gel(f, self.batch_gel_buf.clone());
                                    }
                                }
                                if !self.batch_gel_buf.trim().is_empty()
                                    && ui
                                        .small_button("+")
                                        .on_hover_text(
                                            "Append gel(s) to existing holder on all selected",
                                        )
                                        .clicked()
                                {
                                    for f in &selected_list {
                                        let next = viz_core::gels::append_gel_code(
                                            &f.gel,
                                            &self.batch_gel_buf,
                                        );
                                        self.send_fixture_gel(f, next);
                                    }
                                }
                                if ui
                                    .small_button("Pick")
                                    .on_hover_text("Open Gel Swatchbook (1,301 filters)")
                                    .clicked()
                                {
                                    self.gel_picker_open = true;
                                }
                                if ui
                                    .small_button("×")
                                    .on_hover_text("Clear gel on all selected (Open white)")
                                    .clicked()
                                {
                                    self.batch_gel_buf.clear();
                                    for f in &selected_list {
                                        self.send_fixture_gel(f, String::new());
                                    }
                                }
                            });
                            ui.end_row();

                            // Batch Layer assignment
                            let eff_layers = patch.effective_layers();
                            let first_l = selected_list[0].effective_layer();
                            let common_l = selected_list
                                .iter()
                                .all(|f| f.effective_layer() == first_l)
                                .then_some(first_l);
                            let cur_lbl = match common_l {
                                Some(id) => eff_layers
                                    .iter()
                                    .find(|l| l.id == id)
                                    .map(|l| l.name.as_str())
                                    .unwrap_or(id),
                                None => "Mixed",
                            };
                            ui.label("Layer:");
                            let mut chosen_batch_layer: Option<String> = None;
                            egui::ComboBox::from_id_salt("batch_oip_layer")
                                .selected_text(cur_lbl)
                                .width(110.0)
                                .show_ui(ui, |ui| {
                                    for l in &eff_layers {
                                        if (l.id == viz_core::LAYER_LIGHTING || !l.builtin)
                                            && ui
                                                .selectable_label(
                                                    common_l == Some(l.id.as_str()),
                                                    &l.name,
                                                )
                                                .clicked()
                                        {
                                            chosen_batch_layer = Some(l.id.clone());
                                        }
                                    }
                                });
                            ui.label("");
                            if let Some(nl) = chosen_batch_layer {
                                let stored = if nl == viz_core::LAYER_LIGHTING {
                                    String::new()
                                } else {
                                    nl
                                };
                                for f in &selected_list {
                                    self.send_fixture_layer(f, stored.clone());
                                }
                            }
                            ui.end_row();
                        });

                    // Contextual: Zoom / Beam Angle for zoomable fixtures (PC, Fresnel, Profile, etc.)
                    let mut zoom_count = 0usize;
                    let mut zoom_lo = f32::INFINITY;
                    let mut zoom_hi = f32::NEG_INFINITY;
                    for f in &selected_list {
                        let (lo, hi, fixed) = beam_angle_bounds(f);
                        if !fixed {
                            zoom_count += 1;
                            zoom_lo = zoom_lo.min(lo);
                            zoom_hi = zoom_hi.max(hi);
                        }
                    }
                    if zoom_count > 0 {
                        ui.add_space(3.0);
                        let lbl = if zoom_count == selected_list.len() {
                            "Zoom:".to_string()
                        } else {
                            format!("Zoom ({zoom_count}):")
                        };
                        let mut zoom_changed = false;
                        let mut zoom_commit = false;
                        ui.horizontal(|ui| {
                            ui.label(lbl);
                            let r = ui.add(
                                egui::Slider::new(&mut self.batch_zoom, zoom_lo..=zoom_hi)
                                    .fixed_decimals(1)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                zoom_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                zoom_commit = true;
                            }
                        });
                        if (zoom_changed || zoom_commit) && self.batch_throttle_ok(zoom_commit) {
                            for f in &selected_list {
                                let (lo, hi, fixed) = beam_angle_bounds(f);
                                if !fixed {
                                    let clamped = self.batch_zoom.clamp(lo, hi);
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        None,
                                        Some(clamped),
                                        None,
                                        None,
                                        None,
                                        zoom_commit,
                                    );
                                }
                            }
                        }
                    }

                    // Contextual: PAR 64 Lamp / Elliptical beam orientation & ratio
                    let par_count = selected_list
                        .iter()
                        .filter(|f| f.shape() == FixtureShape::Par64)
                        .count();
                    let elliptical_count =
                        selected_list.iter().filter(|f| is_elliptical(f)).count();
                    if elliptical_count > 0 {
                        ui.separator();
                        let mut rot_changed = false;
                        let mut rot_commit = false;
                        let mut ratio_changed = false;
                        let mut ratio_commit = false;
                        if par_count > 0 {
                            let hdr = if par_count == selected_list.len() {
                                "PAR 64 Lamp".to_string()
                            } else {
                                format!("PAR 64 Lamp ({par_count})")
                            };
                            ui.strong(hdr);
                            // CP60/61/62/95 lamp swap for plot-only PAR 64s in selection
                            let plot_pars: Vec<&str> = selected_list
                                .iter()
                                .filter(|f| f.shape() == FixtureShape::Par64)
                                .filter_map(|f| f.plot_uid())
                                .collect();
                            if !plot_pars.is_empty() {
                                ui.horizontal(|ui| {
                                    for code in ["CP60", "CP61", "CP62", "CP95"] {
                                        let all_active = selected_list
                                            .iter()
                                            .filter(|f| {
                                                f.shape() == FixtureShape::Par64
                                                    && f.plot_uid().is_some()
                                            })
                                            .all(|f| f.model.contains(code));
                                        if ui.selectable_label(all_active, code).clicked()
                                            && !all_active
                                        {
                                            if let Some(entry) = patch
                                                .catalog
                                                .iter()
                                                .find(|c| c.model.contains(code))
                                            {
                                                for uid in &plot_pars {
                                                    self.source.send_command(
                                                        VizCommand::PlotUpdate {
                                                            uid: (*uid).to_string(),
                                                            position: None,
                                                            focus_point: None,
                                                            focus_point_uid: None,
                                                            orientation: None,
                                                            beam_angle: None,
                                                            beam_ratio: None,
                                                            beam_rotation: None,
                                                            shutters: None,
                                                            label: None,
                                                            gel: None,
                                                            manufacturer: Some(
                                                                entry.manufacturer.clone(),
                                                            ),
                                                            model: Some(entry.model.clone()),
                                                            mode: (!entry.mode.is_empty())
                                                                .then(|| entry.mode.clone()),
                                                            layer: None,
                                                            commit: true,
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                let (dc, dcom) = show_par_rotation_dial(
                                    ui,
                                    &mut self.batch_rot,
                                    self.batch_ratio,
                                );
                                if dc {
                                    rot_changed = true;
                                }
                                if dcom {
                                    rot_commit = true;
                                }
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("0°", 0.0f32), ("90°", 90.0)] {
                                            if ui.button(lbl).clicked() {
                                                self.batch_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("-45°", -45.0f32), ("+45°", 45.0)] {
                                            if ui.button(lbl).clicked() {
                                                self.batch_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    let resp = ui.add(
                                        egui::DragValue::new(&mut self.batch_rot)
                                            .speed(1.0)
                                            .range(-180.0..=180.0)
                                            .fixed_decimals(0)
                                            .suffix("°"),
                                    );
                                    if resp.changed() {
                                        rot_changed = true;
                                    }
                                    if resp.drag_stopped() || resp.lost_focus() {
                                        rot_commit = true;
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label("Ratio:");
                                let r = ui.add(
                                    egui::DragValue::new(&mut self.batch_ratio)
                                        .speed(0.02)
                                        .range(1.0..=4.0)
                                        .fixed_decimals(2)
                                        .suffix("×"),
                                );
                                if r.changed() {
                                    ratio_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    ratio_commit = true;
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                ui.label("Ratio:");
                                let r1 = ui.add(
                                    egui::DragValue::new(&mut self.batch_ratio)
                                        .speed(0.02)
                                        .range(1.0..=4.0)
                                        .fixed_decimals(2)
                                        .suffix("×"),
                                );
                                if r1.changed() {
                                    ratio_changed = true;
                                }
                                if r1.drag_stopped() || r1.lost_focus() {
                                    ratio_commit = true;
                                }
                                ui.label("Rot:");
                                let r2 = ui.add(
                                    egui::DragValue::new(&mut self.batch_rot)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r2.changed() {
                                    rot_changed = true;
                                }
                                if r2.drag_stopped() || r2.lost_focus() {
                                    rot_commit = true;
                                }
                            });
                        }
                        if (rot_changed || rot_commit) && self.batch_throttle_ok(rot_commit) {
                            for f in &selected_list {
                                if is_elliptical(f) {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        Some(self.batch_rot),
                                        None,
                                        rot_commit,
                                    );
                                }
                            }
                        }
                        if (ratio_changed || ratio_commit) && self.batch_throttle_ok(ratio_commit) {
                            for f in &selected_list {
                                if is_elliptical(f) {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        None,
                                        None,
                                        Some(self.batch_ratio),
                                        None,
                                        None,
                                        ratio_commit,
                                    );
                                }
                            }
                        }
                    }

                    // Contextual: Framing Shutters for Profile / Découpe fixtures
                    let profile_count = selected_list
                        .iter()
                        .filter(|f| f.shape() == FixtureShape::Profile)
                        .count();
                    if profile_count > 0 {
                        ui.separator();
                        let mut sh_changed = false;
                        let mut sh_commit = false;
                        ui.horizontal(|ui| {
                            let hdr = if profile_count == selected_list.len() {
                                "Shutters".to_string()
                            } else {
                                format!("Shutters ({profile_count})")
                            };
                            ui.strong(hdr);
                            if ui.small_button("Reset").clicked() {
                                self.batch_shutters = Shutters::default();
                                sh_changed = true;
                                sh_commit = true;
                            }
                        });
                        let (sc, scom) = show_shutter_pad(
                            ui,
                            &mut self.batch_shutters,
                            self.oip_shutter_blade,
                        );
                        if sc {
                            sh_changed = true;
                        }
                        if scom {
                            sh_commit = true;
                        }
                        ui.horizontal(|ui| {
                            for (i, lbl) in [(0, "T"), (1, "R"), (2, "B"), (3, "L")] {
                                ui.selectable_value(&mut self.oip_shutter_blade, i, lbl);
                            }
                        });
                        let bi = self.oip_shutter_blade.min(3);
                        let mut ins_pct = self.batch_shutters.blades[bi][0] * 100.0;
                        ui.horizontal(|ui| {
                            ui.label("In:");
                            let r = ui.add(
                                egui::Slider::new(&mut ins_pct, 0.0..=100.0)
                                    .fixed_decimals(0)
                                    .suffix("%"),
                            );
                            if r.changed() {
                                self.batch_shutters.blades[bi][0] = ins_pct / 100.0;
                                sh_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                sh_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Ang:");
                            let r = ui.add(
                                egui::Slider::new(
                                    &mut self.batch_shutters.blades[bi][1],
                                    -45.0..=45.0,
                                )
                                .fixed_decimals(0)
                                .suffix("°"),
                            );
                            if r.changed() {
                                sh_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                sh_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Gate:");
                            let r = ui.add(
                                egui::Slider::new(&mut self.batch_shutters.rotation, -90.0..=90.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                sh_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                sh_commit = true;
                            }
                        });
                        if (sh_changed || sh_commit) && self.batch_throttle_ok(sh_commit) {
                            let sh = self.batch_shutters;
                            for f in &selected_list {
                                if f.shape() == FixtureShape::Profile {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        Some(sh),
                                        sh_commit,
                                    );
                                }
                            }
                        }
                    }

                    // Contextual: Conventional vertical tilt (continuous + presets, preserves each fixture's Pan)
                    let conv_count = selected_list.iter().filter(|f| is_conventional(f)).count();
                    if conv_count > 0 {
                        ui.separator();
                        let prev_conv = self.plan_settings.tilt_convention;
                        ui.horizontal(|ui| {
                            let hdr = if conv_count == selected_list.len() {
                                "Aim / Perche".to_string()
                            } else {
                                format!("Aim / Perche ({conv_count})")
                            };
                            ui.strong(hdr);
                            egui::ComboBox::from_id_salt("batch_tilt_conv")
                                .selected_text(match self.plan_settings.tilt_convention {
                                    TiltConvention::FromHorizontal => "Plongée",
                                    TiltConvention::FromVertical => "Verticale",
                                })
                                .width(78.0)
                                .show_ui(ui, |ui| {
                                    for c in [
                                        TiltConvention::FromHorizontal,
                                        TiltConvention::FromVertical,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.plan_settings.tilt_convention,
                                            c,
                                            c.short_label(),
                                        );
                                    }
                                });
                        });
                        let conv = self.plan_settings.tilt_convention;
                        if conv != prev_conv {
                            let sum: f32 = selected_list
                                .iter()
                                .filter(|f| is_conventional(f))
                                .map(|f| f.rigging_angles().display_tilt(conv))
                                .sum();
                            self.batch_tilt = (sum / conv_count as f32).round();
                        }
                        let target_z = if self.view_mode == ViewMode::Plan2D {
                            self.plan_state.focus_height_z
                        } else {
                            self.focus_height_z
                        };
                        let mut tilt_changed = false;
                        let mut tilt_commit = false;
                        ui.horizontal(|ui| {
                            ui.label("Tilt:");
                            let r = ui.add(
                                egui::DragValue::new(&mut self.batch_tilt)
                                    .speed(0.5)
                                    .range(conv.slider_range())
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                tilt_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                tilt_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            for &(deg, lbl) in conv.presets() {
                                if ui.small_button(lbl).clicked() {
                                    self.batch_tilt = deg;
                                    tilt_changed = true;
                                    tilt_commit = true;
                                }
                            }
                        });
                        if (tilt_changed || tilt_commit) && self.batch_throttle_ok(tilt_commit) {
                            for f in &selected_list {
                                if !is_conventional(f) {
                                    continue;
                                }
                                let a = f.rigging_angles();
                                let fp = focus_point_from_rigging_angles(
                                    [f.position.x, f.position.y, f.position.z],
                                    a.pan_deg,
                                    self.batch_tilt,
                                    conv,
                                    target_z,
                                    a.throw_m.max(4.0),
                                );
                                self.send_fixture_update_raw(
                                    f,
                                    None,
                                    Some(fp),
                                    None,
                                    None,
                                    None,
                                    None,
                                    None,
                                    tilt_commit,
                                );
                            }
                        }
                    }

                    // Contextual: Moving Head mount (Hung/Floor) & Yaw
                    let mh_count = selected_list
                        .iter()
                        .filter(|f| f.shape() == FixtureShape::MovingHead)
                        .count();
                    if mh_count > 0 {
                        ui.separator();
                        let hdr = if mh_count == selected_list.len() {
                            "Moving Head".to_string()
                        } else {
                            format!("Moving Head ({mh_count})")
                        };
                        ui.strong(hdr);
                        let all_floor = selected_list
                            .iter()
                            .filter(|f| f.shape() == FixtureShape::MovingHead)
                            .all(|f| f.orientation.roll.abs() > 90.0);
                        let all_hung = selected_list
                            .iter()
                            .filter(|f| f.shape() == FixtureShape::MovingHead)
                            .all(|f| f.orientation.roll.abs() <= 90.0);
                        ui.horizontal(|ui| {
                            ui.label("Mount:");
                            if ui.selectable_label(all_hung, "Hung").clicked() && !all_hung {
                                for f in &selected_list {
                                    if f.shape() == FixtureShape::MovingHead {
                                        self.send_fixture_update_raw(
                                            f,
                                            None,
                                            None,
                                            Some([f.orientation.yaw, f.orientation.pitch, 0.0]),
                                            None,
                                            None,
                                            None,
                                            None,
                                            true,
                                        );
                                    }
                                }
                            }
                            if ui.selectable_label(all_floor, "Floor").clicked() && !all_floor {
                                for f in &selected_list {
                                    if f.shape() == FixtureShape::MovingHead {
                                        self.send_fixture_update_raw(
                                            f,
                                            None,
                                            None,
                                            Some([f.orientation.yaw, f.orientation.pitch, 180.0]),
                                            None,
                                            None,
                                            None,
                                            None,
                                            true,
                                        );
                                    }
                                }
                            }
                        });
                        let mut yaw_changed = false;
                        let mut yaw_commit = false;
                        ui.horizontal(|ui| {
                            ui.label("Yaw:");
                            let r = ui.add(
                                egui::DragValue::new(&mut self.batch_yaw)
                                    .speed(1.0)
                                    .range(-180.0..=180.0)
                                    .fixed_decimals(1)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                yaw_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                yaw_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            for (lbl, deg) in [
                                ("0°", 0.0f32),
                                ("90°", 90.0),
                                ("180°", 180.0),
                                ("-90°", -90.0),
                            ] {
                                if ui.small_button(lbl).clicked() {
                                    self.batch_yaw = deg;
                                    yaw_changed = true;
                                    yaw_commit = true;
                                }
                            }
                        });
                        if (yaw_changed || yaw_commit) && self.batch_throttle_ok(yaw_commit) {
                            for f in &selected_list {
                                if f.shape() == FixtureShape::MovingHead {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        Some([
                                            self.batch_yaw,
                                            f.orientation.pitch,
                                            f.orientation.roll,
                                        ]),
                                        None,
                                        None,
                                        None,
                                        None,
                                        yaw_commit,
                                    );
                                }
                            }
                        }
                    }

                    // Spotlight Auto-Numbering batch
                    if !plot_items.is_empty() {
                        ui.separator();
                        ui.strong("Auto-Number → OLC");
                        ui.horizontal(|ui| {
                            ui.label("Order:");
                            egui::ComboBox::from_id_salt("batch_num_order")
                                .selected_text(self.plan_state.number_order.label())
                                .width(105.0)
                                .show_ui(ui, |ui| {
                                    for ord in [
                                        AutoNumberOrder::LeftToRight,
                                        AutoNumberOrder::RightToLeft,
                                        AutoNumberOrder::FrontToBack,
                                        AutoNumberOrder::SelectionOrder,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.plan_state.number_order,
                                            ord,
                                            ord.label(),
                                        );
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label("Start:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.number_next)
                                    .speed(1)
                                    .range(1..=9999),
                            );
                            ui.label("Step:");
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.number_step)
                                    .speed(1)
                                    .range(1..=100),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.plan_state.number_skip_occupied, "Skip used");
                            if ui.button("Number → OLC").clicked() {
                                let sorted_uids = sort_for_numbering(
                                    &plot_items,
                                    self.plan_state.number_order,
                                );
                                let count = sorted_uids.len() as u32;
                                let start = self.plan_state.number_next;
                                let step = self.plan_state.number_step.max(1);
                                self.source.send_command(VizCommand::PlotAssignBatch {
                                    uids: sorted_uids,
                                    start,
                                    step,
                                    skip_occupied: self.plan_state.number_skip_occupied,
                                });
                                self.plan_state.number_next =
                                    start.saturating_add(count * step);
                            }
                        });
                        if let Some(err) = self.source.last_command_error() {
                            ui.colored_label(egui::Color32::from_rgb(230, 95, 95), err);
                        }
                    }
                });
        } else if oip_active {
            if let Some(f) = selected_list.into_iter().next() {
                if self.oip_synced_id.as_deref() != Some(f.id.as_str()) {
                    self.oip_synced_id = Some(f.id.clone());
                    self.oip_label_buf = f.name.clone();
                    self.oip_gel_buf = f.gel.clone();
                    self.oip_channel_buf.clear();
                    self.source.set_command_error(None);
                }
                ui.separator();
                let shape = f.shape();
                match f.channel {
                    Some(ch) => ui.strong(format!("Object Info #{ch}")),
                    None => ui.strong("Object Info (Plan only)"),
                };
                let mut pos = [f.position.x, f.position.y, f.position.z];
                let mut yaw = f.orientation.yaw;
                let mut beam_angle = f.beam_angle;
                let mut beam_ratio = f.beam_ratio;
                let mut beam_rot = f.beam_rotation;
                let mut shutters = f.shutters;
                let mut focus_update: Option<([f32; 3], bool)> = None;
                let mut pos_changed = false;
                let mut pos_commit = false;
                let mut yaw_changed = false;
                let mut yaw_commit = false;
                let mut beam_changed = false;
                let mut beam_commit = false;
                let mut ratio_changed = false;
                let mut ratio_commit = false;
                let mut rot_changed = false;
                let mut rot_commit = false;
                let mut shutters_changed = false;
                let mut shutters_commit = false;
                let mut label_commit = false;
                let mut gel_commit = false;

                egui::ScrollArea::vertical()
                    .id_salt("oip_scroll")
                    .show(ui, |ui| {
                        egui::Grid::new("plan_oip_grid")
                            .num_columns(2)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                if f.channel.is_none() {
                                    if let Some(uid) = f.plot_uid() {
                                        if !patch.catalog.is_empty() {
                                            ui.label("Model:");
                                            let cur_model = if f.model.is_empty() {
                                                "Dimmer"
                                            } else {
                                                f.model.as_str()
                                            };
                                            let mut chosen_cat: Option<usize> = None;
                                            egui::ComboBox::from_id_salt("oip_model_combo")
                                                .selected_text(cur_model)
                                                .width(125.0)
                                                .show_ui(ui, |ui| {
                                                    for (i, entry) in
                                                        patch.catalog.iter().enumerate()
                                                    {
                                                        let selected = entry.model == f.model;
                                                        if ui
                                                            .selectable_label(
                                                                selected,
                                                                entry.display_name(),
                                                            )
                                                            .clicked()
                                                        {
                                                            chosen_cat = Some(i);
                                                        }
                                                    }
                                                });
                                            if let Some(ci) = chosen_cat {
                                                let entry = &patch.catalog[ci];
                                                self.source.send_command(VizCommand::PlotUpdate {
                                                    uid: uid.to_string(),
                                                    position: None,
                                                    focus_point: None,
                                                    focus_point_uid: None,
                                                    orientation: None,
                                                    beam_angle: None,
                                                    beam_ratio: None,
                                                    beam_rotation: None,
                                                    shutters: None,
                                                    label: None,
                                                    gel: None,
                                                    manufacturer: Some(entry.manufacturer.clone()),
                                                    model: Some(entry.model.clone()),
                                                    mode: (!entry.mode.is_empty())
                                                        .then(|| entry.mode.clone()),
                                                    layer: None,
                                                    commit: true,
                                                });
                                                self.oip_synced_id = None;
                                            }
                                            ui.end_row();
                                        }
                                    }
                                    ui.label("Label:");
                                    let r = ui.add(
                                        egui::TextEdit::singleline(&mut self.oip_label_buf)
                                            .desired_width(125.0),
                                    );
                                    if r.lost_focus() && self.oip_label_buf != f.name {
                                        label_commit = true;
                                    }
                                    ui.end_row();
                                }

                                // Solo fixture Layer selector
                                {
                                    let eff_layers = patch.effective_layers();
                                    let cur_id = f.effective_layer();
                                    let cur_name = eff_layers
                                        .iter()
                                        .find(|l| l.id == cur_id)
                                        .map(|l| l.name.as_str())
                                        .unwrap_or(cur_id);
                                    ui.label("Layer:");
                                    let mut chosen_l: Option<String> = None;
                                    egui::ComboBox::from_id_salt("solo_oip_layer")
                                        .selected_text(cur_name)
                                        .width(125.0)
                                        .show_ui(ui, |ui| {
                                            for l in &eff_layers {
                                                if (l.id == viz_core::LAYER_LIGHTING || !l.builtin)
                                                    && ui
                                                        .selectable_label(l.id == cur_id, &l.name)
                                                        .clicked()
                                                    && l.id != cur_id
                                                {
                                                    chosen_l = Some(l.id.clone());
                                                }
                                            }
                                        });
                                    if let Some(nl) = chosen_l {
                                        let stored = if nl == viz_core::LAYER_LIGHTING {
                                            String::new()
                                        } else {
                                            nl
                                        };
                                        self.send_fixture_layer(&f, stored);
                                    }
                                    ui.end_row();
                                }

                                ui.label("Gel:");
                                ui.horizontal(|ui| {
                                    let stack_preview =
                                        viz_core::gels::resolve_gel_stack(&self.oip_gel_buf);
                                    let swatch_col = stack_preview
                                        .color_rgb
                                        .map(|rgb| egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .or_else(|| {
                                            lookup_gel(&self.oip_gel_buf).map(|g| {
                                                egui::Color32::from_rgb(
                                                    g.rgb[0], g.rgb[1], g.rgb[2],
                                                )
                                            })
                                        })
                                        .or_else(|| {
                                            (!f.gel_color.is_empty()).then(|| {
                                                let rgb =
                                                    viz_render::math::parse_hex_color(&f.gel_color);
                                                egui::Color32::from_rgb(
                                                    (rgb[0] * 255.0) as u8,
                                                    (rgb[1] * 255.0) as u8,
                                                    (rgb[2] * 255.0) as u8,
                                                )
                                            })
                                        });
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(16.0, 16.0),
                                        egui::Sense::click(),
                                    );
                                    let fill = swatch_col
                                        .unwrap_or(egui::Color32::from_rgb(40, 42, 48));
                                    ui.painter().rect_filled(rect, 2.0, fill);
                                    ui.painter().rect_stroke(
                                        rect,
                                        2.0,
                                        egui::Stroke::new(1.0, egui::Color32::from_gray(120)),
                                        egui::StrokeKind::Middle,
                                    );
                                    let opt_tip = format_gel_optical_summary(&self.oip_gel_buf);
                                    let swatch_tip = if opt_tip.is_empty() {
                                        "Click to open Gel Swatchbook".to_string()
                                    } else {
                                        format!("{opt_tip}\nClick to open Gel Swatchbook")
                                    };
                                    if resp.on_hover_text(swatch_tip).clicked() {
                                        self.gel_picker_open = true;
                                    }

                                    let r = ui.add(
                                        egui::TextEdit::singleline(&mut self.oip_gel_buf)
                                            .hint_text("L201 + R119…")
                                            .desired_width(96.0),
                                    );
                                    if (r.lost_focus()
                                        || (r.has_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                                        && self.oip_gel_buf != f.gel
                                    {
                                        gel_commit = true;
                                    }
                                    if ui
                                        .small_button("Pick")
                                        .on_hover_text("Open Gel Swatchbook (1,301 filters)")
                                        .clicked()
                                    {
                                        self.gel_picker_open = true;
                                    }
                                    if !self.oip_gel_buf.is_empty()
                                        && ui
                                            .small_button("×")
                                            .on_hover_text("Clear gel (Open white)")
                                            .clicked()
                                    {
                                        self.oip_gel_buf.clear();
                                        gel_commit = true;
                                    }
                                });
                                ui.end_row();
                                if !f.gel.is_empty() {
                                    ui.label("");
                                    if let Some(rm_idx) = draw_gel_stack_chips(ui, &f.gel) {
                                        self.oip_gel_buf =
                                            viz_core::gels::remove_gel_at(&f.gel, rm_idx);
                                        gel_commit = true;
                                    }
                                    ui.end_row();
                                }

                                for (label, idx) in [("X:", 0usize), ("Y:", 1), ("Z:", 2)] {
                                    ui.label(label);
                                    let resp = ui.add(
                                        egui::DragValue::new(&mut pos[idx])
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix(" m"),
                                    );
                                    if resp.changed() {
                                        pos_changed = true;
                                    }
                                    if resp.drag_stopped() || resp.lost_focus() {
                                        pos_commit = true;
                                    }
                                    ui.end_row();
                                }
                                ui.label("Yaw:");
                                let resp = ui.add(
                                    egui::DragValue::new(&mut yaw)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(1)
                                        .suffix("°"),
                                );
                                if resp.changed() {
                                    yaw_changed = true;
                                }
                                if resp.drag_stopped() || resp.lost_focus() {
                                    yaw_commit = true;
                                }
                                ui.end_row();
                            });

                        // Moving Head mounting orientation shortcuts (Hung/Floor + 0°/90°/180°/-90°)
                        if shape == FixtureShape::MovingHead {
                            ui.add_space(3.0);
                            let is_floor = f.orientation.roll.abs() > 90.0;
                            ui.horizontal(|ui| {
                                ui.label("Mount:");
                                if ui.selectable_label(!is_floor, "Hung").clicked() && is_floor {
                                    self.send_fixture_transform(
                                        &f,
                                        None,
                                        None,
                                        Some([f.orientation.yaw, f.orientation.pitch, 0.0]),
                                        None,
                                        None,
                                        None,
                                        true,
                                    );
                                }
                                if ui.selectable_label(is_floor, "Floor").clicked() && !is_floor {
                                    self.send_fixture_transform(
                                        &f,
                                        None,
                                        None,
                                        Some([f.orientation.yaw, f.orientation.pitch, 180.0]),
                                        None,
                                        None,
                                        None,
                                        true,
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                for (lbl, deg) in [
                                    ("0°", 0.0f32),
                                    ("90°", 90.0),
                                    ("180°", 180.0),
                                    ("-90°", -90.0),
                                ] {
                                    if ui.small_button(lbl).clicked() {
                                        yaw = deg;
                                        yaw_changed = true;
                                        yaw_commit = true;
                                    }
                                }
                            });
                        } else if !f.is_atmospheric() {
                            // Conventional fixture: physical rigging aim angles (Tilt / Pan / Throw)
                            let angles = f.rigging_angles();
                            let conv = self.plan_settings.tilt_convention;
                            let target_z = if self.view_mode == ViewMode::Plan2D {
                                self.plan_state.focus_height_z
                            } else {
                                self.focus_height_z
                            };
                            let mut tilt_val = angles.display_tilt(conv);
                            let mut pan_val = angles.pan_deg;
                            let mut aim_changed = false;
                            let mut aim_commit = false;

                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.strong("Aim / Perche");
                                egui::ComboBox::from_id_salt("oip_tilt_conv")
                                    .selected_text(match conv {
                                        TiltConvention::FromHorizontal => "Plongée",
                                        TiltConvention::FromVertical => "Verticale",
                                    })
                                    .width(78.0)
                                    .show_ui(ui, |ui| {
                                        for c in [
                                            TiltConvention::FromHorizontal,
                                            TiltConvention::FromVertical,
                                        ] {
                                            ui.selectable_value(
                                                &mut self.plan_settings.tilt_convention,
                                                c,
                                                c.short_label(),
                                            );
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.label("Tilt:");
                                let r = ui.add(
                                    egui::DragValue::new(&mut tilt_val)
                                        .speed(0.5)
                                        .range(conv.slider_range())
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r.changed() {
                                    aim_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    aim_commit = true;
                                }
                                ui.label("Pan:");
                                let rp = ui.add(
                                    egui::DragValue::new(&mut pan_val)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if rp.changed() {
                                    aim_changed = true;
                                }
                                if rp.drag_stopped() || rp.lost_focus() {
                                    aim_commit = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                for &(deg, lbl) in conv.presets() {
                                    if ui.small_button(lbl).clicked() {
                                        tilt_val = deg;
                                        aim_changed = true;
                                        aim_commit = true;
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.small_button("Loin 0°").clicked() {
                                    pan_val = 0.0;
                                    aim_changed = true;
                                    aim_commit = true;
                                }
                                if ui.small_button("Face 180°").clicked() {
                                    pan_val = 180.0;
                                    aim_changed = true;
                                    aim_commit = true;
                                }
                            });
                            ui.label(
                                egui::RichText::new(angles.format_detail(conv))
                                    .small()
                                    .weak(),
                            );
                            if !patch.focus_points.is_empty() {
                                let cur_fp_lbl = patch
                                    .focus_points
                                    .iter()
                                    .find(|fp| fp.uid == f.focus_point_uid)
                                    .map(|fp| fp.name.as_str())
                                    .unwrap_or("None (Free)");
                                ui.horizontal(|ui| {
                                    ui.label("Focus Pt:");
                                    egui::ComboBox::from_id_salt("single_oip_focus_pt")
                                        .selected_text(cur_fp_lbl)
                                        .width(145.0)
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    f.focus_point_uid.is_empty(),
                                                    "None (Free)",
                                                )
                                                .clicked()
                                            {
                                                self.send_fixture_focus_link(
                                                    &f,
                                                    String::new(),
                                                    None,
                                                );
                                            }
                                            for fp in &patch.focus_points {
                                                if ui
                                                    .selectable_label(
                                                        f.focus_point_uid == fp.uid,
                                                        format!("{} (Z={:.1}m)", fp.name, fp.z),
                                                    )
                                                    .clicked()
                                                {
                                                    self.send_fixture_focus_link(
                                                        &f,
                                                        fp.uid.clone(),
                                                        Some(fp.pos()),
                                                    );
                                                }
                                            }
                                        });
                                });
                            }
                            if aim_changed || aim_commit {
                                let fp = focus_point_from_rigging_angles(
                                    pos,
                                    pan_val,
                                    tilt_val,
                                    conv,
                                    target_z,
                                    angles.throw_m.max(4.0),
                                );
                                focus_update = Some((fp, aim_commit));
                            }
                        }

                        // --- Fixture-specific optics ---
                        let (b_min, b_max, is_fixed_beam) = beam_angle_bounds(&f);
                        if !is_fixed_beam {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label("Zoom:");
                                let resp = ui.add(
                                    egui::Slider::new(&mut beam_angle, b_min..=b_max)
                                        .fixed_decimals(1)
                                        .suffix("°"),
                                );
                                if resp.changed() {
                                    beam_changed = true;
                                }
                                if resp.drag_stopped() || resp.lost_focus() {
                                    beam_commit = true;
                                }
                            });
                            let dx = f.focus_point.x - f.position.x;
                            let dy = f.focus_point.y - f.position.y;
                            let dz = f.focus_point.z - f.position.z;
                            let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.5);
                            let gel_stack = viz_core::gels::resolve_gel_stack(&f.gel);
                            let eff_beam = gel_stack
                                .diffusion
                                .map(|d| (beam_angle + d.spread_deg).clamp(2.0, 120.0))
                                .unwrap_or(beam_angle);
                            let diam = 2.0 * dist * (eff_beam * 0.5).to_radians().tan();
                            let flux_lm = f.effective_luminous_flux();
                            let gel_t = gel_stack.combined_transmission_y();
                            let lux = viz_core::estimate_lux(flux_lm, eff_beam, dist, gel_t);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Ø {diam:.1} m @ {dist:.1} m · ~{lux:.0} lx ({:.1}k lm)",
                                    flux_lm / 1000.0
                                ))
                                .small()
                                .weak(),
                            );
                        }

                        // PAR 64: interactive lamp rotation dial + quick presets + CP60/61/62/95 buttons
                        if shape == FixtureShape::Par64 {
                            ui.separator();
                            ui.strong("PAR 64 Lamp");
                            if let Some(uid) = f.plot_uid() {
                                ui.horizontal(|ui| {
                                    for code in ["CP60", "CP61", "CP62", "CP95"] {
                                        let active = f.model.contains(code);
                                        if ui.selectable_label(active, code).clicked() && !active {
                                            if let Some(entry) = patch
                                                .catalog
                                                .iter()
                                                .find(|c| c.model.contains(code))
                                            {
                                                self.source.send_command(VizCommand::PlotUpdate {
                                                    uid: uid.to_string(),
                                                    position: None,
                                                    focus_point: None,
                                                    focus_point_uid: None,
                                                    orientation: None,
                                                    beam_angle: None,
                                                    beam_ratio: None,
                                                    beam_rotation: None,
                                                    shutters: None,
                                                    label: None,
                                                    gel: None,
                                                    manufacturer: Some(entry.manufacturer.clone()),
                                                    model: Some(entry.model.clone()),
                                                    mode: (!entry.mode.is_empty())
                                                        .then(|| entry.mode.clone()),
                                                    layer: None,
                                                    commit: true,
                                                });
                                                self.oip_synced_id = None;
                                            }
                                        }
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                let (dc, dcom) =
                                    show_par_rotation_dial(ui, &mut beam_rot, beam_ratio);
                                if dc {
                                    rot_changed = true;
                                }
                                if dcom {
                                    rot_commit = true;
                                }
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("0°", 0.0f32), ("90°", 90.0)] {
                                            if ui.button(lbl).clicked() {
                                                beam_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("-45°", -45.0f32), ("+45°", 45.0)] {
                                            if ui.button(lbl).clicked() {
                                                beam_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    let resp = ui.add(
                                        egui::DragValue::new(&mut beam_rot)
                                            .speed(1.0)
                                            .range(-180.0..=180.0)
                                            .fixed_decimals(0)
                                            .suffix("°"),
                                    );
                                    if resp.changed() {
                                        rot_changed = true;
                                    }
                                    if resp.drag_stopped() || resp.lost_focus() {
                                        rot_commit = true;
                                    }
                                });
                            });
                        } else if matches!(shape, FixtureShape::LedBar | FixtureShape::Blinder4)
                            || f.beam_ratio > 1.01
                        {
                            ui.horizontal(|ui| {
                                ui.label("Ratio:");
                                let r1 = ui.add(
                                    egui::DragValue::new(&mut beam_ratio)
                                        .speed(0.02)
                                        .range(1.0..=4.0)
                                        .fixed_decimals(2)
                                        .suffix("×"),
                                );
                                if r1.changed() {
                                    ratio_changed = true;
                                }
                                if r1.drag_stopped() || r1.lost_focus() {
                                    ratio_commit = true;
                                }
                                ui.label("Rot:");
                                let r2 = ui.add(
                                    egui::DragValue::new(&mut beam_rot)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r2.changed() {
                                    rot_changed = true;
                                }
                                if r2.drag_stopped() || r2.lost_focus() {
                                    rot_commit = true;
                                }
                            });
                        }

                        // Profile / Découpe: interactive 4-blade framing shutters
                        if shape == FixtureShape::Profile {
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.strong("Shutters");
                                if ui.small_button("Reset").clicked() {
                                    shutters = Shutters::default();
                                    shutters_changed = true;
                                    shutters_commit = true;
                                }
                            });
                            let (sc, scom) =
                                show_shutter_pad(ui, &mut shutters, self.oip_shutter_blade);
                            if sc {
                                shutters_changed = true;
                            }
                            if scom {
                                shutters_commit = true;
                            }
                            ui.horizontal(|ui| {
                                for (i, lbl) in [(0, "T"), (1, "R"), (2, "B"), (3, "L")] {
                                    ui.selectable_value(&mut self.oip_shutter_blade, i, lbl);
                                }
                            });
                            let bi = self.oip_shutter_blade.min(3);
                            let mut ins_pct = shutters.blades[bi][0] * 100.0;
                            ui.horizontal(|ui| {
                                ui.label("In:");
                                let r = ui.add(
                                    egui::Slider::new(&mut ins_pct, 0.0..=100.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                );
                                if r.changed() {
                                    shutters.blades[bi][0] = ins_pct / 100.0;
                                    shutters_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    shutters_commit = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Ang:");
                                let r = ui.add(
                                    egui::Slider::new(&mut shutters.blades[bi][1], -45.0..=45.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r.changed() {
                                    shutters_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    shutters_commit = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label("Gate:");
                                let r = ui.add(
                                    egui::Slider::new(&mut shutters.rotation, -90.0..=90.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r.changed() {
                                    shutters_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    shutters_commit = true;
                                }
                            });
                        }

                        if let Some(uid) = f.plot_uid() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .button("Dup")
                                    .on_hover_text("Duplicate as plot-only fixture (Ctrl+D)")
                                    .clicked()
                                {
                                    self.duplicate_fixture_as_plot(&f);
                                }
                                if ui
                                    .button("Mirror")
                                    .on_hover_text("Duplicate mirrored across X=0 (plot-only)")
                                    .clicked()
                                {
                                    self.mirror_fixture_x_as_plot(&f);
                                }
                                if ui
                                    .button("Del")
                                    .on_hover_text("Remove plot-only fixture (Del)")
                                    .clicked()
                                {
                                    self.source.send_command(VizCommand::PlotDelete {
                                        uid: uid.to_string(),
                                    });
                                    self.selected_fixtures.clear();
                                }
                            });
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label("Ch:");
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut self.oip_channel_buf)
                                        .hint_text("12")
                                        .desired_width(48.0),
                                );
                                let submit = (r.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || ui
                                        .button("→ OLC")
                                        .on_hover_text(
                                            "Assign console channel and add to OLC patch",
                                        )
                                        .clicked();
                                if submit {
                                    if let Ok(ch) = self.oip_channel_buf.trim().parse::<u32>() {
                                        if ch > 0 {
                                            self.source.send_command(
                                                VizCommand::PlotAssignChannel {
                                                    uid: uid.to_string(),
                                                    channel: ch,
                                                },
                                            );
                                            self.oip_channel_buf.clear();
                                        }
                                    }
                                }
                            });
                            if let Some(err) = self.source.last_command_error() {
                                ui.colored_label(egui::Color32::from_rgb(230, 95, 95), err);
                            }
                        }
                    });

                if pos_changed
                    || (pos_commit && (pos != [f.position.x, f.position.y, f.position.z]))
                {
                    self.send_fixture_transform(
                        &f,
                        Some(pos),
                        None,
                        None,
                        None,
                        None,
                        None,
                        pos_commit,
                    );
                }
                if let Some((fp, commit)) = focus_update {
                    self.send_fixture_transform(
                        &f,
                        None,
                        Some(fp),
                        None,
                        None,
                        None,
                        None,
                        commit,
                    );
                }
                if yaw_changed || (yaw_commit && (yaw - f.orientation.yaw).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        Some([yaw, f.orientation.pitch, f.orientation.roll]),
                        None,
                        None,
                        None,
                        yaw_commit,
                    );
                }
                if beam_changed || (beam_commit && (beam_angle - f.beam_angle).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        None,
                        Some(beam_angle),
                        None,
                        None,
                        beam_commit,
                    );
                }
                if ratio_changed || (ratio_commit && (beam_ratio - f.beam_ratio).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        None,
                        None,
                        Some(beam_ratio),
                        None,
                        ratio_commit,
                    );
                }
                if rot_changed || (rot_commit && (beam_rot - f.beam_rotation).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        None,
                        None,
                        None,
                        Some(beam_rot),
                        rot_commit,
                    );
                }
                if shutters_changed || shutters_commit {
                    self.send_fixture_shutters(&f, shutters, shutters_commit);
                }
                if gel_commit {
                    self.send_fixture_gel(&f, self.oip_gel_buf.clone());
                }
                if let Some(uid) = f.plot_uid() {
                    if label_commit {
                        self.source.send_command(VizCommand::PlotUpdate {
                            uid: uid.to_string(),
                            position: None,
                            focus_point: None,
                            focus_point_uid: None,
                            orientation: None,
                            beam_angle: None,
                            beam_ratio: None,
                            beam_rotation: None,
                            shutters: None,
                            label: Some(self.oip_label_buf.clone()),
                            gel: None,
                            manufacturer: None,
                            model: None,
                            mode: None,
                            layer: None,
                            commit: true,
                        });
                    }
                }
            }
        }
    }

    fn stage_3d(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();
        let mut stage = patch.stage.clone();
        stage.fog_density = self.local_fog;
        stage.enabled = self.local_stage_enabled;
        let mut resolved_vec = evaluate_fixtures(
            &patch,
            self.start_time.elapsed().as_secs_f32(),
            |u| self.source.universe(u),
        );
        // Atmospheric DMX machines (Fogger / Hazer) dynamically contribute to 3D stage haze
        let dmx_fog = resolved_vec
            .iter()
            .map(|rf| rf.fog_output)
            .fold(0.0f32, f32::max);
        stage.fog_density = (self.local_fog + dmx_fog * 0.75).clamp(0.0, 1.0);

        // Step smooth ViewCube camera transition if active
        if let Some(tr) = self.camera_transition {
            let dt = ui.input(|i| i.stable_dt);
            if tr.step(&mut self.camera, dt) {
                self.camera_transition = None;
            }
        }

        let avail = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
        let aspect = (rect.width() / rect.height().max(1.0)).max(0.1);
        let vp = self.camera.view_proj(aspect);

        let on_viewcube = ui
            .input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()))
            .is_some_and(|p| viewcube::viewcube_bounds(rect).contains(p));

        // Cancel smooth camera transition if user manually drags/orbits the viewport
        if !on_viewcube && response.dragged() {
            self.camera_transition = None;
        }

        // Keyboard shortcuts in 3D view (Ctrl+A select all, Esc clear)
        if !ui.ctx().egui_wants_keyboard_input() {
            let (esc_pressed, select_all) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.modifiers.command && i.key_pressed(egui::Key::A),
                )
            });
            if esc_pressed {
                self.selected_fixtures.clear();
                self.clear_object_selection();
                self.focus_preview.clear();
            } else if select_all {
                self.clear_object_selection();
                self.selected_fixtures = patch.fixtures.iter().map(|f| f.id.clone()).collect();
            }
        }
        let multi_mod = ui.input(|i| i.modifiers.shift || i.modifiers.command);

        // 3D interactions: Focus 3D when active with selected fixture(s), otherwise camera / selection
        let focus_selected: Vec<(String, [f32; 3])> = if self.focus_mode {
            self.selected_fixtures
                .iter()
                .filter_map(|sel| {
                    patch
                        .fixtures
                        .iter()
                        .find(|f| f.id == *sel)
                        .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                })
                .collect()
        } else {
            Vec::new()
        };

        let pick_3d_fixture = |pos: egui::Pos2| -> Option<String> {
            let mut best: Option<(String, f32)> = None;
            for f in &resolved_vec {
                if let Some(sp) = project_world_to_screen(vp, f.position, rect) {
                    let d = sp.distance(pos);
                    if d < 24.0 && best.as_ref().is_none_or(|(_, bd)| d < *bd) {
                        best = Some((f.id.clone(), d));
                    }
                }
            }
            best.map(|(id, _)| id)
        };

        if !focus_selected.is_empty() {
            let mode_3d = match self.plan_state.focus_mode {
                FocusMode::Parallel => FocusMode::Parallel,
                _ => FocusMode::Point,
            };
            let pointer_pos = response.interact_pointer_pos();
            if response.clicked_by(egui::PointerButton::Primary) && multi_mod {
                if let Some(id) = pointer_pos.and_then(pick_3d_fixture) {
                    if let Some(i) = self.selected_fixtures.iter().position(|s| s == &id) {
                        self.selected_fixtures.remove(i);
                    } else {
                        self.selected_fixtures.push(id);
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let Some(pos) = pointer_pos {
                    if let Some((orig, dir)) = self.camera.screen_ray(pos, rect) {
                        if let Some(hit) = ray_plane_z(orig, dir, self.focus_height_z) {
                            let updates =
                                compute_multi_focus_targets(&focus_selected, mode_3d, hit, None);
                            self.focus_preview = updates.clone();
                            self.send_focus_batch(&patch, &updates, false);
                        }
                    }
                }
            } else if response.drag_stopped_by(egui::PointerButton::Primary)
                || response.clicked_by(egui::PointerButton::Primary)
            {
                if let Some(pos) = pointer_pos {
                    if let Some((orig, dir)) = self.camera.screen_ray(pos, rect) {
                        if let Some(hit) = ray_plane_z(orig, dir, self.focus_height_z) {
                            let updates =
                                compute_multi_focus_targets(&focus_selected, mode_3d, hit, None);
                            self.focus_preview = updates.clone();
                            self.send_focus_batch(&patch, &updates, true);
                        }
                    }
                }
            }

            if response.dragged_by(egui::PointerButton::Secondary) {
                let d = response.drag_delta();
                if ui.input(|i| i.modifiers.shift) {
                    self.camera.pan([d.x, d.y]);
                } else {
                    self.camera.orbit([d.x, d.y]);
                }
            } else if response.dragged_by(egui::PointerButton::Middle) {
                let d = response.drag_delta();
                self.camera.pan([d.x, d.y]);
            }
        } else if !on_viewcube {
            if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let picked = pick_3d_fixture(pos);
                    if multi_mod {
                        if let Some(id) = picked {
                            if let Some(i) = self.selected_fixtures.iter().position(|s| s == &id) {
                                self.selected_fixtures.remove(i);
                            } else {
                                self.selected_fixtures.push(id);
                            }
                        }
                    } else {
                        self.selected_fixtures.clear();
                        if let Some(id) = picked {
                            self.selected_fixtures.push(id);
                        }
                    }
                }
            }
            if response.dragged_by(egui::PointerButton::Primary) {
                let d = response.drag_delta();
                if ui.input(|i| i.modifiers.shift) {
                    self.camera.pan([d.x, d.y]);
                } else {
                    self.camera.orbit([d.x, d.y]);
                }
            } else if response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Secondary)
            {
                let d = response.drag_delta();
                self.camera.pan([d.x, d.y]);
            }
        }

        if response.hovered() {
            let (scroll, zoom_delta, modifiers) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers));
            if (zoom_delta - 1.0).abs() > 1e-4 {
                self.camera.zoom_scale(zoom_delta);
            } else if scroll.length_sq() > 1e-4 {
                if modifiers.shift {
                    self.camera.pan([scroll.x, scroll.y]);
                } else if modifiers.ctrl || modifiers.command {
                    self.camera.zoom(scroll.y);
                } else if self.nav_mode == NavMode::Touchpad {
                    self.camera.orbit([scroll.x, scroll.y]);
                } else if scroll.y.abs() > 0.01 {
                    self.camera.zoom(scroll.y);
                }
            }
        }

        // Apply live Focus 3D preview & worklight beams so the user can aim any selected
        // fixture (patched or plot-only) even when DMX dimmer/shutter/RGB is at zero.
        for rf in &mut resolved_vec {
            if let Some((_, target)) = self.focus_preview.iter().find(|(id, _)| id == &rf.id) {
                rf.focus_point = *target;
                let dx = target[0] - rf.position[0];
                let dy = target[1] - rf.position[1];
                let dz = target[2] - rf.position[2];
                let len = (dx * dx + dy * dy + dz * dz).sqrt();
                if len > 1e-4 {
                    rf.direction = [dx / len, dy / len, dz / len];
                }
            }
            if !matches!(rf.shape, FixtureShape::Fogger | FixtureShape::Hazer)
                && self.selected_fixtures.iter().any(|s| s == &rf.id)
            {
                if self.focus_mode {
                    rf.intensity = rf.intensity.max(0.65);
                    if rf.color[0].max(rf.color[1]).max(rf.color[2]) < 0.05 {
                        rf.color = [1.0, 0.96, 0.88];
                    }
                } else if rf.channel_id.is_none() {
                    rf.intensity = rf.intensity.max(0.35);
                }
            }
        }
        if self.focus_mode && !self.selected_fixtures.is_empty() {
            stage.fog_density = stage.fog_density.max(0.25);
        }
        let resolved = Arc::new(resolved_vec);

        let selected_channel = self
            .selected_fixtures
            .last()
            .and_then(|sel| patch.fixtures.iter().find(|f| f.id == *sel))
            .and_then(|f| f.channel);
        let raw_scenery = self.source.scenery();
        let scenery_master_st = patch.resolve_layer(
            viz_core::LAYER_SCENERY,
            &self.plan_settings.active_layer,
            self.plan_settings.layer_options,
        );
        let include_mvr = self.show_scenery && scenery_master_st.visible;
        let visible_draperies: Vec<&viz_core::Drapery> = if self.plan_settings.show_drapery {
            patch
                .draperies
                .iter()
                .filter(|d| {
                    patch
                        .resolve_layer(
                            d.effective_layer(),
                            &self.plan_settings.active_layer,
                            self.plan_settings.layer_options,
                        )
                        .visible
                })
                .collect()
        } else {
            Vec::new()
        };
        let filtered_scenery = if !include_mvr && visible_draperies.is_empty() {
            let empty_key = 0u64;
            match &self.scenery_3d_cache {
                Some((k, cached)) if *k == empty_key => Arc::clone(cached),
                _ => {
                    let empty = Arc::new(Vec::new());
                    self.scenery_3d_cache = Some((empty_key, Arc::clone(&empty)));
                    empty
                }
            }
        } else {
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let mut h = DefaultHasher::new();
            include_mvr.hash(&mut h);
            (Arc::as_ptr(&raw_scenery) as usize).hash(&mut h);
            raw_scenery.len().hash(&mut h);
            let mut all_mvr_visible = include_mvr;
            if include_mvr {
                for m in raw_scenery.iter() {
                    let lid = m.effective_layer();
                    let vis = if lid == viz_core::LAYER_SCENERY {
                        true
                    } else {
                        patch
                            .resolve_layer(
                                lid,
                                &self.plan_settings.active_layer,
                                self.plan_settings.layer_options,
                            )
                            .visible
                    };
                    vis.hash(&mut h);
                    if !vis {
                        all_mvr_visible = false;
                    }
                }
            }
            visible_draperies.len().hash(&mut h);
            for d in &visible_draperies {
                d.uid.hash(&mut h);
                d.kind.hash(&mut h);
                d.x1.to_bits().hash(&mut h);
                d.y1.to_bits().hash(&mut h);
                d.x2.to_bits().hash(&mut h);
                d.y2.to_bits().hash(&mut h);
                d.z_top.to_bits().hash(&mut h);
                d.height.to_bits().hash(&mut h);
                d.pleated.hash(&mut h);
                d.pleat_depth.to_bits().hash(&mut h);
                d.opening.to_bits().hash(&mut h);
                d.color.hash(&mut h);
                d.opacity.to_bits().hash(&mut h);
            }
            if all_mvr_visible && visible_draperies.is_empty() {
                self.scenery_3d_cache = None;
                raw_scenery
            } else {
                let key = h.finish().max(1);
                match &self.scenery_3d_cache {
                    Some((k, cached)) if *k == key => Arc::clone(cached),
                    _ => {
                        let mut kept: Vec<viz_core::SceneryMesh> = if include_mvr {
                            raw_scenery
                                .iter()
                                .filter(|m| {
                                    let lid = m.effective_layer();
                                    lid == viz_core::LAYER_SCENERY
                                        || patch
                                            .resolve_layer(
                                                lid,
                                                &self.plan_settings.active_layer,
                                                self.plan_settings.layer_options,
                                            )
                                            .visible
                                })
                                .cloned()
                                .collect()
                        } else {
                            Vec::new()
                        };
                        for d in &visible_draperies {
                            kept.push(viz_render::mesh::build_drapery_mesh(d));
                        }
                        let arc = Arc::new(kept);
                        self.scenery_3d_cache = Some((key, Arc::clone(&arc)));
                        arc
                    }
                }
            }
        };
        let has_3d_scenery = !filtered_scenery.is_empty();
        let scene = RenderScene {
            camera: self.camera.clone(),
            stage,
            fixtures: resolved.clone(),
            selected_channel,
            aspect,
            gobo_images: self.source.gobo_images(),
            scenery: filtered_scenery,
            show_scenery: has_3d_scenery,
            fixture_models: self.source.fixture_models(),
            model_quality: self.model_quality,
            pipes: Arc::new(all_3d_pipes(&patch)),
            shadow_quality: self.shadow_quality,
        };
        ui.painter().add(paint_callback(rect, scene));

        let painter = ui.painter_at(rect);
        if self.show_labels {
            for f in resolved.iter() {
                let pos = [f.position[0], f.position[1], f.position[2] + 0.35];
                if let Some(sp) = project_world_to_screen(vp, pos, rect) {
                    let is_sel = self.selected_fixtures.iter().any(|s| s == &f.id);
                    let color = if is_sel {
                        egui::Color32::from_rgb(130, 195, 255)
                    } else if f.channel_id.is_none() {
                        egui::Color32::from_rgb(120, 200, 215)
                    } else {
                        egui::Color32::from_gray(220)
                    };
                    let lbl = match f.channel_id {
                        Some(ch) => format!("#{ch}"),
                        None => f.name.clone(),
                    };
                    painter.text(
                        sp,
                        egui::Align2::CENTER_BOTTOM,
                        lbl,
                        egui::FontId::monospace(11.0),
                        color,
                    );
                }
            }
            for fp in &patch.focus_points {
                if let Some(sp) = project_world_to_screen(vp, fp.pos(), rect) {
                    let rgb = viz_render::math::parse_hex_color(&fp.color);
                    let col = egui::Color32::from_rgb(
                        (rgb[0] * 255.0) as u8,
                        (rgb[1] * 255.0) as u8,
                        (rgb[2] * 255.0) as u8,
                    );
                    let st = egui::Stroke::new(1.4, col);
                    painter.circle_stroke(sp, 6.0, st);
                    painter.line_segment(
                        [sp + egui::vec2(-8.0, 0.0), sp + egui::vec2(8.0, 0.0)],
                        st,
                    );
                    painter.line_segment(
                        [sp + egui::vec2(0.0, -8.0), sp + egui::vec2(0.0, 8.0)],
                        st,
                    );
                    painter.text(
                        sp + egui::vec2(0.0, -9.0),
                        egui::Align2::CENTER_BOTTOM,
                        &fp.name,
                        egui::FontId::proportional(10.5),
                        col,
                    );
                }
            }
        }

        // Visual markers for all selected fixtures' focus targets
        let multi_sel = self.selected_fixtures.len() > 1;
        for sel_id in &self.selected_fixtures {
            if let Some(f) = resolved.iter().find(|f| f.id == *sel_id) {
                let target = self
                    .focus_preview
                    .iter()
                    .find(|(id, _)| id == sel_id)
                    .map(|(_, p)| *p)
                    .unwrap_or(f.focus_point);
                if let (Some(p_src), Some(p_tgt)) = (
                    project_world_to_screen(vp, f.position, rect),
                    project_world_to_screen(vp, target, rect),
                ) {
                    let accent = egui::Color32::from_rgb(255, 200, 80);
                    painter.line_segment([p_src, p_tgt], egui::Stroke::new(1.5, accent));
                    painter.circle_stroke(p_tgt, 6.0, egui::Stroke::new(1.8, accent));
                    if !multi_sel || self.selected_fixtures.last() == Some(sel_id) {
                        painter.text(
                            p_tgt + egui::vec2(10.0, -8.0),
                            egui::Align2::LEFT_BOTTOM,
                            format!("({:.2}, {:.2}, {:.2})", target[0], target[1], target[2]),
                            egui::FontId::monospace(10.5),
                            accent,
                        );
                    }
                }
            }
        }
        // Interactive 3D ViewCube overlay (top-right corner)
        viewcube::show_viewcube(ui, rect, &mut self.camera, &mut self.camera_transition);
    }

    fn plan_2d(&mut self, ui: &mut egui::Ui) {
        self.plan_settings.page_paper = self.export_paper;
        self.plan_settings.page_scale_denom = match self.export_scale {
            ExportScale::Auto => None,
            ExportScale::Fixed(d) => Some(d),
        };
        let patch = self.source.patch();
        // Poll async file picker for underlay import
        if let Some(rx) = &self.underlay_pick_rx {
            if let Ok(picked) = rx.try_recv() {
                self.underlay_pick_rx = None;
                if let Some(path) = picked {
                    if let Some(parent) = path.parent() {
                        self.export_last_dir = Some(parent.to_path_buf());
                    }
                    let path_str = path.to_string_lossy().into_owned();
                    let is_vec = is_cad_vector_path(&path_str);
                    let ul = viz_core::PlanUnderlay {
                        path: path_str,
                        page: 1,
                        dpi: 200,
                        origin: [0.0, 0.0],
                        scale_x: if is_vec { 1.0 } else { 0.01 },
                        scale_y: if is_vec { 1.0 } else { 0.01 },
                        rotation_deg: 0.0,
                        invert: !is_vec && !self.plan_settings.paper_theme,
                        grayscale: !is_vec,
                        hidden_dxf_layers: Vec::new(),
                    };
                    self.underlay_auto_fit_pending = true;
                    self.set_underlay(Some(ul));
                }
            }
        }
        // Sync underlay texture / vector cache with current patch config
        if let Some(info) = self.underlay_rt.sync(ui.ctx(), patch.underlay.as_ref()) {
            if self.underlay_auto_fit_pending {
                self.underlay_auto_fit_pending = false;
                if let Some(mut ul) = patch.underlay.clone() {
                    let s = match info {
                        UnderlayLoadInfo::Raster { width, .. } => {
                            initial_scale_for_stage(width, patch.stage.width)
                        }
                        UnderlayLoadInfo::Vector {
                            meters_per_unit,
                            default_hidden_layers,
                        } => {
                            ul.hidden_dxf_layers = default_hidden_layers;
                            meters_per_unit
                        }
                    };
                    ul.scale_x = s;
                    ul.scale_y = s;
                    self.set_underlay(Some(ul));
                }
            }
        }
        let patch = self.source.patch();
        let dxf_gpu_cache = patch.underlay.as_ref().and_then(|ul| {
            let base_ink = if ul.invert {
                if self.plan_settings.paper_theme {
                    egui::Color32::from_rgb(195, 200, 210)
                } else {
                    egui::Color32::from_rgb(45, 50, 58)
                }
            } else if self.plan_settings.paper_theme {
                egui::Color32::from_rgb(70, 74, 82)
            } else {
                egui::Color32::from_rgb(150, 158, 175)
            };
            self.underlay_rt
                .sync_dxf_display_list(ul, self.plan_settings.paper_theme, base_ink)
        });
        let underlay_tex = self.underlay_rt.texture.as_ref().and_then(|t| {
            self.underlay_rt
                .image_size()
                .map(|(w, h)| (t.id(), [w, h]))
        });
        let underlay_dxf = self.underlay_rt.dxf_plan();
        let scenery = self.source.scenery();
        let fixture_models = self.source.fixture_models();
        let resolved = if self.plan_settings.show_live_fill {
            evaluate_fixtures(
                &patch,
                self.start_time.elapsed().as_secs_f32(),
                |u| self.source.universe(u),
            )
        } else {
            Vec::new()
        };
        let insert_entry = patch
            .catalog
            .get(self.insert_catalog_idx)
            .or_else(|| patch.catalog.first());
        let plan_action = show_plan_2d(
            ui,
            &mut self.plan_camera,
            &self.plan_settings,
            &mut self.plan_state,
            &patch,
            &resolved,
            &scenery,
            &fixture_models,
            self.model_quality,
            insert_entry,
            self.selected_pipe_uid.as_deref(),
            self.selected_drapery_uid.as_deref(),
            self.selected_focus_point_uid.as_deref(),
            self.selected_annotation_uid.as_deref(),
            underlay_tex,
            underlay_dxf,
            dxf_gpu_cache,
            &mut self.selected_fixtures,
            &mut self.plan_fit_requested,
        );
        if !self.selected_fixtures.is_empty() {
            self.clear_object_selection();
        }
        if let Some(action) = plan_action {
            match action {
                PlanAction::SetPositions { updates, commit } => {
                    for (fixture_id, position) in updates {
                        if let Some(f) = patch.fixtures.iter().find(|f| f.id == fixture_id).cloned()
                        {
                            self.send_fixture_transform(
                                &f,
                                Some(position),
                                None,
                                None,
                                None,
                                None,
                                None,
                                commit,
                            );
                        }
                    }
                }
                PlanAction::SetFocus { updates, commit } => {
                    self.send_focus_batch(&patch, &updates, commit);
                }
                PlanAction::InsertFixture {
                    position,
                    focus_point,
                    orientation,
                } => {
                    let entry = patch
                        .catalog
                        .get(self.insert_catalog_idx)
                        .or_else(|| patch.catalog.first());
                    let (mfr, model, mode, beam_angle, beam_ratio) = match entry {
                        Some(c) => (
                            c.manufacturer.clone(),
                            c.model.clone(),
                            (!c.mode.is_empty()).then(|| c.mode.clone()),
                            Some(c.beam_angle),
                            Some(c.beam_ratio),
                        ),
                        None => (
                            "Generic".to_string(),
                            "PAR 64 CP62 (MFL)".to_string(),
                            Some("8-bit".to_string()),
                            Some(11.0),
                            Some(2.18),
                        ),
                    };
                    self.source.send_command(VizCommand::PlotAdd {
                        manufacturer: mfr,
                        model,
                        mode,
                        label: None,
                        position,
                        focus_point,
                        focus_point_uid: None,
                        orientation,
                        beam_angle,
                        beam_ratio,
                        beam_rotation: None,
                        gel: None,
                        layer: self.active_layer_for_new_fixture(),
                    });
                }
                PlanAction::InsertFixturesBatch { positions } => {
                    if !positions.is_empty() {
                        let entry = patch
                            .catalog
                            .get(self.insert_catalog_idx)
                            .or_else(|| patch.catalog.first());
                        let (mfr, model, mode, beam_angle, beam_ratio) = match entry {
                            Some(c) => (
                                c.manufacturer.clone(),
                                c.model.clone(),
                                (!c.mode.is_empty()).then(|| c.mode.clone()),
                                Some(c.beam_angle),
                                Some(c.beam_ratio),
                            ),
                            None => (
                                "Generic".to_string(),
                                "PAR 64 CP62 (MFL)".to_string(),
                                Some("8-bit".to_string()),
                                Some(11.0),
                                Some(2.18),
                            ),
                        };
                        self.source.send_command(VizCommand::PlotAddBatch {
                            manufacturer: mfr,
                            model,
                            mode,
                            positions,
                            beam_angle,
                            beam_ratio,
                            gel: None,
                            layer: self.active_layer_for_new_fixture(),
                        });
                    }
                }
                PlanAction::InsertPipe { p0, p1 } => {
                    let idx = patch.pipes.len() + 1;
                    self.source.send_command(VizCommand::PipeAdd {
                        name: Some(format!("Pipe {idx}")),
                        x_min: p0[0],
                        x_max: p1[0],
                        y: p0[1],
                        z: p0[2],
                        y2: ((p1[1] - p0[1]).abs() > 1e-4).then_some(p1[1]),
                        z2: ((p1[2] - p0[2]).abs() > 1e-4).then_some(p1[2]),
                        layer: self.active_layer_for_new_fixture(),
                    });
                    self.plan_settings.show_pipes = true;
                }
                PlanAction::InsertDrapery {
                    x1,
                    y1,
                    x2,
                    y2,
                    kind,
                    z_top,
                    height,
                    pleated,
                    color,
                    opacity,
                    mirror_pair,
                } => {
                    let idx = patch.draperies.len() + 1;
                    let layer = if self.plan_settings.active_layer == viz_core::LAYER_DRAPERY {
                        None
                    } else {
                        patch
                            .effective_layers()
                            .iter()
                            .find(|l| {
                                l.id == self.plan_settings.active_layer
                                    && !l.locked
                                    && !l.builtin
                            })
                            .map(|l| l.id.clone())
                    };
                    let base_name = if mirror_pair {
                        format!("{} SL {idx}", kind.label())
                    } else {
                        format!("{} {idx}", kind.label())
                    };
                    self.source.send_command(VizCommand::DraperyAdd {
                        name: Some(base_name),
                        kind: Some(kind),
                        x1,
                        y1,
                        x2,
                        y2,
                        z_top: Some(z_top),
                        height: Some(height),
                        pleated: Some(pleated),
                        pleat_depth: None,
                        opening: None,
                        color: Some(color.clone()),
                        opacity: Some(opacity),
                        layer: layer.clone(),
                    });
                    if mirror_pair {
                        self.source.send_command(VizCommand::DraperyAdd {
                            name: Some(format!("{} SR {idx}", kind.label())),
                            kind: Some(kind),
                            x1: -x2,
                            y1: y2,
                            x2: -x1,
                            y2: y1,
                            z_top: Some(z_top),
                            height: Some(height),
                            pleated: Some(pleated),
                            pleat_depth: None,
                            opening: None,
                            color: Some(color),
                            opacity: Some(opacity),
                            layer,
                        });
                    }
                    self.plan_settings.show_drapery = true;
                }
                PlanAction::SelectDrapery { uid } => {
                    self.clear_object_selection();
                    self.selected_drapery_uid = uid;
                }
                PlanAction::MoveDrapery {
                    uid,
                    x1,
                    y1,
                    x2,
                    y2,
                    commit,
                } => {
                    self.selected_drapery_uid = Some(uid.clone());
                    self.selected_pipe_uid = None;
                    if let Some(mut cur) = patch.draperies.iter().find(|d| d.uid == uid).cloned() {
                        cur.x1 = x1;
                        cur.y1 = y1;
                        cur.x2 = x2;
                        cur.y2 = y2;
                        self.source.apply_drapery_local(cur);
                    }
                    self.send_throttled(
                        VizCommand::DraperyUpdate {
                            uid,
                            name: None,
                            kind: None,
                            x1: Some(x1),
                            y1: Some(y1),
                            x2: Some(x2),
                            y2: Some(y2),
                            z_top: None,
                            height: None,
                            pleated: None,
                            pleat_depth: None,
                            opening: None,
                            color: None,
                            opacity: None,
                            layer: None,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::DeleteDrapery { uid } => {
                    self.source.apply_drapery_delete_local(&uid);
                    self.source.send_command(VizCommand::DraperyDelete { uid });
                    self.selected_drapery_uid = None;
                    self.drapery_synced_uid = None;
                }
                PlanAction::InsertFocusPoint { pos } => {
                    let next_name = format!("FP {}", patch.focus_points.len() + 1);
                    self.source.send_command(VizCommand::FocusPointAdd {
                        name: Some(next_name),
                        x: pos[0],
                        y: pos[1],
                        z: pos[2].max(0.0),
                        radius: None,
                        color: None,
                        layer: Some(viz_core::LAYER_LIGHTING.to_string()),
                    });
                }
                PlanAction::SelectFocusPoint { uid } => {
                    self.clear_object_selection();
                    self.selected_focus_point_uid = uid;
                }
                PlanAction::MoveFocusPoint { uid, pos, commit } => {
                    self.selected_focus_point_uid = Some(uid.clone());
                    self.selected_pipe_uid = None;
                    self.selected_drapery_uid = None;
                    if let Some(mut cur) =
                        patch.focus_points.iter().find(|fp| fp.uid == uid).cloned()
                    {
                        cur.x = pos[0];
                        cur.y = pos[1];
                        cur.z = pos[2].max(0.0);
                        self.source.apply_focus_point_local(cur);
                    }
                    self.send_throttled(
                        VizCommand::FocusPointUpdate {
                            uid,
                            name: None,
                            x: Some(pos[0]),
                            y: Some(pos[1]),
                            z: Some(pos[2].max(0.0)),
                            radius: None,
                            color: None,
                            layer: None,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::DeleteFocusPoint { uid } => {
                    self.source.apply_focus_point_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::FocusPointDelete { uid });
                    self.selected_focus_point_uid = None;
                    self.fp_synced_uid = None;
                }
                PlanAction::LinkFixturesToFocusPoint {
                    fixture_ids,
                    focus_point_uid,
                    focus_pos,
                } => {
                    for fid in fixture_ids {
                        if let Some(f) = patch.fixtures.iter().find(|f| f.id == fid).cloned() {
                            self.send_fixture_focus_link(
                                &f,
                                focus_point_uid.clone(),
                                Some(focus_pos),
                            );
                        }
                    }
                }
                PlanAction::InsertAnnotation {
                    kind,
                    points,
                    offset,
                    diameter,
                    elevation_z,
                    text,
                    projection,
                } => {
                    self.source.send_command(VizCommand::AnnotationAdd {
                        kind,
                        points,
                        offset: Some(offset),
                        diameter: Some(diameter),
                        elevation_z,
                        text: (!text.is_empty()).then_some(text),
                        projection,
                        color: None,
                        layer: Some(viz_core::LAYER_ANNOTATIONS.to_string()),
                    });
                }
                PlanAction::SelectAnnotation { uid } => {
                    self.clear_object_selection();
                    self.selected_annotation_uid = uid;
                }
                PlanAction::MoveAnnotation {
                    uid,
                    points,
                    commit,
                } => {
                    self.selected_annotation_uid = Some(uid.clone());
                    self.selected_pipe_uid = None;
                    self.selected_drapery_uid = None;
                    self.selected_focus_point_uid = None;
                    if let Some(mut cur) =
                        patch.annotations.iter().find(|a| a.uid == uid).cloned()
                    {
                        cur.points = points.clone();
                        self.source.apply_annotation_local(cur);
                    }
                    self.send_throttled(
                        VizCommand::AnnotationUpdate {
                            uid,
                            points: Some(points),
                            offset: None,
                            diameter: None,
                            elevation_z: None,
                            text: None,
                            color: None,
                            layer: None,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::DeleteAnnotation { uid } => {
                    self.source.apply_annotation_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::AnnotationDelete { uid });
                    self.selected_annotation_uid = None;
                    self.ann_synced_uid = None;
                }
                PlanAction::ClearSelection => {
                    self.selected_fixtures.clear();
                    self.clear_object_selection();
                    self.oip_synced_id = None;
                }
                PlanAction::NumberFixture { fixture_id } => {
                    if let Some(uid) = fixture_id.strip_prefix("plot:") {
                        let ch = self.plan_state.number_next.max(1);
                        let step = self.plan_state.number_step.max(1);
                        self.source.send_command(VizCommand::PlotAssignBatch {
                            uids: vec![uid.to_string()],
                            start: ch,
                            step,
                            skip_occupied: self.plan_state.number_skip_occupied,
                        });
                        self.plan_state.number_next = ch.saturating_add(step);
                    }
                }
                PlanAction::DuplicateSelected { fixture_ids } => {
                    for fid in fixture_ids {
                        if let Some(f) = patch.fixtures.iter().find(|f| f.id == fid).cloned() {
                            self.duplicate_fixture_as_plot(&f);
                        }
                    }
                }
                PlanAction::DeleteSelected { fixture_ids } => {
                    for fid in &fixture_ids {
                        if let Some(uid) = fid.strip_prefix("plot:") {
                            self.source.send_command(VizCommand::PlotDelete {
                                uid: uid.to_string(),
                            });
                        }
                    }
                    self.selected_fixtures
                        .retain(|id| !fixture_ids.iter().any(|del| del == id));
                }
                PlanAction::SelectPipe { uid } => {
                    self.clear_object_selection();
                    self.selected_pipe_uid = uid;
                }
                PlanAction::MovePipe {
                    uid,
                    p0,
                    p1,
                    commit,
                } => {
                    self.selected_pipe_uid = Some(uid.clone());
                    self.source
                        .apply_pipe_local(&uid, p0, p1, self.pipe_move_fixtures);
                    self.send_throttled(
                        VizCommand::PipeUpdate {
                            uid,
                            name: None,
                            x_min: Some(p0[0]),
                            x_max: Some(p1[0]),
                            y: Some(p0[1]),
                            z: Some(p0[2]),
                            y2: Some(p1[1]),
                            z2: Some(p1[2]),
                            layer: None,
                            move_fixtures: self.pipe_move_fixtures,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::UnderlayCalibratePoints { p1, p2 } => {
                    let measured = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
                    self.underlay_calib_dist_m = (measured * 100.0).round() / 100.0;
                    if self.underlay_calib_dist_m < 0.05 {
                        self.underlay_calib_dist_m = 10.0;
                    }
                    self.underlay_calib_dialog = Some((p1, p2));
                }
                PlanAction::UnderlayAlignHorizontal { p1, p2 } => {
                    if let Some(mut ul) = patch.underlay.clone() {
                        ul.rotation_deg = align_horizontal_from_two_points(&ul, p1, p2);
                        self.set_underlay(Some(ul));
                    }
                }
                PlanAction::UnderlaySetOrigin { point } => {
                    if let Some(mut ul) = patch.underlay.clone() {
                        ul.origin = shift_origin_to_world_zero(&ul, point);
                        self.set_underlay(Some(ul));
                    }
                }
                PlanAction::UnderlayMove { origin, commit } => {
                    if let Some(mut ul) = patch.underlay.clone() {
                        ul.origin = origin;
                        if commit {
                            self.set_underlay(Some(ul));
                        } else {
                            self.source.apply_underlay_local(Some(ul));
                        }
                    }
                }
            }
        }
    }

    fn underlay_calibrate_dialog(&mut self, ctx: &egui::Context) {
        let Some((p1, p2)) = self.underlay_calib_dialog else {
            return;
        };
        let measured = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Calibrate Underlay Scale")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("Measured on plan: {measured:.2} m"));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Real distance:");
                    let r = ui.add(
                        egui::DragValue::new(&mut self.underlay_calib_dist_m)
                            .speed(0.05)
                            .range(0.05..=500.0)
                            .fixed_decimals(2)
                            .suffix(" m"),
                    );
                    if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        apply = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label("Axis:");
                    for ax in [
                        CalibrateAxis::Uniform,
                        CalibrateAxis::XOnly,
                        CalibrateAxis::YOnly,
                    ] {
                        ui.selectable_value(&mut self.underlay_calib_axis, ax, ax.label());
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            let patch = self.source.patch();
            if let Some(mut ul) = patch.underlay.clone() {
                let (sx, sy) = calibrate_scale_from_two_points(
                    &ul,
                    p1,
                    p2,
                    self.underlay_calib_dist_m,
                    self.underlay_calib_axis,
                );
                ul.scale_x = sx;
                ul.scale_y = sy;
                self.set_underlay(Some(ul));
            }
            self.underlay_calib_dialog = None;
        } else if cancel || !open {
            self.underlay_calib_dialog = None;
        }
    }

    fn export_svg_dialog(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.export_save_rx {
            match rx.try_recv() {
                Ok(Ok(Some(path))) => {
                    if let Some(parent) = path.parent() {
                        if parent.is_dir() {
                            self.export_last_dir = Some(parent.to_path_buf());
                        }
                    }
                    self.export_status = Some((true, format!("Saved: {}", path.display())));
                    self.export_save_rx = None;
                }
                Ok(Ok(None)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.export_save_rx = None;
                }
                Ok(Err(e)) => {
                    self.export_status = Some((false, format!("Error: {e}")));
                    self.export_save_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if !self.export_dialog_open {
            return;
        }
        let mut open = self.export_dialog_open;
        egui::Window::new("Export Lighting Plot")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(360.0)
            .show(ctx, |ui| {
                egui::Grid::new("export_plot_grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label("Format:");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.export_format, ExportFormat::Pdf, "PDF");
                            ui.selectable_value(&mut self.export_format, ExportFormat::Svg, "SVG");
                        });
                        ui.end_row();

                        if self.export_format == ExportFormat::Pdf {
                            ui.label("Pages:");
                            ui.checkbox(
                                &mut self.export_all_views,
                                "All views (Top + Front + Side)",
                            );
                            ui.end_row();
                        }

                        ui.label("Paper:");
                        ui.horizontal(|ui| {
                            for (p, lbl) in [
                                (Paper::A4, "A4"),
                                (Paper::A3, "A3"),
                                (Paper::A2, "A2"),
                                (Paper::A1, "A1"),
                                (Paper::A0, "A0"),
                            ] {
                                ui.selectable_value(&mut self.export_paper, p, lbl);
                            }
                        });
                        ui.end_row();

                        ui.label("Scale:");
                        ui.horizontal(|ui| {
                            for sc in [
                                ExportScale::Auto,
                                ExportScale::Fixed(25),
                                ExportScale::Fixed(50),
                                ExportScale::Fixed(100),
                                ExportScale::Fixed(200),
                            ] {
                                ui.selectable_value(&mut self.export_scale, sc, sc.label());
                            }
                        });
                        ui.end_row();

                        ui.label("Title:");
                        ui.text_edit_singleline(&mut self.export_title_block.title);
                        ui.end_row();

                        ui.label("Venue:");
                        ui.text_edit_singleline(&mut self.export_title_block.venue);
                        ui.end_row();

                        ui.label("Designer:");
                        ui.text_edit_singleline(&mut self.export_title_block.designer);
                        ui.end_row();

                        ui.label("Date:");
                        ui.text_edit_singleline(&mut self.export_title_block.date);
                        ui.end_row();

                        ui.label("Angles:");
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.plan_settings.show_angles, "Show");
                            egui::ComboBox::from_id_salt("export_tilt_conv")
                                .selected_text(self.plan_settings.tilt_convention.short_label())
                                .width(140.0)
                                .show_ui(ui, |ui| {
                                    for c in [
                                        TiltConvention::FromHorizontal,
                                        TiltConvention::FromVertical,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.plan_settings.tilt_convention,
                                            c,
                                            c.short_label(),
                                        );
                                    }
                                });
                        });
                        ui.end_row();
                        ui.label("Gel Cut List:");
                        let gel_mode_lbl = match self.export_gel_cut_list {
                            GelCutListMode::Auto => "Auto (on plot / dedicated page)",
                            GelCutListMode::DedicatedPage => "Dedicated PDF page",
                            GelCutListMode::Off => "Off",
                        };
                        egui::ComboBox::from_id_salt("export_gel_cut_mode")
                            .selected_text(gel_mode_lbl)
                            .width(210.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.export_gel_cut_list,
                                    GelCutListMode::Auto,
                                    "Auto (on plot / dedicated page)",
                                );
                                ui.selectable_value(
                                    &mut self.export_gel_cut_list,
                                    GelCutListMode::DedicatedPage,
                                    "Dedicated PDF page",
                                );
                                ui.selectable_value(
                                    &mut self.export_gel_cut_list,
                                    GelCutListMode::Off,
                                    "Off",
                                );
                            });
                        ui.end_row();
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    let saving = self.export_save_rx.is_some();
                    let save_label = match self.export_format {
                        ExportFormat::Pdf => "Save PDF…",
                        ExportFormat::Svg => "Save SVG…",
                    };
                    if ui
                        .add_enabled(!saving, egui::Button::new(save_label))
                        .clicked()
                    {
                        let patch = self.source.patch();
                        let scenery = self.source.scenery();
                        let gdtf_models = if self.plan_settings.use_gdtf_symbols {
                            let all = self.source.fixture_models();
                            let mut map = std::collections::HashMap::new();
                            for f in &patch.fixtures {
                                if let Some(g) = &f.gdtf {
                                    if !map.contains_key(g) {
                                        if let Some(m) = all
                                            .get(&(g.clone(), self.model_quality))
                                            .or_else(|| {
                                                all.get(&(
                                                    g.clone(),
                                                    FixtureModelQuality::Standard,
                                                ))
                                            })
                                        {
                                            map.insert(g.clone(), m.clone());
                                        }
                                    }
                                }
                            }
                            map
                        } else {
                            std::collections::HashMap::new()
                        };
                        let opts = ExportOptions {
                            paper: self.export_paper,
                            scale: self.export_scale,
                            projection: self.plan_settings.projection,
                            title_block: self.export_title_block.clone(),
                            show_channel: self.plan_settings.show_channel,
                            show_address: self.plan_settings.show_address,
                            show_gel: self.plan_settings.show_gel,
                            show_z_height: self.plan_settings.show_z_height,
                            show_angles: self.plan_settings.show_angles,
                            tilt_convention: self.plan_settings.tilt_convention,
                            show_focus_lines: self.plan_settings.show_focus_lines,
                            show_pipes: self.plan_settings.show_pipes,
                            show_scenery: self.plan_settings.show_scenery,
                            show_drapery: self.plan_settings.show_drapery,
                            show_summary: self.plan_settings.show_summary,
                            gel_cut_list: self.export_gel_cut_list,
                            gdtf_models,
                        };
                        let fmt = self.export_format;
                        let payload: Vec<u8> = match fmt {
                            ExportFormat::Pdf => {
                                if self.export_all_views {
                                    render_plan_pdf_pages(
                                        &patch,
                                        &scenery,
                                        &opts,
                                        &[
                                            PlanProjection::Top,
                                            PlanProjection::Front,
                                            PlanProjection::Side,
                                        ],
                                    )
                                } else {
                                    render_plan_pdf(&patch, &scenery, &opts)
                                }
                            }
                            ExportFormat::Svg => render_plan_svg(&patch, &scenery, &opts).into_bytes(),
                        };
                        let ext = match fmt {
                            ExportFormat::Pdf => "pdf",
                            ExportFormat::Svg => "svg",
                        };
                        let suggested = default_export_filename(&self.export_title_block.title, ext);
                        let last_dir = self.export_last_dir.clone();
                        let (tx, rx) = mpsc::channel();
                        self.export_save_rx = Some(rx);
                        self.export_status = None;
                        std::thread::spawn(move || {
                            let mut dialog = rfd::FileDialog::new().set_file_name(&suggested);
                            if let Some(dir) = last_dir {
                                if dir.is_dir() {
                                    dialog = dialog.set_directory(dir);
                                }
                            }
                            dialog = match fmt {
                                ExportFormat::Pdf => dialog.add_filter("PDF document", &["pdf"]),
                                ExportFormat::Svg => dialog.add_filter("SVG vector", &["svg"]),
                            };
                            let result = match dialog.save_file() {
                                Some(mut path) => {
                                    if path.extension().is_none() {
                                        path.set_extension(ext);
                                    }
                                    match std::fs::write(&path, payload) {
                                        Ok(()) => Ok(Some(path)),
                                        Err(e) => Err(e.to_string()),
                                    }
                                }
                                None => Ok(None),
                            };
                            let _ = tx.send(result);
                        });
                    }
                    if ui.button("Close").clicked() {
                        self.export_dialog_open = false;
                    }
                });

                if let Some((ok, msg)) = &self.export_status {
                    let color = if *ok {
                        egui::Color32::from_rgb(80, 200, 120)
                    } else {
                        egui::Color32::from_rgb(220, 90, 90)
                    };
                    ui.colored_label(color, msg);
                }
            });
        self.export_dialog_open = open && self.export_dialog_open;
    }

    fn black_box_dialog(&mut self, ctx: &egui::Context) {
        if !self.black_box_open {
            return;
        }
        let mut open = self.black_box_open;
        let mut generate = false;
        let patch = self.source.patch();
        let stage_w = patch.stage.width.max(4.0);
        let stage_d = patch.stage.depth.max(4.0);
        egui::Window::new("Black Box Masking Generator")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(300.0)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Stage: {:.1} m × {:.1} m (places items on Drapery layer)",
                    stage_w, stage_d
                ));
                ui.add_space(6.0);
                egui::Grid::new("black_box_grid")
                    .num_columns(2)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        ui.label("Leg pairs:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_pairs)
                                .speed(0.1)
                                .range(1..=8),
                        );
                        ui.end_row();

                        ui.label("Leg width:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_leg_w)
                                .speed(0.1)
                                .range(0.5..=6.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();

                        ui.label("Trim Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_trim_z)
                                .speed(0.1)
                                .range(3.0..=20.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();

                        ui.label("Border drop:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_border_drop)
                                .speed(0.1)
                                .range(0.5..=4.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.checkbox(&mut self.black_box_backdrop, "Include Black Backdrop");
                ui.checkbox(&mut self.black_box_cyc, "Include Cyclorama (white)");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Generate").clicked() {
                        generate = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.black_box_open = false;
                    }
                });
            });
        if generate {
            let half_w = stage_w * 0.5;
            let half_d = stage_d * 0.5;
            let leg_w = self.black_box_leg_w.min(half_w * 0.8);
            let pairs = self.black_box_pairs.clamp(1, 8);
            let y_front = -half_d + 1.0;
            let y_back = (half_d - 1.2).max(y_front + 0.5);
            for i in 0..pairs {
                let t = if pairs == 1 {
                    0.5
                } else {
                    i as f32 / (pairs - 1) as f32
                };
                let y = y_front + t * (y_back - y_front);
                let num = i + 1;
                // SL Leg (-X)
                self.source.send_command(VizCommand::DraperyAdd {
                    name: Some(format!("Leg SL {num}")),
                    kind: Some(viz_core::DraperyKind::Leg),
                    x1: -half_w,
                    y1: y,
                    x2: -half_w + leg_w,
                    y2: y,
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
                // SR Leg (+X)
                self.source.send_command(VizCommand::DraperyAdd {
                    name: Some(format!("Leg SR {num}")),
                    kind: Some(viz_core::DraperyKind::Leg),
                    x1: half_w - leg_w,
                    y1: y,
                    x2: half_w,
                    y2: y,
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
                // Matching overhead Border just downstage of the leg pair
                self.source.send_command(VizCommand::DraperyAdd {
                    name: Some(format!("Border {num}")),
                    kind: Some(viz_core::DraperyKind::Border),
                    x1: -half_w,
                    y1: y - 0.15,
                    x2: half_w,
                    y2: y - 0.15,
                    z_top: Some(self.black_box_trim_z + 0.5),
                    height: Some(self.black_box_border_drop),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            if self.black_box_backdrop {
                self.source.send_command(VizCommand::DraperyAdd {
                    name: Some("Backdrop".into()),
                    kind: Some(viz_core::DraperyKind::Curtain),
                    x1: -half_w,
                    y1: half_d - 0.5,
                    x2: half_w,
                    y2: half_d - 0.5,
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            if self.black_box_cyc {
                self.source.send_command(VizCommand::DraperyAdd {
                    name: Some("Cyclorama".into()),
                    kind: Some(viz_core::DraperyKind::Cyc),
                    x1: -half_w,
                    y1: half_d - 0.15,
                    x2: half_w,
                    y2: half_d - 0.15,
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
                    pleated: Some(false),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#e8e8ec".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            self.plan_settings.show_drapery = true;
            self.black_box_open = false;
        }
        self.black_box_open = open && self.black_box_open;
    }

    fn gel_picker_dialog(&mut self, ctx: &egui::Context) {
        if !self.gel_picker_open {
            return;
        }
        let mut open = self.gel_picker_open;
        let mut chosen_gel: Option<String> = None;
        let mut append_gel: Option<String> = None;
        let mut remove_idx: Option<usize> = None;

        // Shared active gel stack across selection (when all selected share the same gel)
        let shared_gel: Option<String> = {
            let patch = self.source.patch();
            let mut gels = self
                .selected_fixtures
                .iter()
                .filter_map(|id| patch.fixtures.iter().find(|f| &f.id == id))
                .map(|f| f.gel.as_str());
            gels.next().and_then(|first| {
                if !first.is_empty() && gels.all(|g| g == first) {
                    Some(first.to_string())
                } else {
                    None
                }
            })
        };

        egui::Window::new("Gel Swatchbook")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([380.0, 460.0])
            .min_size([320.0, 300.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.gel_picker_query)
                            .hint_text("Search L201, R80, Congo, Frost…")
                            .desired_width(220.0),
                    );
                    if !self.gel_picker_query.is_empty() && ui.small_button("×").clicked() {
                        self.gel_picker_query.clear();
                    }
                    if ui
                        .button("Open")
                        .on_hover_text("Clear gel (Open white)")
                        .clicked()
                    {
                        chosen_gel = Some(String::new());
                    }
                });

                if let Some(ref cur_gel) = shared_gel {
                    ui.add_space(2.0);
                    if let Some(idx) = draw_gel_stack_chips(ui, cur_gel) {
                        remove_idx = Some(idx);
                    }
                    let summary = format_gel_optical_summary(cur_gel);
                    if !summary.is_empty() {
                        ui.label(egui::RichText::new(summary).small().weak());
                    }
                }

                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut self.gel_picker_mfg, "All".to_string(), "All");
                    for &mfg in GEL_MANUFACTURERS {
                        ui.selectable_value(&mut self.gel_picker_mfg, mfg.to_string(), mfg);
                    }
                });

                let matches = filter_gel_catalog(&self.gel_picker_query, &self.gel_picker_mfg);
                ui.label(
                    egui::RichText::new(format!(
                        "{} gels  (click = replace, + = stack on {} selected)",
                        matches.len(),
                        self.selected_fixtures.len()
                    ))
                    .small()
                    .weak(),
                );
                ui.separator();

                let row_h = 22.0;
                egui::ScrollArea::vertical()
                    .id_salt("gel_picker_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, matches.len(), |ui, row_range| {
                        for gel in &matches[row_range] {
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(22.0, 14.0),
                                    egui::Sense::hover(),
                                );
                                let color =
                                    egui::Color32::from_rgb(gel.rgb[0], gel.rgb[1], gel.rgb[2]);
                                ui.painter().rect_filled(rect, 2.0, color);
                                ui.painter().rect_stroke(
                                    rect,
                                    2.0,
                                    egui::Stroke::new(0.8, egui::Color32::from_gray(110)),
                                    egui::StrokeKind::Middle,
                                );
                                if ui
                                    .small_button("+")
                                    .on_hover_text(format!(
                                        "Add {} to gel holder without replacing",
                                        gel.code
                                    ))
                                    .clicked()
                                {
                                    append_gel = Some(gel.code.clone());
                                }
                                let label = format!(
                                    "{} — {}  ({:.0}%)",
                                    gel.code, gel.name, gel.transmission_y
                                );
                                if ui
                                    .selectable_label(self.oip_gel_buf == gel.code, label)
                                    .clicked()
                                {
                                    chosen_gel = Some(gel.code.clone());
                                }
                            });
                        }
                    });
            });

        if chosen_gel.is_some() || append_gel.is_some() || remove_idx.is_some() {
            let patch = self.source.patch();
            let targets: Vec<viz_core::Fixture> = self
                .selected_fixtures
                .iter()
                .filter_map(|id| patch.fixtures.iter().find(|f| &f.id == id).cloned())
                .collect();
            if let Some(code) = chosen_gel {
                for f in &targets {
                    self.send_fixture_gel(f, code.clone());
                }
                self.oip_gel_buf = code.clone();
                self.batch_gel_buf = code;
            } else if let Some(code) = append_gel {
                let mut last_expr = String::new();
                for f in &targets {
                    let next = viz_core::gels::append_gel_code(&f.gel, &code);
                    self.send_fixture_gel(f, next.clone());
                    last_expr = next;
                }
                if targets.len() == 1 || shared_gel.is_some() {
                    self.oip_gel_buf = last_expr.clone();
                    self.batch_gel_buf = last_expr;
                }
            } else if let Some(idx) = remove_idx {
                let mut last_expr = String::new();
                for f in &targets {
                    let next = viz_core::gels::remove_gel_at(&f.gel, idx);
                    self.send_fixture_gel(f, next.clone());
                    last_expr = next;
                }
                self.oip_gel_buf = last_expr.clone();
                self.batch_gel_buf = last_expr;
            }
        }
        self.gel_picker_open = open;
    }

    fn gel_cut_list_window(&mut self, ctx: &egui::Context) {
        if !self.plan_state.gel_cut_list_open {
            return;
        }
        let mut open = self.plan_state.gel_cut_list_open;
        let patch = self.source.patch();
        if self.plan_state.summary_cache_version != Some(patch.version) {
            self.plan_state.cached_instrument_summary =
                plan_view::build_instrument_summary(&patch.fixtures);
            self.plan_state.cached_gel_cut_list = viz_core::gels::build_gel_cut_list_by_fixture(
                patch.fixtures.iter().map(|f| (f.name.trim(), f.gel.as_str())),
            );
            self.plan_state.summary_cache_version = Some(patch.version);
        }
        let rows = &self.plan_state.cached_gel_cut_list;
        let total_sheets: usize = rows.iter().map(|r| r.count).sum();

        egui::Window::new("Gel Cut List")
            .open(&mut open)
            .collapsible(true)
            .resizable(true)
            .default_size([620.0, 420.0])
            .min_size([420.0, 220.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!(
                        "{} filters · {total_sheets} sheets to cut",
                        rows.len()
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Copy CSV")
                            .on_hover_text("Copy complete Gel Cut List as CSV to clipboard")
                            .clicked()
                        {
                            let mut csv = String::from(
                                "Code,Name,Brand,Type,Transmission%,Qty,Fixtures\n",
                            );
                            for r in rows {
                                let kind = if r.is_diffusion { "Diffusion" } else { "Color" };
                                let brand = if r.manufacturer.is_empty() {
                                    "Custom"
                                } else {
                                    &r.manufacturer
                                };
                                let y = r
                                    .transmission_y
                                    .map(|v| format!("{v:.0}"))
                                    .unwrap_or_default();
                                let fix = r
                                    .by_fixture
                                    .iter()
                                    .map(|(n, c)| format!("{c}x {n}"))
                                    .collect::<Vec<_>>()
                                    .join("; ");
                                csv.push_str(&format!(
                                    "\"{}\",\"{}\",\"{}\",\"{}\",{},{},\"{}\"\n",
                                    r.code.replace('"', "\"\""),
                                    r.name.replace('"', "\"\""),
                                    brand.replace('"', "\"\""),
                                    kind,
                                    y,
                                    r.count,
                                    fix.replace('"', "\"\""),
                                ));
                            }
                            ui.ctx().copy_text(csv);
                        }
                    });
                });
                ui.separator();

                if rows.is_empty() {
                    ui.label("No gels assigned to fixtures.");
                    return;
                }

                egui::ScrollArea::vertical()
                    .id_salt("gel_cut_list_window_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("gel_cut_list_table")
                            .num_columns(7)
                            .striped(true)
                            .spacing([10.0, 4.0])
                            .show(ui, |ui| {
                                for hdr in [
                                    "",
                                    "Code",
                                    "Name",
                                    "Brand",
                                    "Y%",
                                    "Qty",
                                    "Fixtures (by model)",
                                ] {
                                    ui.strong(hdr);
                                }
                                ui.end_row();

                                for r in rows {
                                    let (sw, _) = ui.allocate_exact_size(
                                        egui::vec2(14.0, 12.0),
                                        egui::Sense::hover(),
                                    );
                                    let fill = r
                                        .rgb
                                        .map(|rgb| egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .unwrap_or(egui::Color32::from_gray(80));
                                    ui.painter().rect_filled(sw, 2.0, fill);
                                    ui.painter().rect_stroke(
                                        sw,
                                        2.0,
                                        egui::Stroke::new(0.8, egui::Color32::from_gray(110)),
                                        egui::StrokeKind::Middle,
                                    );
                                    let code_lbl = if r.is_diffusion {
                                        format!("░ {}", r.code)
                                    } else {
                                        r.code.clone()
                                    };
                                    ui.monospace(code_lbl);
                                    ui.label(&r.name);
                                    ui.label(if r.manufacturer.is_empty() {
                                        "Custom"
                                    } else {
                                        &r.manufacturer
                                    });
                                    ui.monospace(
                                        r.transmission_y
                                            .map(|v| format!("{v:.0}%"))
                                            .unwrap_or_else(|| "—".to_string()),
                                    );
                                    ui.monospace(format!("×{}", r.count));
                                    let fix_str = r
                                        .by_fixture
                                        .iter()
                                        .map(|(n, c)| format!("{c}× {n}"))
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    ui.label(fix_str);
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.plan_state.gel_cut_list_open = open;
    }

    fn symbol_picker_dialog(&mut self, ctx: &egui::Context) {
        if !self.symbol_picker.open
            || self.symbol_picker.pinned
            || self.view_mode != ViewMode::Plan2D
            || self.plan_settings.tool != PlanTool::Insert
        {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.symbol_picker.open = false;
            return;
        }
        let patch = self.source.patch();
        let fixture_models = self.source.fixture_models();
        let mut open = self.symbol_picker.open;
        let mut chosen: Option<usize> = None;

        egui::Window::new("Symbol Selector")
            .open(&mut open)
            .resizable(true)
            .collapsible(false)
            .default_size([580.0, 430.0])
            .min_size([400.0, 280.0])
            .show(ctx, |ui| {
                chosen = show_symbol_picker_contents(
                    ui,
                    &mut self.symbol_picker,
                    patch.version,
                    &patch.catalog,
                    &patch.fixtures,
                    self.insert_catalog_idx,
                    &mut self.plan_state.footprint_cache,
                    &fixture_models,
                    self.model_quality,
                    self.plan_settings.use_gdtf_symbols,
                    false,
                );
            });

        if let Some(idx) = chosen {
            self.insert_catalog_idx = idx;
            self.plan_state.insert_anchor = None;
            if !self.symbol_picker.pinned {
                open = false;
            }
        }
        self.symbol_picker.open = open;
    }

    fn select_plan_tool(&mut self, tool: PlanTool) {
        self.plan_settings.tool = tool;
        if let Some(ts) = ToolSet::for_tool(tool) {
            self.active_tool_set = ts;
        }
    }

    fn activate_insert_pipe_tool(&mut self) {
        self.select_plan_tool(PlanTool::InsertPipe);
        self.plan_settings.show_pipes = true;
        self.plan_state.pipe_insert_anchor = None;
    }

    fn activate_insert_drapery_tool(&mut self) {
        self.select_plan_tool(PlanTool::InsertDrapery);
        self.plan_settings.show_drapery = true;
        self.plan_state.drapery_insert_anchor = None;
    }

    fn handle_undo_redo_shortcuts(&mut self, ctx: &egui::Context) {
        if ctx.egui_wants_keyboard_input() {
            return;
        }
        let action = ctx.input(|i| {
            if !i.modifiers.command || i.modifiers.alt {
                return None;
            }
            if i.key_pressed(egui::Key::Z) {
                if i.modifiers.shift {
                    Some(VizCommand::Redo)
                } else {
                    Some(VizCommand::Undo)
                }
            } else if i.key_pressed(egui::Key::Y) && !i.modifiers.shift {
                Some(VizCommand::Redo)
            } else {
                None
            }
        });
        if let Some(cmd) = action {
            self.source.send_command(cmd);
        }
    }

    fn handle_plan_tool_shortcuts(&mut self, ctx: &egui::Context) {
        if self.view_mode != ViewMode::Plan2D || ctx.egui_wants_keyboard_input() {
            return;
        }
        let key = ctx.input(|i| {
            if i.modifiers.command || i.modifiers.alt || i.modifiers.ctrl {
                return None;
            }
            if i.key_pressed(egui::Key::V) {
                Some('v')
            } else if i.key_pressed(egui::Key::I) {
                Some('i')
            } else if i.key_pressed(egui::Key::F) {
                Some('f')
            } else if i.key_pressed(egui::Key::N) {
                Some('n')
            } else if i.key_pressed(egui::Key::M) {
                Some('m')
            } else if i.key_pressed(egui::Key::T) {
                Some('t')
            } else if i.key_pressed(egui::Key::P) {
                Some('p')
            } else if i.key_pressed(egui::Key::D) {
                Some('d')
            } else if i.key_pressed(egui::Key::U) {
                Some('u')
            } else if i.key_pressed(egui::Key::O) {
                Some('o')
            } else {
                None
            }
        });
        match key {
            Some('v') => self.select_plan_tool(PlanTool::SelectMove),
            Some('i') => self.select_plan_tool(PlanTool::Insert),
            Some('f') => self.select_plan_tool(PlanTool::Focus),
            Some('n') => self.select_plan_tool(PlanTool::Number),
            Some('m') => self.select_plan_tool(PlanTool::Ruler),
            Some('t') => {
                self.select_plan_tool(PlanTool::Annotate);
                self.plan_state.annotate_points.clear();
            }
            Some('p') => self.activate_insert_pipe_tool(),
            Some('d') => self.activate_insert_drapery_tool(),
            Some('u') if cycle_primary_tool_mode(self.plan_settings.tool, &mut self.plan_state) => {
                ctx.request_repaint();
            }
            Some('o')
                if cycle_secondary_tool_mode(
                    self.plan_settings.tool,
                    &mut self.plan_state,
                    &mut self.symbol_picker.open,
                ) =>
            {
                ctx.request_repaint();
            }
            _ => {}
        }
    }

    fn plan_tool_palette(&mut self, ui: &mut egui::Ui) {
        let accent = theme::DARK.accent;
        ui.vertical_centered(|ui| {
            ui.add_space(4.0);
            let draw_btn = |ui: &mut egui::Ui,
                            active: bool,
                            shortcut: &str,
                            tip: &str,
                            draw_icon: &dyn Fn(&egui::Painter, egui::Rect, egui::Color32)|
             -> bool {
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
                let visuals = ui.style().interact(&resp);
                let bg = if active {
                    theme::DARK.accent_soft
                } else if resp.hovered() {
                    visuals.bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                let border = if active {
                    egui::Stroke::new(1.5, accent)
                } else if resp.hovered() {
                    egui::Stroke::new(1.0, accent.gamma_multiply(0.75))
                } else {
                    egui::Stroke::NONE
                };
                let painter = ui.painter();
                painter.rect(rect, 5.0, bg, border, egui::StrokeKind::Inside);
                let fg = if active {
                    accent
                } else {
                    ui.visuals().text_color()
                };
                draw_icon(painter, rect.shrink(6.0), fg);
                painter.text(
                    rect.right_bottom() + egui::vec2(-2.5, -1.5),
                    egui::Align2::RIGHT_BOTTOM,
                    shortcut,
                    egui::FontId::monospace(8.0),
                    ui.visuals().weak_text_color(),
                );
                resp.on_hover_text(tip).clicked()
            };

            // ── BASIC PALETTE (always visible) ───────────────────────────────
            ui.label(
                egui::RichText::new("BASIC")
                    .size(8.0)
                    .strong()
                    .color(ui.visuals().weak_text_color()),
            );
            ui.add_space(2.0);

            // Select / Move (V)
            if draw_btn(
                ui,
                self.plan_settings.tool == PlanTool::SelectMove,
                "V",
                "Select / Move (V)\nClick/drag fixtures, pipes or drapery · Shift/Ctrl multi-select · Double-click pipe",
                &|p, r, c| {
                    let s = egui::Stroke::new(1.5, c);
                    let tip = r.left_top() + egui::vec2(3.0, 1.0);
                    let pts = vec![
                        tip,
                        tip + egui::vec2(0.0, 14.0),
                        tip + egui::vec2(4.0, 10.5),
                        tip + egui::vec2(7.0, 16.0),
                        tip + egui::vec2(9.0, 15.0),
                        tip + egui::vec2(6.0, 9.5),
                        tip + egui::vec2(11.0, 9.5),
                    ];
                    p.add(egui::Shape::closed_line(pts, s));
                },
            ) {
                self.select_plan_tool(PlanTool::SelectMove);
            }
            ui.add_space(3.0);

            // Ruler / Measure (M)
            if draw_btn(
                ui,
                self.plan_settings.tool == PlanTool::Ruler,
                "M",
                "Measure / Ruler (M)\nDrag between two points to measure distance & angle",
                &|p, r, c| {
                    let s = egui::Stroke::new(1.5, c);
                    let a = r.left_bottom() + egui::vec2(2.0, -2.0);
                    let b = r.right_top() + egui::vec2(-2.0, 2.0);
                    p.line_segment([a, b], s);
                    p.circle_filled(a, 2.2, c);
                    p.circle_filled(b, 2.2, c);
                },
            ) {
                self.select_plan_tool(PlanTool::Ruler);
            }
            ui.add_space(3.0);

            // Dimensions, Stage Axes & Annotations (T)
            if draw_btn(
                ui,
                self.plan_settings.tool == PlanTool::Annotate,
                "T",
                "Dimensions, Stage Axes & Notes (T)\nH/V, Aligned, Chain, Baseline, Angle, Radius/Ø, Elev Z, CL, PL, Ref, Callout, Note (U: cycle · O: flip/Ø)",
                &|p, r, c| {
                    let s = egui::Stroke::new(1.5, c);
                    let y = r.center().y + 3.0;
                    p.line_segment([egui::pos2(r.left() + 2.0, y), egui::pos2(r.right() - 2.0, y)], s);
                    p.line_segment([egui::pos2(r.left() + 2.0, y - 4.0), egui::pos2(r.left() + 2.0, y + 4.0)], s);
                    p.line_segment([egui::pos2(r.right() - 2.0, y - 4.0), egui::pos2(r.right() - 2.0, y + 4.0)], s);
                    p.text(
                        egui::pos2(r.center().x, r.top() + 5.0),
                        egui::Align2::CENTER_CENTER,
                        "↔",
                        egui::FontId::proportional(10.0),
                        c,
                    );
                },
            ) {
                self.select_plan_tool(PlanTool::Annotate);
                self.plan_state.annotate_points.clear();
            }

            ui.add_space(4.0);
            ui.separator();
            ui.add_space(2.0);

            // ── TOOL SETS (Vectorworks Spotlight style: Lighting / Rigging / Stage) ──
            let active_tool_owner = ToolSet::for_tool(self.plan_settings.tool);
            for ts in ToolSet::ALL {
                let is_open = self.active_tool_set == ts;
                let has_active_tool = active_tool_owner == Some(ts);
                let (rect, resp) =
                    ui.allocate_exact_size(egui::vec2(38.0, 17.0), egui::Sense::click());
                let bg = if is_open {
                    theme::DARK.accent_soft
                } else if resp.hovered() {
                    ui.style().interact(&resp).bg_fill
                } else {
                    egui::Color32::TRANSPARENT
                };
                let border = if is_open {
                    egui::Stroke::new(1.0, accent)
                } else {
                    egui::Stroke::NONE
                };
                let p = ui.painter();
                p.rect(rect, 3.0, bg, border, egui::StrokeKind::Inside);
                let txt_col = if is_open {
                    accent
                } else {
                    ui.visuals().weak_text_color()
                };
                p.text(
                    rect.center(),
                    egui::Align2::CENTER_CENTER,
                    ts.short_label(),
                    egui::FontId::proportional(9.5),
                    txt_col,
                );
                if has_active_tool && !is_open {
                    p.circle_filled(rect.right_top() + egui::vec2(-3.0, 3.0), 2.0, accent);
                }
                if resp.on_hover_text(ts.tooltip()).clicked() {
                    self.active_tool_set = ts;
                }
                ui.add_space(2.0);
            }
            ui.separator();
            ui.add_space(3.0);

            match self.active_tool_set {
                ToolSet::Lighting => {
                    // Insert Fixture (I)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::Insert,
                        "I",
                        "Insert Lighting Device (I)\n1× / Orient / Line N× (U: cycle mode · O: Symbol Selector)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            let ctr = r.center() + egui::vec2(-2.0, 1.0);
                            p.circle_stroke(ctr, 6.5, s);
                            let plus = r.right_top() + egui::vec2(-3.0, 3.0);
                            p.line_segment(
                                [plus + egui::vec2(-3.5, 0.0), plus + egui::vec2(3.5, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [plus + egui::vec2(0.0, -3.5), plus + egui::vec2(0.0, 3.5)],
                                s,
                            );
                        },
                    ) {
                        self.select_plan_tool(PlanTool::Insert);
                    }
                    ui.add_space(3.0);

                    // Focus (F)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::Focus,
                        "F",
                        "Focus Instruments (F)\nPoint / Parallel / Spread (U: cycle mode · O: Floor/Face Z)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            let ctr = r.center();
                            p.circle_stroke(ctr, 6.5, s);
                            p.line_segment(
                                [ctr + egui::vec2(-9.5, 0.0), ctr + egui::vec2(-3.5, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [ctr + egui::vec2(3.5, 0.0), ctr + egui::vec2(9.5, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [ctr + egui::vec2(0.0, -9.5), ctr + egui::vec2(0.0, -3.5)],
                                s,
                            );
                            p.line_segment(
                                [ctr + egui::vec2(0.0, 3.5), ctr + egui::vec2(0.0, 9.5)],
                                s,
                            );
                        },
                    ) {
                        self.select_plan_tool(PlanTool::Focus);
                    }
                    ui.add_space(3.0);

                    // Auto-Number (N)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::Number,
                        "N",
                        "Auto-Numbering (N)\nClick plot-only fixtures to assign sequential OLC channels",
                        &|p, r, c| {
                            p.text(
                                r.center() + egui::vec2(-1.0, -1.0),
                                egui::Align2::CENTER_CENTER,
                                "#",
                                egui::FontId::monospace(17.0),
                                c,
                            );
                        },
                    ) {
                        self.select_plan_tool(PlanTool::Number);
                    }
                }
                ToolSet::Rigging => {
                    // Add Pipe (P)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::InsertPipe,
                        "P",
                        "Insert Lighting Pipe (P)\nFixed or 2-Click Span (U: cycle mode)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.6, c);
                            let y = r.center().y + 2.0;
                            p.line_segment(
                                [
                                    egui::pos2(r.left() + 1.0, y - 1.5),
                                    egui::pos2(r.right() - 1.0, y - 1.5),
                                ],
                                s,
                            );
                            p.line_segment(
                                [
                                    egui::pos2(r.left() + 1.0, y + 1.5),
                                    egui::pos2(r.right() - 1.0, y + 1.5),
                                ],
                                s,
                            );
                            p.line_segment(
                                [
                                    egui::pos2(r.left() + 1.0, y - 4.0),
                                    egui::pos2(r.left() + 1.0, y + 4.0),
                                ],
                                s,
                            );
                            p.line_segment(
                                [
                                    egui::pos2(r.right() - 1.0, y - 4.0),
                                    egui::pos2(r.right() - 1.0, y + 4.0),
                                ],
                                s,
                            );
                            let plus = r.right_top() + egui::vec2(-3.0, 2.5);
                            p.line_segment(
                                [plus + egui::vec2(-3.0, 0.0), plus + egui::vec2(3.0, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [plus + egui::vec2(0.0, -3.0), plus + egui::vec2(0.0, 3.0)],
                                s,
                            );
                        },
                    ) {
                        self.activate_insert_pipe_tool();
                    }
                }
                ToolSet::Stage => {
                    // Add Drapery (D)
                    if draw_btn(
                        ui,
                        self.plan_settings.tool == PlanTool::InsertDrapery,
                        "D",
                        "Insert Drapery / Soft Goods (D)\nLegs, borders, curtains, cycs & scrims (U: type · O: Fixed/Span)",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            let y = r.center().y + 1.0;
                            let mut pts = Vec::with_capacity(9);
                            for i in 0..=8 {
                                let t = i as f32 / 8.0;
                                let x = r.left() + 1.5 + t * (r.width() - 3.0);
                                let dy = (t * std::f32::consts::TAU * 1.5).sin() * 3.0;
                                pts.push(egui::pos2(x, y + dy));
                            }
                            p.add(egui::Shape::line(pts, s));
                            let plus = r.right_top() + egui::vec2(-3.0, 2.5);
                            p.line_segment(
                                [plus + egui::vec2(-3.0, 0.0), plus + egui::vec2(3.0, 0.0)],
                                s,
                            );
                            p.line_segment(
                                [plus + egui::vec2(0.0, -3.0), plus + egui::vec2(0.0, 3.0)],
                                s,
                            );
                        },
                    ) {
                        self.activate_insert_drapery_tool();
                    }
                    ui.add_space(3.0);

                    // Quick action: Black Box masking kit generator
                    if draw_btn(
                        ui,
                        self.black_box_open,
                        "BB",
                        "Generate Black Box Masking Kit…\nCreates symmetric legs, borders & backdrop/cyc",
                        &|p, r, c| {
                            let s = egui::Stroke::new(1.5, c);
                            // U-shaped stage masking frame (backdrop + SL/SR legs)
                            let tl = r.left_top() + egui::vec2(2.0, 3.0);
                            let tr = r.right_top() + egui::vec2(-2.0, 3.0);
                            let bl = r.left_bottom() + egui::vec2(2.0, -3.0);
                            let br = r.right_bottom() + egui::vec2(-2.0, -3.0);
                            p.line_segment([tl, tr], s);
                            p.line_segment([tl, bl], s);
                            p.line_segment([tr, br], s);
                            p.line_segment(
                                [tl + egui::vec2(0.0, 5.0), tl + egui::vec2(4.0, 5.0)],
                                s,
                            );
                            p.line_segment(
                                [tr + egui::vec2(0.0, 5.0), tr + egui::vec2(-4.0, 5.0)],
                                s,
                            );
                        },
                    ) {
                        self.black_box_open = true;
                    }
                }
            }
        });
    }

    fn plan_status_bar(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();
        ui.horizontal_centered(|ui| {
            // Live cursor world coordinates
            let (ax_u, ax_v) = match self.plan_settings.projection {
                PlanProjection::Top => ("X", "Y"),
                PlanProjection::Front => ("X", "Z"),
                PlanProjection::Side => ("Y", "Z"),
            };
            let coord_str = match self.plan_state.hover_world {
                Some([u, v]) => format!("{ax_u}: {u:+6.2} m   {ax_v}: {v:+6.2} m"),
                None => format!("{ax_u}:   --- m   {ax_v}:   --- m"),
            };
            ui.label(egui::RichText::new(coord_str).monospace().small());
            ui.separator();

            // Approximate drafting scale (click = Fit)
            let scale_den = approx_scale_denominator(self.plan_camera.pixels_per_meter);
            if ui
                .small_button(format!("~1:{scale_den}"))
                .on_hover_text("Approximate scale · Click to Fit scene")
                .clicked()
            {
                self.plan_fit_requested = true;
            }
            ui.separator();

            // Compact Snap selector
            ui.label(egui::RichText::new("Snap:").small().weak());
            for step in [SnapStep::Off, SnapStep::Q25, SnapStep::Half, SnapStep::One] {
                ui.selectable_value(&mut self.plan_settings.snap, step, step.label());
            }
            ui.separator();

            // DXF/DWG vector OSnap toggle + options menu
            let osnap_on = self.plan_settings.osnap.any_active();
            let osnap_lbl = match self.plan_state.last_osnap {
                Some(hit) => format!("OSnap:{}", hit.kind.short_label()),
                None => "OSnap".to_string(),
            };
            if ui
                .selectable_label(osnap_on, egui::RichText::new(osnap_lbl).small())
                .on_hover_text("Object snaps on DXF/DWG underlay (END/MID/NEAR) · Hold Alt to bypass")
                .clicked()
            {
                self.plan_settings.osnap.enabled = !self.plan_settings.osnap.enabled;
            }
            ui.menu_button(egui::RichText::new("▾").small(), |ui| {
                ui.checkbox(&mut self.plan_settings.osnap.endpoint, "Endpoint (END)");
                ui.checkbox(&mut self.plan_settings.osnap.midpoint, "Midpoint (MID)");
                ui.checkbox(&mut self.plan_settings.osnap.nearest, "Nearest (NEAR)");
            });

            // Full-canvas crosshair toggle
            if ui
                .selectable_label(
                    self.plan_settings.show_crosshair,
                    egui::RichText::new("+").small().strong(),
                )
                .on_hover_text("Toggle full-canvas CAD crosshair")
                .clicked()
            {
                self.plan_settings.show_crosshair = !self.plan_settings.show_crosshair;
            }
            ui.separator();

            // Selection status
            let sel_txt = if !self.selected_fixtures.is_empty() {
                format!("{} fixture(s) selected", self.selected_fixtures.len())
            } else if let Some(puid) = &self.selected_pipe_uid {
                patch
                    .pipes
                    .iter()
                    .find(|p| &p.uid == puid)
                    .map(|p| format!("Pipe: {} (Z={:.2}m)", p.name, p.z))
                    .unwrap_or_else(|| "Ready".to_string())
            } else if let Some(duid) = &self.selected_drapery_uid {
                patch
                    .draperies
                    .iter()
                    .find(|d| &d.uid == duid)
                    .map(|d| {
                        format!(
                            "Drapery: {} ({}, {:.1}×{:.1}m)",
                            d.name,
                            d.kind.label(),
                            d.length(),
                            d.height
                        )
                    })
                    .unwrap_or_else(|| "Ready".to_string())
            } else {
                "Ready".to_string()
            };
            ui.label(egui::RichText::new(sel_txt).small());

            // Contextual hint on the right
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let hint = match self.plan_settings.tool {
                    PlanTool::SelectMove => {
                        "Alt: free · Shift/Ctrl: multi · Dbl-click pipe: select row"
                    }
                    PlanTool::Insert => {
                        "U: mode · O: Symbol Selector · Alt: free · Esc/R-click: cancel"
                    }
                    PlanTool::InsertPipe => {
                        "U: Fixed/Span · Alt: free · Esc/R-click: cancel"
                    }
                    PlanTool::InsertDrapery => {
                        "U: type · O: Fixed/Span · Alt: free · Esc/R-click: cancel"
                    }
                    PlanTool::Focus => {
                        "U: mode · O: Floor/Face Z · Shift/Ctrl+click: multi · Esc: cancel"
                    }
                    PlanTool::Number => "Click plot-only fixtures to assign sequential channels",
                    PlanTool::Ruler => "Drag between two points · Alt: free",
                    PlanTool::Annotate => {
                        "U: cycle type · O: flip offset / Ø · R-click or Enter: finish chain · Esc: cancel"
                    }
                };
                ui.label(egui::RichText::new(hint).small().weak());
            });
        });
    }

    fn levels(&self, ui: &mut egui::Ui) {
        let Some(frame) = self.source.universe(self.selected_universe) else {
            ui.label("Waiting for data…");
            return;
        };
        let avail = ui.available_width();
        let cell = (avail / COLUMNS as f32).clamp(10.0, 40.0);
        let rows = DMX_CHANNELS / COLUMNS;
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(cell * COLUMNS as f32, cell * rows as f32),
            egui::Sense::hover(),
        );
        let painter = ui.painter_at(rect);
        for (i, &v) in frame.iter().enumerate() {
            let (col, row) = (i % COLUMNS, i / COLUMNS);
            let r = egui::Rect::from_min_size(
                rect.min + egui::vec2(col as f32 * cell, row as f32 * cell),
                egui::vec2(cell - 1.0, cell - 1.0),
            );
            painter.rect_filled(r, 1.0, egui::Color32::from_gray(v));
            if cell >= 24.0 {
                let text_color = if v > 127 {
                    egui::Color32::BLACK
                } else {
                    egui::Color32::WHITE
                };
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    v.to_string(),
                    egui::FontId::monospace(10.0),
                    text_color,
                );
            }
        }
    }
}

impl eframe::App for VizApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.sync_from_source();
        self.handle_undo_redo_shortcuts(ui.ctx());
        self.handle_plan_tool_shortcuts(ui.ctx());
        egui::Panel::top("header").show(ui, |ui| self.header(ui));
        if self.view_mode == ViewMode::Plan2D {
            egui::Panel::bottom("plan_status")
                .resizable(false)
                .exact_size(24.0)
                .show(ui, |ui| self.plan_status_bar(ui));
        }
        if matches!(self.view_mode, ViewMode::Stage3D | ViewMode::Plan2D) {
            if self.view_mode == ViewMode::Plan2D {
                egui::Panel::left("plan_tools")
                    .resizable(false)
                    .exact_size(48.0)
                    .show(ui, |ui| self.plan_tool_palette(ui));
            }
            if self.show_nav_panel {
                egui::Panel::left("fixtures")
                    .default_size(220.0)
                    .min_size(185.0)
                    .show(ui, |ui| self.navigation_sidebar(ui));
            }
            if self.show_oip_panel {
                egui::Panel::right("oip")
                    .default_size(270.0)
                    .min_size(235.0)
                    .show(ui, |ui| self.oip_sidebar(ui));
            }
            if self.view_mode == ViewMode::Plan2D
                && self.plan_settings.tool == PlanTool::Insert
                && self.symbol_picker.open
                && self.symbol_picker.pinned
            {
                let patch = self.source.patch();
                let fixture_models = self.source.fixture_models();
                let mut chosen: Option<usize> = None;
                egui::Panel::right("symbol_picker")
                    .default_size(285.0)
                    .min_size(240.0)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.strong("Symbol Selector");
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("×").clicked() {
                                        self.symbol_picker.open = false;
                                    }
                                },
                            );
                        });
                        ui.separator();
                        chosen = show_symbol_picker_contents(
                            ui,
                            &mut self.symbol_picker,
                            patch.version,
                            &patch.catalog,
                            &patch.fixtures,
                            self.insert_catalog_idx,
                            &mut self.plan_state.footprint_cache,
                            &fixture_models,
                            self.model_quality,
                            self.plan_settings.use_gdtf_symbols,
                            true,
                        );
                    });
                if let Some(idx) = chosen {
                    self.insert_catalog_idx = idx;
                    self.plan_state.insert_anchor = None;
                }
            }
            egui::CentralPanel::default()
                .frame(egui::Frame::NONE)
                .show(ui, |ui| match self.view_mode {
                    ViewMode::Stage3D => self.stage_3d(ui),
                    ViewMode::Plan2D => self.plan_2d(ui),
                    ViewMode::DmxGrid => unreachable!(),
                });
        } else {
            egui::CentralPanel::default().show(ui, |ui| self.levels(ui));
        }
        self.export_svg_dialog(ui.ctx());
        self.gel_picker_dialog(ui.ctx());
        self.black_box_dialog(ui.ctx());
        self.gel_cut_list_window(ui.ctx());
        self.symbol_picker_dialog(ui.ctx());
        self.underlay_calibrate_dialog(ui.ctx());
        // Adaptive repaint cadence: 60 Hz in Stage 3D / DMX Grid, ~30 Hz in Plan 2D with
        // Live DMX Fill, and light 5 Hz idle poll in static Plan 2D (input events still
        // trigger immediate repaints).
        let repaint_ms = match self.view_mode {
            ViewMode::Plan2D if !self.plan_settings.show_live_fill => 200,
            ViewMode::Plan2D => 33,
            ViewMode::Stage3D | ViewMode::DmxGrid => 16,
        };
        ui.ctx().request_repaint_after(Duration::from_millis(repaint_ms));
    }
}

fn default_export_filename(title: &str, ext: &str) -> String {
    let mut slug = String::new();
    let mut prev_sep = false;
    for ch in title.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !slug.is_empty() {
            slug.push('_');
            prev_sep = true;
        }
    }
    let slug = slug.trim_matches('_');
    if slug.is_empty() {
        format!("lighting_plot.{ext}")
    } else {
        format!("{slug}.{ext}")
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    let demo = args.iter().any(|a| a == "--demo");
    let endpoint = args
        .iter()
        .position(|a| a == "--endpoint")
        .and_then(|i| args.get(i + 1).cloned())
        .unwrap_or_else(|| zmq::DEFAULT_ENDPOINT.to_string());

    let state = SharedState::new();
    let label = if demo {
        state.spawn_demo();
        "demo".to_string()
    } else {
        zmq::spawn(state.clone(), zmq::ZmqConfig::new(endpoint.clone()));
        endpoint
    };

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("OLC Viz")
            .with_inner_size([1280.0, 760.0]),
        renderer: eframe::Renderer::Wgpu,
        ..Default::default()
    };
    eframe::run_native(
        "OLC Viz",
        options,
        Box::new(move |cc| {
            theme::apply_theme(&cc.egui_ctx);
            if let Some(render_state) = &cc.wgpu_render_state {
                viz_render::init_wgpu(render_state);
            }
            Ok(Box::new(VizApp::new(state, label)))
        }),
    )
}

/// Return `(min_deg, max_deg, is_fixed)` for a fixture's beam zoom range.
fn beam_angle_bounds(f: &viz_core::Fixture) -> (f32, f32, bool) {
    if let (Some(mn), Some(mx)) = (f.beam_angle_min, f.beam_angle_max) {
        let lo = mn.min(mx).clamp(1.0, 170.0);
        let hi = mn.max(mx).clamp(1.0, 170.0);
        return (lo, hi, (hi - lo) < 0.25);
    }
    match f.shape() {
        FixtureShape::Par64
        | FixtureShape::Pinspot
        | FixtureShape::Cyc
        | FixtureShape::Blinder4
        | FixtureShape::Fogger
        | FixtureShape::Hazer => (f.beam_angle, f.beam_angle, true),
        FixtureShape::Pc => (10.0, 55.0, false),
        FixtureShape::Fresnel => (12.0, 60.0, false),
        FixtureShape::Profile => (16.0, 35.0, false),
        _ => (5.0, 90.0, false),
    }
}

/// Interactive circular dial for rotating a PAR 64 elliptical lamp beam.
/// Returns `(changed, commit)`.
fn show_par_rotation_dial(
    ui: &mut egui::Ui,
    rot_deg: &mut f32,
    beam_ratio: f32,
) -> (bool, bool) {
    let size = 62.0f32;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let center = rect.center();
    let r = size * 0.46;

    let mut changed = false;
    let mut commit = false;
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let p = resp.interact_pointer_pos().unwrap();
        let d = p - center;
        if d.length_sq() > 9.0 {
            // Top (-Y screen) = 0°, rotating clockwise = +deg
            let deg = d.x.atan2(-d.y).to_degrees();
            *rot_deg = deg.round().clamp(-180.0, 180.0);
            changed = true;
            if resp.clicked() {
                commit = true;
            }
        }
    }
    if resp.drag_stopped() {
        commit = true;
    }

    let painter = ui.painter_at(rect);
    painter.circle_filled(center, r, egui::Color32::from_rgb(24, 26, 32));
    painter.circle_stroke(center, r, egui::Stroke::new(1.0, egui::Color32::from_gray(90)));

    // Draw rotated beam ellipse inside the dial
    let ratio = beam_ratio.clamp(1.15, 3.0);
    let ry = r * 0.78;
    let rx = (ry / ratio).max(r * 0.22);
    let (s, c) = rot_deg.to_radians().sin_cos();
    let steps = 24usize;
    let mut pts = Vec::with_capacity(steps);
    for i in 0..steps {
        let a = i as f32 * std::f32::consts::TAU / steps as f32;
        let lx = a.cos() * rx;
        let ly = a.sin() * ry;
        let px = center.x + lx * c + ly * s;
        let py = center.y + lx * s - ly * c;
        pts.push(egui::pos2(px, py));
    }
    painter.add(egui::Shape::convex_polygon(
        pts,
        egui::Color32::from_rgba_unmultiplied(255, 220, 130, 110),
        egui::Stroke::new(1.2, egui::Color32::from_rgb(255, 210, 95)),
    ));
    // Major-axis handle dot
    let handle = egui::pos2(center.x + ry * s, center.y - ry * c);
    painter.line_segment(
        [
            egui::pos2(center.x - ry * s, center.y + ry * c),
            handle,
        ],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 225, 135)),
    );
    painter.circle_filled(handle, 3.2, egui::Color32::from_rgb(255, 195, 60));
    (changed, commit)
}

/// Interactive 4-blade framing shutter gate visualizer for Profile / Découpe fixtures.
/// Dragging inside the gate adjusts insertion of `active_blade` in real time.
fn show_shutter_pad(
    ui: &mut egui::Ui,
    shutters: &mut Shutters,
    active_blade: usize,
) -> (bool, bool) {
    let size = 128.0f32;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let center = rect.center();
    let r = size * 0.44;
    let bi = active_blade.min(3);

    let mut changed = false;
    let mut commit = false;
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let p = resp.interact_pointer_pos().unwrap();
        let u = (p.x - center.x) / r;
        let v = -(p.y - center.y) / r; // +v = up
        let plane = shutters.half_planes()[bi];
        let proj = u * plane[0] + v * plane[1];
        // d = 1 - 2 * ins => ins = (1 - proj) / 2
        let new_ins = ((1.0 - proj) * 0.5).clamp(0.0, 1.0);
        if (new_ins - shutters.blades[bi][0]).abs() > 1e-3 {
            shutters.blades[bi][0] = new_ins;
            changed = true;
        }
        if resp.clicked() {
            commit = true;
        }
    }
    if resp.drag_stopped() {
        commit = true;
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 22, 28));
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, egui::Color32::from_gray(70)),
        egui::StrokeKind::Middle,
    );
    // Dark unlit beam disk outline
    painter.circle_filled(center, r, egui::Color32::from_rgb(36, 38, 46));
    painter.circle_stroke(center, r, egui::Stroke::new(1.0, egui::Color32::from_gray(100)));

    // Clip unit disk by all 4 shutter half-planes to draw the lit aperture
    let steps = 28usize;
    let mut poly: Vec<[f32; 2]> = (0..steps)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / steps as f32;
            [a.cos(), a.sin()]
        })
        .collect();
    let planes = shutters.half_planes();
    for pl in planes {
        poly = clip_polygon_half_plane(&poly, pl);
        if poly.len() < 3 {
            break;
        }
    }
    if poly.len() >= 3 {
        let screen_pts: Vec<egui::Pos2> = poly
            .iter()
            .map(|&[u, v]| egui::pos2(center.x + u * r, center.y - v * r))
            .collect();
        painter.add(egui::Shape::convex_polygon(
            screen_pts,
            egui::Color32::from_rgba_unmultiplied(255, 230, 150, 195),
            egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 225, 130)),
        ));
    }

    // Highlight the active blade's cut line across the gate
    let [nx, ny, d, _] = planes[bi];
    let tx = -ny;
    let ty = nx;
    let a = egui::pos2(center.x + (nx * d - tx * 1.05) * r, center.y - (ny * d - ty * 1.05) * r);
    let b = egui::pos2(center.x + (nx * d + tx * 1.05) * r, center.y - (ny * d + ty * 1.05) * r);
    painter.line_segment([a, b], egui::Stroke::new(1.8, egui::Color32::from_rgb(90, 185, 255)));

    (changed, commit)
}

/// Format a concise optical summary (transmission Y% and diffusion spread) for a gel stack.
fn format_gel_optical_summary(gel_expr: &str) -> String {
    let stack = viz_core::gels::resolve_gel_stack(gel_expr);
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = stack.combined_transmission_y() {
        parts.push(format!("T={t:.0}%"));
    }
    if let Some(d) = stack.diffusion {
        let kind = if d.anisotropic >= 1.5 { "Silk" } else { "Frost" };
        parts.push(format!("+{:.0}° {kind}", d.spread_deg));
    }
    parts.join(" · ")
}

/// Draw removable chips for every filter in `gel_expr`; returns the removed chip index if clicked.
fn draw_gel_stack_chips(ui: &mut egui::Ui, gel_expr: &str) -> Option<usize> {
    let entries = viz_core::gels::parse_gel_stack_entries(gel_expr);
    if entries.is_empty() {
        return None;
    }
    let mut remove_idx: Option<usize> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 3.0);
        for (idx, (code, entry_opt)) in entries.iter().enumerate() {
            let is_diff = entry_opt.and_then(|e| e.diffusion).is_some();
            let chip_label = if is_diff {
                format!("░ {code} ×")
            } else {
                format!("{code} ×")
            };
            let btn = if let Some(entry) = entry_opt {
                let rgb = entry.rgb;
                let fill = egui::Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 46);
                let stroke = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                egui::Button::new(egui::RichText::new(chip_label).small())
                    .fill(fill)
                    .stroke(egui::Stroke::new(0.8, stroke))
            } else {
                egui::Button::new(egui::RichText::new(chip_label).small())
            };
            let tip = match entry_opt {
                Some(e) => format!(
                    "{} — {} ({:.0}%)\nClick to remove from holder",
                    e.code, e.name, e.transmission_y
                ),
                None => "Click to remove from holder".to_string(),
            };
            if ui.add(btn).on_hover_text(tip).clicked() {
                remove_idx = Some(idx);
            }
        }
    });
    remove_idx
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_export_filename_slugifies_title() {
        assert_eq!(default_export_filename("Hamlet Acte I", "pdf"), "hamlet_acte_i.pdf");
        assert_eq!(default_export_filename("   ", "svg"), "lighting_plot.svg");
        assert_eq!(default_export_filename("Plan / Scène 1", "pdf"), "plan_sc_ne_1.pdf");
    }

    #[test]
    fn tool_set_maps_specialty_tools_and_keeps_basic_independent() {
        assert_eq!(ToolSet::for_tool(PlanTool::SelectMove), None);
        assert_eq!(ToolSet::for_tool(PlanTool::Ruler), None);
        assert_eq!(ToolSet::for_tool(PlanTool::Insert), Some(ToolSet::Lighting));
        assert_eq!(ToolSet::for_tool(PlanTool::Focus), Some(ToolSet::Lighting));
        assert_eq!(ToolSet::for_tool(PlanTool::Number), Some(ToolSet::Lighting));
        assert_eq!(ToolSet::for_tool(PlanTool::InsertPipe), Some(ToolSet::Rigging));
        assert_eq!(ToolSet::for_tool(PlanTool::InsertDrapery), Some(ToolSet::Stage));
    }

    #[test]
    fn cycle_tool_modes_u_and_o_cover_all_interactive_tools() {
        let mut st = PlanInteractionState::default();
        let mut picker_open = false;

        // Insert: U cycles Single -> Orient -> Line -> Single; O toggles Symbol Selector
        assert_eq!(st.insert_mode, InsertMode::Single);
        assert!(cycle_primary_tool_mode(PlanTool::Insert, &mut st));
        assert_eq!(st.insert_mode, InsertMode::Orient);
        assert!(cycle_primary_tool_mode(PlanTool::Insert, &mut st));
        assert_eq!(st.insert_mode, InsertMode::Line);
        assert!(cycle_primary_tool_mode(PlanTool::Insert, &mut st));
        assert_eq!(st.insert_mode, InsertMode::Single);

        assert!(cycle_secondary_tool_mode(PlanTool::Insert, &mut st, &mut picker_open));
        assert!(picker_open);
        assert!(cycle_secondary_tool_mode(PlanTool::Insert, &mut st, &mut picker_open));
        assert!(!picker_open);

        // InsertPipe: U toggles Fixed <-> Span
        let start_pipe = st.pipe_insert_mode;
        assert!(cycle_primary_tool_mode(PlanTool::InsertPipe, &mut st));
        assert_ne!(st.pipe_insert_mode, start_pipe);
        assert!(cycle_primary_tool_mode(PlanTool::InsertPipe, &mut st));
        assert_eq!(st.pipe_insert_mode, start_pipe);

        // InsertDrapery: U cycles Leg -> Border -> Curtain -> Cyc -> Scrim -> Leg; O toggles Fixed/Span
        st.apply_drapery_preset(viz_core::DraperyKind::Leg);
        for expected in [
            viz_core::DraperyKind::Border,
            viz_core::DraperyKind::Curtain,
            viz_core::DraperyKind::Cyc,
            viz_core::DraperyKind::Scrim,
            viz_core::DraperyKind::Leg,
        ] {
            assert!(cycle_primary_tool_mode(PlanTool::InsertDrapery, &mut st));
            assert_eq!(st.drapery_insert_kind, expected);
        }
        let start_dm = st.drapery_insert_mode;
        assert!(cycle_secondary_tool_mode(PlanTool::InsertDrapery, &mut st, &mut picker_open));
        assert_ne!(st.drapery_insert_mode, start_dm);

        // Focus: U cycles Point -> Parallel -> Spread -> Point; O toggles Floor (0.0) <-> Face (1.6)
        st.focus_mode = FocusMode::Point;
        assert!(cycle_primary_tool_mode(PlanTool::Focus, &mut st));
        assert_eq!(st.focus_mode, FocusMode::Parallel);
        assert!(cycle_primary_tool_mode(PlanTool::Focus, &mut st));
        assert_eq!(st.focus_mode, FocusMode::Spread);
        assert!(cycle_primary_tool_mode(PlanTool::Focus, &mut st));
        assert_eq!(st.focus_mode, FocusMode::Point);

        st.focus_height_z = 1.6;
        assert!(cycle_secondary_tool_mode(PlanTool::Focus, &mut st, &mut picker_open));
        assert!((st.focus_height_z - 0.0).abs() < 1e-4);
        assert!(cycle_secondary_tool_mode(PlanTool::Focus, &mut st, &mut picker_open));
        assert!((st.focus_height_z - 1.6).abs() < 1e-4);

        // Non-modal tools return false
        assert!(!cycle_primary_tool_mode(PlanTool::SelectMove, &mut st));
        assert!(!cycle_secondary_tool_mode(PlanTool::Ruler, &mut st, &mut picker_open));
    }
}
