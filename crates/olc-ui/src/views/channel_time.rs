//! Per-channel cue timing editor (`Cue::channel_times`: Delay In, Time In, Delay Out, Time Out).

use eframe::egui::{self, RichText, Vec2};
use olc_core::CoreApp;
use olc_i18n::tr;
use olc_show::ChannelTime;

use crate::theme::DARK;

/// Transient UI state for the Channel Time editor.
pub struct ChannelTimeViewState {
    pub selected_cue: Option<f64>,
    pub add_time_in: f32,
    pub add_time_out: f32,
    pub add_delay: f32,
}

impl Default for ChannelTimeViewState {
    fn default() -> Self {
        Self {
            selected_cue: None,
            add_time_in: 3.0,
            add_time_out: 3.0,
            add_delay: 0.0,
        }
    }
}

/// Render the Channel Time editor for the active sequence.
pub fn show_channel_time(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut ChannelTimeViewState) {
    let seq_id = core.active_sequence;
    let active_cue = core.runners.get(&seq_id).and_then(|r| {
        core.show
            .sequences
            .get(&seq_id)
            .and_then(|s| r.current_cue_number(s))
    });

    if state.selected_cue.is_none() {
        state.selected_cue = active_cue;
    }

    let cue_numbers: Vec<f64> = core
        .show
        .sequences
        .get(&seq_id)
        .map(|s| s.steps.iter().map(|st| st.cue.number).collect())
        .unwrap_or_default();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr("Channel Time"))
                .strong()
                .color(DARK.text_primary),
        );
        ui.separator();
        let sel_label = state
            .selected_cue
            .map_or_else(|| "Select Cue".into(), |c| format!("Cue {c:.1}"));
        egui::ComboBox::from_id_salt("ch_time_cue_combo")
            .selected_text(sel_label)
            .show_ui(ui, |ui| {
                for num in &cue_numbers {
                    ui.selectable_value(
                        &mut state.selected_cue,
                        Some(*num),
                        format!("Cue {num:.1}"),
                    );
                }
            });
    });
    ui.separator();

    let Some(cue_num) = state.selected_cue else {
        ui.label(RichText::new("No cue selected").color(DARK.text_secondary));
        return;
    };

    ui.horizontal(|ui| {
        ui.label("Up (s):");
        ui.add(
            egui::DragValue::new(&mut state.add_time_in)
                .range(0.0..=600.0)
                .speed(0.1),
        );
        ui.label("Down (s):");
        ui.add(
            egui::DragValue::new(&mut state.add_time_out)
                .range(0.0..=600.0)
                .speed(0.1),
        );
        ui.label("Delay (s):");
        ui.add(
            egui::DragValue::new(&mut state.add_delay)
                .range(0.0..=600.0)
                .speed(0.1),
        );
        let sel_count = core.selection.as_slice().len();
        if ui
            .add_enabled(
                sel_count > 0,
                egui::Button::new(format!("Apply to Selection ({sel_count})")),
            )
            .clicked()
        {
            let sel = core.selection.as_slice().to_vec();
            if let Some(seq) = core.show.sequences.get_mut(&seq_id)
                && let Some(step) = seq
                    .steps
                    .iter_mut()
                    .find(|s| (s.cue.number - cue_num).abs() < 1e-6)
            {
                for ch in sel {
                    step.cue.channel_times.insert(
                        ch,
                        ChannelTime {
                            delay_in: state.add_delay,
                            time_in: state.add_time_in,
                            delay_out: state.add_delay,
                            time_out: state.add_time_out,
                        },
                    );
                }
            }
        }
    });
    ui.separator();

    let mut remove_ch: Option<u32> = None;
    if let Some(seq) = core.show.sequences.get_mut(&seq_id)
        && let Some(step) = seq
            .steps
            .iter_mut()
            .find(|s| (s.cue.number - cue_num).abs() < 1e-6)
    {
        if step.cue.channel_times.is_empty() {
            ui.label(
                RichText::new("No per-channel timing overrides on this cue.")
                    .color(DARK.text_secondary),
            );
        } else {
            egui::ScrollArea::vertical().show(ui, |ui| {
                egui::Grid::new("channel_time_grid")
                    .striped(true)
                    .spacing(Vec2::new(12.0, 6.0))
                    .show(ui, |ui| {
                        ui.label(RichText::new("Ch").strong().color(DARK.accent));
                        ui.label(RichText::new("Delay In").strong().color(DARK.accent));
                        ui.label(RichText::new("Time In").strong().color(DARK.accent));
                        ui.label(RichText::new("Delay Out").strong().color(DARK.accent));
                        ui.label(RichText::new("Time Out").strong().color(DARK.accent));
                        ui.label("");
                        ui.end_row();

                        for (&ch, ct) in &mut step.cue.channel_times {
                            ui.label(RichText::new(format!("{ch}")).monospace());
                            ui.add(
                                egui::DragValue::new(&mut ct.delay_in)
                                    .range(0.0..=600.0)
                                    .speed(0.1),
                            );
                            ui.add(
                                egui::DragValue::new(&mut ct.time_in)
                                    .range(0.0..=600.0)
                                    .speed(0.1),
                            );
                            ui.add(
                                egui::DragValue::new(&mut ct.delay_out)
                                    .range(0.0..=600.0)
                                    .speed(0.1),
                            );
                            ui.add(
                                egui::DragValue::new(&mut ct.time_out)
                                    .range(0.0..=600.0)
                                    .speed(0.1),
                            );
                            if ui.small_button("×").clicked() {
                                remove_ch = Some(ch);
                            }
                            ui.end_row();
                        }
                    });
            });
            if let Some(ch) = remove_ch {
                step.cue.channel_times.remove(&ch);
            }
        }
    }
}
