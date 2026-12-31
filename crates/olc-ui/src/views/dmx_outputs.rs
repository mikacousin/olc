//! DMX network output settings view (`sACN` / `Art-Net` per universe) and live TX manager.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_dmx::{
    DmxOutput, EnttecOutput, EnttecPortInfo, Protocol, UdpArtNetOutput, UdpSacnOutput,
    UniverseConfig, UniverseMap, discover_enttec_ports, load_universe_map, resolve_port_name,
    save_universe_map,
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

/// Manages configured DMX universes and active UDP sACN / Art-Net / Enttec transmitters.
pub struct DmxOutputManager {
    pub universes: UniverseMap,
    pub artnet_target: String,
    pub enttec_port: String,
    pub discovered_ports: Vec<EnttecPortInfo>,
    pub running: bool,
    pub frames_sent: u64,
    pub last_error: Option<String>,
    sacn_out: Option<UdpSacnOutput>,
    artnet_out: Option<UdpArtNetOutput>,
    enttec_outs: HashMap<u16, EnttecOutput<std::fs::File>>,
}

impl Default for DmxOutputManager {
    fn default() -> Self {
        let mut universes = UniverseMap::default_map(1);
        if let Some(u1) = universes.get_mut(1) {
            set_protocol_enabled(u1, Protocol::Sacn, true);
        }
        if let Some(path) = universes_config_path()
            && let Ok(loaded) = load_universe_map(&path)
            && !loaded.is_empty()
        {
            universes = loaded;
        }
        Self {
            universes,
            artnet_target: "255.255.255.255:6454".into(),
            enttec_port: "Auto-detect".into(),
            discovered_ports: Vec::new(),
            running: false,
            frames_sent: 0,
            last_error: None,
            sacn_out: None,
            artnet_out: None,
            enttec_outs: HashMap::new(),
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

    /// Bind UDP sockets and optional Enttec serial ports required by enabled universe protocols.
    pub fn start(&mut self) -> Result<(), String> {
        let needs_sacn = self
            .universes
            .iter()
            .any(|(_, cfg)| has_protocol(cfg, Protocol::Sacn));
        let needs_artnet = self
            .universes
            .iter()
            .any(|(_, cfg)| has_protocol(cfg, Protocol::ArtNet));
        let enttec_universes: Vec<(u16, String, u8)> = self
            .universes
            .iter()
            .filter(|(_, cfg)| has_protocol(cfg, Protocol::DmxUsbPro))
            .map(|(&uid, cfg)| {
                let port = if cfg.dmx_usb_pro.port.is_empty() {
                    self.enttec_port.clone()
                } else {
                    cfg.dmx_usb_pro.port.clone()
                };
                (uid, port, cfg.dmx_usb_pro.port_index)
            })
            .collect();

        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);
        self.sacn_out = if needs_sacn {
            Some(
                UdpSacnOutput::bind(bind_addr, "OpenLightingConsole", 100, 0, None)
                    .map_err(|e| format!("sACN bind failed: {e}"))?,
            )
        } else {
            None
        };

        self.artnet_out = if needs_artnet {
            let target: SocketAddr = self
                .artnet_target
                .trim()
                .parse()
                .map_err(|e| format!("Invalid Art-Net target '{}': {e}", self.artnet_target))?;
            Some(
                UdpArtNetOutput::bind(bind_addr, target)
                    .map_err(|e| format!("Art-Net bind failed: {e}"))?,
            )
        } else {
            None
        };

        self.enttec_outs.clear();
        if !enttec_universes.is_empty() {
            if self.discovered_ports.is_empty() {
                self.scan_ports();
            }
            for (uid, port_cfg, port_idx) in enttec_universes {
                let resolved =
                    resolve_port_name(&port_cfg, &self.discovered_ports).ok_or_else(|| {
                        format!("No Enttec port found for universe {uid} ({port_cfg})")
                    })?;
                let file = std::fs::OpenOptions::new()
                    .write(true)
                    .open(&resolved)
                    .map_err(|e| format!("Enttec open {resolved} failed: {e}"))?;
                self.enttec_outs
                    .insert(uid, EnttecOutput::new(uid, port_idx.max(1), file));
            }
        }

        self.running = true;
        self.last_error = None;
        Ok(())
    }

    /// Stop transmitting and release UDP/serial handles.
    pub fn stop(&mut self) {
        self.running = false;
        self.sacn_out = None;
        self.artnet_out = None;
        self.enttec_outs.clear();
    }

    /// Send rendered 512-byte DMX frames to enabled network outputs.
    pub fn send_frames(&mut self, frames: &HashMap<u16, [u8; 512]>) {
        if !self.running {
            return;
        }
        let empty = [0u8; 512];
        for (&uid, cfg) in self.universes.iter() {
            let frame = frames.get(&uid).unwrap_or(&empty);
            if has_protocol(cfg, Protocol::Sacn)
                && let Some(sacn) = &mut self.sacn_out
                && let Err(err) = sacn.send_frame(uid, frame)
            {
                self.last_error = Some(err.to_string());
            }
            if has_protocol(cfg, Protocol::ArtNet)
                && let Some(artnet) = &mut self.artnet_out
                && let Err(err) = artnet.send_frame(uid, frame)
            {
                self.last_error = Some(err.to_string());
            }
            if has_protocol(cfg, Protocol::DmxUsbPro)
                && let Some(enttec) = self.enttec_outs.get_mut(&uid)
                && let Err(err) = enttec.send_frame(uid, frame)
            {
                self.last_error = Some(err.to_string());
            }
            self.frames_sent += 1;
        }
    }
}

/// Render the DMX Outputs configuration & status view.
pub fn show_dmx_outputs(ui: &mut egui::Ui, mgr: &mut DmxOutputManager) {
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

        let status_txt = if mgr.running {
            format!("ACTIVE ({} frames)", mgr.frames_sent)
        } else {
            "STOPPED".into()
        };
        ui.label(RichText::new(status_txt).monospace().color(if mgr.running {
            DARK.success
        } else {
            DARK.text_muted
        }));

        ui.separator();
        ui.label("Art-Net Target:");
        ui.add(egui::TextEdit::singleline(&mut mgr.artnet_target).desired_width(160.0));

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

        if ui.button(tr("+ Add Universe")).clicked() {
            let next_id = mgr
                .universes
                .iter()
                .map(|(&id, _)| id)
                .max()
                .map_or(1, |m| m + 1);
            mgr.universes.insert(UniverseConfig::new(next_id));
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
    let mut to_remove = None;

    for uid in ids {
        let Some(cfg) = mgr.universes.get_mut(uid) else {
            continue;
        };
        egui::Frame::new()
            .fill(DARK.bg_card)
            .stroke(Stroke::new(1.0, DARK.border_subtle))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::symmetric(8, 6))
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Universe {uid:<3}"))
                            .monospace()
                            .strong()
                            .color(DARK.accent),
                    );

                    let mut sacn_on = has_protocol(cfg, Protocol::Sacn);
                    if uid > 0 && ui.checkbox(&mut sacn_on, "sACN").changed() {
                        set_protocol_enabled(cfg, Protocol::Sacn, sacn_on);
                    }
                    if sacn_on {
                        ui.label("Prio:");
                        ui.add(egui::DragValue::new(&mut cfg.sacn.priority).range(1..=200));
                    }

                    let mut artnet_on = has_protocol(cfg, Protocol::ArtNet);
                    if ui.checkbox(&mut artnet_on, "Art-Net").changed() {
                        set_protocol_enabled(cfg, Protocol::ArtNet, artnet_on);
                    }
                    if artnet_on {
                        ui.label("Net:");
                        ui.add(egui::DragValue::new(&mut cfg.artnet.net).range(0..=127));
                        ui.label("Sub:");
                        ui.add(egui::DragValue::new(&mut cfg.artnet.sub).range(0..=15));
                    }

                    let mut enttec_on = has_protocol(cfg, Protocol::DmxUsbPro);
                    if ui.checkbox(&mut enttec_on, "Enttec USB Pro").changed() {
                        set_protocol_enabled(cfg, Protocol::DmxUsbPro, enttec_on);
                    }
                    if enttec_on {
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
                                    let lbl = if p.is_ftdi_enttec() {
                                        format!("{} (FTDI)", p.port_name)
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
                    }

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("Remove").clicked() {
                            to_remove = Some(uid);
                        }
                    });
                });
            });
    }

    if let Some(uid) = to_remove {
        mgr.universes.remove(uid);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_dmx_output_manager_configures_sacn_on_universe_1() {
        let mut mgr = DmxOutputManager::default();
        assert!(!mgr.running);
        assert!(
            mgr.universes
                .get(1)
                .is_some_and(|u| has_protocol(u, Protocol::Sacn))
        );
        mgr.stop();
        assert!(!mgr.running);
    }
}
