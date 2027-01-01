//! Centralized Fixture Library & GDTF importer view.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc;

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_core::CoreApp;
use olc_devices::{
    ChannelDefinition, ChannelRange, ChannelType, CieXyY, CurlHttpTransport, DmxModeDefinition,
    EmitterProfile, FixtureColorProfile, FixtureDefinition, FixtureLibrary, FixtureType,
    GdtfShareClient, GdtfShareEntry, Resolution, builtin_library,
};
use olc_files::{GdtfWheel, parse_gdtf_full_bytes};
use olc_i18n::tr;

use crate::storage::{load_gdtf_share_credentials, sanitize_fixture_stem, user_fixtures_dir};
use crate::theme::DARK;

const ALL_CHANNEL_TYPES: [ChannelType; 26] = [
    ChannelType::Intensity,
    ChannelType::Pan,
    ChannelType::Tilt,
    ChannelType::Red,
    ChannelType::Green,
    ChannelType::Blue,
    ChannelType::White,
    ChannelType::Amber,
    ChannelType::Lime,
    ChannelType::Cyan,
    ChannelType::Indigo,
    ChannelType::Magenta,
    ChannelType::Yellow,
    ChannelType::ColorWheel,
    ChannelType::GoboWheel,
    ChannelType::Strobe,
    ChannelType::StrobeDuration,
    ChannelType::Zoom,
    ChannelType::Focus,
    ChannelType::Iris,
    ChannelType::Prism,
    ChannelType::Frost,
    ChannelType::Macro,
    ChannelType::Reset,
    ChannelType::ColorTemp,
    ChannelType::Generic,
];

const COLOR_EMITTER_TYPES: [ChannelType; 10] = [
    ChannelType::Red,
    ChannelType::Green,
    ChannelType::Blue,
    ChannelType::White,
    ChannelType::Amber,
    ChannelType::Lime,
    ChannelType::Cyan,
    ChannelType::Indigo,
    ChannelType::Magenta,
    ChannelType::Yellow,
];

/// Provenance of a fixture definition in [`FixtureLibraryState`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FixtureSource {
    BuiltIn,
    Gdtf(PathBuf),
    UserJson(PathBuf),
}

impl FixtureSource {
    /// Human-readable source label for the catalog table.
    pub fn label(&self) -> &'static str {
        match self {
            Self::BuiltIn => "Built-in",
            Self::Gdtf(_) => "GDTF",
            Self::UserJson(_) => "User",
        }
    }

    /// Backing file path on disk for non-built-in fixtures, if any.
    pub fn disk_path(&self) -> Option<&Path> {
        match self {
            Self::BuiltIn => None,
            Self::Gdtf(p) | Self::UserJson(p) if !p.as_os_str().is_empty() => Some(p.as_path()),
            Self::Gdtf(_) | Self::UserJson(_) => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EditorTab {
    #[default]
    ModesChannels,
    RangesWheels,
    ColorProfile,
}

/// Shared fixture library state (built-in definitions + user `.json` & `.gdtf` profiles).
pub struct FixtureLibraryState {
    pub library: FixtureLibrary,
    pub wheels_by_key: BTreeMap<String, Vec<GdtfWheel>>,
    pub sources_by_key: BTreeMap<String, FixtureSource>,
    pub fixtures_dir: Option<PathBuf>,
    pub search: String,
    pub selected_key: Option<String>,
    pub last_status: Option<String>,
    pub editor_open: bool,
    pub share_window_open: bool,
    pub draft: FixtureDefinition,
    inspector_tab: EditorTab,
    editor_tab: EditorTab,
    editor_mode_idx: usize,
    editor_channel_idx: usize,
    pub share_user: String,
    pub share_pass: String,
    pub share_query: String,
    pub share_entries: Vec<GdtfShareEntry>,
    share_list_rx: Option<mpsc::Receiver<Result<Vec<GdtfShareEntry>, String>>>,
    share_dl_rx: Option<mpsc::Receiver<Result<Vec<u8>, String>>>,
    gdtf_pick_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
}

impl Default for FixtureLibraryState {
    fn default() -> Self {
        let mut state = Self::with_fixtures_dir(user_fixtures_dir());
        if let Some((user, pass)) = load_gdtf_share_credentials() {
            state.share_user = user;
            state.share_pass = pass;
        }
        state
    }
}

impl FixtureLibraryState {
    /// Construct a library state backed by `fixtures_dir` (or purely in-memory if `None`).
    pub fn with_fixtures_dir(fixtures_dir: Option<PathBuf>) -> Self {
        let library = builtin_library();
        let mut sources_by_key = BTreeMap::new();
        for def in library.all() {
            sources_by_key.insert(def.key(), FixtureSource::BuiltIn);
        }
        let selected_key = library.all().next().map(|d| d.key());
        let mut state = Self {
            library,
            wheels_by_key: BTreeMap::new(),
            sources_by_key,
            fixtures_dir: fixtures_dir.clone(),
            search: String::new(),
            selected_key,
            last_status: None,
            editor_open: false,
            share_window_open: false,
            draft: default_custom_draft(),
            inspector_tab: EditorTab::ModesChannels,
            editor_tab: EditorTab::ModesChannels,
            editor_mode_idx: 0,
            editor_channel_idx: 0,
            share_user: String::new(),
            share_pass: String::new(),
            share_query: String::new(),
            share_entries: Vec::new(),
            share_list_rx: None,
            share_dl_rx: None,
            gdtf_pick_rx: None,
        };
        if let Some(dir) = fixtures_dir {
            state.load_user_fixtures_from(&dir);
        }
        state
    }

    /// Scan `base_dir/gdtf/*.gdtf` and `base_dir/*.json` into `self.library`.
    pub fn load_user_fixtures_from(&mut self, base_dir: &Path) {
        let mut loaded = 0usize;
        let mut skipped = 0usize;

        let gdtf_dir = base_dir.join("gdtf");
        if let Ok(entries) = std::fs::read_dir(&gdtf_dir) {
            let mut paths: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("gdtf"))
                })
                .collect();
            paths.sort();
            for path in paths {
                if let Ok(bytes) = std::fs::read(&path)
                    && let Ok(parsed) = parse_gdtf_full_bytes(&bytes)
                {
                    let key = parsed.definition.key();
                    if !parsed.wheels.is_empty() {
                        self.wheels_by_key.insert(key.clone(), parsed.wheels);
                    }
                    self.sources_by_key.insert(key, FixtureSource::Gdtf(path));
                    self.library.register(parsed.definition);
                    loaded += 1;
                } else {
                    skipped += 1;
                }
            }
        }

        if let Ok(entries) = std::fs::read_dir(base_dir) {
            let mut paths: Vec<PathBuf> = entries
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| {
                    p.extension()
                        .and_then(|s| s.to_str())
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("json"))
                })
                .collect();
            paths.sort();
            for path in paths {
                if let Ok(bytes) = std::fs::read(&path)
                    && let Some(mut def) = parse_fixture_json_bytes(&bytes)
                {
                    def.is_builtin = false;
                    let key = def.key();
                    self.sources_by_key
                        .insert(key, FixtureSource::UserJson(path));
                    self.library.register(def);
                    loaded += 1;
                } else {
                    skipped += 1;
                }
            }
        }

        if loaded > 0 || skipped > 0 {
            self.last_status = Some(if skipped > 0 {
                format!("Loaded {loaded} user/GDTF fixture(s) ({skipped} skipped)")
            } else {
                format!("Loaded {loaded} user/GDTF fixture(s)")
            });
        }
    }

    /// Register `self.draft` into `self.library`, persist JSON if `fixtures_dir` is set, and select it.
    pub fn save_draft_to_library(&mut self) -> String {
        let mut def = self.draft.clone();
        if def.manufacturer.trim().is_empty() {
            def.manufacturer = "Custom".into();
        }
        if def.model.trim().is_empty() {
            def.model = "Unnamed".into();
        }
        if def.dmx_modes.is_empty() {
            def.dmx_modes = default_custom_draft().dmx_modes;
        }
        def.is_builtin = false;
        let key = def.key();

        let saved_path = if let Some(dir) = &self.fixtures_dir {
            let stem = sanitize_fixture_stem(&def.manufacturer, &def.model);
            let path = dir.join(format!("{stem}.json"));
            if let Err(err) = persist_json_definition(&path, &def) {
                let msg = format!("Saved {key} in memory (disk error: {err})");
                self.library.register(def);
                self.sources_by_key
                    .insert(key.clone(), FixtureSource::UserJson(PathBuf::new()));
                self.selected_key = Some(key);
                self.last_status = Some(msg.clone());
                self.editor_open = false;
                return msg;
            }
            path
        } else {
            PathBuf::new()
        };

        self.library.register(def);
        self.sources_by_key
            .insert(key.clone(), FixtureSource::UserJson(saved_path));
        self.selected_key = Some(key.clone());
        let msg = format!("Saved {key}");
        self.last_status = Some(msg.clone());
        self.editor_open = false;
        msg
    }

    /// Delete the currently selected non-built-in fixture from memory and disk.
    pub fn delete_selected(&mut self, used_count: usize) -> Result<String, String> {
        let key = self
            .selected_key
            .clone()
            .ok_or_else(|| "No fixture selected.".to_string())?;
        let (mfr, model) = key
            .split_once('/')
            .ok_or_else(|| "Invalid fixture key.".to_string())?;
        let is_builtin = self.library.get(mfr, model).is_some_and(|d| d.is_builtin)
            || matches!(self.sources_by_key.get(&key), Some(FixtureSource::BuiltIn));
        if is_builtin {
            return Err("Built-in fixtures cannot be deleted.".into());
        }
        if used_count > 0 {
            return Err(format!(
                "Cannot delete {key}: {used_count} fixture(s) currently patched."
            ));
        }

        if let Some(source) = self.sources_by_key.remove(&key)
            && let Some(path) = source.disk_path()
            && path.exists()
            && let Err(err) = std::fs::remove_file(path)
        {
            return Err(format!("Failed to delete {}: {err}", path.display()));
        }
        self.wheels_by_key.remove(&key);
        self.library.remove(mfr, model);
        self.selected_key = self.library.all().next().map(|d| d.key());
        let msg = format!("Deleted {key}");
        self.last_status = Some(msg.clone());
        Ok(msg)
    }

    fn open_editor_with(&mut self, def: FixtureDefinition) {
        self.draft = def;
        if self.draft.dmx_modes.is_empty() {
            self.draft.dmx_modes = default_custom_draft().dmx_modes;
        }
        self.editor_tab = EditorTab::ModesChannels;
        self.editor_mode_idx = 0;
        self.editor_channel_idx = 0;
        self.editor_open = true;
    }
}

