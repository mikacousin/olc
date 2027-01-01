//! Grouped domain state sub-structs for `VizApp`.

use super::*;

/// Active object selection across 2D, 3D, and Navigation panels.
#[derive(Default)]
pub(crate) struct SelectionState {
    pub(crate) fixtures: Vec<String>,
    pub(crate) pipe_uid: Option<String>,
    pub(crate) drapery_uid: Option<String>,
    pub(crate) focus_point_uid: Option<String>,
    pub(crate) annotation_uid: Option<String>,
    pub(crate) scene_object_uid: Option<String>,
}

/// Synchronized edit buffers and batch controls for the Object Info Palette (OIP).
pub(crate) struct OipBuffers {
    pub(crate) synced_id: Option<String>,
    pub(crate) label_buf: String,
    pub(crate) gel_buf: String,
    pub(crate) channel_buf: String,
    pub(crate) notes_buf: String,
    pub(crate) shutter_blade: usize,
    pub(crate) shutter_physical_handles: bool,
    pub(crate) batch_z: f32,
    pub(crate) batch_synced_key: Vec<String>,
    pub(crate) batch_gel_buf: String,
    pub(crate) batch_zoom: f32,
    pub(crate) batch_ratio: f32,
    pub(crate) batch_rot: f32,
    pub(crate) batch_tilt: f32,
    pub(crate) batch_yaw: f32,
    pub(crate) batch_shutters: Shutters,
    pub(crate) pipe_synced_uid: Option<String>,
    pub(crate) pipe_name_buf: String,
    pub(crate) pipe_move_fixtures: bool,
    pub(crate) drapery_synced_uid: Option<String>,
    pub(crate) drapery_name_buf: String,
    pub(crate) drapery_color_buf: String,
    pub(crate) fp_synced_uid: Option<String>,
    pub(crate) fp_name_buf: String,
    pub(crate) fp_color_buf: String,
    pub(crate) ann_synced_uid: Option<String>,
    pub(crate) ann_text_buf: String,
    pub(crate) ann_color_buf: String,
    pub(crate) scene_obj_synced_uid: Option<String>,
    pub(crate) scene_obj_name_buf: String,
    pub(crate) scene_obj_color_rgb: [f32; 3],
}

impl Default for OipBuffers {
    fn default() -> Self {
        Self {
            synced_id: None,
            label_buf: String::new(),
            gel_buf: String::new(),
            channel_buf: String::new(),
            notes_buf: String::new(),
            shutter_blade: 0,
            shutter_physical_handles: false,
            batch_z: 5.0,
            batch_synced_key: Vec::new(),
            batch_gel_buf: String::new(),
            batch_zoom: 25.0,
            batch_ratio: 1.0,
            batch_rot: 0.0,
            batch_tilt: 45.0,
            batch_yaw: 0.0,
            batch_shutters: Shutters::default(),
            pipe_synced_uid: None,
            pipe_name_buf: String::new(),
            pipe_move_fixtures: true,
            drapery_synced_uid: None,
            drapery_name_buf: String::new(),
            drapery_color_buf: String::new(),
            fp_synced_uid: None,
            fp_name_buf: String::new(),
            fp_color_buf: String::new(),
            ann_synced_uid: None,
            ann_text_buf: String::new(),
            ann_color_buf: String::new(),
            scene_obj_synced_uid: None,
            scene_obj_name_buf: String::new(),
            scene_obj_color_rgb: [0.7, 0.7, 0.72],
        }
    }
}

/// Left Navigation sidebar tabs, search filters, and layer editing buffers.
pub(crate) struct NavPanelState {
    pub(crate) tab: NavTab,
    pub(crate) fixture_filter: NavFixtureFilter,
    pub(crate) filter: String,
    pub(crate) scene_filter: String,
    pub(crate) selected_layer_id: String,
    pub(crate) layer_synced_id: Option<String>,
    pub(crate) layer_name_buf: String,
    pub(crate) new_layer_name_buf: String,
}

impl Default for NavPanelState {
    fn default() -> Self {
        Self {
            tab: NavTab::Fixtures,
            fixture_filter: NavFixtureFilter::All,
            filter: String::new(),
            scene_filter: String::new(),
            selected_layer_id: viz_core::LAYER_LIGHTING.to_string(),
            layer_synced_id: None,
            layer_name_buf: String::new(),
            new_layer_name_buf: String::new(),
        }
    }
}

pub(crate) enum DwgMappingsIoResult {
    Imported(crate::dwg_rules::UserCatalogMappings),
    Exported(Result<PathBuf, String>),
    Cancelled,
}

/// CAD/PDF underlay runtime, calibration, section extraction, and DWG discovery dialogs.
pub(crate) struct UnderlayUiState {
    pub(crate) rt: UnderlayRuntime,
    pub(crate) pick_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    pub(crate) selected_uid: Option<String>,
    pub(crate) show_3d: bool,
    pub(crate) auto_fit_uid: Option<String>,
    pub(crate) calib_dialog: Option<(String, [f32; 2], [f32; 2])>,
    pub(crate) calib_dist_m: f32,
    pub(crate) calib_axis: CalibrateAxis,
    pub(crate) section_extract_dialog: Option<SectionExtractDialogState>,
    pub(crate) dwg_discovery_dialog: Option<dwg_detect::DwgDiscoveryState>,
    pub(crate) dwg_mappings_dialog: Option<DwgMappingsDialogState>,
    pub(crate) dwg_mappings_io_rx: Option<mpsc::Receiver<DwgMappingsIoResult>>,
    pub(crate) dxf_layer_filter: String,
}

