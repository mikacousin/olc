//! Cue list view with sequence switcher, MIB/Wrap toggles, resizable columns, and Cue Parts.

use eframe::egui::{
    self, Align, CornerRadius, CursorIcon, Layout, Margin, RichText, Sense, Stroke, Vec2,
};
use olc_core::{CoreApp, RunnerStatus, TrackingDisplayState, TrackingEngine};

use crate::storage::CueListColumnWidths;
use crate::theme::DARK;

const SEP_WIDTH: f32 = 6.0;
const HEADER_HEIGHT: f32 = 22.0;

/// Suggest the next whole cue number for `core.active_sequence`.
pub fn next_cue_number(core: &CoreApp) -> f64 {
    core.show
        .sequences
        .get(&core.active_sequence)
        .and_then(|seq| seq.steps.last())
        .map_or(1.0, |s| s.cue.number.floor() + 1.0)
}

fn cell(ui: &mut egui::Ui, width: f32, height: f32, add_contents: impl FnOnce(&mut egui::Ui)) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, height), Sense::hover());
    let mut child_ui = ui.new_child(
        egui::UiBuilder::new()
            .max_rect(rect)
            .layout(Layout::left_to_right(Align::Center)),
    );
    child_ui.spacing_mut().item_spacing.x = 4.0;
    child_ui.set_clip_rect(ui.clip_rect().intersect(rect));
    add_contents(&mut child_ui);
}

