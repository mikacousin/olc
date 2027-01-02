//! Main `eframe::App` shell rendering the ViewBar, split/tabbed workspaces, and CLI bar.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, Key, Margin, RichText, Sense, Stroke, Vec2};
use olc_core::{CoreApp, ProgressTracker, RunnerStatus};
use olc_files::FileType;
use olc_i18n::tr;
use olc_show::Lightshow;

use crate::command_bar::{CommandBarState, CommandStatus};
use crate::config::{AppMode, LaunchConfig};
use crate::file_io::{
    PendingImport, export_show_ascii, load_show_from_path_with_library, merge_show_selective,
    save_show_olc,
};
use crate::storage::{
    AppPreferences, load_preferences, load_workspace_profile, preferences_path, save_preferences,
    save_workspace_profile, workspace_profile_path,
};
use crate::theme::DARK;
use crate::views::ConsoleViewState;
use crate::views::channel_time::show_channel_time;
use crate::views::color_picker::show_color_picker;
use crate::views::cuelist::show_cuelist;
use crate::views::curves::show_curves_editor;
use crate::views::device_inspector::show_device_inspector;
use crate::views::dmx_monitor::show_dmx_monitor;
use crate::views::dmx_outputs::show_dmx_outputs;
use crate::views::effects::show_effects_editor;
use crate::views::faders::show_faders;
use crate::views::fixture_library::show_fixture_library;
use crate::views::groups::show_groups;
use crate::views::history::show_history;
use crate::views::independents::show_independents;
use crate::views::live_channels::{LevelReadout, show_live_channels};
use crate::views::palettes::show_palettes;
use crate::views::patch::show_patch;
use crate::views::playbacks::show_playbacks;
use crate::views::settings::{ControllerRuntime, show_settings};
use crate::views::track_channels::show_track_channels;
use crate::views::virtual_console::show_virtual_console;
use crate::views::viz::{build_viz_patch_and_frames, show_viz_2d, show_viz_3d};
use crate::workspace::{PaneKind, SnapshotScope, SplitAxis, SplitNode, WorkspaceManager};

enum WorkspaceAction {
    ActivateTab {
        screen_id: u8,
        pane_id: u32,
    },
    AddTab {
        screen_id: u8,
        pane_id: u32,
        kind: PaneKind,
    },
    Split {
        screen_id: u8,
        pane_id: u32,
        axis: SplitAxis,
        kind: PaneKind,
    },
    Close {
        screen_id: u8,
        pane_id: u32,
    },
}

struct BgLoadJob {
    path: PathBuf,
    for_import: bool,
    rx: std::sync::mpsc::Receiver<Result<(Lightshow, FileType), String>>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FileDialogKind {
    OpenShow,
    SaveShowAs,
    ImportShow,
    ExportAscii,
}

struct PendingFileDialog {
    kind: FileDialogKind,
    rx: std::sync::mpsc::Receiver<Option<PathBuf>>,
}

/// Unified OpenLightingConsole `egui` / `wgpu` application shell.
pub struct OlcApp {
    pub core: CoreApp,
    pub workspaces: WorkspaceManager,
    pub command_bar: CommandBarState,
    pub views: ConsoleViewState,
    pub config: LaunchConfig,
    pub prefs: AppPreferences,
    pub controllers: ControllerRuntime,
    pub progress: ProgressTracker,
    pub current_file: Option<PathBuf>,
    pending_import: Option<PendingImport>,
    bg_load: Option<BgLoadJob>,
    pending_dialog: Option<PendingFileDialog>,
    last_frame: Instant,
    next_snapshot_idx: u32,
}

impl OlcApp {
    /// Construct [`OlcApp`] from `config` and an initial `show`.
    pub fn new(config: LaunchConfig, show: Lightshow) -> Self {
        let mode = config.mode;
        let workspaces = workspace_profile_path(mode)
            .and_then(|p| load_workspace_profile(&p))
            .filter(|w| w.mode == mode)
            .unwrap_or_else(|| WorkspaceManager::new(mode));

        let prefs = preferences_path()
            .and_then(|p| load_preferences(&p))
            .unwrap_or_default();
        if config.lang.is_none() {
            olc_i18n::init(Some(prefs.language.as_str()));
        }

        let mut views = ConsoleViewState::default();
        views.live.readout = if prefs.readout_dmx {
            LevelReadout::Dmx255
        } else {
            LevelReadout::Percent
        };
        views.cue_record_time = prefs.default_fade_time;
        views.viz.ensure_remote_connected(&config);
        let current_file = config.show_path.clone();

        let mut core = CoreApp::new(show);
        if !prefs.dmx_in_mappings.is_empty() {
            core.dmx_in.replace_mappings(prefs.dmx_in_mappings.clone());
        }
        views.dmx_outputs.ensure_patch_universes(
            core.show
                .patch
                .iter()
                .flat_map(|(_, dev)| dev.parts.iter().map(|p| p.address.universe)),
        );
        if mode == AppMode::Console
            && let Err(err) = views.dmx_outputs.start()
        {
            views.dmx_outputs.last_error = Some(err);
        }

        Self {
            core,
            workspaces,
            command_bar: CommandBarState::new(),
            views,
            config,
            prefs,
            controllers: ControllerRuntime::default(),
            progress: ProgressTracker::new(),
            current_file,
            pending_import: None,
            bg_load: None,
            pending_dialog: None,
            last_frame: Instant::now(),
            next_snapshot_idx: 4,
        }
    }

    fn record_recent_file(&mut self, path: &Path) {
        self.prefs.push_recent(path.to_path_buf());
        if let Some(p) = preferences_path() {
            let _ = save_preferences(&p, &self.prefs);
        }
    }