fn persist_json_definition(path: &Path, def: &FixtureDefinition) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(def).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}

#[derive(serde::Deserialize)]
struct LegacyFixtureJson {
    #[serde(default)]
    manufacturer: String,
    #[serde(default)]
    model: String,
    #[serde(default)]
    fixture_type: Option<String>,
    #[serde(default)]
    dmx_modes: Vec<LegacyModeJson>,
    #[serde(default)]
    notes: String,
    #[serde(default = "legacy_default_beam_angle")]
    default_beam_angle: f32,
    #[serde(default = "legacy_default_beam_ratio")]
    default_beam_ratio: f32,
}

fn legacy_default_beam_angle() -> f32 {
    25.0
}

fn legacy_default_beam_ratio() -> f32 {
    1.0
}

#[derive(serde::Deserialize)]
struct LegacyModeJson {
    name: String,
    #[serde(default)]
    description: String,
    #[serde(default)]
    channel_defs: Vec<LegacyChannelJson>,
}

#[derive(serde::Deserialize)]
struct LegacyChannelJson {
    channel_type: String,
    offset: u16,
    #[serde(default)]
    label: String,
    #[serde(default)]
    default_value: f64,
    #[serde(default)]
    highlight_value: Option<f64>,
    #[serde(default)]
    fine_offset: Option<u16>,
    #[serde(default)]
    ultra_fine_offset: Option<u16>,
    #[serde(default)]
    ranges: Vec<LegacyRangeJson>,
}

#[derive(serde::Deserialize)]
struct LegacyRangeJson {
    #[serde(default)]
    label: String,
    #[serde(default)]
    value_min: u8,
    #[serde(default)]
    value_max: u8,
    #[serde(default)]
    physical_min: Option<f32>,
    #[serde(default)]
    physical_max: Option<f32>,
}

