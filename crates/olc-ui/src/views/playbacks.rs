//! Playbacks Overview panel showing active sequences, faders, and running effects.

use eframe::egui::{self, RichText, Stroke, Vec2};
use olc_core::{CoreApp, RunnerStatus};
use olc_i18n::tr;

use crate::theme::DARK;

/// Render the real-time Playbacks Overview panel.
pub fn show_playbacks(ui: &mut egui::Ui, core: &mut CoreApp) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr("Playbacks"))
                .strong()
                .color(DARK.text_primary),
        );
        ui.separator();
        ui.label(
            RichText::new(format!(
                "GM: {:.0}% {}",
                core.show.grand_master * 100.0,
                if core.blackout { "[BLACKOUT]" } else { "" }
            ))
            .monospace()
            .color(if core.blackout {
                DARK.danger
            } else {
                DARK.warning
            }),
        );
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.label(RichText::new("Sequences").strong().color(DARK.accent));
        let seq_ids: Vec<u32> = core.show.sequences.keys().copied().collect();
        for seq_id in seq_ids {
            let (name, mib, wrap, cur_cue, next_cue, progress, status) = {
                let seq = &core.show.sequences[&seq_id];
                let runner = core.runners.get(&seq_id);
                let cur_idx = runner.and_then(|r| r.current_step_index());
                let cur = runner.and_then(|r| r.current_cue_number(seq));
                let next = cur_idx
                    .and_then(|i| seq.steps.get(i + 1))
                    .or_else(|| seq.steps.first())
                    .map(|s| s.cue.number);
                let prog = runner.map_or(0.0, |r| r.transition_progress());
                let st = runner.map_or(RunnerStatus::Idle, |r| r.status());
                (
                    seq.text.clone(),
                    seq.mib_enabled,
                    seq.wrap_around,
                    cur,
                    next,
                    prog,
                    st,
                )
            };

            egui::Frame::new()
                .fill(DARK.bg_card)
                .stroke(Stroke::new(1.0, DARK.border_subtle))
                .corner_radius(4)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(format!("Seq {seq_id}: {name}")).strong());
                        if mib {
                            ui.label(RichText::new("MIB").small().color(DARK.accent));
                        }
                        if wrap {
                            ui.label(RichText::new("WRAP").small().color(DARK.warning));
                        }
                        ui.separator();
                        let cur_txt = cur_cue.map_or_else(|| "-".into(), |c| format!("{c:.1}"));
                        let next_txt = next_cue.map_or_else(|| "-".into(), |c| format!("{c:.1}"));
                        ui.label(
                            RichText::new(format!("Cur: {cur_txt}  Next: {next_txt}"))
                                .monospace()
                                .color(DARK.text_secondary),
                        );
                        let st_txt = match status {
                            RunnerStatus::Idle => "Idle",
                            RunnerStatus::Running => "Running",
                            RunnerStatus::Paused => "Paused",
                            RunnerStatus::Complete => "Complete",
                        };
                        ui.add(
                            egui::ProgressBar::new(progress)
                                .desired_width(110.0)
                                .text(st_txt),
                        );
                        if ui.button("GO").clicked() {
                            core.go(Some(seq_id));
                        }
                        let pause_lbl = if status == RunnerStatus::Paused {
                            "▶"
                        } else {
                            "||"
                        };
                        if ui.button(pause_lbl).clicked() {
                            core.pause(Some(seq_id));
                        }
                        if ui.button("BACK").clicked() {
                            core.back(Some(seq_id));
                        }
                    });
                });
        }

        ui.add_space(10.0);
        ui.label(RichText::new("Active Faders").strong().color(DARK.accent));
        let mut active_faders = Vec::new();
        for (&page_idx, page) in &core.show.faders.pages {
            for f in page.values() {
                if f.level > 0.0 {
                    active_faders.push((page_idx, f.index, f.text.clone(), f.level));
                }
            }
        }
        if active_faders.is_empty() {
            ui.label(
                RichText::new("No active faders above 0%.")
                    .small()
                    .color(DARK.text_secondary),
            );
        } else {
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::new(8.0, 6.0);
                for (page, idx, label, lvl) in active_faders {
                    egui::Frame::new()
                        .fill(DARK.bg_card)
                        .stroke(Stroke::new(1.0, DARK.border_subtle))
                        .corner_radius(4)
                        .inner_margin(egui::Margin::symmetric(8, 4))
                        .show(ui, |ui| {
                            ui.label(
                                RichText::new(format!(
                                    "P{page} F{idx} {} ({:.0}%)",
                                    label,
                                    lvl * 100.0
                                ))
                                .monospace()
                                .small(),
                            );
                        });
                }
            });
        }

        ui.add_space(10.0);
        ui.horizontal(|ui| {
            ui.label(RichText::new("Running Effects").strong().color(DARK.accent));
            if core.effects.has_active() && ui.small_button("Stop All").clicked() {
                core.stop_all_effects();
            }
        });
        let running: Vec<(u32, usize, f32)> = core
            .effects
            .active_instances()
            .iter()
            .map(|r| (r.instance.effect_number, r.instance.channels.len(), r.phase))
            .collect();
        if running.is_empty() {
            ui.label(
                RichText::new("No running effects.")
                    .small()
                    .color(DARK.text_secondary),
            );
        } else {
            let mut stop_fx: Option<u32> = None;
            for (fx_num, ch_cnt, phase) in running {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!(
                            "FX {fx_num} · {ch_cnt} ch · phase {:.0}%",
                            phase * 100.0
                        ))
                        .monospace(),
                    );
                    if ui.small_button("Stop").clicked() {
                        stop_fx = Some(fx_num);
                    }
                });
            }
            if let Some(fx) = stop_fx {
                core.stop_effect(fx);
            }
        }
    });
}