    fn poll_bg_load(&mut self, ctx: &egui::Context) {
        let Some(job) = self.bg_load.take() else {
            return;
        };
        match job.rx.try_recv() {
            Ok(Ok((show, ftype))) => {
                self.progress.finish();
                if job.for_import {
                    self.pending_import = Some(PendingImport::new(job.path.clone(), ftype, show));
                    self.command_bar.status =
                        CommandStatus::Info(format!("Ready to import {}", job.path.display()));
                } else {
                    self.core = CoreApp::new(show);
                    self.views.dmx_outputs.ensure_patch_universes(
                        self.core
                            .show
                            .patch
                            .iter()
                            .flat_map(|(_, dev)| dev.parts.iter().map(|p| p.address.universe)),
                    );
                    self.current_file = (ftype == FileType::Olc).then_some(job.path.clone());
                    self.record_recent_file(&job.path);
                    self.command_bar.status =
                        CommandStatus::Success(format!("Opened {}", job.path.display()));
                }
            }
            Ok(Err(err)) => {
                self.progress.finish();
                self.command_bar.status = CommandStatus::Error(err);
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.bg_load = Some(job);
                ctx.request_repaint_after(std::time::Duration::from_millis(50));
            }
            Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                self.progress.finish();
                self.command_bar.status =
                    CommandStatus::Error("Background file loader terminated".into());
            }
        }
    }