/// Parse a fixture `.json` file in either Rust native format or legacy Python format.
pub fn parse_fixture_json_bytes(bytes: &[u8]) -> Option<FixtureDefinition> {
    if let Ok(def) = serde_json::from_slice::<FixtureDefinition>(bytes) {
        return Some(def);
    }

    let legacy: LegacyFixtureJson = serde_json::from_slice(bytes).ok()?;
    if legacy.manufacturer.trim().is_empty() && legacy.model.trim().is_empty() {
        return None;
    }

    let fixture_type = legacy
        .fixture_type
        .as_deref()
        .and_then(|s| {
            serde_json::from_value::<FixtureType>(serde_json::Value::String(s.into())).ok()
        })
        .unwrap_or(FixtureType::Generic);

    let dmx_modes = legacy
        .dmx_modes
        .into_iter()
        .map(|m| {
            let channels = m
                .channel_defs
                .into_iter()
                .map(|c| {
                    let channel_type = serde_json::from_value::<ChannelType>(
                        serde_json::Value::String(c.channel_type),
                    )
                    .unwrap_or(ChannelType::Generic);
                    let resolution = if c.ultra_fine_offset.is_some() {
                        Resolution::Bits24
                    } else if c.fine_offset.is_some() {
                        Resolution::Bits16
                    } else {
                        Resolution::Bits8
                    };
                    let max_dmx = match resolution {
                        Resolution::Bits8 => 255.0,
                        Resolution::Bits16 => 65_535.0,
                        Resolution::Bits24 => 16_777_215.0,
                    };
                    let default_value = (c.default_value / max_dmx).clamp(0.0, 1.0) as f32;
                    let highlight_value = c.highlight_value.map_or_else(
                        || {
                            if channel_type == ChannelType::Intensity {
                                1.0
                            } else {
                                default_value
                            }
                        },
                        |hv| (hv / max_dmx).clamp(0.0, 1.0) as f32,
                    );
                    let ranges = c
                        .ranges
                        .into_iter()
                        .map(|r| ChannelRange {
                            dmx_from: r.value_min,
                            dmx_to: r.value_max,
                            name: r.label,
                            physical_from: r.physical_min,
                            physical_to: r.physical_max,
                            ..Default::default()
                        })
                        .collect();
                    ChannelDefinition {
                        channel_type,
                        offset: c.offset,
                        fine_offset: None,
                        label: c.label,
                        resolution,
                        default_value,
                        highlight_value,
                        ranges,
                    }
                })
                .collect();
            DmxModeDefinition {
                name: m.name,
                description: m.description,
                channels,
            }
        })
        .collect();

    Some(FixtureDefinition {
        manufacturer: legacy.manufacturer,
        model: legacy.model,
        fixture_type,
        dmx_modes,
        notes: legacy.notes,
        is_builtin: false,
        default_beam_angle: legacy.default_beam_angle,
        default_beam_ratio: legacy.default_beam_ratio,
        color_profile: None,
    })
}

/// Parse a `.gdtf` archive from `bytes`, register it in `state.library`, and persist to disk if configured.
pub fn import_gdtf_bytes_into_library(
    state: &mut FixtureLibraryState,
    bytes: &[u8],
) -> Result<String, String> {
    let parsed = parse_gdtf_full_bytes(bytes).map_err(|e| format!("Invalid GDTF: {e}"))?;
    let key = parsed.definition.key();
    let label = format!(
        "Imported {} ({} modes)",
        key,
        parsed.definition.dmx_modes.len()
    );

    let saved_path = if let Some(dir) = &state.fixtures_dir {
        let gdtf_dir = dir.join("gdtf");
        let stem = sanitize_fixture_stem(&parsed.definition.manufacturer, &parsed.definition.model);
        let path = gdtf_dir.join(format!("{stem}.gdtf"));
        if std::fs::create_dir_all(&gdtf_dir).is_ok() && std::fs::write(&path, bytes).is_ok() {
            path
        } else {
            PathBuf::new()
        }
    } else {
        PathBuf::new()
    };

    if !parsed.wheels.is_empty() {
        state.wheels_by_key.insert(key.clone(), parsed.wheels);
    }
    state
        .sources_by_key
        .insert(key.clone(), FixtureSource::Gdtf(saved_path));
    state.library.register(parsed.definition);
    state.selected_key = Some(key);
    state.last_status = Some(label.clone());
    Ok(label)
}

fn compute_used_counts(core: &CoreApp) -> BTreeMap<String, usize> {
    let mut counts = BTreeMap::new();
    for (_ch, dev) in core.show.patch.iter() {
        let key = format!("{}/{}", dev.manufacturer, dev.model);
        *counts.entry(key).or_insert(0) += 1;
    }
    counts
}

