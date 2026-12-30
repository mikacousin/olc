//! Dockable Virtual Console physical desk surface (no separate OS window, no fader pages).

use eframe::egui::{self, Color32, CornerRadius, Pos2, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::{CoreApp, EditMode, RunnerStatus};
use olc_i18n::tr;

use crate::command_bar::{CommandBarState, CommandStatus};
use crate::theme::DARK;

/// Render the Virtual Console panel inside the workspace split/tab tree.
pub fn show_virtual_console(ui: &mut egui::Ui, core: &mut CoreApp, cmd: &mut CommandBarState) {
    egui::ScrollArea::both().show(ui, |ui| {
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 10.0;
            render_section(ui, tr("PLAYBACK & MASTER"), |ui| {
                render_playback_master(ui, core, cmd);
            });
            render_section(ui, tr("CUE & SYSTEM"), |ui| {
                render_cue_system(ui, core, cmd);
            });
            render_section(ui, tr("KEYPAD & INTENSITY"), |ui| {
                render_keypad(ui, core, cmd);
            });
            render_section(ui, tr("LEVEL WHEEL & NAV"), |ui| {
                render_level_nav(ui, core, cmd);
            });
            render_section(ui, tr("TARGETS & PALETTES"), |ui| {
                render_targets(ui, cmd);
            });
        });
    });
}

fn render_section(ui: &mut egui::Ui, title: &str, body: impl FnOnce(&mut egui::Ui)) {
    egui::Frame::new()
        .fill(DARK.bg_panel)
        .stroke(Stroke::new(1.0, DARK.border_subtle))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(8))
        .show(ui, |ui| {
            ui.vertical(|ui| {
                ui.label(RichText::new(title).small().strong().color(DARK.accent));
                ui.add_space(4.0);
                body(ui);
            });
        });
}

fn render_playback_master(ui: &mut egui::Ui, core: &mut CoreApp, cmd: &mut CommandBarState) {
    ui.horizontal_top(|ui| {
        // Vector Grand Master vertical fader
        let gm = core.show.grand_master;
        let new_gm = draw_vertical_fader(ui, "GM", gm, DARK.warning);
        if (new_gm - gm).abs() > 1e-4 {
            core.set_grand_master(new_gm);
        }

        ui.vertical(|ui| {
            let bo = core.blackout;
            let bo_btn = egui::Button::new(RichText::new("BLACKOUT").strong().color(if bo {
                DARK.bg_window
            } else {
                DARK.danger
            }))
            .min_size(Vec2::new(112.0, 30.0))
            .fill(if bo { DARK.danger } else { DARK.bg_card });
            if ui.add(bo_btn).clicked() {
                core.set_blackout(!bo);
            }

            ui.add_space(4.0);
            let is_blind = core.edit_context.is_blind();
            let mode_lbl = match &core.edit_context.mode {
                EditMode::Live => "LIVE",
                EditMode::BlindCue { .. } => "BLIND CUE",
                EditMode::BlindPalette { .. } => "BLIND PAL",
            };
            let mode_btn = egui::Button::new(RichText::new(mode_lbl).strong().color(if is_blind {
                DARK.bg_window
            } else {
                DARK.success
            }))
            .min_size(Vec2::new(112.0, 26.0))
            .fill(if is_blind { DARK.warning } else { DARK.bg_card });
            if ui.add(mode_btn).clicked() {
                let target = if is_blind { "LIVE" } else { "BLIND" };
                run_cmd(core, cmd, target);
            }

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui
                    .add(
                        egui::Button::new(RichText::new("MAIN GO").strong().color(DARK.bg_window))
                            .min_size(Vec2::new(72.0, 32.0))
                            .fill(DARK.success),
                    )
                    .clicked()
                {
                    core.go(None);
                }
                if ui
                    .add(
                        egui::Button::new(RichText::new("||").strong())
                            .min_size(Vec2::new(34.0, 32.0)),
                    )
                    .clicked()
                {
                    core.pause(None);
                }
            });
            if ui
                .add(
                    egui::Button::new(RichText::new("BACK").strong())
                        .min_size(Vec2::new(112.0, 26.0)),
                )
                .clicked()
            {
                core.back(None);
            }

            // Active crossfade bar
            let (progress, status_txt) = if let Some(r) = core.runners.get(&core.active_sequence) {
                let p = r.transition_progress();
                let s = match r.status() {
                    RunnerStatus::Idle => "Idle",
                    RunnerStatus::Running => "Running",
                    RunnerStatus::Paused => "Paused",
                    RunnerStatus::Complete => "Complete",
                };
                (p, s)
            } else {
                (0.0, "Idle")
            };
            ui.add_space(4.0);
            ui.add(
                egui::ProgressBar::new(progress)
                    .desired_width(112.0)
                    .text(status_txt),
            );
        });
    });
}

