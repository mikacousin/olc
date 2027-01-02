//! DMX network output settings view (`sACN` / `Art-Net` / `Enttec`) and 44 Hz `DmxEngine` manager.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_dmx::{
    DmxEngine, DmxLoopStats, EnttecOutput, EnttecPortInfo, Protocol, UdpArtNetOutput,
    UdpSacnOutput, UniverseConfig, UniverseMap, default_universe_map, discover_enttec_ports,
    load_universe_map, open_enttec_serial, resolve_port_name, save_universe_map,
};
use olc_i18n::tr;

use crate::storage::universes_config_path;
use crate::theme::DARK;

fn has_protocol(cfg: &UniverseConfig, protocol: Protocol) -> bool {
    cfg.protocols().contains(&protocol)
}

fn set_protocol_enabled(cfg: &mut UniverseConfig, protocol: Protocol, enabled: bool) {
    let mut set = cfg.protocols().clone();
    if enabled {
        set.insert(protocol);
    } else {
        set.remove(&protocol);
    }
    let _ = cfg.set_protocols(set);
}

fn next_free_universe_id(map: &UniverseMap) -> u16 {
    let mut candidate = 1u16;
    while map.get(candidate).is_some() && candidate < 63999 {
        candidate += 1;
    }
    candidate
}

/// Manages configured DMX universes and the real-time 44 Hz [`DmxEngine`].
pub struct DmxOutputManager {
    pub universes: UniverseMap,
    pub artnet_target: String,
    pub enttec_port: String,
    pub discovered_ports: Vec<EnttecPortInfo>,
    pub running: bool,
    pub last_error: Option<String>,
    pub new_universe_id: u16,
    confirm_remove_uid: Option<u16>,
    engine: Option<DmxEngine>,
}

impl Default for DmxOutputManager {
    fn default() -> Self {
        let mut universes = default_universe_map();
        if let Some(path) = universes_config_path()
            && let Ok(loaded) = load_universe_map(&path)
            && !loaded.is_empty()
        {
            universes = loaded;
        }
        let new_universe_id = next_free_universe_id(&universes);
        Self {
            universes,
            artnet_target: "255.255.255.255:6454".into(),
            enttec_port: "Auto-detect".into(),
            discovered_ports: Vec::new(),
            running: false,
            last_error: None,
            new_universe_id,
            confirm_remove_uid: None,
            engine: None,
        }
    }
}

impl DmxOutputManager {
    /// Persist the current universe configuration to `universes.json`.
    pub fn save_config(&mut self) {
        if let Some(path) = universes_config_path()
            && let Err(err) = save_universe_map(&path, &self.universes)
        {
            self.last_error = Some(format!("Failed to save universes.json: {err}"));
        } else {
            self.last_error = None;
        }
    }

    /// Refresh the cached list of discovered USB-serial ports.
    pub fn scan_ports(&mut self) {
        self.discovered_ports = discover_enttec_ports();
    }

    /// Auto-provision any patch universe `>= 1` missing from `UniverseMap` and the live engine.
    pub fn ensure_patch_universes(&mut self, uids: impl IntoIterator<Item = u16>) {
        for uid in uids {
            if self.universes.ensure_universe(uid) {
                if let Some(engine) = &self.engine {
                    engine.ensure_universe(uid);
                }
                self.new_universe_id = next_free_universe_id(&self.universes);
            }
        }
    }