/// Render the Fixture Library & GDTF manager view.
pub fn show_fixture_library(ui: &mut egui::Ui, state: &mut FixtureLibraryState, core: &CoreApp) {
    poll_gdtf_share_jobs(ui, state);
    if let Some(rx) = state.gdtf_pick_rx.take() {
        match rx.try_recv() {
            Ok(Some(path)) => match std::fs::read(&path) {
                Ok(bytes) => {
                    if let Err(err) = import_gdtf_bytes_into_library(state, &bytes) {
                        state.last_status = Some(err);
                    }
                }
                Err(err) => {
                    state.last_status = Some(format!("Read error: {err}"));
                }
            },
            Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {}
            Err(mpsc::TryRecvError::Empty) => {
                state.gdtf_pick_rx = Some(rx);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    let used_counts = compute_used_counts(core);
    let selected_def = state
        .selected_key
        .as_deref()
        .and_then(|k| k.split_once('/'))
        .and_then(|(mfr, model)| state.library.get(mfr, model))
        .cloned();
    let selected_is_user = selected_def.as_ref().is_some_and(|d| !d.is_builtin);
    let selected_used = state
        .selected_key
        .as_deref()
        .and_then(|k| used_counts.get(k))
        .copied()
        .unwrap_or(0);

    ui.horizontal_wrapped(|ui| {
        ui.label(RichText::new("Search:").color(DARK.text_secondary));
        ui.add(
            egui::TextEdit::singleline(&mut state.search)
                .hint_text("Manufacturer or model...")
                .desired_width(180.0),
        );
        if ui.button(tr("+ Import GDTF")).clicked() && state.gdtf_pick_rx.is_none() {
            let (tx, rx) = mpsc::channel();
            state.gdtf_pick_rx = Some(rx);
            let repaint_ctx = ui.ctx().clone();
            std::thread::spawn(move || {
                let picked = rfd::FileDialog::new()
                    .add_filter("GDTF Fixture", &["gdtf"])
                    .pick_file();
                let _ = tx.send(picked);
                repaint_ctx.request_repaint();
            });
        }
        if ui.button(tr("+ New")).clicked() {
            state.open_editor_with(default_custom_draft());
        }
        if ui
            .add_enabled(selected_is_user, egui::Button::new(tr("Edit")))
            .clicked()
            && let Some(def) = &selected_def
        {
            state.open_editor_with(def.clone());
        }
        if ui
            .add_enabled(selected_def.is_some(), egui::Button::new(tr("Duplicate")))
            .clicked()
            && let Some(mut copy) = selected_def.clone()
        {
            copy.model = format!("{} (Custom)", copy.model);
            copy.is_builtin = false;
            state.open_editor_with(copy);
        }
        if ui
            .add_enabled(selected_is_user, egui::Button::new(tr("Delete")))
            .clicked()
        {
            if let Err(err) = state.delete_selected(selected_used) {
                state.last_status = Some(err);
            }
        }
        if ui
            .selectable_label(state.share_window_open, tr("GDTF Share…"))
            .clicked()
        {
            state.share_window_open = !state.share_window_open;
        }
        if let Some(status) = &state.last_status {
            ui.separator();
            ui.label(RichText::new(status).small().color(DARK.accent));
        }
    });

    ui.separator();

    struct CatalogRow {
        key: String,
        manufacturer: String,
        model: String,
        fixture_type: FixtureType,
        mode_count: usize,
        source_label: &'static str,
        used: usize,
    }

    let rows: Vec<CatalogRow> = state
        .library
        .search(&state.search)
        .into_iter()
        .map(|d| {
            let key = d.key();
            let source_label = state
                .sources_by_key
                .get(&key)
                .map_or("Built-in", FixtureSource::label);
            let used = used_counts.get(&key).copied().unwrap_or(0);
            CatalogRow {
                key,
                manufacturer: d.manufacturer.clone(),
                model: d.model.clone(),
                fixture_type: d.fixture_type,
                mode_count: d.dmx_modes.len(),
                source_label,
                used,
            }
        })
        .collect();

    let avail = ui.available_size();
    let left_w = (avail.x * 0.42)
        .clamp(360.0, 640.0)
        .min((avail.x - 280.0).max(240.0));
    let pane_h = avail.y.max(240.0);

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(left_w, pane_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                egui::ScrollArea::both()
                    .id_salt("fixture_lib_catalog")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("fixture_lib_grid")
                            .striped(true)
                            .min_col_width(44.0)
                            .spacing([10.0, 4.0])
                            .show(ui, |ui| {
                                for hdr in
                                    ["Manufacturer", "Model", "Type", "Modes", "Source", "Used"]
                                {
                                    ui.label(
                                        RichText::new(hdr)
                                            .strong()
                                            .small()
                                            .color(DARK.text_secondary),
                                    );
                                }
                                ui.end_row();

                                for row in &rows {
                                    let selected =
                                        state.selected_key.as_deref() == Some(row.key.as_str());
                                    let mfr_resp = ui.selectable_label(selected, &row.manufacturer);
                                    let model_resp = ui.selectable_label(selected, &row.model);
                                    ui.label(
                                        RichText::new(format!("{:?}", row.fixture_type)).small(),
                                    );
                                    ui.label(RichText::new(format!("{}", row.mode_count)).small());
                                    ui.label(RichText::new(row.source_label).small());
                                    let used_text = RichText::new(format!("{}", row.used)).small();
                                    let used_text = if row.used > 0 {
                                        used_text.strong().color(DARK.accent)
                                    } else {
                                        used_text.color(DARK.text_muted)
                                    };
                                    ui.label(used_text);
                                    ui.end_row();

                                    if mfr_resp.clicked() || model_resp.clicked() {
                                        state.selected_key = Some(row.key.clone());
                                    }
                                }
                            });
                    });
            },
        );

        ui.separator();

        ui.vertical(|ui| {
            ui.set_min_height(pane_h);
            if state.editor_open {
                show_custom_fixture_editor(ui, state);
            } else {
                show_selected_fixture_inspector(ui, state, selected_def.as_ref(), selected_used);
            }
        });
    });

    show_gdtf_share_window(ui.ctx(), state);
}

fn poll_gdtf_share_jobs(ui: &mut egui::Ui, state: &mut FixtureLibraryState) {
    if let Some(rx) = state.share_list_rx.take() {
        match rx.try_recv() {
            Ok(Ok(entries)) => {
                state.last_status = Some(format!("GDTF Share: {} fixtures", entries.len()));
                state.share_entries = entries;
            }
            Ok(Err(err)) => {
                state.last_status = Some(format!("GDTF Share: {err}"));
            }
            Err(mpsc::TryRecvError::Empty) => {
                state.share_list_rx = Some(rx);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
    }
    if let Some(rx) = state.share_dl_rx.take() {
        match rx.try_recv() {
            Ok(Ok(bytes)) => {
                if let Err(err) = import_gdtf_bytes_into_library(state, &bytes) {
                    state.last_status = Some(err);
                }
            }
            Ok(Err(err)) => {
                state.last_status = Some(format!("Download failed: {err}"));
            }
            Err(mpsc::TryRecvError::Empty) => {
                state.share_dl_rx = Some(rx);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(80));
            }
            Err(mpsc::TryRecvError::Disconnected) => {}
        }
    }
}

fn show_selected_fixture_inspector(
    ui: &mut egui::Ui,
    state: &mut FixtureLibraryState,
    selected_def: Option<&FixtureDefinition>,
    used_count: usize,
) {
    let Some(def) = selected_def else {
        ui.label(RichText::new("Select a fixture definition.").color(DARK.text_muted));
        return;
    };

    let source_label = state
        .sources_by_key
        .get(&def.key())
        .map_or("Built-in", FixtureSource::label);
    ui.heading(format!("{} — {}", def.manufacturer, def.model));
    ui.label(
        RichText::new(format!(
            "Type: {:?}  |  Source: {}  |  Used: {}  |  Beam: {:.1}° (ratio {:.2})",
            def.fixture_type,
            source_label,
            used_count,
            def.default_beam_angle,
            def.default_beam_ratio
        ))
        .small()
        .color(DARK.text_secondary),
    );
    if !def.notes.trim().is_empty() {
        ui.label(RichText::new(&def.notes).small().color(DARK.text_muted));
    }
    ui.separator();

    ui.horizontal(|ui| {
        ui.selectable_value(
            &mut state.inspector_tab,
            EditorTab::ModesChannels,
            "Modes & Channels",
        );
        ui.selectable_value(
            &mut state.inspector_tab,
            EditorTab::RangesWheels,
            "Ranges / Wheels",
        );
        ui.selectable_value(
            &mut state.inspector_tab,
            EditorTab::ColorProfile,
            "Color Profile",
        );
    });
    ui.separator();

    egui::ScrollArea::vertical()
        .id_salt("fixture_lib_inspector")
        .auto_shrink([false, false])
        .show(ui, |ui| match state.inspector_tab {
            EditorTab::ModesChannels => {
                for mode in &def.dmx_modes {
                    egui::Frame::new()
                        .fill(DARK.bg_card)
                        .stroke(Stroke::new(1.0, DARK.border_subtle))
                        .corner_radius(CornerRadius::same(4))
                        .inner_margin(Margin::symmetric(8, 6))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "Mode: {} ({} ch)",
                                    mode.name,
                                    mode.footprint()
                                ))
                                .strong(),
                            );
                            for ch in &mode.channels {
                                ui.label(
                                    RichText::new(format!(
                                        "  +{:<2}  {:?}  ({})  {:?}  def={} hi={}",
                                        ch.offset + 1,
                                        ch.channel_type,
                                        ch.label,
                                        ch.resolution,
                                        norm_to_u8(ch.default_value),
                                        norm_to_u8(ch.highlight_value),
                                    ))
                                    .monospace()
                                    .small(),
                                );
                            }
                        });
                }
            }
            EditorTab::RangesWheels => {
                let mut any_range = false;
                for mode in &def.dmx_modes {
                    for ch in &mode.channels {
                        if ch.ranges.is_empty() {
                            continue;
                        }
                        any_range = true;
                        ui.strong(format!(
                            "{} · +{} {} ({:?})",
                            mode.name,
                            ch.offset + 1,
                            ch.label,
                            ch.channel_type
                        ));
                        for r in &ch.ranges {
                            ui.label(
                                RichText::new(format!(
                                    "  DMX {:>3}..={:<3}  {}",
                                    r.dmx_from, r.dmx_to, r.name
                                ))
                                .monospace()
                                .small(),
                            );
                        }
                    }
                }
                if !any_range {
                    ui.label(RichText::new("No channel ranges defined.").color(DARK.text_muted));
                }
                if let Some(wheels) = state.wheels_by_key.get(&def.key()) {
                    ui.separator();
                    ui.strong(format!("Wheels ({})", wheels.len()));
                    for w in wheels {
                        ui.label(
                            RichText::new(format!("• {} ({} slots)", w.name, w.slots.len()))
                                .small(),
                        );
                    }
                }
            }
            EditorTab::ColorProfile => {
                if let Some(profile) = &def.color_profile {
                    ui.strong(format!(
                        "Color Profile ({} emitters)",
                        profile.emitters.len()
                    ));
                    for em in &profile.emitters {
                        ui.label(
                            RichText::new(format!(
                                "• {:?}: xy=({:.3}, {:.3}) Y={:.3} lm={:.3}",
                                em.channel_type, em.xy.x, em.xy.y, em.xy.big_y, em.relative_lumen
                            ))
                            .monospace()
                            .small(),
                        );
                    }
                } else {
                    ui.label(
                        RichText::new("No custom color profile (uses default RGBW).")
                            .color(DARK.text_muted),
                    );
                }
            }
        });
}

