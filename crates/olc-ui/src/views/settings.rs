//! Preferences & Settings panel (General/UI, DMX summary, OSC, MIDI).

use std::net::Ipv4Addr;

use eframe::egui::{self, RichText};
use olc_controllers::{
    MdnsAdvertiser, MidiAction, MidiLearnState, MidiMessage, MidiPortBackend, MidiPortInfo,
    MidiRouter, OsMidiBackend, OscPacket, OscQueryConfig, OscQueryServer, OscRouter,
    OscUdpEndpoint, TouchOscSync,
};
use olc_i18n::{Lang, tr};

use crate::storage::{AppPreferences, olc_config_dir, preferences_path, save_preferences};
use crate::theme::DARK;
use crate::views::live_channels::LevelReadout;

/// Live OSC / OSCQuery / MIDI hardware controller runtime held by [`OlcApp`].
pub struct ControllerRuntime {
    pub osc_router: OscRouter,
    pub touchosc: TouchOscSync,
    pub osc_endpoint: Option<OscUdpEndpoint>,
    pub oscquery: Option<OscQueryServer>,
    pub oscquery_port: u16,
    pub midi_router: MidiRouter,
    pub midi_learn: MidiLearnState,
    pub midi_backend: OsMidiBackend,
    pub midi_ports: Vec<MidiPortInfo>,
    pub learn_action_idx: usize,
    pub status: Option<String>,
}

impl Default for ControllerRuntime {
    fn default() -> Self {
        let midi_backend = OsMidiBackend::new();
        let midi_ports = midi_backend.list_inputs();
        let midi_router = olc_config_dir()
            .map(|d| d.join("midi_mappings.json"))
            .and_then(|p| MidiRouter::load_json(&p).ok())
            .unwrap_or_default();
        Self {
            osc_router: OscRouter::new(),
            touchosc: TouchOscSync::new(),
            osc_endpoint: None,
            oscquery: None,
            oscquery_port: 8080,
            midi_router,
            midi_learn: MidiLearnState::new(),
            midi_backend,
            midi_ports,
            learn_action_idx: 0,
            status: None,
        }
    }
}