fn render_cue_system(ui: &mut egui::Ui, core: &mut CoreApp, cmd: &mut CommandBarState) {
    let btn_w = 78.0;
    let btn_h = 28.0;
    let rows: [&[(&str, &str, Color32)]; 4] = [
        &[
            ("RECORD", "RECORD", DARK.danger),
            ("UPDATE", "UPDATE", DARK.warning),
            ("QONLY", "QONLY", DARK.text_primary),
            ("PART", "PART", DARK.text_primary),
        ],
        &[
            ("TIME", "TIME", DARK.accent),
            ("DELAY", "DELAY", DARK.accent),
            ("FOLLOW", "FOLLOW", DARK.accent),
            ("WAIT", "WAIT", DARK.accent),
        ],
        &[
            ("LINK", "LINK", DARK.text_primary),
            ("SNEAK", "SNEAK", DARK.text_primary),
            ("CHECK", "CHECK", DARK.text_primary),
            ("MIB", "MIB", DARK.text_primary),
        ],
        &[
            ("HIGHLIGHT", "HIGHLIGHT", DARK.warning),
            ("REMDIM", "REMDIM", DARK.text_primary),
            ("UNDO", "__UNDO__", DARK.text_secondary),
            ("REDO", "__REDO__", DARK.text_secondary),
        ],
    ];
    for row in rows {
        ui.horizontal(|ui| {
            for &(label, token, color) in row {
                let active = (label == "HIGHLIGHT" && core.highlight)
                    || (label == "CHECK" && core.check.active.is_some());
                let fill = if active { color } else { DARK.bg_card };
                let fg = if active { DARK.bg_window } else { color };
                if ui
                    .add(
                        egui::Button::new(RichText::new(label).small().strong().color(fg))
                            .min_size(Vec2::new(btn_w, btn_h))
                            .fill(fill),
                    )
                    .clicked()
                {
                    match token {
                        "__UNDO__" => {
                            if let Some(d) = core.undo() {
                                cmd.status = CommandStatus::Info(format!("Undo: {d}"));
                            }
                        }
                        "__REDO__" => {
                            if let Some(d) = core.redo() {
                                cmd.status = CommandStatus::Info(format!("Redo: {d}"));
                            }
                        }
                        "HIGHLIGHT" | "REMDIM" | "MIB" => run_cmd(core, cmd, token),
                        "UPDATE" => {
                            cmd.update_popover_open = !cmd.update_popover_open;
                        }
                        _ => cmd.append_token(token, true),
                    }
                }
            }
        });
    }
}

fn render_keypad(ui: &mut egui::Ui, core: &mut CoreApp, cmd: &mut CommandBarState) {
    let key_sz = Vec2::new(46.0, 30.0);
    let rows: [&[&str]; 5] = [
        &["7", "8", "9", "THRU"],
        &["4", "5", "6", "+"],
        &["1", "2", "3", "-"],
        &["0", ".", "@", "FULL"],
        &["CLEAR", "⌫", "OUT", "ENTER"],
    ];
    for row in rows {
        ui.horizontal(|ui| {
            for &lbl in row {
                let (fill, fg) = match lbl {
                    "ENTER" => (DARK.accent, DARK.bg_window),
                    "FULL" => (DARK.success, DARK.bg_window),
                    "OUT" | "CLEAR" => (DARK.bg_card, DARK.danger),
                    _ => (DARK.bg_card, DARK.text_primary),
                };
                if ui
                    .add(
                        egui::Button::new(RichText::new(lbl).small().strong().color(fg))
                            .min_size(key_sz)
                            .fill(fill),
                    )
                    .clicked()
                {
                    match lbl {
                        "0" | "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "." => {
                            cmd.buffer.push_str(lbl);
                        }
                        "⌫" => {
                            cmd.buffer.pop();
                        }
                        "CLEAR" => {
                            run_cmd(core, cmd, "CLEAR");
                        }
                        "FULL" => {
                            cmd.append_token("AT 100", false);
                            let line = cmd.buffer.trim().to_string();
                            run_cmd(core, cmd, &line);
                            cmd.buffer.clear();
                        }
                        "OUT" => {
                            cmd.append_token("AT 0", false);
                            let line = cmd.buffer.trim().to_string();
                            run_cmd(core, cmd, &line);
                            cmd.buffer.clear();
                        }
                        "ENTER" => {
                            let line = cmd.buffer.trim().to_string();
                            if !line.is_empty() {
                                run_cmd(core, cmd, &line);
                                cmd.buffer.clear();
                            }
                        }
                        tok => cmd.append_token(tok, true),
                    }
                }
            }
        });
    }
}