fn show_gdtf_share_window(ctx: &egui::Context, state: &mut FixtureLibraryState) {
    if !state.share_window_open {
        return;
    }
    let mut open = state.share_window_open;
    egui::Window::new("GDTF Share Online")
        .open(&mut open)
        .resizable(true)
        .default_size([540.0, 420.0])
        .show(ctx, |ui| {
            ui.horizontal_wrapped(|ui| {
                ui.label("User:");
                ui.add(egui::TextEdit::singleline(&mut state.share_user).desired_width(120.0));
                ui.label("Password:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.share_pass)
                        .password(true)
                        .desired_width(120.0),
                );
                let busy = state.share_list_rx.is_some() || state.share_dl_rx.is_some();
                if ui
                    .add_enabled(!busy, egui::Button::new("Login & Fetch Catalog"))
                    .clicked()
                {
                    let user = state.share_user.clone();
                    let pass = state.share_pass.clone();
                    let (tx, rx) = mpsc::channel();
                    state.share_list_rx = Some(rx);
                    state.last_status = Some("Connecting to gdtf-share.com...".into());
                    std::thread::spawn(move || {
                        let mut client = GdtfShareClient::default();
                        let res = client
                            .login(&user, &pass)
                            .and_then(|()| client.fetch_list())
                            .map_err(|e| e.to_string());
                        let _ = tx.send(res);
                    });
                }
                if busy {
                    ui.spinner();
                }
            });

            if !state.share_entries.is_empty() {
                ui.horizontal(|ui| {
                    ui.label("Filter:");
                    ui.add(egui::TextEdit::singleline(&mut state.share_query).desired_width(200.0));
                });
                let hits = GdtfShareClient::<CurlHttpTransport>::search(
                    &state.share_entries,
                    &state.share_query,
                );
                let mut dl_rid: Option<u64> = None;
                egui::ScrollArea::vertical()
                    .max_height(150.0)
                    .show(ui, |ui| {
                        for entry in hits.into_iter().take(40) {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} · {} (rev {})",
                                        entry.manufacturer, entry.fixture, entry.revision
                                    ))
                                    .small(),
                                );
                                if ui.small_button("Download").clicked() {
                                    dl_rid = Some(entry.rid);
                                }
                            });
                        }
                    });
                if let Some(rid) = dl_rid {
                    let user = state.share_user.clone();
                    let pass = state.share_pass.clone();
                    let (tx, rx) = mpsc::channel();
                    state.share_dl_rx = Some(rx);
                    state.last_status = Some(format!("Downloading GDTF rid={rid}..."));
                    std::thread::spawn(move || {
                        let mut client = GdtfShareClient::default();
                        let res = if user.is_empty() {
                            client.download_gdtf(rid)
                        } else {
                            client
                                .login(&user, &pass)
                                .and_then(|()| client.download_gdtf(rid))
                        }
                        .map_err(|e| e.to_string());
                        let _ = tx.send(res);
                    });
                }
            }
        });
    state.share_window_open = open;
}

fn default_custom_draft() -> FixtureDefinition {
    FixtureDefinition {
        manufacturer: "Custom".into(),
        model: "New Fixture".into(),
        fixture_type: FixtureType::Generic,
        dmx_modes: vec![DmxModeDefinition {
            name: "Standard".into(),
            description: "Custom DMX mode".into(),
            channels: vec![ChannelDefinition::simple(
                ChannelType::Intensity,
                0,
                "Dimmer",
                0,
                255,
            )],
        }],
        notes: String::new(),
        is_builtin: false,
        default_beam_angle: 25.0,
        default_beam_ratio: 0.7,
        color_profile: None,
    }
}

fn norm_to_u8(val: f32) -> u8 {
    (val.clamp(0.0, 1.0) * 255.0).round() as u8
}

