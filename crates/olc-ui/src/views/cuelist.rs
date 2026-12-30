//! Cue list view with sequence switcher, MIB/Wrap toggles, inline timing/label editing, and Cue Parts.

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_core::CoreApp;

use crate::theme::DARK;

/// Suggest the next whole cue number for `core.active_sequence`.
pub fn next_cue_number(core: &CoreApp) -> f64 {
    core.show
        .sequences
        .get(&core.active_sequence)
        .and_then(|seq| seq.steps.last())
        .map_or(1.0, |s| s.cue.number.floor() + 1.0)
}

/// Render the Cue List panel for `core.active_sequence`.
pub fn show_cuelist(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    record_time: &mut f32,
    record_label: &mut String,
) {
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
        if ui.button("PAUSE").clicked() {
            core.pause(Some(seq_id));
        }
        ui.separator();

        if let Some(seq_mut) = core.show.sequences.get_mut(&seq_id) {
            ui.checkbox(&mut seq_mut.mib_enabled, "MIB");
            ui.checkbox(&mut seq_mut.wrap_around, "Wrap");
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
    });

    ui.separator();

    let active_cue = core.show.sequences.get(&seq_id).and_then(|seq| {
        core.runners
            .get(&seq_id)
            .and_then(|r| r.current_cue_number(seq))
    });

    let mut pending_cmd: Option<String> = None;
    let mut pending_goto: Option<f64> = None;

    let Some(seq) = core.show.sequences.get_mut(&seq_id) else {
        ui.label("No active sequence.");
        return;
    };

    if seq.steps.is_empty() {
        ui.label(
            RichText::new("Cue list is empty. Set levels and click Record Cue.")
                .color(DARK.text_muted),
        );
        return;
    }

    for step in &mut seq.steps {
        let is_active = active_cue.is_some_and(|c| (c - step.cue.number).abs() < 1e-6);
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
                ui.horizontal_wrapped(|ui| {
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

                    ui.add(
                        egui::TextEdit::singleline(&mut step.cue.text)
                            .desired_width(130.0)
                            .hint_text("Label"),
                    );

                    ui.label(RichText::new("In:").small().color(DARK.text_muted));
                    ui.add(
                        egui::DragValue::new(&mut step.time_in)
                            .speed(0.1)
                            .range(0.0..=300.0)
                            .suffix("s"),
                    );
                    ui.label(RichText::new("Out:").small().color(DARK.text_muted));
                    ui.add(
                        egui::DragValue::new(&mut step.time_out)
                            .speed(0.1)
                            .range(0.0..=300.0)
                            .suffix("s"),
                    );

                    let mut has_follow = step.follow.is_some();
                    if ui.checkbox(&mut has_follow, "Fol").changed() {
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

                    let mut has_wait = step.wait.is_some();
                    if ui.checkbox(&mut has_wait, "Wait").changed() {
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

                    ui.label(
                        RichText::new(format!("({} ch)", step.cue.channels.len()))
                            .small()
                            .color(DARK.text_muted),
                    );

                    if step.cue.is_block {
                        ui.label(RichText::new("[BLK]").small().strong().color(DARK.parked));
                    }
                    if step.cue.is_assert {
                        ui.label(RichText::new("[AST]").small().strong().color(DARK.danger));
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Del").clicked() {
                            pending_cmd = Some(format!("DELETE CUE {}", step.cue.number));
                        }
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
                            pending_cmd = Some(format!("{verb} CUE {}", step.cue.number));
                        }
                    });
                });

                if !step.cue.parts.is_empty() {
                    for part in &step.cue.parts {
                        ui.label(
                            RichText::new(format!(
                                "   ↳ Part {} ({})  I:{:.1}s  P:{}  C:{}  B:{}",
                                part.part_number,
                                part.label,
                                part.time_in,
                                part.time_position
                                    .map_or_else(|| "-".into(), |t| format!("{t:.1}s")),
                                part.time_color
                                    .map_or_else(|| "-".into(), |t| format!("{t:.1}s")),
                                part.time_beam
                                    .map_or_else(|| "-".into(), |t| format!("{t:.1}s")),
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

    if let Some(cue) = pending_goto {
        core.goto(Some(seq_id), cue);
    }
    if let Some(cmd) = pending_cmd {
        let _ = core.execute(&cmd);
    }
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
