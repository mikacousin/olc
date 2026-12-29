mod app_state;
mod dwg_detect;
mod dwg_rules;
mod dxf_loader;
mod osnap;
mod plan_view;
mod symbol_picker;
mod theme;
mod ui_command_palette;
mod ui_dialogs;
mod ui_header;
mod ui_nav;
mod ui_oip;
mod ui_tools;
mod ui_views;
mod ui_widgets;
mod underlay;
mod viewcube;
mod viz_commands;

use std::path::PathBuf;
use std::sync::{Arc, mpsc};
use std::time::{Duration, Instant};

use app_state::*;
use eframe::egui;
pub(crate) use olc_i18n::{Lang, tr};
use plan_view::{
    AlignAxis, AutoNumberOrder, AvInsertKind, DistributeAxis, FocusMode, InsertMode,
    PipeInsertMode, PlanAction, PlanCamera, PlanInteractionState, PlanProjection, PlanSettings,
    PlanTool, SceneryInsertKind, SceneryInsertMode, SnapStep, StageDeckInsertKind,
    UnderlayCalibMode, align_positions, all_3d_pipes, approx_scale_denominator,
    compute_multi_focus_targets, distribute_positions, mirror_x_transform, show_plan_2d,
    sort_for_numbering,
};
use symbol_picker::{SymbolPickerState, show_active_symbol_button, show_symbol_picker_contents};
use underlay::{
    CalibrateAxis, UnderlayLoadInfo, UnderlayRuntime, align_horizontal_from_two_points,
    calibrate_scale_from_two_points, initial_scale_for_stage, is_cad_vector_path,
    shift_origin_to_world_zero, wrap_deg_180,
};
use viz_core::gels::{GEL_MANUFACTURERS, filter_gels as filter_gel_catalog, lookup_gel};
use viz_core::{
    DMX_CHANNELS, FixtureModelQuality, FixtureShape, Paper, Shutters, TiltConvention,
    focus_point_from_rigging_angles,
};
use viz_export::{
    CardPlanScale, ExportOptions, ExportScale, FocusNotesGroupBy, FocusNotesOptions,
    GelCutListMode, TitleBlock, render_focus_notes_cards_pdf, render_focus_notes_csv,
    render_focus_notes_table_pdf, render_plan_pdf, render_plan_pdf_pages, render_plan_svg,
};
use viz_render::camera::{OrbitCamera, ray_plane_z};
use viz_render::dmx_eval::{GoboPhaseTracker, evaluate_fixtures, evaluate_fixtures_with_state};
use viz_render::math::project_world_to_screen;
use viz_render::mesh::clip_polygon_half_plane;
use viz_render::{RenderScene, paint_callback};
use viz_source::{DmxSource, SharedState, VizCommand, zmq};

const COLUMNS: usize = 32;
pub(crate) const OLC_VERSION: &str = env!("OLC_VERSION");

#[derive(Debug, Clone)]
pub(crate) struct SectionExtractDialogState {
    pub source_uid: String,
    pub p1: [f32; 2],
    pub p2: [f32; 2],
    pub name: String,
    pub target_plane: viz_core::UnderlayPlane,
    pub rotation_deg: f32,
    pub flip_x: bool,
    pub elevation: f32,
    pub hide_from_source: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ViewMode {
    Stage3D,
    Plan2D,
    Split,
    Quad,
    DmxGrid,
}

impl ViewMode {
    pub(crate) fn is_2d(self) -> bool {
        matches!(self, Self::Plan2D | Self::Split | Self::Quad)
    }