fn show_custom_fixture_editor(ui: &mut egui::Ui, state: &mut FixtureLibraryState) {
    if state.draft.dmx_modes.is_empty() {
        state.draft.dmx_modes = default_custom_draft().dmx_modes;
    }
    if state.editor_mode_idx >= state.draft.dmx_modes.len() {
        state.editor_mode_idx = 0;
    }

    egui::Frame::new()
        .fill(DARK.bg_card)
        .stroke(Stroke::new(1.0, DARK.accent))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(tr("Custom Fixture Editor"))
                        .strong()
                        .color(DARK.accent),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        state.editor_open = false;
                    }
                    if ui.button(tr("Save to Library")).clicked() {
                        state.save_draft_to_library();
                    }
                });
            });

            ui.horizontal_wrapped(|ui| {
                ui.label("Mfr:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.draft.manufacturer).desired_width(110.0),
                );
                ui.label("Model:");
                ui.add(egui::TextEdit::singleline(&mut state.draft.model).desired_width(140.0));
                ui.label(tr("Type:"));
                egui::ComboBox::from_id_salt("custom_fix_type")
                    .selected_text(format!("{:?}", state.draft.fixture_type))
                    .show_ui(ui, |ui| {
                        for ft in [
                            FixtureType::Dimmer,
                            FixtureType::MovingHead,
                            FixtureType::LedPar,
                            FixtureType::Strobe,
                            FixtureType::Laser,
                            FixtureType::Generic,
                        ] {
                            ui.selectable_value(
                                &mut state.draft.fixture_type,
                                ft,
                                format!("{ft:?}"),
                            );
                        }
                    });
                ui.label("Beam °:");
                ui.add(
                    egui::DragValue::new(&mut state.draft.default_beam_angle)
                        .range(0.0..=170.0)
                        .speed(0.5),
                );
                ui.label("Ratio:");
                ui.add(
                    egui::DragValue::new(&mut state.draft.default_beam_ratio)
                        .range(0.05..=1.0)
                        .speed(0.02),
                );
                ui.label("Notes:");
                ui.add(egui::TextEdit::singleline(&mut state.draft.notes).desired_width(160.0));
            });

            ui.separator();
            ui.horizontal(|ui| {
                ui.selectable_value(
                    &mut state.editor_tab,
                    EditorTab::ModesChannels,
                    "Modes & Channels",
                );
                ui.selectable_value(
                    &mut state.editor_tab,
                    EditorTab::RangesWheels,
                    "Ranges / Wheels",
                );
                ui.selectable_value(
                    &mut state.editor_tab,
                    EditorTab::ColorProfile,
                    "Color Profile",
                );
            });
            ui.separator();

            match state.editor_tab {
                EditorTab::ModesChannels => show_editor_modes_tab(ui, state),
                EditorTab::RangesWheels => show_editor_ranges_tab(ui, state),
                EditorTab::ColorProfile => show_editor_color_tab(ui, state),
            }
        });
}

fn show_editor_modes_tab(ui: &mut egui::Ui, state: &mut FixtureLibraryState) {
    let mode_count = state.draft.dmx_modes.len();
    let mode_idx = state.editor_mode_idx.min(mode_count - 1);

    ui.horizontal_wrapped(|ui| {
        ui.label("Active Mode:");
        let active_name = state.draft.dmx_modes[mode_idx].name.clone();
        egui::ComboBox::from_id_salt("editor_active_mode")
            .selected_text(format!(
                "{active_name} ({} ch)",
                state.draft.dmx_modes[mode_idx].footprint()
            ))
            .show_ui(ui, |ui| {
                for (i, m) in state.draft.dmx_modes.iter().enumerate() {
                    ui.selectable_value(
                        &mut state.editor_mode_idx,
                        i,
                        format!("{} ({} ch)", m.name, m.footprint()),
                    );
                }
            });
        if ui.small_button("+ Mode").clicked() {
            let idx = state.draft.dmx_modes.len() + 1;
            state.draft.dmx_modes.push(DmxModeDefinition {
                name: format!("Mode {idx}"),
                description: String::new(),
                channels: vec![ChannelDefinition::simple(
                    ChannelType::Intensity,
                    0,
                    "Dimmer",
                    0,
                    255,
                )],
            });
            state.editor_mode_idx = state.draft.dmx_modes.len() - 1;
        }
        if ui.small_button("Duplicate Mode").clicked() {
            let mut copy = state.draft.dmx_modes[mode_idx].clone();
            copy.name = format!("{} (Copy)", copy.name);
            state.draft.dmx_modes.push(copy);
            state.editor_mode_idx = state.draft.dmx_modes.len() - 1;
        }
        if ui
            .add_enabled(mode_count > 1, egui::Button::new("Delete Mode").small())
            .clicked()
        {
            state.draft.dmx_modes.remove(mode_idx);
            state.editor_mode_idx = state.editor_mode_idx.min(state.draft.dmx_modes.len() - 1);
        }
    });

    let mode_idx = state.editor_mode_idx.min(state.draft.dmx_modes.len() - 1);
    let mode = &mut state.draft.dmx_modes[mode_idx];
    ui.horizontal_wrapped(|ui| {
        ui.label("Mode Name:");
        ui.add(egui::TextEdit::singleline(&mut mode.name).desired_width(130.0));
        ui.label("Description:");
        ui.add(egui::TextEdit::singleline(&mut mode.description).desired_width(200.0));
        ui.label(RichText::new(format!("Footprint: {} ch", mode.footprint())).small());
        if ui.small_button("+ Channel").clicked() {
            let next_off = mode.footprint();
            mode.channels.push(ChannelDefinition::simple(
                ChannelType::Generic,
                next_off,
                format!("Ch {}", next_off + 1),
                0,
                255,
            ));
        }
    });

    let mut remove_idx = None;
    egui::ScrollArea::vertical()
        .id_salt("editor_channels_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("editor_channels_grid")
                .striped(true)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    for hdr in [
                        "#",
                        "Offset",
                        "Label",
                        "Type",
                        "Res",
                        "Default",
                        "Highlight",
                        "",
                    ] {
                        ui.label(RichText::new(hdr).small().strong());
                    }
                    ui.end_row();

                    for (i, ch) in mode.channels.iter_mut().enumerate() {
                        ui.label(RichText::new(format!("#{}", i + 1)).monospace().small());
                        ui.add(egui::DragValue::new(&mut ch.offset).range(0..=511));
                        ui.add(egui::TextEdit::singleline(&mut ch.label).desired_width(95.0));
                        egui::ComboBox::from_id_salt(("custom_ch_type", mode_idx, i))
                            .selected_text(format!("{:?}", ch.channel_type))
                            .show_ui(ui, |ui| {
                                for ct in ALL_CHANNEL_TYPES {
                                    ui.selectable_value(
                                        &mut ch.channel_type,
                                        ct,
                                        format!("{ct:?}"),
                                    );
                                }
                            });
                        egui::ComboBox::from_id_salt(("custom_ch_res", mode_idx, i))
                            .selected_text(format!("{:?}", ch.resolution))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut ch.resolution, Resolution::Bits8, "8-bit");
                                ui.selectable_value(
                                    &mut ch.resolution,
                                    Resolution::Bits16,
                                    "16-bit",
                                );
                                ui.selectable_value(
                                    &mut ch.resolution,
                                    Resolution::Bits24,
                                    "24-bit",
                                );
                            });
                        let mut def_u8 = norm_to_u8(ch.default_value);
                        if ui
                            .add(egui::DragValue::new(&mut def_u8).range(0..=255))
                            .changed()
                        {
                            ch.default_value = f32::from(def_u8) / 255.0;
                        }
                        let mut hi_u8 = norm_to_u8(ch.highlight_value);
                        if ui
                            .add(egui::DragValue::new(&mut hi_u8).range(0..=255))
                            .changed()
                        {
                            ch.highlight_value = f32::from(hi_u8) / 255.0;
                        }
                        if ui.small_button("×").clicked() {
                            remove_idx = Some(i);
                        }
                        ui.end_row();
                    }
                });
        });

    if let Some(idx) = remove_idx
        && mode.channels.len() > 1
    {
        mode.channels.remove(idx);
    }
}