    fn show_top_bar(&mut self, ui: &mut egui::Ui) {
        egui::Panel::top("olc_top_bar")
            .frame(
                egui::Frame::new()
                    .fill(DARK.bg_window)
                    .stroke(Stroke::new(1.0, DARK.border_subtle))
                    .inner_margin(Margin::symmetric(10, 6)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("OLC").strong().size(15.0).color(DARK.accent));
                    let (mode_label, mode_color) = match self.config.mode {
                        AppMode::Console => ("CONSOLE", DARK.success),
                        AppMode::Visualizer => ("VIZ READ-ONLY", DARK.warning),
                    };
                    egui::Frame::new()
                        .fill(DARK.bg_card)
                        .stroke(Stroke::new(1.0, mode_color))
                        .corner_radius(4)
                        .inner_margin(Margin::symmetric(6, 2))
                        .show(ui, |ui| {
                            ui.label(RichText::new(mode_label).small().strong().color(mode_color));
                        });

                    ui.label(RichText::new(&self.core.show.name).color(DARK.text_secondary));
                    if self.config.mode == AppMode::Console {
                        let dmx_on = self.views.dmx_outputs.running;
                        let (dmx_label, dmx_color) = if dmx_on {
                            ("DMX ON", DARK.success)
                        } else {
                            ("DMX OFF", DARK.text_muted)
                        };
                        let dmx_pill = egui::Button::new(
                            RichText::new(dmx_label).small().strong().color(dmx_color),
                        )
                        .fill(DARK.bg_card)
                        .stroke(Stroke::new(1.0, dmx_color))
                        .corner_radius(4);
                        if ui
                            .add(dmx_pill)
                            .on_hover_text("Toggle 44 Hz DMX Output")
                            .clicked()
                        {
                            if dmx_on {
                                self.views.dmx_outputs.stop();
                            } else if let Err(err) = self.views.dmx_outputs.start() {
                                self.views.dmx_outputs.last_error = Some(err);
                            }
                        }
                    }
                    if let Some(job) = &self.bg_load {
                        ui.separator();
                        ui.spinner();
                        let fname = job
                            .path
                            .file_name()
                            .and_then(|s| s.to_str())
                            .unwrap_or("file");
                        ui.label(
                            RichText::new(format!("Loading {fname}..."))
                                .small()
                                .color(DARK.parked),
                        );
                    }
                    if self.config.mode == AppMode::Console {
                        ui.menu_button(tr("File"), |ui| {
                            if ui.button(tr("New Show (Ctrl+N)")).clicked() {
                                self.action_new_show();
                                ui.close();
                            }
                            if ui.button(tr("Open... (Ctrl+O)")).clicked() {
                                let ctx = ui.ctx().clone();
                                self.action_open_dialog(&ctx);
                                ui.close();
                            }
                            let recent = self.prefs.recent_files.clone();
                            ui.menu_button(tr("Open Recent"), |ui| {
                                if recent.is_empty() {
                                    ui.label(
                                        RichText::new("(empty)").small().color(DARK.text_secondary),
                                    );
                                } else {
                                    for path in &recent {
                                        let label = path
                                            .file_name()
                                            .and_then(|n| n.to_str())
                                            .unwrap_or("show");
                                        if ui
                                            .button(label)
                                            .on_hover_text(path.display().to_string())
                                            .clicked()
                                        {
                                            self.open_path(path);
                                            ui.close();
                                        }
                                    }
                                    ui.separator();
                                    if ui.button(tr("Clear Recent")).clicked() {
                                        self.prefs.clear_recent();
                                        if let Some(p) = preferences_path() {
                                            let _ = save_preferences(&p, &self.prefs);
                                        }
                                        ui.close();
                                    }
                                }
                            });
                            if ui.button(tr("Save (Ctrl+S)")).clicked() {
                                let ctx = ui.ctx().clone();
                                self.action_save(&ctx);
                                ui.close();
                            }
                            if ui.button(tr("Save As... (Ctrl+Shift+S)")).clicked() {
                                let ctx = ui.ctx().clone();
                                self.action_save_as_dialog(&ctx);
                                ui.close();
                            }
                            ui.separator();
                            if ui
                                .button(tr("Import (MVR / ASCII / Eos / OLC)..."))
                                .clicked()
                            {
                                let ctx = ui.ctx().clone();
                                self.action_import_dialog(&ctx);
                                ui.close();
                            }
                            if ui.button(tr("Export USITT ASCII...")).clicked() {
                                let ctx = ui.ctx().clone();
                                self.action_export_ascii_dialog(&ctx);
                                ui.close();
                            }
                        });
                    }
                    ui.separator();

                    // ViewBar: clickable Workspace Snapshots
                    let snaps: Vec<(u32, String)> = self
                        .workspaces
                        .mode_snapshots()
                        .into_iter()
                        .map(|s| (s.index, s.name.clone()))
                        .collect();
                    for (idx, name) in snaps {
                        let active = self.workspaces.active_snapshot == Some(idx);
                        let btn = egui::Button::new(RichText::new(format!("{idx}: {name}")).color(
                            if active {
                                DARK.text_primary
                            } else {
                                DARK.text_secondary
                            },
                        ))
                        .fill(if active {
                            DARK.accent_fill
                        } else {
                            DARK.bg_control
                        });
                        if ui.add(btn).clicked() {
                            self.workspaces.recall_snapshot(idx, 1);
                        }
                    }

                    if !self.workspaces.locked && ui.button("+ Save View").clicked() {
                        let idx = self.next_snapshot_idx;
                        self.next_snapshot_idx += 1;
                        self.workspaces.record_snapshot(
                            idx,
                            format!("View {idx}"),
                            SnapshotScope::AllScreens,
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if self.config.mode == AppMode::Console {
                            let bo = self.core.blackout;
                            let bo_btn = egui::Button::new(
                                RichText::new("BLACKOUT").strong().color(if bo {
                                    Color32::WHITE
                                } else {
                                    DARK.danger
                                }),
                            )
                            .fill(if bo {
                                DARK.danger
                            } else {
                                DARK.bg_card
                            });
                            if ui.add(bo_btn).clicked() {
                                self.core.set_blackout(!bo);
                            }

                            let main_pct = (self.core.show.grand_master * 100.0).round() as u32;
                            if main_pct < 100 {
                                egui::Frame::new()
                                    .fill(DARK.warning)
                                    .corner_radius(egui::CornerRadius::same(4))
                                    .inner_margin(egui::Margin::symmetric(8, 3))
                                    .show(ui, |ui| {
                                        ui.label(
                                            RichText::new(format!("MAIN {main_pct}%"))
                                                .small()
                                                .strong()
                                                .color(DARK.bg_window),
                                        );
                                    })
                                    .response
                                    .on_hover_text("Main Fader is below 100%");
                            }
                        }

                        let locked = self.workspaces.locked;
                        let lock_label = if locked { "Locked" } else { "Unlocked" };
                        let lock_btn =
                            egui::Button::new(RichText::new(lock_label).color(if locked {
                                DARK.warning
                            } else {
                                DARK.text_secondary
                            }))
                            .fill(if locked {
                                DARK.bg_card
                            } else {
                                DARK.bg_control
                            });
                        if ui.add(lock_btn).clicked() {
                            self.workspaces.toggle_lock();
                        }

                        if !locked {
                            if ui
                                .button("+ Screen")
                                .on_hover_text("Open a detachable secondary viewport")
                                .clicked()
                            {
                                self.workspaces.add_secondary_viewport(PaneKind::Viz3D);
                            }
                            if ui
                                .button("Save Profile")
                                .on_hover_text("Save workspace layout to user config")
                                .clicked()
                            {
                                if let Some(path) = workspace_profile_path(self.config.mode) {
                                    match save_workspace_profile(&path, &self.workspaces) {
                                        Ok(()) => {
                                            self.command_bar.status = CommandStatus::Success(
                                                format!("Saved profile to {}", path.display()),
                                            );
                                        }
                                        Err(err) => {
                                            self.command_bar.status = CommandStatus::Error(
                                                format!("Failed to save profile: {err}"),
                                            );
                                        }
                                    }
                                }
                            }
                            if ui
                                .button("Reset")
                                .on_hover_text("Reset workspaces to built-in presets")
                                .clicked()
                            {
                                self.workspaces = WorkspaceManager::new(self.config.mode);
                            }
                        }
                    });
                });
            });
    }

    fn show_central_workspace(&mut self, ui: &mut egui::Ui, dt: f32) {
        let mut pending: Option<WorkspaceAction> = None;
        let locked = self.workspaces.locked;
        let mode = self.config.mode;

        egui::CentralPanel::default()
            .frame(
                egui::Frame::new()
                    .fill(DARK.bg_window)
                    .inner_margin(Margin::same(6)),
            )
            .show(ui, |ui| {
                if let Some(vp) = self.workspaces.viewports.first_mut() {
                    let screen_id = vp.screen_id;
                    let mut render_ctx = WorkspaceRenderCtx {
                        screen_id,
                        locked,
                        mode,
                        dt,
                        core: &mut self.core,
                        command_bar: &mut self.command_bar,
                        views: &mut self.views,
                        config: &self.config,
                        prefs: &mut self.prefs,
                        controllers: &mut self.controllers,
                        pending: &mut pending,
                    };
                    render_split_node(ui, &mut vp.root, &mut render_ctx);
                }
            });

        if let Some(action) = pending {
            match action {
                WorkspaceAction::ActivateTab { screen_id, pane_id } => {
                    if let Some(vp) = self
                        .workspaces
                        .viewports
                        .iter_mut()
                        .find(|v| v.screen_id == screen_id)
                    {
                        vp.root.set_active_tab(pane_id);
                    }
                }
                WorkspaceAction::AddTab {
                    screen_id,
                    pane_id,
                    kind,
                } => {
                    self.workspaces.add_tab(screen_id, pane_id, kind);
                }
                WorkspaceAction::Split {
                    screen_id,
                    pane_id,
                    axis,
                    kind,
                } => {
                    self.workspaces.split_pane(screen_id, pane_id, axis, kind);
                }
                WorkspaceAction::Close { screen_id, pane_id } => {
                    self.workspaces.close_pane(screen_id, pane_id);
                }
            }
        }
    }
}