impl Default for UnderlayUiState {
    fn default() -> Self {
        Self {
            rt: UnderlayRuntime::default(),
            pick_rx: None,
            selected_uid: None,
            show_3d: true,
            auto_fit_uid: None,
            calib_dialog: None,
            calib_dist_m: 10.0,
            calib_axis: CalibrateAxis::Uniform,
            section_extract_dialog: None,
            dwg_discovery_dialog: None,
            dwg_mappings_dialog: None,
            dwg_mappings_io_rx: None,
            dxf_layer_filter: String::new(),
        }
    }
}

/// 3D viewport rendering, quality presets, scenery caches, and 3D focus-aiming state.
pub(crate) struct Render3DState {
    pub(crate) show_labels: bool,
    pub(crate) show_scenery: bool,
    pub(crate) scenery_3d_cache: Option<(u64, Arc<Vec<viz_core::SceneryMesh>>)>,
    pub(crate) scenery_2d_cache: Option<(u64, Arc<Vec<viz_core::SceneryMesh>>)>,
    pub(crate) model_quality: FixtureModelQuality,
    pub(crate) shadow_quality: viz_render::ShadowQuality,
    pub(crate) volumetric_quality: viz_render::VolumetricQuality,
    pub(crate) hdr_exposure: f32,
    pub(crate) bloom_enabled: bool,
    pub(crate) local_stage_enabled: bool,
    pub(crate) focus_mode: bool,
    pub(crate) focus_height_z: f32,
    pub(crate) local_fog: f32,
    pub(crate) gobo_phase: GoboPhaseTracker,
    pub(crate) focus_preview: Vec<(String, [f32; 3])>,
}

impl Default for Render3DState {
    fn default() -> Self {
        Self {
            show_labels: true,
            show_scenery: true,
            scenery_3d_cache: None,
            scenery_2d_cache: None,
            model_quality: FixtureModelQuality::Standard,
            shadow_quality: viz_render::ShadowQuality::Low,
            volumetric_quality: viz_render::VolumetricQuality::Medium,
            hdr_exposure: 1.0,
            bloom_enabled: true,
            local_stage_enabled: true,
            focus_mode: false,
            focus_height_z: 0.0,
            local_fog: 0.35,
            gobo_phase: GoboPhaseTracker::new(),
            focus_preview: Vec::new(),
        }
    }
}

/// PDF / SVG plot and Focus Notes export dialog state.
pub(crate) struct ExportDialogState {
    pub(crate) open: bool,
    pub(crate) kind: ExportKind,
    pub(crate) format: ExportFormat,
    pub(crate) focus_notes_format: FocusNotesFormat,
    pub(crate) focus_notes_group_by: FocusNotesGroupBy,
    pub(crate) focus_notes_card_scale: CardPlanScale,
    pub(crate) focus_notes_include_plot: bool,
    pub(crate) focus_notes_visible_only: bool,
    pub(crate) all_views: bool,
    pub(crate) paper: Paper,
    pub(crate) scale: ExportScale,
    pub(crate) gel_cut_list: GelCutListMode,
    pub(crate) title_block: TitleBlock,
    pub(crate) last_dir: Option<PathBuf>,
    pub(crate) save_rx: Option<mpsc::Receiver<Result<Option<PathBuf>, String>>>,
    pub(crate) status: Option<(bool, String)>,
}

impl Default for ExportDialogState {
    fn default() -> Self {
        Self {
            open: false,
            kind: ExportKind::Plot,
            format: ExportFormat::Pdf,
            focus_notes_format: FocusNotesFormat::TablePdf,
            focus_notes_group_by: FocusNotesGroupBy::Channel,
            focus_notes_card_scale: CardPlanScale::AutoFitBeam,
            focus_notes_include_plot: true,
            focus_notes_visible_only: true,
            all_views: false,
            paper: Paper::A3,
            scale: ExportScale::Auto,
            gel_cut_list: GelCutListMode::Auto,
            title_block: TitleBlock::default(),
            last_dir: None,
            save_rx: None,
            status: None,
        }
    }
}

/// Gel swatchbook dialog state.
pub(crate) struct GelPickerState {
    pub(crate) open: bool,
    pub(crate) query: String,
    pub(crate) mfg: String,
}

impl Default for GelPickerState {
    fn default() -> Self {
        Self {
            open: false,
            query: String::new(),
            mfg: "All".to_string(),
        }
    }
}

/// Black Box masking generator dialog state.
pub(crate) struct BlackBoxState {
    pub(crate) open: bool,
    pub(crate) pairs: usize,
    pub(crate) leg_w: f32,
    pub(crate) trim_z: f32,
    pub(crate) border_drop: f32,
    pub(crate) backdrop: bool,
    pub(crate) cyc: bool,
}

impl Default for BlackBoxState {
    fn default() -> Self {
        Self {
            open: false,
            pairs: 3,
            leg_w: 2.0,
            trim_z: 7.0,
            border_drop: 1.5,
            backdrop: true,
            cyc: false,
        }
    }
}

/// Offscreen / CLI screenshot capture state.
#[derive(Default)]
pub(crate) struct ScreenshotState {
    pub(crate) out: Option<PathBuf>,
    pub(crate) frames: u32,
    pub(crate) requested: bool,
}