fn show_editor_ranges_tab(ui: &mut egui::Ui, state: &mut FixtureLibraryState) {
    let mode_idx = state.editor_mode_idx.min(state.draft.dmx_modes.len() - 1);
    let ch_count = state.draft.dmx_modes[mode_idx].channels.len();

    if ch_count == 0 {
        ui.label(RichText::new("No channels in active mode.").color(DARK.text_muted));
    } else {
        if state.editor_channel_idx >= ch_count {
            state.editor_channel_idx = 0;
        }
        let mode = &mut state.draft.dmx_modes[mode_idx];
        ui.horizontal_wrapped(|ui| {
            ui.label("Channel:");
            let cur_ch = &mode.channels[state.editor_channel_idx];
            egui::ComboBox::from_id_salt("editor_range_channel")
                .selected_text(format!(
                    "+{} {} ({:?})",
                    cur_ch.offset + 1,
                    cur_ch.label,
                    cur_ch.channel_type
                ))
                .show_ui(ui, |ui| {
                    for (i, ch) in mode.channels.iter().enumerate() {
                        ui.selectable_value(
                            &mut state.editor_channel_idx,
                            i,
                            format!("+{} {} ({:?})", ch.offset + 1, ch.label, ch.channel_type),
                        );
                    }
                });
            if ui.small_button("+ Add Range").clicked() {
                mode.channels[state.editor_channel_idx]
                    .ranges
                    .push(ChannelRange {
                        dmx_from: 0,
                        dmx_to: 255,
                        name: "Range".into(),
                        physical_from: None,
                        physical_to: None,
                        ..Default::default()
                    });
            }
        });

        let ch = &mut mode.channels[state.editor_channel_idx];
        let mut remove_idx = None;
        egui::Grid::new("editor_ranges_grid")
            .striped(true)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                for hdr in ["DMX From", "DMX To", "Name", "Phys From", "Phys To", ""] {
                    ui.label(RichText::new(hdr).small().strong());
                }
                ui.end_row();

                for (i, r) in ch.ranges.iter_mut().enumerate() {
                    ui.add(egui::DragValue::new(&mut r.dmx_from).range(0..=255));
                    ui.add(egui::DragValue::new(&mut r.dmx_to).range(0..=255));
                    ui.add(egui::TextEdit::singleline(&mut r.name).desired_width(130.0));

                    let mut has_pf = r.physical_from.is_some();
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut has_pf, "").changed() {
                            r.physical_from = has_pf.then_some(0.0);
                        }
                        if let Some(pf) = &mut r.physical_from {
                            ui.add(egui::DragValue::new(pf).speed(0.1));
                        }
                    });

                    let mut has_pt = r.physical_to.is_some();
                    ui.horizontal(|ui| {
                        if ui.checkbox(&mut has_pt, "").changed() {
                            r.physical_to = has_pt.then_some(1.0);
                        }
                        if let Some(pt) = &mut r.physical_to {
                            ui.add(egui::DragValue::new(pt).speed(0.1));
                        }
                    });

                    if ui.small_button("×").clicked() {
                        remove_idx = Some(i);
                    }
                    ui.end_row();
                }
            });
        if let Some(idx) = remove_idx {
            ch.ranges.remove(idx);
        }
    }

    if let Some(wheels) = state.wheels_by_key.get(&state.draft.key()) {
        ui.separator();
        ui.strong(format!("GDTF Wheels ({})", wheels.len()));
        for w in wheels {
            ui.label(RichText::new(format!("• {} ({} slots)", w.name, w.slots.len())).small());
        }
    }
}