impl eframe::App for OlcApp {
    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        self.poll_bg_load(ui.ctx());
        self.poll_file_dialog(ui.ctx());
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.core.tick(dt);

        if self.config.mode == AppMode::Console {
            self.command_bar
                .handle_global_shortcuts(ui.ctx(), &mut self.core);
            self.controllers.poll(&mut self.core, &self.prefs);
        }

        self.show_top_bar(ui);

        let show_cli = self.config.mode == AppMode::Console
            && self
                .workspaces
                .viewports
                .first()
                .is_some_and(|vp| vp.show_cli);

        if show_cli {
            egui::Panel::bottom("olc_cli_bar")
                .frame(
                    egui::Frame::new()
                        .fill(DARK.bg_panel)
                        .stroke(Stroke::new(1.0, DARK.border_subtle))
                        .inner_margin(Margin::symmetric(10, 6)),
                )
                .show(ui, |ui| {
                    self.command_bar.show(ui, &mut self.core);
                });
        }

        self.show_central_workspace(ui, dt);
        self.show_secondary_viewports(ui.ctx(), dt);
        if self.config.mode == AppMode::Console {
            self.handle_file_shortcuts_and_drop(ui.ctx());
            self.show_import_dialog(ui.ctx());
        }

        let prog = self.progress.snapshot();
        if prog.active {
            egui::Area::new(ui.make_persistent_id("olc_progress_overlay"))
                .anchor(egui::Align2::RIGHT_BOTTOM, egui::Vec2::new(-16.0, -52.0))
                .show(ui.ctx(), |ui| {
                    egui::Frame::new()
                        .fill(DARK.bg_panel)
                        .stroke(Stroke::new(1.0, DARK.accent))
                        .corner_radius(6)
                        .inner_margin(Margin::same(10))
                        .show(ui, |ui| {
                            ui.set_min_width(240.0);
                            ui.horizontal(|ui| {
                                ui.spinner();
                                ui.label(
                                    RichText::new(&prog.title).strong().color(DARK.text_primary),
                                );
                            });
                            if !prog.detail.is_empty() {
                                ui.label(
                                    RichText::new(&prog.detail)
                                        .small()
                                        .color(DARK.text_secondary),
                                );
                            }
                            if let Some(frac) = prog.fraction {
                                ui.add(egui::ProgressBar::new(frac).show_percentage());
                            }
                        });
                });
        }

        if self.config.mode == AppMode::Console {
            if self.views.dmx_outputs.dmx_in_enabled {
                self.views.dmx_outputs.poll_dmx_in(&mut self.core);
            }
            if self.views.dmx_outputs.running {
                self.views.dmx_outputs.poll_events();
                let (_, frames) = build_viz_patch_and_frames(&self.core);
                self.views.dmx_outputs.push_frames(&frames);
            }
        }

        if self.config.mode == AppMode::Visualizer
            || self.views.effects.preview_running
            || self.core.effects.has_active()
            || self
                .core
                .runners
                .values()
                .any(|r| r.status() == RunnerStatus::Running)
        {
            ui.ctx().request_repaint();
        } else if self.views.dmx_outputs.dmx_in_enabled {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(25));
        } else if self.views.dmx_outputs.running {
            ui.ctx()
                .request_repaint_after(std::time::Duration::from_millis(50));
        }
    }
}

impl OlcApp {
    fn show_secondary_viewports(&mut self, ctx: &egui::Context, dt: f32) {
        let secondary_ids: Vec<(u8, String)> = self
            .workspaces
            .viewports
            .iter()
            .filter(|v| v.screen_id > 1)
            .map(|v| (v.screen_id, v.title.clone()))
            .collect();

        let locked = self.workspaces.locked;
        let mode = self.config.mode;
        let mut to_close = Vec::new();
        let mut pending: Option<WorkspaceAction> = None;

        for (screen_id, title) in secondary_ids {
            let vp_id = egui::ViewportId::from_hash_of(("olc_screen", screen_id));
            let builder = egui::ViewportBuilder::default()
                .with_title(title)
                .with_inner_size([960.0, 640.0]);

            ctx.show_viewport_immediate(vp_id, builder, |vp_ui, _class| {
                if vp_ui.ctx().input(|i| i.viewport().close_requested()) {
                    to_close.push(screen_id);
                    return;
                }
                if mode == AppMode::Console {
                    self.command_bar
                        .handle_global_shortcuts(vp_ui.ctx(), &mut self.core);
                }
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::new()
                            .fill(DARK.bg_window)
                            .inner_margin(Margin::same(6)),
                    )
                    .show(vp_ui, |ui| {
                        if let Some(vp) = self
                            .workspaces
                            .viewports
                            .iter_mut()
                            .find(|v| v.screen_id == screen_id)
                        {
                            let mut render_ctx = WorkspaceRenderCtx {
                                screen_id,
                                locked,
                                mode,
                                dt,
                                core: &mut self.core,
                                command_bar: &mut self.command_bar,
                                views: &mut self.views,
                                config: &self.config,
                                prefs: &mut self.prefs,
                                controllers: &mut self.controllers,
                                pending: &mut pending,
                            };
                            render_split_node(ui, &mut vp.root, &mut render_ctx);
                        }
                    });
            });
        }

        for id in to_close {
            self.workspaces.remove_secondary_viewport(id);
        }