    /// Bind sockets/serial ports and start the dedicated 44 Hz [`DmxEngine`].
    pub fn start(&mut self) -> Result<(), String> {
        self.stop();

        let needs_sacn = self
            .universes
            .iter()
            .any(|(_, cfg)| has_protocol(cfg, Protocol::Sacn));
        let needs_artnet = self
            .universes
            .iter()
            .any(|(_, cfg)| has_protocol(cfg, Protocol::ArtNet));
        let enttec_universes: Vec<(u16, String, u8, String)> = self
            .universes
            .iter()
            .filter(|(_, cfg)| has_protocol(cfg, Protocol::DmxUsbPro))
            .map(|(&uid, cfg)| {
                let port = if cfg.dmx_usb_pro.port.is_empty() {
                    self.enttec_port.clone()
                } else {
                    cfg.dmx_usb_pro.port.clone()
                };
                (
                    uid,
                    port,
                    cfg.dmx_usb_pro.port_index.max(1),
                    cfg.dmx_usb_pro.model.clone(),
                )
            })
            .collect();

        let mut engine = DmxEngine::new(self.universes.clone());
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

        if needs_sacn {
            let mut sacn = UdpSacnOutput::bind(bind_addr, "OpenLightingConsole", 100, 0, None)
                .map_err(|e| format!("sACN bind failed: {e}"))?;
            sacn.apply_universe_map(&self.universes);
            engine.add_output(Box::new(sacn));
        }

        if needs_artnet {
            let target: SocketAddr = self
                .artnet_target
                .trim()
                .parse()
                .map_err(|e| format!("Invalid Art-Net target '{}': {e}", self.artnet_target))?;
            let mut artnet = UdpArtNetOutput::bind(bind_addr, target)
                .map_err(|e| format!("Art-Net bind failed: {e}"))?;
            artnet.apply_universe_map(&self.universes);
            engine.add_output(Box::new(artnet));
        }

        if !enttec_universes.is_empty() {
            if self.discovered_ports.is_empty() {
                self.scan_ports();
            }
            let mut by_port: BTreeMap<String, Vec<(u16, u8, String)>> = BTreeMap::new();
            for (uid, port_cfg, port_idx, model) in enttec_universes {
                let resolved =
                    resolve_port_name(&port_cfg, &self.discovered_ports).ok_or_else(|| {
                        format!("No Enttec port found for universe {uid} ({port_cfg})")
                    })?;
                by_port
                    .entry(resolved)
                    .or_default()
                    .push((uid, port_idx, model));
            }
            for (resolved, entries) in by_port {
                let force_v1 = entries.iter().all(|(_, _, m)| m == "Pro V1");
                let explicit_mk2 = entries
                    .iter()
                    .any(|(_, idx, m)| m == "Pro Mk2" || *idx == 2);
                let detected_mk2 = self
                    .discovered_ports
                    .iter()
                    .any(|p| p.port_name == resolved && p.is_mk2());
                let is_mk2 = !force_v1 && (explicit_mk2 || detected_mk2);

                let writer = open_enttec_serial(&resolved, is_mk2)
                    .map_err(|e| format!("Enttec open {resolved} failed: {e}"))?;
                for (uid, port_idx, _) in entries {
                    engine.add_output(Box::new(EnttecOutput::new(uid, port_idx, writer.clone())));
                }
            }
        }

        engine
            .start(44.0)
            .map_err(|e| format!("DMX loop start failed: {e}"))?;
        self.engine = Some(engine);
        self.running = true;
        self.last_error = None;
        Ok(())
    }

    /// Stop transmitting, terminate sACN streams, and release UDP/serial handles.
    pub fn stop(&mut self) {
        self.running = false;
        self.engine = None;
    }

    /// Push rendered 512-byte DMX frames into the 44 Hz [`DmxEngine`].
    pub fn push_frames(&mut self, frames: &HashMap<u16, [u8; 512]>) {
        if !self.running {
            return;
        }
        self.ensure_patch_universes(frames.keys().copied());
        if let Some(engine) = &self.engine {
            for (&uid, frame) in frames {
                engine.apply_frame(uid, frame);
            }
        }
    }

    /// Return real-time 44 Hz loop timing statistics when running.
    pub fn stats(&self) -> Option<DmxLoopStats> {
        self.engine.as_ref().and_then(DmxEngine::stats)
    }
}