fn show_editor_color_tab(ui: &mut egui::Ui, state: &mut FixtureLibraryState) {
    if state.draft.color_profile.is_none() {
        ui.horizontal(|ui| {
            ui.label(RichText::new("No custom color profile defined.").color(DARK.text_muted));
            if ui.small_button("+ Default RGBW Profile").clicked() {
                state.draft.color_profile = Some(FixtureColorProfile::default_rgbw());
            }
            if ui.small_button("+ Empty Profile").clicked() {
                state.draft.color_profile = Some(FixtureColorProfile::default());
            }
        });
        return;
    }

    let mut clear_profile = false;
    if let Some(profile) = &mut state.draft.color_profile {
        ui.horizontal(|ui| {
            if ui.small_button("+ Emitter").clicked() {
                profile.emitters.push(EmitterProfile {
                    channel_type: ChannelType::Red,
                    xy: CieXyY {
                        x: 0.64,
                        y: 0.33,
                        big_y: 0.2126,
                    },
                    relative_lumen: 1.0,
                    spectrum: None,
                });
            }
            if ui.small_button("Clear Profile").clicked() {
                clear_profile = true;
            }
        });

        let mut remove_idx = None;
        egui::Grid::new("editor_color_profile_grid")
            .striped(true)
            .spacing([8.0, 4.0])
            .show(ui, |ui| {
                for hdr in ["Emitter", "CIE x", "CIE y", "CIE Y", "Rel. Lumen", ""] {
                    ui.label(RichText::new(hdr).small().strong());
                }
                ui.end_row();

                for (i, em) in profile.emitters.iter_mut().enumerate() {
                    egui::ComboBox::from_id_salt(("editor_emitter_ct", i))
                        .selected_text(format!("{:?}", em.channel_type))
                        .show_ui(ui, |ui| {
                            for ct in COLOR_EMITTER_TYPES {
                                ui.selectable_value(&mut em.channel_type, ct, format!("{ct:?}"));
                            }
                        });
                    ui.add(
                        egui::DragValue::new(&mut em.xy.x)
                            .range(0.0..=1.0)
                            .speed(0.005),
                    );
                    ui.add(
                        egui::DragValue::new(&mut em.xy.y)
                            .range(0.0..=1.0)
                            .speed(0.005),
                    );
                    ui.add(
                        egui::DragValue::new(&mut em.xy.big_y)
                            .range(0.0..=1.0)
                            .speed(0.005),
                    );
                    ui.add(
                        egui::DragValue::new(&mut em.relative_lumen)
                            .range(0.0..=10.0)
                            .speed(0.05),
                    );
                    if ui.small_button("×").clicked() {
                        remove_idx = Some(i);
                    }
                    ui.end_row();
                }
            });
        if let Some(idx) = remove_idx {
            profile.emitters.remove(idx);
        }
    }
    if clear_profile {
        state.draft.color_profile = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp_fixtures_dir(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("olc_fixlib_{name}_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create temp fixtures dir");
        dir
    }

    #[test]
    fn imports_gdtf_fixture_into_shared_library() {
        let mut state = FixtureLibraryState::with_fixtures_dir(None);
        let initial_len = state.library.len();
        let bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../test/data/sample_moving_head_gobos.gdtf"
        ))
        .expect("read gdtf");
        let msg = import_gdtf_bytes_into_library(&mut state, &bytes).expect("import gdtf");
        assert!(msg.contains("Imported"));
        assert_eq!(state.library.len(), initial_len + 1);
    }

    #[test]
    fn creates_and_saves_custom_fixture_definition() {
        let mut state = FixtureLibraryState::with_fixtures_dir(None);
        let initial_len = state.library.len();
        state.draft.manufacturer = "Acme".into();
        state.draft.model = "Custom Wash".into();
        let msg = state.save_draft_to_library();
        assert!(msg.contains("Acme/Custom Wash"));
        assert_eq!(state.library.len(), initial_len + 1);
        assert!(state.library.get("Acme", "Custom Wash").is_some());
    }

    #[test]
    fn loads_persists_and_deletes_user_and_gdtf_fixtures_on_disk() {
        let dir = temp_fixtures_dir("persist_delete");
        let gdtf_bytes = std::fs::read(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../test/data/sample_moving_head_gobos.gdtf"
        ))
        .expect("read sample gdtf");

        let mut state = FixtureLibraryState::with_fixtures_dir(Some(dir.clone()));
        import_gdtf_bytes_into_library(&mut state, &gdtf_bytes).expect("import gdtf");

        state.draft = default_custom_draft();
        state.draft.manufacturer = "Acme".into();
        state.draft.model = "MultiMode Spot".into();
        state.draft.dmx_modes.push(DmxModeDefinition {
            name: "Extended".into(),
            description: "With range".into(),
            channels: vec![ChannelDefinition {
                channel_type: ChannelType::Strobe,
                offset: 0,
                fine_offset: None,
                label: "Shutter".into(),
                resolution: Resolution::Bits8,
                default_value: 0.0,
                highlight_value: 1.0,
                ranges: vec![ChannelRange {
                    dmx_from: 0,
                    dmx_to: 10,
                    name: "Open".into(),
                    physical_from: Some(0.0),
                    physical_to: Some(0.0),
                    ..Default::default()
                }],
            }],
        });
        state.draft.color_profile = Some(FixtureColorProfile::default_rgbw());
        state.save_draft_to_library();

        // Reload from the same directory to verify auto-loading of both .gdtf and .json.
        let mut reloaded = FixtureLibraryState::with_fixtures_dir(Some(dir.clone()));
        let custom = reloaded
            .library
            .get("Acme", "MultiMode Spot")
            .expect("reloaded custom fixture");
        assert_eq!(custom.dmx_modes.len(), 2);
        assert_eq!(custom.dmx_modes[1].channels[0].ranges.len(), 1);
        assert!(custom.color_profile.is_some());
        assert_eq!(
            reloaded
                .sources_by_key
                .get("Acme/MultiMode Spot")
                .map(FixtureSource::label),
            Some("User")
        );

        // Built-in cannot be deleted.
        reloaded.selected_key = Some("Generic/Dimmer".into());
        assert!(reloaded.delete_selected(0).is_err());

        // Patched user fixture cannot be deleted while used > 0.
        reloaded.selected_key = Some("Acme/MultiMode Spot".into());
        assert!(reloaded.delete_selected(2).is_err());

        // Deleting when unused removes from memory and disk.
        let json_path = reloaded
            .sources_by_key
            .get("Acme/MultiMode Spot")
            .and_then(FixtureSource::disk_path)
            .expect("json path")
            .to_path_buf();
        assert!(json_path.exists());
        reloaded.delete_selected(0).expect("delete unused");
        assert!(!json_path.exists());
        assert!(reloaded.library.get("Acme", "MultiMode Spot").is_none());

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn loads_legacy_python_json_and_reports_skipped_files() {
        let dir = temp_fixtures_dir("legacy_json");
        let legacy_json = r#"{
  "manufacturer": "Robe",
  "model": "Legacy Spot",
  "fixture_type": "moving_head",
  "notes": "From Python",
  "is_builtin": false,
  "default_beam_angle": 18.0,
  "default_beam_ratio": 1.2,
  "dmx_modes": [
    {
      "name": "Mode 1",
      "description": "16-bit pan",
      "channel_defs": [
        {
          "channel_type": "pan",
          "offset": 0,
          "label": "Pan",
          "default_value": 32768,
          "highlight_value": null,
          "fine_offset": 1,
          "ultra_fine_offset": null,
          "ranges": [
            {
              "label": "Pan Range",
              "value_min": 0,
              "value_max": 255,
              "physical_min": -270.0,
              "physical_max": 270.0
            }
          ]
        }
      ]
    }
  ]
}"#;
        std::fs::write(dir.join("Robe__Legacy_Spot.json"), legacy_json).expect("write legacy json");
        std::fs::write(dir.join("broken.json"), b"{not valid json").expect("write broken json");

        let state = FixtureLibraryState::with_fixtures_dir(Some(dir.clone()));
        let def = state
            .library
            .get("Robe", "Legacy Spot")
            .expect("legacy fixture loaded");
        assert_eq!(def.fixture_type, FixtureType::MovingHead);
        assert_eq!(def.dmx_modes.len(), 1);
        let ch = &def.dmx_modes[0].channels[0];
        assert_eq!(ch.resolution, Resolution::Bits16);
        assert!((ch.default_value - 0.5).abs() < 0.01);
        assert_eq!(ch.ranges.len(), 1);
        assert_eq!(ch.ranges[0].name, "Pan Range");
        assert_eq!(
            state
                .sources_by_key
                .get("Robe/Legacy Spot")
                .map(FixtureSource::label),
            Some("User")
        );
        assert_eq!(
            state.last_status.as_deref(),
            Some("Loaded 1 user/GDTF fixture(s) (1 skipped)")
        );

        let _ = std::fs::remove_dir_all(&dir);
    }
}
