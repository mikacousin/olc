//! Main `eframe::App` shell rendering the ViewBar, split/tabbed workspaces, and CLI bar.

use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use olc_core::{CoreApp, RunnerStatus};
use olc_show::Lightshow;

use crate::command_bar::CommandBarState;
use crate::config::{AppMode, LaunchConfig};
use crate::theme::DARK;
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

/// Unified OpenLightingConsole `egui` / `wgpu` application shell.
pub struct OlcApp {
    pub core: CoreApp,
    pub workspaces: WorkspaceManager,
    pub command_bar: CommandBarState,
    pub config: LaunchConfig,
    last_frame: Instant,
    next_snapshot_idx: u32,
}

impl OlcApp {
    /// Construct [`OlcApp`] from `config` and an initial `show`.
    pub fn new(config: LaunchConfig, show: Lightshow) -> Self {
        let mode = config.mode;
        Self {
            core: CoreApp::new(show),
            workspaces: WorkspaceManager::new(mode),
            command_bar: CommandBarState::new(),
            config,
            last_frame: Instant::now(),
            next_snapshot_idx: 4,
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

                            let mut gm_pct = self.core.show.grand_master * 100.0;
                            if ui
                                .add(
                                    egui::Slider::new(&mut gm_pct, 0.0..=100.0)
                                        .text("GM")
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                )
                                .changed()
                            {
                                self.core.set_grand_master(gm_pct / 100.0);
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
                    });
                });
            });
    }

    fn show_central_workspace(&mut self, ui: &mut egui::Ui) {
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
                    render_split_node(
                        ui,
                        &mut vp.root,
                        screen_id,
                        locked,
                        mode,
                        &mut self.core,
                        &self.command_bar,
                        &self.config,
                        &mut pending,
                    );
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
        let now = Instant::now();
        let dt = now.duration_since(self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;
        self.core.tick(dt);

        if self.config.mode == AppMode::Console {
            self.command_bar
                .handle_global_shortcuts(ui.ctx(), &mut self.core);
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

        self.show_central_workspace(ui);

        if self
            .core
            .runners
            .values()
            .any(|r| r.status() == RunnerStatus::Running)
        {
            ui.ctx().request_repaint();
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_split_node(
    ui: &mut egui::Ui,
    node: &mut SplitNode,
    screen_id: u8,
    locked: bool,
    mode: AppMode,
    core: &mut CoreApp,
    command_bar: &CommandBarState,
    config: &LaunchConfig,
    pending: &mut Option<WorkspaceAction>,
) {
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
                                *pending = Some(WorkspaceAction::ActivateTab {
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
                                        *pending = Some(WorkspaceAction::Close {
                                            screen_id,
                                            pane_id: current_pane.id,
                                        });
                                    }
                                    ui.menu_button("Split", |ui| {
                                        for kind in PaneKind::all_for_mode(mode) {
                                            if ui.button(format!("H: {}", kind.label())).clicked() {
                                                *pending = Some(WorkspaceAction::Split {
                                                    screen_id,
                                                    pane_id: current_pane.id,
                                                    axis: SplitAxis::Horizontal,
                                                    kind,
                                                });
                                                ui.close();
                                            }
                                            if ui.button(format!("V: {}", kind.label())).clicked() {
                                                *pending = Some(WorkspaceAction::Split {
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
                                                *pending = Some(WorkspaceAction::AddTab {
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
                            render_pane_body(ui, current_pane.kind, core, command_bar, config);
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
            render_split_node(
                &mut ui1,
                first,
                screen_id,
                locked,
                mode,
                core,
                command_bar,
                config,
                pending,
            );
            let mut ui2 = ui.new_child(egui::UiBuilder::new().max_rect(second_rect));
            render_split_node(
                &mut ui2,
                second,
                screen_id,
                locked,
                mode,
                core,
                command_bar,
                config,
                pending,
            );
        }
    }
}

fn render_pane_body(
    ui: &mut egui::Ui,
    kind: PaneKind,
    core: &mut CoreApp,
    command_bar: &CommandBarState,
    config: &LaunchConfig,
) {
    match kind {
        PaneKind::LiveChannels => render_live_channels_pane(ui, core),
        PaneKind::CueList => render_cuelist_pane(ui, core),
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
        PaneKind::Viz3D | PaneKind::Viz2D => {
            ui.heading(kind.label());
            if let Some(ep) = &config.connect_endpoint {
                ui.label(
                    RichText::new(format!("Remote stream endpoint: {ep}"))
                        .monospace()
                        .color(DARK.accent),
                );
            }
            ui.label(
                RichText::new("2D/3D GPU viewport integration scheduled for Lot 4D.")
                    .color(DARK.text_muted),
            );
        }
        other => {
            ui.heading(other.label());
            ui.label(
                RichText::new("Custom vector widget view scheduled for Lots 4B/4C.")
                    .color(DARK.text_muted),
            );
        }
    }
}

fn render_live_channels_pane(ui: &mut egui::Ui, core: &mut CoreApp) {
    let mut channels = core.available_channels();
    if channels.is_empty() {
        channels = (1..=24).collect();
    }
    let arbitrated = core.arbitrate();

    ui.horizontal_wrapped(|ui| {
        for ch in channels {
            let level = arbitrated.channels.get(&ch).copied().unwrap_or(0.0);
            let is_selected = core.selection.contains(ch);
            let is_parked = core.show.park.is_parked(ch);
            let is_manual = core.live.has_manual(ch);

            let border_color = if is_selected {
                DARK.selected
            } else if is_parked {
                DARK.parked
            } else if is_manual {
                DARK.manual
            } else {
                DARK.border_control
            };

            let (rect, resp) = ui.allocate_exact_size(Vec2::new(66.0, 86.0), Sense::click());
            if resp.clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    core.selection.add([ch]);
                } else {
                    core.selection.select([ch]);
                }
            }

            let painter = ui.painter();
            painter.rect(
                rect,
                CornerRadius::same(5),
                DARK.bg_card,
                Stroke::new(if is_selected { 2.0 } else { 1.0 }, border_color),
                egui::StrokeKind::Inside,
            );

            // Vertical intensity meter bar
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 8.0, rect.top() + 26.0),
                egui::pos2(rect.right() - 8.0, rect.bottom() - 24.0),
            );
            painter.rect_filled(bar_rect, 2.0, DARK.bg_input);
            if level > 0.0 {
                let fill_h = bar_rect.height() * level.clamp(0.0, 1.0);
                let fill_rect = egui::Rect::from_min_max(
                    egui::pos2(bar_rect.left(), bar_rect.bottom() - fill_h),
                    bar_rect.right_bottom(),
                );
                let fill_color = if is_parked {
                    DARK.parked
                } else if is_manual {
                    DARK.manual
                } else {
                    DARK.tracking_up
                };
                painter.rect_filled(fill_rect, 2.0, fill_color);
            }

            painter.text(
                egui::pos2(rect.center().x, rect.top() + 13.0),
                egui::Align2::CENTER_CENTER,
                format!("CH {ch}"),
                egui::FontId::monospace(11.5),
                if is_selected {
                    DARK.selected
                } else {
                    DARK.text_primary
                },
            );

            let pct = (level * 100.0).round() as u32;
            painter.text(
                egui::pos2(rect.center().x, rect.bottom() - 12.0),
                egui::Align2::CENTER_CENTER,
                format!("{pct}%"),
                egui::FontId::monospace(11.5),
                if level > 0.0 {
                    DARK.text_primary
                } else {
                    DARK.text_muted
                },
            );
        }
    });
}

fn render_cuelist_pane(ui: &mut egui::Ui, core: &mut CoreApp) {
    let seq_id = core.active_sequence;
    let active_cue = core.show.sequences.get(&seq_id).and_then(|seq| {
        core.runners
            .get(&seq_id)
            .and_then(|r| r.current_cue_number(seq))
    });

    let Some(seq) = core.show.sequences.get(&seq_id).cloned() else {
        ui.label("No active sequence.");
        return;
    };

    if seq.steps.is_empty() {
        ui.label(
            RichText::new("Cue list is empty. Use `RECORD CUE 1 TIME 2` to record a cue.")
                .color(DARK.text_muted),
        );
        return;
    }

    for step in &seq.steps {
        let is_active = active_cue.is_some_and(|c| (c - step.cue.number).abs() < 1e-6);
        let row_fill = if is_active {
            DARK.accent_fill
        } else {
            DARK.bg_card
        };
        egui::Frame::new()
            .fill(row_fill)
            .stroke(Stroke::new(1.0, DARK.border_subtle))
            .corner_radius(4)
            .inner_margin(Margin::symmetric(8, 5))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:>6.1}", step.cue.number))
                            .monospace()
                            .strong(),
                    );
                    ui.label(RichText::new(&step.cue.text).color(DARK.text_primary));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("GOTO").clicked() {
                            core.goto(Some(seq_id), step.cue.number);
                        }
                        ui.label(
                            RichText::new(format!(
                                "In {:.1}s / Out {:.1}s",
                                step.time_in, step.time_out
                            ))
                            .monospace()
                            .small()
                            .color(DARK.text_secondary),
                        );
                    });
                });
            });
    }
}