/// Render the DMX Outputs configuration & status view.
pub fn show_dmx_outputs(
    ui: &mut egui::Ui,
    mgr: &mut DmxOutputManager,
    patched_counts: &HashMap<u16, usize>,
) {
    ui.horizontal_wrapped(|ui| {
        let toggle_label = if mgr.running {
            "Stop DMX Output"
        } else {
            "Start DMX Output"
        };
        let toggle_btn =
            egui::Button::new(RichText::new(toggle_label).strong().color(if mgr.running {
                DARK.text_primary
            } else {
                DARK.success
            }))
            .fill(if mgr.running {
                DARK.danger
            } else {
                DARK.bg_control
            });
        if ui.add(toggle_btn).clicked() {
            if mgr.running {
                mgr.stop();
            } else if let Err(err) = mgr.start() {
                mgr.last_error = Some(err);
            }
        }

        if mgr.running {
            if let Some(stats) = mgr.stats() {
                let color = if stats.late_count > 0 {
                    DARK.warning
                } else {
                    DARK.success
                };
                ui.label(
                    RichText::new(format!(
                        "ACTIVE | {:.1} Hz | {} frames | {} late",
                        stats.effective_hz, stats.frame_count, stats.late_count
                    ))
                    .monospace()
                    .color(color),
                );
            } else {
                ui.label(RichText::new("ACTIVE").monospace().color(DARK.success));
            }
        } else {
            ui.label(RichText::new("STOPPED").monospace().color(DARK.text_muted));
        }

        ui.separator();
        ui.label("Art-Net Target:");
        ui.add(egui::TextEdit::singleline(&mut mgr.artnet_target).desired_width(150.0));

        if ui.button(tr("Scan USB Ports")).clicked() {
            mgr.scan_ports();
        }
        if !mgr.discovered_ports.is_empty() {
            ui.label(
                RichText::new(format!("({} USB)", mgr.discovered_ports.len()))
                    .small()
                    .color(DARK.success),
            );
        }

        ui.separator();
        ui.label("U:");
        ui.add(egui::DragValue::new(&mut mgr.new_universe_id).range(1..=63999));
        let can_add = mgr.universes.get(mgr.new_universe_id).is_none();
        if ui
            .add_enabled(can_add, egui::Button::new(tr("+ Add Universe")))
            .clicked()
        {
            let mut cfg = UniverseConfig::new(mgr.new_universe_id);
            let _ = cfg.enable(Protocol::ArtNet);
            let _ = cfg.enable(Protocol::Sacn);
            mgr.universes.insert(cfg);
            mgr.new_universe_id = next_free_universe_id(&mgr.universes);
        }
        if ui.button(tr("Save Config")).clicked() {
            mgr.save_config();
        }
    });

    if let Some(err) = &mgr.last_error {
        ui.label(RichText::new(err).color(DARK.danger).small());
    }

    ui.separator();

    let ids: Vec<u16> = mgr.universes.iter().map(|(&id, _)| id).collect();
    let can_remove_any = ids.len() > 1;
    let mut to_remove = None;

    egui::ScrollArea::vertical().show(ui, |ui| {
        for uid in ids {
            let patched = patched_counts.get(&uid).copied().unwrap_or(0);
            let Some(cfg) = mgr.universes.get_mut(uid) else {
                continue;
            };
            egui::Frame::new()
                .fill(DARK.bg_card)
                .stroke(Stroke::new(1.0, DARK.border_subtle))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::symmetric(10, 8))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("Universe {uid}"))
                                .monospace()
                                .strong()
                                .color(DARK.accent),
                        );
                        if patched > 0 {
                            ui.label(
                                RichText::new(format!("({patched} patched)"))
                                    .small()
                                    .color(DARK.text_secondary),
                            );
                        }
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if mgr.confirm_remove_uid == Some(uid) {
                                if ui.small_button("Cancel").clicked() {
                                    mgr.confirm_remove_uid = None;
                                }
                                if ui
                                    .add(
                                        egui::Button::new(
                                            RichText::new("Confirm Delete")
                                                .small()
                                                .color(DARK.text_primary),
                                        )
                                        .fill(DARK.danger),
                                    )
                                    .clicked()
                                {
                                    to_remove = Some(uid);
                                    mgr.confirm_remove_uid = None;
                                }
                            } else if ui
                                .add_enabled(can_remove_any, egui::Button::new("Remove").small())
                                .clicked()
                            {
                                if patched > 0 {
                                    mgr.confirm_remove_uid = Some(uid);
                                } else {
                                    to_remove = Some(uid);
                                }
                            }
                        });
                    });

                    ui.separator();

                    ui.columns(3, |cols| {
                        // Column 1: Art-Net
                        cols[0].vertical(|ui| {
                            ui.label(RichText::new("Art-Net").strong().color(DARK.text_primary));
                            let mut artnet_on = has_protocol(cfg, Protocol::ArtNet);
                            if ui.checkbox(&mut artnet_on, "Enable Art-Net").changed() {
                                set_protocol_enabled(cfg, Protocol::ArtNet, artnet_on);
                            }
                            ui.add_enabled_ui(artnet_on, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Net:");
                                    ui.add(
                                        egui::DragValue::new(&mut cfg.artnet.net).range(0..=127),
                                    );
                                    ui.label("Sub:");
                                    ui.add(egui::DragValue::new(&mut cfg.artnet.sub).range(0..=15));
                                });
                                ui.horizontal(|ui| {
                                    ui.checkbox(&mut cfg.artnet.sync_active, "ArtSync");
                                    ui.label(
                                        RichText::new(format!(
                                            "Addr {}.{}.{}",
                                            cfg.artnet.net,
                                            cfg.artnet.sub,
                                            uid & 0x0F
                                        ))
                                        .small()
                                        .monospace()
                                        .color(DARK.text_muted),
                                    );
                                });
                            });
                        });

                        // Column 2: sACN
                        cols[1].vertical(|ui| {
                            ui.label(
                                RichText::new("sACN (E1.31)")
                                    .strong()
                                    .color(DARK.text_primary),
                            );
                            let mut sacn_on = has_protocol(cfg, Protocol::Sacn);
                            if ui
                                .add_enabled(
                                    uid > 0,
                                    egui::Checkbox::new(&mut sacn_on, "Enable sACN"),
                                )
                                .changed()
                            {
                                set_protocol_enabled(cfg, Protocol::Sacn, sacn_on);
                            }
                            ui.add_enabled_ui(sacn_on && uid > 0, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Priority:");
                                    ui.add(
                                        egui::DragValue::new(&mut cfg.sacn.priority).range(1..=200),
                                    );
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Sync Addr:");
                                    ui.add(
                                        egui::DragValue::new(&mut cfg.sacn.sync_address)
                                            .range(0..=63999),
                                    );
                                });
                            });
                        });

                        // Column 3: Enttec DMX USB Pro / Mk2
                        cols[2].vertical(|ui| {
                            ui.label(
                                RichText::new("Enttec USB Pro")
                                    .strong()
                                    .color(DARK.text_primary),
                            );
                            let mut enttec_on = has_protocol(cfg, Protocol::DmxUsbPro);
                            if ui
                                .checkbox(&mut enttec_on, "Enable Enttec USB Pro")
                                .changed()
                            {
                                set_protocol_enabled(cfg, Protocol::DmxUsbPro, enttec_on);
                            }
                            ui.add_enabled_ui(enttec_on, |ui| {
                                egui::ComboBox::from_id_salt(("enttec_port", uid))
                                    .selected_text(if cfg.dmx_usb_pro.port.is_empty() {
                                        "Auto-detect"
                                    } else {
                                        cfg.dmx_usb_pro.port.as_str()
                                    })
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(
                                            &mut cfg.dmx_usb_pro.port,
                                            "Auto-detect".into(),
                                            "Auto-detect",
                                        );
                                        for p in &mgr.discovered_ports {
                                            let lbl = if p.is_mk2() {
                                                format!("{} (DMX USB PRO MK2)", p.port_name)
                                            } else if p.is_ftdi_enttec() {
                                                format!("{} (DMX USB PRO)", p.port_name)
                                            } else {
                                                p.port_name.clone()
                                            };
                                            ui.selectable_value(
                                                &mut cfg.dmx_usb_pro.port,
                                                p.port_name.clone(),
                                                lbl,
                                            );
                                        }
                                    });

                                ui.horizontal(|ui| {
                                    egui::ComboBox::from_id_salt(("enttec_model", uid))
                                        .width(105.0)
                                        .selected_text(if cfg.dmx_usb_pro.model.is_empty() {
                                            "Auto-detect"
                                        } else {
                                            cfg.dmx_usb_pro.model.as_str()
                                        })
                                        .show_ui(ui, |ui| {
                                            for model in ["Auto-detect", "Pro V1", "Pro Mk2"] {
                                                ui.selectable_value(
                                                    &mut cfg.dmx_usb_pro.model,
                                                    model.into(),
                                                    model,
                                                );
                                            }
                                        });

                                    let port_lbl = if cfg.dmx_usb_pro.port_index == 2 {
                                        "Port 2"
                                    } else {
                                        "Port 1"
                                    };
                                    egui::ComboBox::from_id_salt(("enttec_port_idx", uid))
                                        .width(70.0)
                                        .selected_text(port_lbl)
                                        .show_ui(ui, |ui| {
                                            ui.selectable_value(
                                                &mut cfg.dmx_usb_pro.port_index,
                                                1,
                                                "Port 1",
                                            );
                                            ui.selectable_value(
                                                &mut cfg.dmx_usb_pro.port_index,
                                                2,
                                                "Port 2",
                                            );
                                        });
                                });
                            });
                        });
                    });
                });
            ui.add_space(4.0);
        }
    });

    if let Some(uid) = to_remove {
        mgr.universes.remove(uid);
        mgr.new_universe_id = next_free_universe_id(&mgr.universes);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dmx_output_manager_configures_four_universes_with_artnet_and_sacn() {
        let mut mgr = DmxOutputManager::default();
        assert!(!mgr.running);
        assert_eq!(mgr.universes.len(), 4);
        for uid in 1..=4 {
            assert!(mgr.universes.get(uid).is_some_and(|u| {
                has_protocol(u, Protocol::Sacn) && has_protocol(u, Protocol::ArtNet)
            }));
        }
        mgr.ensure_patch_universes([6]);
        assert!(mgr.universes.get(6).is_some());
        mgr.stop();
        assert!(!mgr.running);
    }
}
