//! Preferences & Settings panel (General/UI, DMX summary, OSC, MIDI).

use eframe::egui::{self, RichText};
use olc_i18n::{Lang, tr};

use crate::storage::{AppPreferences, preferences_path, save_preferences};
use crate::theme::DARK;
use crate::views::live_channels::LevelReadout;

/// Active tab inside [`show_settings`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SettingsTab {
    #[default]
    General,
    Dmx,
    Osc,
    Midi,
}

/// Transient UI state for the Settings panel.
#[derive(Default)]
pub struct SettingsViewState {
    pub tab: SettingsTab,
    pub status_msg: Option<String>,
}

/// Render the Preferences & Settings panel.
pub fn show_settings(
    ui: &mut egui::Ui,
    prefs: &mut AppPreferences,
    readout: &mut LevelReadout,
    default_cue_time: &mut f32,
    state: &mut SettingsViewState,
    universe_count: usize,
) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr("Settings"))
                .strong()
                .color(DARK.text_primary),
        );
        ui.separator();
        ui.selectable_value(&mut state.tab, SettingsTab::General, tr("General"));
        ui.selectable_value(&mut state.tab, SettingsTab::Dmx, tr("DMX"));
        ui.selectable_value(&mut state.tab, SettingsTab::Osc, tr("OSC"));
        ui.selectable_value(&mut state.tab, SettingsTab::Midi, tr("MIDI"));
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if ui.button(tr("Save Preferences")).clicked() {
                if let Some(path) = preferences_path() {
                    match save_preferences(&path, prefs) {
                        Ok(()) => state.status_msg = Some(tr("Preferences saved").to_string()),
                        Err(e) => state.status_msg = Some(format!("Error: {e}")),
                    }
                }
            }
            if let Some(msg) = &state.status_msg {
                ui.label(RichText::new(msg).small().color(DARK.success));
            }
        });
    });
    ui.separator();

    egui::ScrollArea::vertical().show(ui, |ui| match state.tab {
        SettingsTab::General => {
            egui::Grid::new("settings_general_grid")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    ui.label(tr("Language"));
                    egui::ComboBox::from_id_salt("settings_lang_combo")
                        .selected_text(match prefs.language.as_str() {
                            "en" => "English",
                            "fr" => "Français",
                            _ => "Auto",
                        })
                        .show_ui(ui, |ui| {
                            if ui
                                .selectable_value(&mut prefs.language, "auto".into(), "Auto")
                                .clicked()
                            {
                                olc_i18n::init(None);
                            }
                            if ui
                                .selectable_value(&mut prefs.language, "en".into(), "English")
                                .clicked()
                            {
                                olc_i18n::set_lang(Lang::En);
                            }
                            if ui
                                .selectable_value(&mut prefs.language, "fr".into(), "Français")
                                .clicked()
                            {
                                olc_i18n::set_lang(Lang::Fr);
                            }
                        });
                    ui.end_row();

                    ui.label(tr("Default Readout"));
                    ui.horizontal(|ui| {
                        if ui.selectable_label(!prefs.readout_dmx, "% (0-100)").clicked() {
                            prefs.readout_dmx = false;
                            *readout = LevelReadout::Percent;
                        }
                        if ui.selectable_label(prefs.readout_dmx, "DMX (0-255)").clicked() {
                            prefs.readout_dmx = true;
                            *readout = LevelReadout::Dmx255;
                        }
                    });
                    ui.end_row();

                    ui.label(tr("Default Fade Time (s)"));
                    if ui
                        .add(
                            egui::DragValue::new(&mut prefs.default_fade_time)
                                .range(0.0..=120.0)
                                .speed(0.1),
                        )
                        .changed()
                    {
                        *default_cue_time = prefs.default_fade_time;
                    }
                    ui.end_row();

                    ui.label(tr("Autosave"));
                    ui.checkbox(&mut prefs.autosave_enabled, "");
                    ui.end_row();
                });
        }
        SettingsTab::Dmx => {
            ui.label(
                RichText::new(format!("Configured DMX universes: {universe_count}"))
                    .color(DARK.text_primary),
            );
            ui.add_space(4.0);
            ui.label(
                RichText::new(
                    "Use the 'DMX Outputs' panel to configure sACN / Art-Net per-universe targets and start/stop TX.",
                )
                .small()
                .color(DARK.text_secondary),
            );
        }
        SettingsTab::Osc => {
            egui::Grid::new("settings_osc_grid")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    ui.label("OSC Enabled");
                    ui.checkbox(&mut prefs.osc_enabled, "");
                    ui.end_row();

                    ui.label("RX Port (UDP)");
                    ui.add(egui::DragValue::new(&mut prefs.osc_rx_port).range(1024..=65535));
                    ui.end_row();

                    ui.label("TX Host");
                    ui.text_edit_singleline(&mut prefs.osc_tx_host);
                    ui.end_row();

                    ui.label("TX Port (UDP)");
                    ui.add(egui::DragValue::new(&mut prefs.osc_tx_port).range(1024..=65535));
                    ui.end_row();
                });
        }
        SettingsTab::Midi => {
            egui::Grid::new("settings_midi_grid")
                .num_columns(2)
                .spacing([16.0, 10.0])
                .show(ui, |ui| {
                    ui.label("MIDI Enabled");
                    ui.checkbox(&mut prefs.midi_enabled, "");
                    ui.end_row();

                    ui.label("Preferred Input Port");
                    ui.text_edit_singleline(&mut prefs.midi_in_port);
                    ui.end_row();

                    ui.label("Preferred Output Port");
                    ui.text_edit_singleline(&mut prefs.midi_out_port);
                    ui.end_row();
                });
        }
    });
}