    pub(crate) fn is_3d(self) -> bool {
        matches!(self, Self::Stage3D | Self::Split | Self::Quad)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavTab {
    Fixtures,
    Pipes,
    Drapery,
    Scene,
    FocusPoints,
    Layers,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NavFixtureFilter {
    All,
    Placed,
    Unplaced,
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
            Self::Stage => {
                "Stage & Scenery Tool Set (Drapery, Stage Deck, 3D Volumes & Props, Black Box, Import 3D)"
            }
        }
    }

    fn for_tool(tool: PlanTool) -> Option<Self> {
        match tool {
            PlanTool::Insert | PlanTool::Focus | PlanTool::Number => Some(Self::Lighting),
            PlanTool::InsertPipe => Some(Self::Rigging),
            PlanTool::InsertDrapery
            | PlanTool::InsertStageDeck
            | PlanTool::InsertScenery
            | PlanTool::InsertAV => Some(Self::Stage),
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
        PlanTool::InsertStageDeck => {
            state.deck_kind = match state.deck_kind {
                StageDeckInsertKind::Deck => StageDeckInsertKind::Stairs,
                StageDeckInsertKind::Stairs => StageDeckInsertKind::Ramp,
                StageDeckInsertKind::Ramp => StageDeckInsertKind::Deck,
            };
            state.deck_size = match state.deck_kind {
                StageDeckInsertKind::Deck => [2.0, 1.0, 0.40],
                StageDeckInsertKind::Stairs => [1.2, 2.0, 1.0],
                StageDeckInsertKind::Ramp => [1.5, 3.0, 1.0],
            };
            true
        }
        PlanTool::InsertScenery => {
            let all = SceneryInsertKind::ALL;
            let idx = all
                .iter()
                .position(|k| *k == state.scenery_kind)
                .map_or(0, |i| (i + 1) % all.len());
            let next = all[idx];
            state.scenery_kind = next;
            state.scenery_size = next.default_size();
            state.scenery_color = next.default_color();
            state.scenery_anchor = None;
            true
        }
        PlanTool::InsertAV => {
            let all = AvInsertKind::ALL;
            let idx = all
                .iter()
                .position(|k| *k == state.av_kind)
                .map_or(0, |i| (i + 1) % all.len());
            let next = all[idx];
            state.av_kind = next;
            state.av_size = next.default_size();
            state.av_z = next.default_z();
            state.av_anchor = None;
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
        PlanTool::InsertStageDeck => {
            state.deck_skirt = !state.deck_skirt;
            true
        }
        PlanTool::InsertScenery => {
            state.scenery_mode = match state.scenery_mode {
                SceneryInsertMode::Click => SceneryInsertMode::TwoPoint,
                SceneryInsertMode::TwoPoint => SceneryInsertMode::Click,
            };
            state.scenery_anchor = None;
            true
        }
        PlanTool::InsertAV => {
            if state.av_kind.supports_two_point() {
                state.av_mode = match state.av_mode {
                    SceneryInsertMode::Click => SceneryInsertMode::TwoPoint,
                    SceneryInsertMode::TwoPoint => SceneryInsertMode::Click,
                };
                state.av_anchor = None;
                true
            } else if state.av_kind.supports_mirror() {
                state.av_mirror_pair = !state.av_mirror_pair;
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
enum ExportKind {
    Plot,
    FocusNotes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FocusNotesFormat {
    TablePdf,
    CardsPdf,
    Csv,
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
    plan_cameras: [PlanCamera; 3],
    plan_settings: PlanSettings,
    plan_state: PlanInteractionState,
    plan_fit_requested: [bool; 3],
    insert_catalog_idx: usize,
    symbol_picker: SymbolPickerState,
    scene_import_pick_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    show_nav_panel: bool,
    show_oip_panel: bool,
    split_ratio: f32,
    quad_split_y: f32,
    command_palette: ui_command_palette::CommandPaletteState,
    active_tool_set: ToolSet,
    last_patch_version: u64,
    last_cmd_sent: Instant,
    start_time: Instant,
    selection: SelectionState,
    oip: OipBuffers,
    nav: NavPanelState,
    underlay: UnderlayUiState,
    render3d: Render3DState,
    export: ExportDialogState,
    gel_picker: GelPickerState,
    black_box: BlackBoxState,
    screenshot: ScreenshotState,
}

#[derive(Debug, Clone)]
pub(crate) struct DwgMappingsDialogState {
    pub mappings: dwg_rules::UserCatalogMappings,
    pub filter: String,
    pub new_key_buf: String,
    pub new_catalog_idx: usize,
    pub confirm_clear: bool,
    pub status_msg: String,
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
            plan_cameras: std::array::from_fn(|_| PlanCamera::default()),
            plan_settings: PlanSettings::default(),
            plan_state: PlanInteractionState::default(),
            plan_fit_requested: [true; 3],
            insert_catalog_idx: 0,
            symbol_picker: SymbolPickerState::default(),
            scene_import_pick_rx: None,
            show_nav_panel: true,
            show_oip_panel: true,
            split_ratio: 0.5,
            quad_split_y: 0.5,
            command_palette: ui_command_palette::CommandPaletteState::default(),
            active_tool_set: ToolSet::Lighting,
            last_patch_version: 0,
            last_cmd_sent: now - Duration::from_secs(1),
            start_time: now,
            selection: SelectionState::default(),
            oip: OipBuffers::default(),
            nav: NavPanelState::default(),
            underlay: UnderlayUiState::default(),
            render3d: Render3DState::default(),
            export: ExportDialogState::default(),
            gel_picker: GelPickerState::default(),
            black_box: BlackBoxState::default(),
            screenshot: ScreenshotState::default(),
        }
    }

    fn sync_from_source(&mut self) {
        let universes = self.source.universes();
        if !universes.is_empty() && !universes.contains(&self.selected_universe) {
            self.selected_universe = universes[0];
        }
        if let Some(next_id) = self.source.take_pending_select_id() {
            self.selection.fixtures.clear();
            self.selection.fixtures.push(next_id);
            self.oip.synced_id = None;
        }
        let patch = self.source.patch();
        if patch.version != self.last_patch_version {
            self.last_patch_version = patch.version;
            self.render3d.local_fog = patch.stage.fog_density;
            self.render3d.local_stage_enabled = patch.stage.enabled;
            self.render3d.focus_preview.clear();
            self.selection
                .fixtures
                .retain(|sel| patch.fixtures.iter().any(|f| f.id == *sel));
        }
    }

    fn send_throttled(&mut self, cmd: VizCommand, force: bool) {
        if force || self.last_cmd_sent.elapsed() >= Duration::from_millis(50) {
            self.last_cmd_sent = Instant::now();
            self.source.send_command(cmd);
        }
    }

    pub(crate) fn projection_idx(proj: PlanProjection) -> usize {
        match proj {
            PlanProjection::Top => 0,
            PlanProjection::Front => 1,
            PlanProjection::Side => 2,
        }
    }

    pub(crate) fn active_plan_camera(&self) -> &PlanCamera {
        &self.plan_cameras[Self::projection_idx(self.plan_settings.projection)]
    }

    pub(crate) fn active_plan_camera_mut(&mut self) -> &mut PlanCamera {
        let idx = Self::projection_idx(self.plan_settings.projection);
        &mut self.plan_cameras[idx]
    }

    pub(crate) fn request_plan_fit_active(&mut self) {
        let idx = Self::projection_idx(self.plan_settings.projection);
        self.plan_fit_requested[idx] = true;
    }

    pub(crate) fn request_plan_fit_all(&mut self) {
        self.plan_fit_requested = [true; 3];
    }
}

use ui_oip::{draw_gel_stack_chips, format_gel_optical_summary};

impl eframe::App for VizApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.sync_from_source();
        if let Some(out_path) = self.screenshot.out.clone() {
            if self.selection.fixtures.is_empty() {
                let patch = self.source.patch();
                if let Some(first) = patch.fixtures.first() {
                    self.selection.fixtures.push(first.id.clone());
                }
            }
            self.screenshot.frames = self.screenshot.frames.saturating_add(1);
            if self.screenshot.frames >= 25 && !self.screenshot.requested {
                self.screenshot.requested = true;
                let ctx_clone = ui.ctx().clone();
                let out_clone = out_path.clone();
                ui.ctx().request_screenshot(move |img| {
                    let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
                    if let Err(err) = image::save_buffer(
                        &out_clone,
                        &raw,
                        img.width() as u32,
                        img.height() as u32,
                        image::ColorType::Rgba8,
                    ) {
                        eprintln!("Failed to save screenshot {}: {err}", out_clone.display());
                    }
                    ctx_clone.send_viewport_cmd(egui::ViewportCommand::Close);
                    ctx_clone.request_repaint();
                });
            }
            ui.ctx().request_repaint();
        }
        self.handle_undo_redo_shortcuts(ui.ctx());
        self.handle_command_palette_shortcut(ui.ctx());
        self.handle_plan_tool_shortcuts(ui.ctx());
        egui::Panel::top("header").show(ui, |ui| self.header(ui));
        egui::Panel::bottom("status_bar")
            .resizable(false)
            .exact_size(24.0)
            .show(ui, |ui| self.unified_status_bar(ui));
        if self.view_mode.is_2d() || self.view_mode.is_3d() {
            if self.view_mode.is_2d() {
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
                    .default_size(310.0)
                    .min_size(300.0)
                    .max_size(450.0)
                    .show(ui, |ui| self.oip_sidebar(ui));
            }
            if self.view_mode.is_2d()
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
                            self.render3d.model_quality,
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
                    ViewMode::Split => self.split_2d_3d(ui),
                    ViewMode::Quad => self.quad_2d_3d(ui),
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
        self.underlay_extract_section_dialog(ui.ctx());
        self.dwg_fixture_discovery_dialog(ui.ctx());
        self.dwg_mappings_manager_dialog(ui.ctx());
        self.command_palette_dialog(ui.ctx());
        // Adaptive repaint cadence: 60 Hz in Stage 3D / Split / DMX Grid, ~30 Hz in Plan 2D with
        // Live DMX Fill, and light 5 Hz idle poll in static Plan 2D (input events still
        // trigger immediate repaints).
        let repaint_ms = match self.view_mode {
            ViewMode::Plan2D if !self.plan_settings.show_live_fill => 200,
            ViewMode::Plan2D => 33,
            ViewMode::Stage3D | ViewMode::Split | ViewMode::Quad | ViewMode::DmxGrid => 16,
        };
        ui.ctx()
            .request_repaint_after(Duration::from_millis(repaint_ms));
    }
}

fn main() -> eframe::Result {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--version" || a == "-V") {
        println!("olc-viz {OLC_VERSION}");
        return Ok(());
    }
    let cli_lang = args
        .iter()
        .position(|a| a == "--lang")
        .and_then(|i| args.get(i + 1))
        .cloned();
    olc_i18n::init(cli_lang.as_deref());
    let demo = args.iter().any(|a| a == "--demo");
    let endpoint = args
        .iter()
        .position(|a| a == "--endpoint")
        .and_then(|i| args.get(i + 1).cloned())
        .unwrap_or_else(|| zmq::DEFAULT_ENDPOINT.to_string());
    let initial_view = args
        .iter()
        .position(|a| a == "--view")
        .and_then(|i| args.get(i + 1))
        .map(|v| match v.to_ascii_lowercase().as_str() {
            "2d" | "plan" | "plan2d" => ViewMode::Plan2D,
            "split" | "2d3d" => ViewMode::Split,
            "quad" | "4view" => ViewMode::Quad,
            "dmx" | "grid" => ViewMode::DmxGrid,
            _ => ViewMode::Stage3D,
        });
    let screenshot_out = args
        .iter()
        .position(|a| a == "--screenshot")
        .and_then(|i| args.get(i + 1).cloned())
        .map(PathBuf::from);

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
            let mut app = VizApp::new(state, label);
            if let Some(vm) = initial_view {
                app.view_mode = vm;
            }
            if let Some(path) = screenshot_out {
                if app.view_mode.is_2d() {
                    app.plan_settings.show_live_fill = true;
                }
                app.screenshot.out = Some(path);
            }
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ui_dialogs::default_export_filename;

    #[test]
    fn default_export_filename_slugifies_title() {
        assert_eq!(
            default_export_filename("Hamlet Acte I", "pdf"),
            "hamlet_acte_i.pdf"
        );
        assert_eq!(default_export_filename("   ", "svg"), "lighting_plot.svg");
        assert_eq!(
            default_export_filename("Plan / Scène 1", "pdf"),
            "plan_sc_ne_1.pdf"
        );
    }

    #[test]
    fn tool_set_maps_specialty_tools_and_keeps_basic_independent() {
        assert_eq!(ToolSet::for_tool(PlanTool::SelectMove), None);
        assert_eq!(ToolSet::for_tool(PlanTool::Ruler), None);
        assert_eq!(ToolSet::for_tool(PlanTool::Insert), Some(ToolSet::Lighting));
        assert_eq!(ToolSet::for_tool(PlanTool::Focus), Some(ToolSet::Lighting));
        assert_eq!(ToolSet::for_tool(PlanTool::Number), Some(ToolSet::Lighting));
        assert_eq!(
            ToolSet::for_tool(PlanTool::InsertPipe),
            Some(ToolSet::Rigging)
        );
        assert_eq!(
            ToolSet::for_tool(PlanTool::InsertDrapery),
            Some(ToolSet::Stage)
        );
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

        assert!(cycle_secondary_tool_mode(
            PlanTool::Insert,
            &mut st,
            &mut picker_open
        ));
        assert!(picker_open);
        assert!(cycle_secondary_tool_mode(
            PlanTool::Insert,
            &mut st,
            &mut picker_open
        ));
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
        assert!(cycle_secondary_tool_mode(
            PlanTool::InsertDrapery,
            &mut st,
            &mut picker_open
        ));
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
        assert!(cycle_secondary_tool_mode(
            PlanTool::Focus,
            &mut st,
            &mut picker_open
        ));
        assert!((st.focus_height_z - 0.0).abs() < 1e-4);
        assert!(cycle_secondary_tool_mode(
            PlanTool::Focus,
            &mut st,
            &mut picker_open
        ));
        assert!((st.focus_height_z - 1.6).abs() < 1e-4);

        // Non-modal tools return false
        assert!(!cycle_primary_tool_mode(PlanTool::SelectMove, &mut st));
        assert!(!cycle_secondary_tool_mode(
            PlanTool::Ruler,
            &mut st,
            &mut picker_open
        ));
    }

    #[test]
    fn view_mode_quad_and_projection_idx_work() {
        assert!(ViewMode::Quad.is_2d());
        assert!(ViewMode::Quad.is_3d());
        assert_eq!(VizApp::projection_idx(PlanProjection::Top), 0);
        assert_eq!(VizApp::projection_idx(PlanProjection::Front), 1);
        assert_eq!(VizApp::projection_idx(PlanProjection::Side), 2);
    }

    #[test]
    fn olc_version_matches_root_version_file() {
        assert!(!OLC_VERSION.is_empty());
        let version_path =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../../VERSION");
        let file_version = std::fs::read_to_string(&version_path).unwrap_or_default();
        assert_eq!(OLC_VERSION, file_version.trim());
    }
}
