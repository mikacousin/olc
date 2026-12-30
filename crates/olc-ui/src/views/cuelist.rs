//! Cue list view with playback controls, quick cue recording, block/assert badges, and deletion.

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
    let seq_id = core.active_sequence;
    let next_cue = next_cue_number(core);

    ui.horizontal_wrapped(|ui| {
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
                .desired_width(130.0),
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

    let Some(seq) = core.show.sequences.get(&seq_id).cloned() else {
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

    for step in &seq.steps {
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
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("{:>6.1}", step.cue.number))
                            .monospace()
                            .strong()
                            .color(if is_active {
                                DARK.text_primary
                            } else {
                                DARK.accent
                            }),
                    );
                    ui.label(RichText::new(&step.cue.text).color(DARK.text_primary));

                    if step.cue.is_block {
                        ui.label(
                            RichText::new("[BLK]")
                                .monospace()
                                .small()
                                .color(DARK.tracking_blocked),
                        );
                    }
                    if step.cue.is_assert {
                        ui.label(
                            RichText::new("[AST]")
                                .monospace()
                                .small()
                                .color(DARK.warning),
                        );
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("DEL").clicked() {
                            let _ = core.execute(&format!("DELETE CUE {}", step.cue.number));
                        }
                        let blk_label = if step.cue.is_block { "UNBLK" } else { "BLK" };
                        if ui.small_button(blk_label).clicked() {
                            let verb = if step.cue.is_block {
                                "UNBLOCK"
                            } else {
                                "BLOCK"
                            };
                            let _ = core.execute(&format!("{verb} CUE {}", step.cue.number));
                        }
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_incremented_cue_number() {
        let mut core = CoreApp::default();
        assert_eq!(next_cue_number(&core), 1.0);
        core.execute("RECORD CUE 1.5").expect("record 1.5");
        assert_eq!(next_cue_number(&core), 2.0);
    }
}