        if let Some(action) = pending {
            match action {
                WorkspaceAction::ActivateTab { screen_id, pane_id } => {
                    if let Some(vp) = self
                        .workspaces
                        .viewports
                        .iter_mut()
                        .find(|v| v.screen_id == screen_id)
                    {
                        vp.root.set_active_tab(pane_id);
                    }
                }
                WorkspaceAction::AddTab {
                    screen_id,
                    pane_id,
                    kind,
                } => {
                    self.workspaces.add_tab(screen_id, pane_id, kind);
                }
                WorkspaceAction::Split {
                    screen_id,
                    pane_id,
                    axis,
                    kind,
                } => {
                    self.workspaces.split_pane(screen_id, pane_id, axis, kind);
                }
                WorkspaceAction::Close { screen_id, pane_id } => {
                    self.workspaces.close_pane(screen_id, pane_id);
                }
            }
        }
    }

    fn action_new_show(&mut self) {
        self.core = CoreApp::default();
        self.current_file = None;
        self.command_bar.status = CommandStatus::Info("New show created".into());
    }

    fn start_bg_load(&mut self, path: &Path, for_import: bool) {
        let owned = path.to_path_buf();
        let (tx, rx) = std::sync::mpsc::channel();
        let thread_path = owned.clone();
        let fname = owned
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("file")
            .to_string();
        self.progress.start(if for_import {
            format!("Importing {fname}")
        } else {
            format!("Opening {fname}")
        });
        self.progress
            .update("Parsing file on background thread...", None);
        let tracker = self.progress.clone();
        let user_library = self.views.fixture_library.library.clone();
        std::thread::spawn(move || {
            let res = load_show_from_path_with_library(&thread_path, Some(&user_library));
            tracker.finish();
            let _ = tx.send(res);
        });
        self.command_bar.status = CommandStatus::Info(format!("Loading {fname}..."));
        self.bg_load = Some(BgLoadJob {
            path: owned,
            for_import,
            rx,
        });
    }

    fn open_path(&mut self, path: &Path) {
        self.start_bg_load(path, false);
    }

    fn stage_import_path(&mut self, path: &Path) {
        self.start_bg_load(path, true);
    }

    fn spawn_file_dialog(&mut self, ctx: &egui::Context, kind: FileDialogKind) {
        if self.pending_dialog.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.pending_dialog = Some(PendingFileDialog { kind, rx });
        let repaint_ctx = ctx.clone();
        std::thread::spawn(move || {
            let picked = match kind {
                FileDialogKind::OpenShow => rfd::FileDialog::new()
                    .add_filter("Show files", &["olc", "mvr", "esf3d", "esf2"])
                    .add_filter("OLC Show", &["olc"])
                    .add_filter("MVR", &["mvr"])
                    .add_filter("ETC Eos", &["esf3d", "esf2"])
                    .pick_file(),
                FileDialogKind::SaveShowAs => rfd::FileDialog::new()
                    .add_filter("OLC Show", &["olc"])
                    .set_file_name("show.olc")
                    .save_file(),
                FileDialogKind::ImportShow => rfd::FileDialog::new()
                    .add_filter("Importable shows", &["mvr", "olc", "asc", "esf3d", "esf2"])
                    .add_filter("MVR", &["mvr"])
                    .add_filter("USITT ASCII", &["asc", "txt"])
                    .add_filter("ETC Eos", &["esf3d", "esf2"])
                    .add_filter("OLC Show", &["olc"])
                    .pick_file(),
                FileDialogKind::ExportAscii => rfd::FileDialog::new()
                    .add_filter("USITT ASCII", &["asc"])
                    .set_file_name("show.asc")
                    .save_file(),
            };
            let _ = tx.send(picked);
            repaint_ctx.request_repaint();
        });
    }

    fn poll_file_dialog(&mut self, ctx: &egui::Context) {
        let Some(pending) = self.pending_dialog.take() else {
            return;
        };
        match pending.rx.try_recv() {
            Ok(Some(mut path)) => match pending.kind {
                FileDialogKind::OpenShow => {
                    self.open_path(&path);
                }
                FileDialogKind::SaveShowAs => {
                    if path.extension().is_none() {
                        path.set_extension("olc");
                    }
                    match save_show_olc(&path, &self.core.show) {
                        Ok(()) => {
                            self.current_file = Some(path.clone());
                            self.record_recent_file(&path);
                            self.command_bar.status =
                                CommandStatus::Success(format!("Saved {}", path.display()));
                        }
                        Err(err) => {
                            self.command_bar.status = CommandStatus::Error(err);
                        }
                    }
                }
                FileDialogKind::ImportShow => {
                    self.stage_import_path(&path);
                }
                FileDialogKind::ExportAscii => {
                    if path.extension().is_none() {
                        path.set_extension("asc");
                    }
                    match export_show_ascii(&path, &self.core.show) {
                        Ok(()) => {
                            self.command_bar.status =
                                CommandStatus::Success(format!("Exported {}", path.display()));
                        }
                        Err(err) => {
                            self.command_bar.status = CommandStatus::Error(err);
                        }
                    }
                }
            },
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                self.pending_dialog = Some(pending);
                ctx.request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    fn action_open_dialog(&mut self, ctx: &egui::Context) {
        self.spawn_file_dialog(ctx, FileDialogKind::OpenShow);
    }

    fn action_save(&mut self, ctx: &egui::Context) {
        if let Some(path) = self.current_file.clone() {
            match save_show_olc(&path, &self.core.show) {
                Ok(()) => {
                    self.command_bar.status =
                        CommandStatus::Success(format!("Saved {}", path.display()));
                }
                Err(err) => {
                    self.command_bar.status = CommandStatus::Error(err);
                }
            }
        } else {
            self.action_save_as_dialog(ctx);
        }
    }

    fn action_save_as_dialog(&mut self, ctx: &egui::Context) {
        self.spawn_file_dialog(ctx, FileDialogKind::SaveShowAs);
    }

    fn action_import_dialog(&mut self, ctx: &egui::Context) {
        self.spawn_file_dialog(ctx, FileDialogKind::ImportShow);
    }

    fn action_export_ascii_dialog(&mut self, ctx: &egui::Context) {
        self.spawn_file_dialog(ctx, FileDialogKind::ExportAscii);
    }

    fn handle_file_shortcuts_and_drop(&mut self, ctx: &egui::Context) {
        let (new_p, open_p, save_p, save_as_p, dropped) = ctx.input(|i| {
            let ctrl = i.modifiers.ctrl || i.modifiers.mac_cmd;
            (
                ctrl && i.key_pressed(Key::N),
                ctrl && i.key_pressed(Key::O),
                ctrl && !i.modifiers.shift && i.key_pressed(Key::S),
                ctrl && i.modifiers.shift && i.key_pressed(Key::S),
                i.raw.dropped_files.clone(),
            )
        });

        if new_p {
            self.action_new_show();
        } else if open_p {
            self.action_open_dialog(ctx);
        } else if save_p {
            self.action_save(ctx);
        } else if save_as_p {
            self.action_save_as_dialog(ctx);
        }

        for file in dropped {
            let path = file.path();
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(str::to_ascii_lowercase);
            if ext.as_deref() == Some("olc") {
                self.open_path(path);
            } else {
                self.stage_import_path(path);
            }
        }
    }

    fn show_import_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut staged) = self.pending_import.take() else {
            return;
        };

        let mut keep_open = true;
        let mut confirm = false;
        let mut cancel = false;

        let title = match staged.file_type {
            FileType::Mvr => "MVR Scene Import",
            FileType::Ascii => "USITT ASCII Import",
            FileType::EosEsf3d => "ETC Eos Show Import",
            FileType::Olc => "OLC Show Import",
            FileType::Unknown => "Import Options",
        };
        let counts = crate::file_io::count_show_categories(&staged.show);

        egui::Window::new(title)
            .open(&mut keep_open)
            .collapsible(false)
            .resizable(false)
            .show(ctx, |ui| {
                ui.label(
                    RichText::new(format!("File: {}", staged.source_path.display())).monospace(),
                );
                ui.separator();

                ui.checkbox(
                    &mut staged.selection.replace_existing,
                    tr("Replace existing categories (instead of merge)"),
                );
                ui.horizontal(|ui| {
                    ui.label(tr("Channel Offset:"));
                    ui.add(
                        egui::DragValue::new(&mut staged.selection.channel_offset)
                            .range(0..=10000)
                            .speed(1),
                    );
                });
                ui.separator();

                if counts.fixtures > 0 {
                    ui.checkbox(
                        &mut staged.selection.patch,
                        format!("Patch / Fixtures ({})", counts.fixtures),
                    );
                    ui.checkbox(
                        &mut staged.selection.rematch_gdtf,
                        tr("Rematch imported fixtures against built-in library"),
                    );
                }
                if staged.file_type != FileType::Mvr && counts.cues > 0 {
                    ui.checkbox(
                        &mut staged.selection.sequences,
                        format!(
                            "Cues & Sequences ({} seq, {} cues)",
                            counts.sequences, counts.cues
                        ),
                    );
                }
                if counts.groups > 0 {
                    ui.checkbox(
                        &mut staged.selection.groups,
                        format!("Groups ({})", counts.groups),
                    );
                }
                if counts.palettes > 0 {
                    ui.checkbox(
                        &mut staged.selection.palettes,
                        format!("Palettes & Presets ({})", counts.palettes),
                    );
                }
                if counts.curves > 0 {
                    ui.checkbox(
                        &mut staged.selection.curves,
                        format!("Custom Curves ({})", counts.curves),
                    );
                }
                if counts.effects > 0 {
                    ui.checkbox(
                        &mut staged.selection.effects,
                        format!("Effects ({})", counts.effects),
                    );
                }
                if counts.faders > 0 {
                    ui.checkbox(
                        &mut staged.selection.faders,
                        format!("Faders / Submasters ({})", counts.faders),
                    );
                }
                if counts.independents > 0 {
                    ui.checkbox(
                        &mut staged.selection.independents,
                        format!("Independents ({})", counts.independents),
                    );
                }

                let has_3d = counts.meshes > 0
                    || counts.trusses > 0
                    || counts.focus_points > 0
                    || counts.draperies > 0;
                if staged.file_type == FileType::Mvr || has_3d {
                    ui.separator();
                    ui.label(RichText::new("3D Scene / MVR").strong().color(DARK.accent));
                    if counts.meshes > 0 || counts.trusses > 0 {
                        ui.checkbox(
                            &mut staged.selection.scenery,
                            format!(
                                "3D Scenery & Trusses ({} meshes, {} trusses)",
                                counts.meshes, counts.trusses
                            ),
                        );
                    }
                    if counts.focus_points > 0 {
                        ui.checkbox(
                            &mut staged.selection.focus_points,
                            format!("Focus Points ({})", counts.focus_points),
                        );
                    }
                    if counts.draperies > 0 {
                        ui.checkbox(
                            &mut staged.selection.draperies,
                            format!("Detected Drapery ({})", counts.draperies),
                        );
                    }
                    ui.checkbox(
                        &mut staged.selection.recenter_xy,
                        tr("Recenter XY on stage"),
                    );
                    ui.checkbox(
                        &mut staged.selection.auto_stage_bounds,
                        tr("Auto-detect stage bounds"),
                    );
                }

                if staged.file_type == FileType::Ascii && staged.detected_chasers > 0 {
                    ui.separator();
                    ui.label(RichText::new("ASCII Chasers").strong().color(DARK.accent));
                    ui.checkbox(
                        &mut staged.selection.convert_chasers,
                        format!(
                            "Convert detected chaser sequences to Effects ({})",
                            staged.detected_chasers
                        ),
                    );
                }

                ui.separator();
                ui.horizontal(|ui| {
                    if ui.button(tr("Cancel")).clicked() {
                        cancel = true;
                    }
                    if ui.button(tr("Import Selected")).clicked() {
                        confirm = true;
                    }
                });
            });

        if confirm {
            let summary =
                merge_show_selective(&mut self.core.show, &staged.show, &staged.selection);
            self.views.dmx_outputs.ensure_patch_universes(
                self.core
                    .show
                    .patch
                    .iter()
                    .flat_map(|(_, dev)| dev.parts.iter().map(|p| p.address.universe)),
            );
            self.command_bar.status = CommandStatus::Success(summary);
        } else if keep_open && !cancel {
            self.pending_import = Some(staged);
        }
    }
}