fn render_level_nav(ui: &mut egui::Ui, core: &mut CoreApp, cmd: &mut CommandBarState) {
    ui.horizontal_top(|ui| {
        // Custom vector Level Wheel
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(40.0, 134.0), Sense::drag());
        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(6), DARK.bg_card);
        painter.rect_stroke(
            rect,
            CornerRadius::same(6),
            Stroke::new(1.0, DARK.border_subtle),
            egui::StrokeKind::Inside,
        );
        // Knurled wheel ribs
        let mut y = rect.top() + 8.0;
        while y < rect.bottom() - 8.0 {
            painter.line_segment(
                [
                    Pos2::new(rect.left() + 6.0, y),
                    Pos2::new(rect.right() - 6.0, y),
                ],
                Stroke::new(1.5, DARK.border_control),
            );
            y += 9.0;
        }
        if resp.dragged() {
            let delta = -resp.drag_delta().y * 0.004;
            nudge_selected_intensity(core, delta);
        } else if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.1 {
                nudge_selected_intensity(core, scroll * 0.0015);
            }
        }
        resp.on_hover_text("Drag or scroll to adjust selected channels");

        ui.vertical(|ui| {
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new("+10%").min_size(Vec2::new(50.0, 26.0)))
                    .clicked()
                {
                    nudge_selected_intensity(core, 0.10);
                }
                if ui
                    .add(egui::Button::new("-10%").min_size(Vec2::new(50.0, 26.0)))
                    .clicked()
                {
                    nudge_selected_intensity(core, -0.10);
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new("LAST").min_size(Vec2::new(50.0, 26.0)))
                    .clicked()
                {
                    run_cmd(core, cmd, "LAST");
                }
                if ui
                    .add(egui::Button::new("NEXT").min_size(Vec2::new(50.0, 26.0)))
                    .clicked()
                {
                    run_cmd(core, cmd, "NEXT");
                }
            });
            ui.horizontal(|ui| {
                if ui
                    .add(egui::Button::new("ODD").min_size(Vec2::new(50.0, 26.0)))
                    .clicked()
                {
                    run_cmd(core, cmd, "ODD");
                }
                if ui
                    .add(egui::Button::new("EVEN").min_size(Vec2::new(50.0, 26.0)))
                    .clicked()
                {
                    run_cmd(core, cmd, "EVEN");
                }
            });
            if ui
                .add(egui::Button::new("INVERT").min_size(Vec2::new(104.0, 26.0)))
                .clicked()
            {
                run_cmd(core, cmd, "INVERT");
            }
        });
    });
}

fn render_targets(ui: &mut egui::Ui, cmd: &mut CommandBarState) {
    let sz = Vec2::new(66.0, 28.0);
    let rows: [&[&str]; 4] = [
        &["CHAN", "GROUP", "CUE", "SUB"],
        &["IP", "FP", "CP", "BP"],
        &["PRESET", "EFFECT", "CURVE", "PATCH"],
        &["LABEL", "PARK", "COPY TO", "MOVE TO"],
    ];
    for row in rows {
        ui.horizontal(|ui| {
            for &tok in row {
                if ui
                    .add(
                        egui::Button::new(RichText::new(tok).small().strong())
                            .min_size(sz)
                            .fill(DARK.bg_card),
                    )
                    .clicked()
                {
                    cmd.append_token(tok, true);
                }
            }
        });
    }
}

fn draw_vertical_fader(ui: &mut egui::Ui, label: &str, value: f32, accent: Color32) -> f32 {
    let mut out = value.clamp(0.0, 1.0);
    ui.vertical(|ui| {
        ui.label(
            RichText::new(format!("{:.0}%", out * 100.0))
                .small()
                .monospace()
                .color(accent),
        );
        let (rect, resp) = ui.allocate_exact_size(Vec2::new(32.0, 114.0), Sense::click_and_drag());
        if resp.dragged() || resp.clicked() {
            if let Some(pos) = resp.interact_pointer_pos() {
                let t = 1.0 - ((pos.y - rect.top()) / rect.height()).clamp(0.0, 1.0);
                out = t;
            }
        }
        let painter = ui.painter_at(rect);
        let track = Rect::from_center_size(rect.center(), Vec2::new(8.0, rect.height() - 10.0));
        painter.rect_filled(track, CornerRadius::same(4), DARK.bg_card);
        let fill_h = track.height() * out;
        let fill_rect =
            Rect::from_min_max(Pos2::new(track.left(), track.bottom() - fill_h), track.max);
        painter.rect_filled(fill_rect, CornerRadius::same(4), accent);
        let knob_y = track.bottom() - fill_h;
        let knob =
            Rect::from_center_size(Pos2::new(rect.center().x, knob_y), Vec2::new(26.0, 10.0));
        painter.rect_filled(knob, CornerRadius::same(3), DARK.text_primary);
        ui.label(
            RichText::new(label)
                .small()
                .strong()
                .color(DARK.text_secondary),
        );
    });
    out
}

fn nudge_selected_intensity(core: &mut CoreApp, delta: f32) {
    let sel: Vec<u32> = core.selection.as_slice().to_vec();
    if sel.is_empty() {
        return;
    }
    let arb = core.arbitrate();
    for ch in sel {
        let cur = core
            .live
            .intensity(ch)
            .or_else(|| arb.channels.get(&ch).copied())
            .unwrap_or(0.0);
        core.live.set_intensity(ch, (cur + delta).clamp(0.0, 1.0));
    }
}

fn run_cmd(core: &mut CoreApp, cmd: &mut CommandBarState, line: &str) {
    match core.execute(line) {
        Ok(outcome) => {
            cmd.status = CommandStatus::Success(outcome.status_message);
        }
        Err(err) => {
            cmd.status = CommandStatus::Error(err.to_string());
        }
    }
}
