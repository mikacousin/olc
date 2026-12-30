//! DMX network output settings view (`sACN` / `Art-Net` per universe) and live TX manager.

use std::collections::HashMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr};

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_dmx::{DmxOutput, Protocol, UdpArtNetOutput, UdpSacnOutput, UniverseConfig, UniverseMap};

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

/// Manages configured DMX universes and active UDP sACN / Art-Net transmitters.
pub struct DmxOutputManager {
    pub universes: UniverseMap,
    pub artnet_target: String,
    pub running: bool,
    pub frames_sent: u64,
    pub last_error: Option<String>,
    sacn_out: Option<UdpSacnOutput>,
    artnet_out: Option<UdpArtNetOutput>,
}

impl Default for DmxOutputManager {
    fn default() -> Self {
        let mut universes = UniverseMap::default_map(1);
        if let Some(u1) = universes.get_mut(1) {
            set_protocol_enabled(u1, Protocol::Sacn, true);
        }
        Self {
            universes,
            artnet_target: "255.255.255.255:6454".into(),
            running: false,
            frames_sent: 0,
            last_error: None,
            sacn_out: None,
            artnet_out: None,
        }
    }
}

impl DmxOutputManager {
    /// Bind UDP sockets required by enabled universe protocols and start transmitting.
    pub fn start(&mut self) -> Result<(), String> {
        let needs_sacn = self
            .universes
            .iter()
            .any(|(_, cfg)| has_protocol(cfg, Protocol::Sacn));
        let needs_artnet = self
            .universes
            .iter()
            .any(|(_, cfg)| has_protocol(cfg, Protocol::ArtNet));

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

        self.running = true;
        self.last_error = None;
        Ok(())
    }

    /// Stop transmitting and release UDP sockets.
    pub fn stop(&mut self) {
        self.running = false;
        self.sacn_out = None;
        self.artnet_out = None;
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

        if ui.button("+ Add Universe").clicked() {
            let next_id = mgr
                .universes
                .iter()
                .map(|(&id, _)| id)
                .max()
                .map_or(1, |m| m + 1);
            mgr.universes.insert(UniverseConfig::new(next_id));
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