struct WorkspaceRenderCtx<'a> {
    screen_id: u8,
    locked: bool,
    mode: AppMode,
    dt: f32,
    core: &'a mut CoreApp,
    command_bar: &'a mut CommandBarState,
    views: &'a mut ConsoleViewState,
    config: &'a LaunchConfig,
    prefs: &'a mut AppPreferences,
    controllers: &'a mut ControllerRuntime,
    pending: &'a mut Option<WorkspaceAction>,
}

fn render_split_node(ui: &mut egui::Ui, node: &mut SplitNode, ctx: &mut WorkspaceRenderCtx<'_>) {
    let screen_id = ctx.screen_id;
    let locked = ctx.locked;
    let mode = ctx.mode;
    match node {
        SplitNode::Tabs { active, panes } => {
            if panes.is_empty() {
                return;
            }
            if *active >= panes.len() {
                *active = panes.len() - 1;
            }
            let current_pane = panes[*active].clone();

            egui::Frame::new()
                .fill(DARK.bg_panel)
                .stroke(Stroke::new(1.0, DARK.border_subtle))
                .corner_radius(CornerRadius::same(6))
                .inner_margin(Margin::same(6))
                .show(ui, |ui| {
                    // Tab bar header
                    ui.horizontal(|ui| {
                        for pane in panes.iter() {
                            let is_active = pane.id == current_pane.id;
                            let btn =
                                egui::Button::new(RichText::new(&pane.title).color(if is_active {
                                    DARK.text_primary
                                } else {
                                    DARK.text_muted
                                }))
                                .fill(if is_active {
                                    DARK.bg_card
                                } else {
                                    DARK.bg_panel
                                })
                                .stroke(Stroke::new(
                                    1.0,
                                    if is_active {
                                        DARK.accent
                                    } else {
                                        Color32::TRANSPARENT
                                    },
                                ));
                            if ui.add(btn).clicked() {
                                *ctx.pending = Some(WorkspaceAction::ActivateTab {
                                    screen_id,
                                    pane_id: pane.id,
                                });
                            }
                        }

                        if !locked {
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.small_button("×").on_hover_text("Close tab").clicked() {
                                        *ctx.pending = Some(WorkspaceAction::Close {
                                            screen_id,
                                            pane_id: current_pane.id,
                                        });
                                    }
                                    ui.menu_button("Split", |ui| {
                                        for kind in PaneKind::all_for_mode(mode) {
                                            if ui.button(format!("H: {}", kind.label())).clicked() {
                                                *ctx.pending = Some(WorkspaceAction::Split {
                                                    screen_id,
                                                    pane_id: current_pane.id,
                                                    axis: SplitAxis::Horizontal,
                                                    kind,
                                                });
                                                ui.close();
                                            }
                                            if ui.button(format!("V: {}", kind.label())).clicked() {
                                                *ctx.pending = Some(WorkspaceAction::Split {
                                                    screen_id,
                                                    pane_id: current_pane.id,
                                                    axis: SplitAxis::Vertical,
                                                    kind,
                                                });
                                                ui.close();
                                            }
                                        }
                                    });
                                    ui.menu_button("+", |ui| {
                                        for kind in PaneKind::all_for_mode(mode) {
                                            if ui.button(kind.label()).clicked() {
                                                *ctx.pending = Some(WorkspaceAction::AddTab {
                                                    screen_id,
                                                    pane_id: current_pane.id,
                                                    kind,
                                                });
                                                ui.close();
                                            }
                                        }
                                    });
                                },
                            );
                        }
                    });
                    ui.separator();

                    egui::ScrollArea::both()
                        .id_salt(("pane_body", current_pane.id))
                        .auto_shrink([false, false])
                        .show(ui, |ui| {
                            render_pane_body(
                                ui,
                                current_pane.kind,
                                ctx.dt,
                                ctx.core,
                                ctx.command_bar,
                                ctx.views,
                                ctx.config,
                                ctx.prefs,
                                ctx.controllers,
                            );
                        });
                });
        }
        SplitNode::Split {
            axis,
            ratio,
            first,
            second,
        } => {
            let rect = ui.available_rect_before_wrap();
            let gap = 6.0;
            let (first_rect, handle_rect, second_rect) = match axis {
                SplitAxis::Horizontal => {
                    let usable = (rect.width() - gap).max(40.0);
                    let w1 = (usable * *ratio).clamp(20.0, usable - 20.0);
                    let r1 = egui::Rect::from_min_size(rect.min, Vec2::new(w1, rect.height()));
                    let hr = egui::Rect::from_min_size(
                        egui::pos2(rect.min.x + w1, rect.min.y),
                        Vec2::new(gap, rect.height()),
                    );
                    let r2 = egui::Rect::from_min_max(
                        egui::pos2(rect.min.x + w1 + gap, rect.min.y),
                        rect.max,
                    );
                    (r1, hr, r2)
                }
                SplitAxis::Vertical => {
                    let usable = (rect.height() - gap).max(40.0);
                    let h1 = (usable * *ratio).clamp(20.0, usable - 20.0);
                    let r1 = egui::Rect::from_min_size(rect.min, Vec2::new(rect.width(), h1));
                    let hr = egui::Rect::from_min_size(
                        egui::pos2(rect.min.x, rect.min.y + h1),
                        Vec2::new(rect.width(), gap),
                    );
                    let r2 = egui::Rect::from_min_max(
                        egui::pos2(rect.min.x, rect.min.y + h1 + gap),
                        rect.max,
                    );
                    (r1, hr, r2)
                }
            };

            if !locked {
                let handle_resp = ui.interact(
                    handle_rect,
                    ui.scope_id().with((
                        "split_handle",
                        screen_id,
                        rect.min.x as i32,
                        rect.min.y as i32,
                    )),
                    Sense::drag(),
                );
                if handle_resp.dragged() {
                    let delta = handle_resp.drag_delta();
                    match axis {
                        SplitAxis::Horizontal if rect.width() > gap => {
                            *ratio = (*ratio + delta.x / (rect.width() - gap)).clamp(0.15, 0.85);
                        }
                        SplitAxis::Vertical if rect.height() > gap => {
                            *ratio = (*ratio + delta.y / (rect.height() - gap)).clamp(0.15, 0.85);
                        }
                        _ => {}
                    }
                }
                let color = if handle_resp.hovered() || handle_resp.dragged() {
                    DARK.accent
                } else {
                    DARK.border_subtle
                };
                ui.painter()
                    .rect_filled(handle_rect.shrink(1.0), 2.0, color);
            }

            let mut ui1 = ui.new_child(egui::UiBuilder::new().max_rect(first_rect));
            render_split_node(&mut ui1, first, ctx);
            let mut ui2 = ui.new_child(egui::UiBuilder::new().max_rect(second_rect));
            render_split_node(&mut ui2, second, ctx);
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_pane_body(
    ui: &mut egui::Ui,
    kind: PaneKind,
    dt: f32,
    core: &mut CoreApp,
    command_bar: &mut CommandBarState,
    views: &mut ConsoleViewState,
    config: &LaunchConfig,
    prefs: &mut AppPreferences,
    controllers: &mut ControllerRuntime,
) {
    match kind {
        PaneKind::LiveChannels => {
            let prev_sel = core.selection.as_slice().to_vec();
            show_live_channels(ui, core, &mut views.live);
            if core.selection.as_slice() != prev_sel.as_slice() {
                command_bar.sync_from_selection(core.selection.as_slice());
            }
        }
        PaneKind::CueList => {
            if show_cuelist(
                ui,
                core,
                &mut views.cue_record_time,
                &mut views.cue_record_label,
                &mut prefs.cuelist_columns,
            ) && let Some(p) = preferences_path()
            {
                let _ = save_preferences(&p, prefs);
            }
        }
        PaneKind::Patch => show_patch(
            ui,
            core,
            &mut views.patch_form,
            &views.fixture_library.library,
        ),
        PaneKind::FixtureLibrary => show_fixture_library(ui, &mut views.fixture_library, core),
        PaneKind::Palettes => show_palettes(ui, core, &mut views.palettes),
        PaneKind::Groups => show_groups(ui, core, &mut views.groups),
        PaneKind::DeviceInspector => show_device_inspector(ui, core, &mut views.device_inspector),
        PaneKind::Faders => show_faders(ui, core),
        PaneKind::Curves => show_curves_editor(ui, core, &mut views.curves),
        PaneKind::Effects => show_effects_editor(ui, core, &mut views.effects, dt),
        PaneKind::ColorPicker => show_color_picker(ui, core, &mut views.color_picker),
        PaneKind::DmxOutputs => {
            let patched_counts: std::collections::HashMap<u16, usize> = core
                .show
                .patch
                .iter()
                .flat_map(|(_, dev)| dev.parts.iter().map(|p| p.address.universe))
                .fold(std::collections::HashMap::new(), |mut acc, uid| {
                    *acc.entry(uid).or_insert(0) += 1;
                    acc
                });
            let prev_mappings = core.dmx_in.mappings().to_vec();
            show_dmx_outputs(ui, &mut views.dmx_outputs, &patched_counts, core);
            if core.dmx_in.mappings() != prev_mappings.as_slice() {
                prefs.dmx_in_mappings = core.dmx_in.mappings().to_vec();
                if let Some(p) = preferences_path() {
                    let _ = save_preferences(&p, prefs);
                }
            }
        }
        PaneKind::DmxMonitor => {
            let prev_sel = core.selection.as_slice().to_vec();
            show_dmx_monitor(
                ui,
                core,
                &mut views.dmx_monitor,
                &views.dmx_outputs.universes,
            );
            if core.selection.as_slice() != prev_sel.as_slice() {
                command_bar.sync_from_selection(core.selection.as_slice());
            }
        }
        PaneKind::Logs => {
            if command_bar.log_lines.is_empty() {
                ui.label(
                    RichText::new("No commands executed yet. Type e.g. `1 THRU 4 AT 75`.")
                        .color(DARK.text_muted),
                );
            } else {
                for line in command_bar.log_lines.iter().rev().take(50) {
                    ui.label(RichText::new(line).monospace().color(DARK.text_secondary));
                }
            }
        }
        PaneKind::Viz3D => show_viz_3d(ui, core, &mut views.viz, config),
        PaneKind::Viz2D => show_viz_2d(ui, core, &mut views.viz, config),
        PaneKind::VirtualConsole => show_virtual_console(ui, core, command_bar),
        PaneKind::TrackChannels => show_track_channels(ui, core, &mut views.track_channels),
        PaneKind::Independents => show_independents(ui, core, &mut views.independents),
        PaneKind::ChannelTime => show_channel_time(ui, core, &mut views.channel_time),
        PaneKind::Playbacks => show_playbacks(ui, core),
        PaneKind::History => show_history(ui, core),
        PaneKind::Settings => {
            let uni_count = views.dmx_outputs.universes.len().max(1);
            show_settings(
                ui,
                prefs,
                &mut views.live.readout,
                &mut views.cue_record_time,
                &mut views.settings,
                controllers,
                uni_count,
            );
        }
    }
}
