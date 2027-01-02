//! Track Channels cue-by-cue spreadsheet view with semantic tracking colors.

use eframe::egui::{self, RichText, Vec2};
use olc_core::{CoreApp, ResolvedCueState, TrackingDisplayState, TrackingEngine};
use olc_i18n::tr;

use crate::theme::DARK;

/// Transient UI state for the Track Channels spreadsheet.
pub struct TrackChannelsState {
    pub seq_id: u32,
    pub only_active: bool,
    pub edit_cell: Option<(f64, u32)>,
    pub edit_buf: String,
}

impl Default for TrackChannelsState {
    fn default() -> Self {
        Self {
            seq_id: 1,
            only_active: true,
            edit_cell: None,
            edit_buf: String::new(),
        }
    }
}

/// Render the Cue × Channel tracking spreadsheet.
pub fn show_track_channels(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut TrackChannelsState) {
    if !core.show.sequences.contains_key(&state.seq_id) {
        state.seq_id = core.active_sequence;
    }

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr("Track Channels"))
                .strong()
                .color(DARK.text_primary),
        );
        ui.separator();
        let seq_ids: Vec<(u32, String)> = core
            .show
            .sequences
            .iter()
            .map(|(&id, s)| (id, s.text.clone()))
            .collect();
        egui::ComboBox::from_id_salt("track_seq_combo")
            .selected_text(format!("Seq {}", state.seq_id))
            .show_ui(ui, |ui| {
                for (id, name) in seq_ids {
                    ui.selectable_value(&mut state.seq_id, id, format!("{id}: {name}"));
                }
            });
        ui.checkbox(&mut state.only_active, tr("Active Only"));
    });
    ui.separator();

    let Some(seq) = core.show.sequences.get(&state.seq_id) else {
        ui.label(RichText::new("No sequence").color(DARK.text_secondary));
        return;
    };

    if seq.steps.is_empty() {
        ui.label(RichText::new("No cues in sequence").color(DARK.text_secondary));
        return;
    }

    let resolved: Vec<(f64, ResolvedCueState)> = seq
        .steps
        .iter()
        .map(|s| {
            (
                s.cue.number,
                TrackingEngine::resolve_with_mib(seq, s.cue.number),
            )
        })
        .collect();

    let mut channels: Vec<u32> = if state.only_active {
        let mut set = std::collections::BTreeSet::new();
        for (_, rc) in &resolved {
            for (&ch, info) in &rc.channels {
                if info.level > 0.0 || info.state != TrackingDisplayState::Zero {
                    set.insert(ch);
                }
            }
        }
        set.into_iter().collect()
    } else {
        core.available_channels()
    };
    if channels.is_empty() {
        channels = core.available_channels();
    }

    let mut pending_edit: Option<(f64, u32, f32)> = None;

    egui::ScrollArea::both().show(ui, |ui| {
        egui::Grid::new("track_channels_matrix")
            .striped(true)
            .spacing(Vec2::new(6.0, 4.0))
            .show(ui, |ui| {
                ui.label(RichText::new("Cue").strong().color(DARK.accent));
                for &ch in &channels {
                    ui.label(
                        RichText::new(format!("Ch {ch}"))
                            .small()
                            .strong()
                            .monospace()
                            .color(DARK.text_secondary),
                    );
                }
                ui.end_row();

                for (num, rc) in &resolved {
                    let num = *num;
                    ui.label(
                        RichText::new(format!("{num:.1}"))
                            .strong()
                            .monospace()
                            .color(DARK.text_primary),
                    );
                    for &ch in &channels {
                        let info = rc.channels.get(&ch);
                        let lvl = info.map_or(0.0, |i| i.level);
                        let disp = info.map_or(TrackingDisplayState::Zero, |i| i.state);
                        let color = match disp {
                            TrackingDisplayState::MovedUp => DARK.tracking_up,
                            TrackingDisplayState::MovedDown => DARK.tracking_down,
                            TrackingDisplayState::Tracked => DARK.tracking_tracked,
                            TrackingDisplayState::Blocked => DARK.tracking_blocked,
                            TrackingDisplayState::Manual => DARK.manual,
                            TrackingDisplayState::Mib => DARK.accent,
                            TrackingDisplayState::Zero => DARK.text_muted,
                        };

                        if state.edit_cell == Some((num, ch)) {
                            let resp = ui.add(
                                egui::TextEdit::singleline(&mut state.edit_buf).desired_width(44.0),
                            );
                            if resp.lost_focus() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                                if let Ok(pct) = state.edit_buf.trim().parse::<f32>() {
                                    pending_edit = Some((num, ch, (pct / 100.0).clamp(0.0, 1.0)));
                                }
                                state.edit_cell = None;
                            }
                        } else {
                            let text = if lvl <= 0.0 && disp == TrackingDisplayState::Zero {
                                "·".to_string()
                            } else {
                                format!("{:.0}", lvl * 100.0)
                            };
                            if ui
                                .add(
                                    egui::Button::new(
                                        RichText::new(text).small().monospace().color(color),
                                    )
                                    .min_size(Vec2::new(42.0, 20.0))
                                    .fill(DARK.bg_card),
                                )
                                .clicked()
                            {
                                state.edit_cell = Some((num, ch));
                                state.edit_buf = format!("{:.0}", lvl * 100.0);
                            }
                        }
                    }
                    ui.end_row();
                }
            });
    });

    if let Some((cue_num, ch, lvl)) = pending_edit
        && let Some(seq) = core.show.sequences.get_mut(&state.seq_id)
        && let Some(step) = seq
            .steps
            .iter_mut()
            .find(|s| (s.cue.number - cue_num).abs() < 1e-6)
    {
        if lvl <= 0.0 {
            step.cue.channels.remove(&ch);
        } else {
            step.cue.channels.insert(ch, lvl);
        }
    }
}