/// Render the Cue List panel for `core.active_sequence`.
///
/// Returns `true` when column widths were committed or reset so callers can persist preferences.
pub fn show_cuelist(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    record_time: &mut f32,
    record_label: &mut String,
    columns: &mut CueListColumnWidths,
) -> bool {
    columns.clamp_all();
    let mut columns_changed = false;

    let seq_ids: Vec<(u32, String)> = core
        .show
        .sequences
        .iter()
        .map(|(&id, s)| (id, s.text.clone()))
        .collect();
    let seq_id = core.active_sequence;
    let next_cue = next_cue_number(core);

    ui.horizontal_wrapped(|ui| {
        if seq_ids.len() > 1 {
            let cur_lbl = seq_ids.iter().find(|(id, _)| *id == seq_id).map_or_else(
                || format!("Seq {seq_id}"),
                |(id, t)| format!("Seq {id}: {t}"),
            );
            egui::ComboBox::from_id_salt("cuelist_seq_select")
                .selected_text(cur_lbl)
                .show_ui(ui, |ui| {
                    for (id, t) in &seq_ids {
                        ui.selectable_value(
                            &mut core.active_sequence,
                            *id,
                            format!("Seq {id}: {t}"),
                        );
                    }
                });
        }

        if ui.button("GO").clicked() {
            core.go(Some(seq_id));
        }
        if ui.button("BACK").clicked() {
            core.back(Some(seq_id));
        }
        let is_paused = core
            .runners
            .get(&seq_id)
            .is_some_and(|r| r.status() == RunnerStatus::Paused);
        let pause_label = if is_paused { "RESUME" } else { "PAUSE" };
        if ui.button(pause_label).clicked() {
            core.pause(Some(seq_id));
        }
        ui.separator();

        if let Some(seq_mut) = core.show.sequences.get_mut(&seq_id) {
            ui.checkbox(&mut seq_mut.mib_enabled, "MIB");
            ui.checkbox(&mut seq_mut.wrap_around, "Wrap");
            ui.checkbox(&mut seq_mut.tracking_mode, "Track")
                .on_hover_text("Tracking mode (checked) vs Cue-Only / State mode (unchecked)");
            ui.separator();
        }

        ui.label(RichText::new("Time:").color(DARK.text_secondary));
        ui.add(
            egui::DragValue::new(record_time)
                .speed(0.1)
                .range(0.0..=60.0)
                .suffix("s"),
        );
        ui.add(
            egui::TextEdit::singleline(record_label)
                .hint_text("Cue label")
                .desired_width(120.0),
        );
        if ui.button(format!("Record Cue {next_cue:.0}")).clicked() {
            let cmd = if record_label.trim().is_empty() {
                format!("RECORD CUE {next_cue} TIME {:.2}", *record_time)
            } else {
                format!(
                    "RECORD CUE {next_cue} TIME {:.2} LABEL \"{}\"",
                    *record_time,
                    record_label.trim().replace('"', "\\\"")
                )
            };
            if core.execute(&cmd).is_ok() {
                record_label.clear();
            }
        }

        ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
            if ui
                .small_button("Reset Cols")
                .on_hover_text("Reset Cue List column widths")
                .clicked()
            {
                *columns = CueListColumnWidths::default();
                columns_changed = true;
            }
        });
    });

    ui.separator();

    let (active_cue, fade_progress, is_fading) = core
        .show
        .sequences
        .get(&seq_id)
        .and_then(|seq| {
            core.runners.get(&seq_id).map(|r| {
                (
                    r.current_cue_number(seq),
                    r.transition_progress(),
                    r.status() == RunnerStatus::Running,
                )
            })
        })
        .unwrap_or((None, 0.0, false));
    let curve_ids: Vec<(u16, String)> = core
        .show
        .curves
        .iter()
        .map(|(&id, c)| (id, c.name.clone()))
        .collect();

    let mut pending_cmd: Option<String> = None;
    let mut pending_goto: Option<f64> = None;

    let Some(seq) = core.show.sequences.get_mut(&seq_id) else {
        ui.label("No active sequence.");
        return columns_changed;
    };

    if seq.steps.is_empty() {
        ui.label(
            RichText::new("Cue list is empty. Set levels and click Record Cue.")
                .color(DARK.text_muted),
        );
        return columns_changed;
    }

    let headers = [
        "Cue", "Label", "In", "Out", "Follow", "Wait", "Link", "Curve", "Info", "Actions",
    ];
    let col_widths = [
        columns.cue,
        columns.label,
        columns.time_in,
        columns.time_out,
        columns.follow,
        columns.wait,
        columns.link,
        columns.curve,
        columns.info,
        columns.actions,
    ];
    let total_table_width: f32 = col_widths.iter().sum::<f32>() + SEP_WIDTH * 9.0 + 16.0;

    egui::ScrollArea::horizontal()
        .id_salt("cuelist_hscroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            ui.set_min_width(total_table_width);

            // Sticky resizable header row
            egui::Frame::new()
                .fill(DARK.bg_window)
                .stroke(Stroke::new(1.0, DARK.border_subtle))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 0.0;
                        for (idx, title) in headers.iter().enumerate() {
                            let w = col_widths[idx];
                            cell(ui, w, HEADER_HEIGHT, |ui| {
                                ui.label(
                                    RichText::new(*title)
                                        .small()
                                        .strong()
                                        .color(DARK.text_secondary),
                                );
                            });
                            if idx < headers.len() - 1 {
                                let (rect, resp) = ui.allocate_exact_size(
                                    Vec2::new(SEP_WIDTH, HEADER_HEIGHT),
                                    Sense::click_and_drag(),
                                );
                                let hovered = resp.hovered() || resp.dragged();
                                if hovered {
                                    ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
                                }
                                let line_color = if hovered {
                                    DARK.accent
                                } else {
                                    DARK.border_subtle
                                };
                                let x = rect.center().x;
                                ui.painter().line_segment(
                                    [
                                        egui::pos2(x, rect.top() + 2.0),
                                        egui::pos2(x, rect.bottom() - 2.0),
                                    ],
                                    Stroke::new(if hovered { 2.0 } else { 1.0 }, line_color),
                                );
                                if resp.dragged()
                                    && let Some(w_mut) = columns.width_mut(idx)
                                {
                                    let min_w = CueListColumnWidths::MIN_WIDTHS[idx];
                                    *w_mut = (*w_mut + resp.drag_delta().x)
                                        .clamp(min_w, CueListColumnWidths::MAX_WIDTH);
                                }
                                if resp.drag_stopped() {
                                    columns_changed = true;
                                }
                                if resp.double_clicked() {
                                    columns.reset_column(idx);
                                    columns_changed = true;
                                }
                            }
                        }
                    });
                });

            ui.add_space(3.0);

            egui::ScrollArea::vertical()
                .id_salt("cuelist_vscroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    for step in &mut seq.steps {
                        let is_active =
                            active_cue.is_some_and(|c| (c - step.cue.number).abs() < 1e-6);
                        let row_fill = if is_active {
                            DARK.accent_fill
                        } else {
                            DARK.bg_card
                        };
                        let border = if is_active {
                            DARK.accent
                        } else {
                            DARK.border_subtle
                        };

                        egui::Frame::new()
                            .fill(row_fill)
                            .stroke(Stroke::new(1.0, border))
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 0.0;
                                    let row_h = 22.0;

                                    cell(ui, columns.cue, row_h, |ui| {
                                        if ui
                                            .button(
                                                RichText::new(format!("Q {}", step.cue.number))
                                                    .monospace()
                                                    .strong(),
                                            )
                                            .clicked()
                                        {
                                            pending_goto = Some(step.cue.number);
                                        }
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.label, row_h, |ui| {
                                        ui.add(
                                            egui::TextEdit::singleline(&mut step.cue.text)
                                                .desired_width((columns.label - 6.0).max(40.0))
                                                .hint_text("Label"),
                                        );
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.time_in, row_h, |ui| {
                                        ui.add(
                                            egui::DragValue::new(&mut step.time_in)
                                                .speed(0.1)
                                                .range(0.0..=300.0)
                                                .suffix("s"),
                                        );
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.time_out, row_h, |ui| {
                                        ui.add(
                                            egui::DragValue::new(&mut step.time_out)
                                                .speed(0.1)
                                                .range(0.0..=300.0)
                                                .suffix("s"),
                                        );
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.follow, row_h, |ui| {
                                        let mut has_follow = step.follow.is_some();
                                        if ui.checkbox(&mut has_follow, "").changed() {
                                            step.follow = if has_follow { Some(1.0) } else { None };
                                        }
                                        if let Some(f) = &mut step.follow {
                                            ui.add(
                                                egui::DragValue::new(f)
                                                    .speed(0.1)
                                                    .range(0.0..=300.0)
                                                    .suffix("s"),
                                            );
                                        }
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.wait, row_h, |ui| {
                                        let mut has_wait = step.wait.is_some();
                                        if ui.checkbox(&mut has_wait, "").changed() {
                                            step.wait = if has_wait { Some(1.0) } else { None };
                                        }
                                        if let Some(w) = &mut step.wait {
                                            ui.add(
                                                egui::DragValue::new(w)
                                                    .speed(0.1)
                                                    .range(0.0..=300.0)
                                                    .suffix("s"),
                                            );
                                        }
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.link, row_h, |ui| {
                                        let mut has_link = step.link.is_some();
                                        if ui.checkbox(&mut has_link, "").changed() {
                                            step.link = if has_link { Some(1.0) } else { None };
                                        }
                                        if let Some(lnk) = &mut step.link {
                                            ui.add(
                                                egui::DragValue::new(lnk)
                                                    .speed(0.5)
                                                    .range(0.0..=9999.0)
                                                    .prefix("Q"),
                                            );
                                        }
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.curve, row_h, |ui| {
                                        let cur_curve_lbl = step
                                            .cue
                                            .curve_id
                                            .map_or_else(|| "Linear".into(), |c| format!("C{c}"));
                                        egui::ComboBox::from_id_salt((
                                            "cue_curve",
                                            seq_id,
                                            step.cue.number.to_bits(),
                                        ))
                                        .selected_text(cur_curve_lbl)
                                        .width((columns.curve - 6.0).max(44.0))
                                        .show_ui(
                                            ui,
                                            |ui| {
                                                ui.selectable_value(
                                                    &mut step.cue.curve_id,
                                                    None,
                                                    "Linear",
                                                );
                                                for (cid, cname) in &curve_ids {
                                                    ui.selectable_value(
                                                        &mut step.cue.curve_id,
                                                        Some(u32::from(*cid)),
                                                        format!("C{cid}: {cname}"),
                                                    );
                                                }
                                            },
                                        );
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.info, row_h, |ui| {
                                        ui.label(
                                            RichText::new(format!(
                                                "{} ch",
                                                step.cue.channels.len()
                                            ))
                                            .small()
                                            .color(DARK.text_muted),
                                        );
                                        if step.cue.is_block {
                                            ui.label(
                                                RichText::new("[BLK]")
                                                    .small()
                                                    .strong()
                                                    .color(DARK.parked),
                                            );
                                        }
                                        if step.cue.is_assert {
                                            ui.label(
                                                RichText::new("[AST]")
                                                    .small()
                                                    .strong()
                                                    .color(DARK.danger),
                                            );
                                        }
                                    });
                                    ui.add_space(SEP_WIDTH);

                                    cell(ui, columns.actions, row_h, |ui| {
                                        let blk_label = if step.cue.is_block {
                                            "Unblock"
                                        } else {
                                            "Block"
                                        };
                                        if ui.small_button(blk_label).clicked() {
                                            let verb = if step.cue.is_block {
                                                "UNBLOCK"
                                            } else {
                                                "BLOCK"
                                            };
                                            pending_cmd =
                                                Some(format!("{verb} CUE {}", step.cue.number));
                                        }
                                        ui.add_space(4.0);
                                        if ui.small_button("Del").clicked() {
                                            pending_cmd =
                                                Some(format!("DELETE CUE {}", step.cue.number));
                                        }
                                    });
                                });

                                if is_active && is_fading {
                                    ui.add(
                                        egui::ProgressBar::new(fade_progress)
                                            .desired_height(5.0)
                                            .show_percentage(),
                                    );
                                }

                                if !step.cue.parts.is_empty() {
                                    for part in &step.cue.parts {
                                        ui.label(
                                            RichText::new(format!(
                                                "   ↳ Part {} ({})  I:{:.1}s  P:{}  C:{}  B:{}",
                                                part.part_number,
                                                part.label,
                                                part.time_in,
                                                part.time_position.map_or_else(
                                                    || "-".into(),
                                                    |t| format!("{t:.1}s")
                                                ),
                                                part.time_color.map_or_else(
                                                    || "-".into(),
                                                    |t| format!("{t:.1}s")
                                                ),
                                                part.time_beam.map_or_else(
                                                    || "-".into(),
                                                    |t| format!("{t:.1}s")
                                                ),
                                            ))
                                            .monospace()
                                            .small()
                                            .color(DARK.text_secondary),
                                        );
                                    }
                                }
                                if !step.cue.notes.is_empty() {
                                    ui.label(
                                        RichText::new(format!("   Note: {}", step.cue.notes))
                                            .small()
                                            .italics()
                                            .color(DARK.text_muted),
                                    );
                                }
                            });
                    }
                });
        });

    if let Some(cue) = pending_goto {
        core.goto(Some(seq_id), cue);
    }
    if let Some(cmd) = pending_cmd {
        let _ = core.execute(&cmd);
    }

    if let Some(cue_num) = active_cue
        && let Some(seq) = core.show.sequences.get(&seq_id)
    {
        ui.separator();
        egui::CollapsingHeader::new(format!("Cue {cue_num} Channels Preview"))
            .default_open(false)
            .show(ui, |ui| {
                let resolved = TrackingEngine::resolve_with_mib(seq, cue_num);
                if resolved.channels.is_empty() {
                    ui.label(
                        RichText::new("No active channels in this cue.")
                            .small()
                            .color(DARK.text_muted),
                    );
                } else {
                    ui.horizontal_wrapped(|ui| {
                        for (&ch, info) in &resolved.channels {
                            if info.level <= 0.0 && info.state == TrackingDisplayState::Zero {
                                continue;
                            }
                            let col = match info.state {
                                TrackingDisplayState::MovedUp => DARK.tracking_up,
                                TrackingDisplayState::MovedDown => DARK.tracking_down,
                                TrackingDisplayState::Tracked => DARK.tracking_tracked,
                                TrackingDisplayState::Blocked => DARK.tracking_blocked,
                                TrackingDisplayState::Manual => DARK.manual,
                                TrackingDisplayState::Mib => DARK.accent,
                                TrackingDisplayState::Zero => DARK.text_muted,
                            };
                            ui.label(
                                RichText::new(format!("Ch{ch}:{:.0}%", info.level * 100.0))
                                    .monospace()
                                    .small()
                                    .color(col),
                            );
                        }
                    });
                }
            });
    }

    columns_changed
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_next_cue_number_sequentially() {
        let mut core = CoreApp::default();
        assert_eq!(next_cue_number(&core), 1.0);
        core.execute("1 AT 80").expect("set 1");
        core.execute("RECORD CUE 1.5").expect("record 1.5");
        assert_eq!(next_cue_number(&core), 2.0);
    }
}