impl ControllerRuntime {
    /// Poll incoming OSC and MIDI messages and route them into `core`.
    pub fn poll(&mut self, core: &mut olc_core::CoreApp, prefs: &AppPreferences) {
        if let Some(ep) = &self.osc_endpoint {
            while let Ok(Some((pkt, src))) = ep.try_recv() {
                let outcome = self.osc_router.dispatch_packet(&pkt, core);
                for fb in outcome.feedback {
                    let _ = ep.send_to(&OscPacket::Message(fb), src);
                }
            }
            if !prefs.osc_tx_host.trim().is_empty()
                && let Ok(ip) = prefs.osc_tx_host.trim().parse::<std::net::IpAddr>()
            {
                let target = std::net::SocketAddr::new(ip, prefs.osc_tx_port);
                for msg in self.touchosc.diff_messages(core) {
                    let _ = ep.send_to(&OscPacket::Message(msg), target);
                }
            }
        }

        for msg in self.midi_backend.poll_incoming() {
            if let Some(trig) = self.midi_learn.try_capture(&msg, &mut self.midi_router) {
                self.status = Some(format!("Learned MIDI trigger: {trig:?}"));
                continue;
            }
            let feedback = self.midi_router.handle_message(&msg, core);
            for fb in feedback {
                let _ = self.midi_backend.send_outgoing(&fb);
            }
        }
    }
}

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
    controllers: &mut ControllerRuntime,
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

                    ui.label("OSCQuery HTTP Port");
                    ui.add(egui::DragValue::new(&mut controllers.oscquery_port).range(1024..=65535));
                    ui.end_row();
                });

            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let running = controllers.osc_endpoint.is_some();
                if ui
                    .button(if running {
                        "Stop OSC & OSCQuery"
                    } else {
                        "Start OSC & OSCQuery"
                    })
                    .clicked()
                {
                    if running {
                        controllers.osc_endpoint = None;
                        controllers.oscquery = None;
                        controllers.status = Some("OSC stopped".into());
                    } else {
                        let bind_addr: std::net::SocketAddr =
                            format!("0.0.0.0:{}", prefs.osc_rx_port)
                                .parse()
                                .expect("valid socket addr");
                        match OscUdpEndpoint::bind(bind_addr) {
                            Ok(ep) => {
                                controllers.osc_endpoint = Some(ep);
                                controllers.touchosc.reset();
                                let oq_cfg = OscQueryConfig {
                                    service_name: "OpenLightingConsole".into(),
                                    osc_ip: "127.0.0.1".into(),
                                    osc_port: prefs.osc_rx_port,
                                    http_port: controllers.oscquery_port,
                                };
                                match OscQueryServer::start(oq_cfg) {
                                    Ok(srv) => {
                                        controllers.status = Some(format!(
                                            "OSC :{0} + OSCQuery http://{1}",
                                            prefs.osc_rx_port,
                                            srv.bound_addr()
                                        ));
                                        controllers.oscquery = Some(srv);
                                    }
                                    Err(e) => {
                                        controllers.status = Some(format!("OSCQuery error: {e}"));
                                    }
                                }
                            }
                            Err(e) => {
                                controllers.status = Some(format!("OSC bind failed: {e}"));
                            }
                        }
                    }
                }
                if ui.button("Advertise mDNS").clicked() {
                    match MdnsAdvertiser::advertise_olc(
                        "OpenLightingConsole",
                        Ipv4Addr::LOCALHOST,
                        prefs.osc_rx_port,
                        controllers.oscquery_port,
                    ) {
                        Ok(()) => controllers.status = Some("mDNS announcement sent".into()),
                        Err(e) => controllers.status = Some(format!("mDNS error: {e}")),
                    }
                }
            });
            if let Some(st) = &controllers.status {
                ui.label(RichText::new(st).small().color(DARK.accent));
            }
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

            ui.add_space(6.0);
            ui.horizontal(|ui| {
                if ui.button("Scan MIDI Ports").clicked() {
                    controllers.midi_ports = controllers.midi_backend.list_inputs();
                }
                if !prefs.midi_in_port.trim().is_empty() && ui.button("Open Port").clicked() {
                    match controllers.midi_backend.open_device(prefs.midi_in_port.trim()) {
                        Ok(()) => {
                            controllers.status =
                                Some(format!("Opened MIDI port {}", prefs.midi_in_port));
                        }
                        Err(e) => controllers.status = Some(format!("MIDI open failed: {e}")),
                    }
                }
                if ui.button("Save Mappings").clicked()
                    && let Some(dir) = olc_config_dir()
                {
                    let path = dir.join("midi_mappings.json");
                    match controllers.midi_router.save_json(&path) {
                        Ok(()) => controllers.status = Some("Saved midi_mappings.json".into()),
                        Err(e) => controllers.status = Some(format!("Save error: {e}")),
                    }
                }
            });
            if !controllers.midi_ports.is_empty() {
                ui.label(
                    RichText::new(format!(
                        "Detected ports: {}",
                        controllers
                            .midi_ports
                            .iter()
                            .map(|p| p.id.as_str())
                            .collect::<Vec<_>>()
                            .join(", ")
                    ))
                    .small()
                    .color(DARK.text_secondary),
                );
            }

            ui.separator();
            ui.label(RichText::new("MIDI Learn").strong().color(DARK.accent));
            let learn_actions: [(&str, MidiAction); 7] = [
                ("GO", MidiAction::Go),
                ("BACK", MidiAction::Back),
                ("PAUSE", MidiAction::Pause),
                ("Grand Master", MidiAction::GrandMaster),
                ("Blackout Toggle", MidiAction::BlackoutToggle),
                ("Crossfade", MidiAction::Crossfade),
                ("Fader 1", MidiAction::FaderSlot(0)),
            ];
            ui.horizontal(|ui| {
                egui::ComboBox::from_id_salt("midi_learn_action")
                    .selected_text(learn_actions[controllers.learn_action_idx].0)
                    .show_ui(ui, |ui| {
                        for (i, (lbl, _)) in learn_actions.iter().enumerate() {
                            ui.selectable_value(&mut controllers.learn_action_idx, i, *lbl);
                        }
                    });
                if controllers.midi_learn.is_armed() {
                    if ui.button("Cancel Learn").clicked() {
                        controllers.midi_learn.cancel();
                    }
                    ui.label(
                        RichText::new("Waiting for Note / CC / PitchBend...")
                            .small()
                            .color(DARK.warning),
                    );
                } else if ui.button("Learn").clicked() {
                    controllers
                        .midi_learn
                        .arm(learn_actions[controllers.learn_action_idx].1.clone());
                }
                if controllers.midi_learn.is_armed() && ui.small_button("Simulate Note 60").clicked() {
                    let msg = MidiMessage::NoteOn {
                        channel: 0,
                        note: 60,
                        velocity: 127,
                    };
                    if let Some(trig) = controllers
                        .midi_learn
                        .try_capture(&msg, &mut controllers.midi_router)
                    {
                        controllers.status = Some(format!("Learned {trig:?}"));
                    }
                }
            });

            let keys: Vec<_> = controllers.midi_router.bindings().keys().copied().collect();
            let mut remove_trig = None;
            for trig in keys {
                if let Some(act) = controllers.midi_router.bindings().get(&trig) {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{trig:?}  ->  {act:?}"))
                                .small()
                                .monospace(),
                        );
                        if ui.small_button("×").clicked() {
                            remove_trig = Some(trig);
                        }
                    });
                }
            }
            if let Some(trig) = remove_trig {
                controllers.midi_router.unbind(&trig);
            }
            if let Some(st) = &controllers.status {
                ui.label(RichText::new(st).small().color(DARK.accent));
            }
        }
    });
}
