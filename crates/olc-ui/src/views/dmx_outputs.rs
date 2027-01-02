//! DMX network output settings view (`sACN` / `Art-Net` / `Enttec`) and 44 Hz `DmxEngine` manager.

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_dmx::{
    ARTNET_PORT, ArtNetDeviceInfo, ArtNetDeviceKind, ArtNetDiscovery, DmxEngine, DmxLoopStats,
    DmxOutput, EnttecEvent, EnttecPortInfo, EnttecPortManager, EnttecPortStatus,
    ManagedEnttecOutput, Protocol, SACN_PORT, SacnDiscovery, SacnSourceInfo, UdpArtNetOutput,
    UdpSacnOutput, UniverseConfig, UniverseMap, default_universe_map, discover_enttec_ports,
    load_universe_map, resolve_port_name, save_universe_map,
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

/// Active sub-tab in the DMX Outputs view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DmxOutputsTab {
    #[default]
    Universes,
    NetworkDiscovery,
    DmxIn,
}

/// Severity level for non-blocking DMX notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DmxNotifLevel {
    Info,
    Warning,
    Error,
}

/// Non-blocking DMX hardware/network lifecycle notification.
#[derive(Debug, Clone)]
pub struct DmxNotification {
    pub level: DmxNotifLevel,
    pub message: String,
    pub created_at: Instant,
}

/// Manages configured DMX universes and the real-time 44 Hz [`DmxEngine`].
pub struct DmxOutputManager {
    pub universes: UniverseMap,
    pub artnet_target: String,
    pub enttec_port: String,
    pub discovered_ports: Vec<EnttecPortInfo>,
    pub active_tab: DmxOutputsTab,
    pub running: bool,
    pub dirty_config: bool,
    pub last_error: Option<String>,
    pub new_universe_id: u16,
    pub notifications: Vec<DmxNotification>,
    confirm_remove_uid: Option<u16>,
    engine: Option<DmxEngine>,
    artnet_discovery: Option<ArtNetDiscovery>,
    sacn_discovery: Option<SacnDiscovery>,
    enttec_managers: BTreeMap<String, Arc<EnttecPortManager>>,
    known_artnet_nodes: BTreeMap<Ipv4Addr, String>,
    known_sacn_sources: BTreeMap<[u8; 16], String>,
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
            active_tab: DmxOutputsTab::Universes,
            running: false,
            dirty_config: false,
            last_error: None,
            new_universe_id,
            notifications: Vec::new(),
            confirm_remove_uid: None,
            engine: None,
            artnet_discovery: None,
            sacn_discovery: None,
            enttec_managers: BTreeMap::new(),
            known_artnet_nodes: BTreeMap::new(),
            known_sacn_sources: BTreeMap::new(),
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
            self.dirty_config = false;
        }
    }

    /// Refresh the cached list of discovered USB-serial ports.
    pub fn scan_ports(&mut self) {
        self.discovered_ports = discover_enttec_ports();
    }

    /// Auto-provision any patch universe `>= 1` missing from `UniverseMap` and the live engine.
    pub fn ensure_patch_universes(&mut self, uids: impl IntoIterator<Item = u16>) {
        let mut added = false;
        for uid in uids {
            if self.universes.ensure_universe(uid) {
                added = true;
                self.new_universe_id = next_free_universe_id(&self.universes);
            }
        }
        if added && self.running {
            self.hot_reload();
        }
    }

    fn build_outputs_and_sync_discovery(&mut self) -> Result<Vec<Box<dyn DmxOutput>>, String> {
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

        let mut outputs: Vec<Box<dyn DmxOutput>> = Vec::new();
        let bind_addr = SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), 0);

        if needs_sacn {
            let mut sacn = UdpSacnOutput::bind(bind_addr, "OpenLightingConsole", 100, 0, None)
                .map_err(|e| format!("sACN bind failed: {e}"))?;
            sacn.apply_universe_map(&self.universes);
            let sacn_universes: Vec<u16> = self
                .universes
                .iter()
                .filter(|(uid, cfg)| **uid >= 1 && has_protocol(cfg, Protocol::Sacn))
                .map(|(&uid, _)| uid)
                .collect();
            if let Some(disc) = &self.sacn_discovery {
                disc.set_active_universes(sacn_universes);
            } else {
                self.sacn_discovery = SacnDiscovery::start(
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), SACN_PORT),
                    sacn.cid(),
                    "OpenLightingConsole".into(),
                    sacn_universes.clone(),
                    None,
                )
                .or_else(|_| {
                    SacnDiscovery::start(
                        bind_addr,
                        sacn.cid(),
                        "OpenLightingConsole".into(),
                        sacn_universes,
                        None,
                    )
                })
                .ok();
            }
            outputs.push(Box::new(sacn));
        } else {
            self.sacn_discovery = None;
            self.known_sacn_sources.clear();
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
            let artnet_wire_universes: Vec<u16> = self
                .universes
                .iter()
                .filter(|(_, cfg)| has_protocol(cfg, Protocol::ArtNet))
                .map(|(&uid, cfg)| cfg.artnet.artnet_universe(uid))
                .collect();
            if let Some(disc) = &self.artnet_discovery {
                disc.set_local_universes(artnet_wire_universes);
            } else {
                self.artnet_discovery = ArtNetDiscovery::start(
                    SocketAddr::new(IpAddr::V4(Ipv4Addr::UNSPECIFIED), ARTNET_PORT),
                    target,
                    artnet_wire_universes.clone(),
                )
                .or_else(|_| ArtNetDiscovery::start(bind_addr, target, artnet_wire_universes))
                .ok();
            }
            if let Some(disc) = &self.artnet_discovery {
                artnet.set_node_lookup(disc.node_lookup());
            }
            outputs.push(Box::new(artnet));
        } else {
            self.artnet_discovery = None;
            self.known_artnet_nodes.clear();
        }

        if enttec_universes.is_empty() {
            self.enttec_managers.clear();
        } else {
            if self.discovered_ports.is_empty() {
                self.scan_ports();
            }
            let mut by_port: BTreeMap<String, Vec<(u16, u8, String)>> = BTreeMap::new();
            for (uid, port_cfg, port_idx, model) in enttec_universes {
                let port_key = resolve_port_name(&port_cfg, &self.discovered_ports)
                    .unwrap_or_else(|| port_cfg.clone());
                by_port
                    .entry(port_key)
                    .or_default()
                    .push((uid, port_idx, model));
            }
            self.enttec_managers.retain(|k, _| by_port.contains_key(k));

            for (port_key, entries) in by_port {
                let force_v1 = entries.iter().all(|(_, _, m)| m == "Pro V1");
                let explicit_mk2 = entries
                    .iter()
                    .any(|(_, idx, m)| m == "Pro Mk2" || *idx == 2);
                let detected_mk2 = self
                    .discovered_ports
                    .iter()
                    .any(|p| p.port_name == port_key && p.is_mk2());
                let is_mk2 = !force_v1 && (explicit_mk2 || detected_mk2);

                let needs_new = self
                    .enttec_managers
                    .get(&port_key)
                    .is_none_or(|m| m.is_mk2() != is_mk2);
                let manager = if needs_new {
                    let m = EnttecPortManager::start(port_key.clone(), is_mk2);
                    self.enttec_managers
                        .insert(port_key.clone(), Arc::clone(&m));
                    m
                } else {
                    Arc::clone(&self.enttec_managers[&port_key])
                };

                for (uid, port_idx, _) in entries {
                    outputs.push(Box::new(ManagedEnttecOutput::new(
                        uid,
                        port_idx,
                        Arc::clone(&manager),
                    )));
                }
            }
        }

        Ok(outputs)
    }

    /// Bind sockets/serial ports and start the dedicated 44 Hz [`DmxEngine`].
    pub fn start(&mut self) -> Result<(), String> {
        self.stop();
        let outputs = self.build_outputs_and_sync_discovery()?;
        let mut engine = DmxEngine::new(self.universes.clone());
        for out in outputs {
            engine.add_output(out);
        }
        engine
            .start(44.0)
            .map_err(|e| format!("DMX loop start failed: {e}"))?;
        self.engine = Some(engine);
        self.running = true;
        self.last_error = None;
        Ok(())
    }

    /// Hot-reload protocol outputs and discovery without stopping the 44 Hz DMX loop.
    pub fn hot_reload(&mut self) {
        if !self.running {
            return;
        }
        match self.build_outputs_and_sync_discovery() {
            Ok(outputs) => {
                if let Some(engine) = &self.engine {
                    engine.replace_outputs(self.universes.clone(), outputs);
                }
                self.last_error = None;
            }
            Err(err) => {
                self.last_error = Some(err);
            }
        }
    }

    /// Poll Enttec hotplug events and Art-Net/sACN discovery diffs into non-blocking notifications.
    pub fn poll_events(&mut self) {
        let now = Instant::now();
        self.notifications
            .retain(|n| now.duration_since(n.created_at) < Duration::from_secs(6));

        for mgr in self.enttec_managers.values() {
            for ev in mgr.drain_events() {
                let (level, message) = match ev {
                    EnttecEvent::Connected { port } => (
                        DmxNotifLevel::Info,
                        format!("Enttec USB Pro connected on {port}"),
                    ),
                    EnttecEvent::ConnectFailed { port, error } => (
                        DmxNotifLevel::Error,
                        format!("Enttec connection failed on {port}: {error}"),
                    ),
                    EnttecEvent::Disconnected { port, error } => (
                        DmxNotifLevel::Warning,
                        format!("Enttec USB Pro disconnected on {port}: {error}"),
                    ),
                };
                self.notifications.push(DmxNotification {
                    level,
                    message,
                    created_at: now,
                });
            }
        }

        if let Some(disc) = &self.artnet_discovery {
            let mut next_nodes = BTreeMap::new();
            for dev in disc.devices_snapshot() {
                if dev.kind == ArtNetDeviceKind::Node {
                    next_nodes.insert(dev.ip, dev.name);
                }
            }
            for (ip, name) in &next_nodes {
                if !self.known_artnet_nodes.contains_key(ip) {
                    self.notifications.push(DmxNotification {
                        level: DmxNotifLevel::Info,
                        message: format!("Art-Net Node detected: {name} ({ip})"),
                        created_at: now,
                    });
                }
            }
            for (ip, name) in &self.known_artnet_nodes {
                if !next_nodes.contains_key(ip) {
                    self.notifications.push(DmxNotification {
                        level: DmxNotifLevel::Warning,
                        message: format!("Art-Net Node lost: {name} ({ip})"),
                        created_at: now,
                    });
                }
            }
            self.known_artnet_nodes = next_nodes;
        }

        if let Some(disc) = &self.sacn_discovery {
            let mut next_sources = BTreeMap::new();
            for src in disc.sources_snapshot() {
                next_sources.insert(src.cid, src.source_name);
            }
            for (cid, name) in &next_sources {
                if !self.known_sacn_sources.contains_key(cid) {
                    self.notifications.push(DmxNotification {
                        level: DmxNotifLevel::Info,
                        message: format!("sACN Source detected: {name}"),
                        created_at: now,
                    });
                }
            }
            for (cid, name) in &self.known_sacn_sources {
                if !next_sources.contains_key(cid) {
                    self.notifications.push(DmxNotification {
                        level: DmxNotifLevel::Warning,
                        message: format!("sACN Source lost: {name}"),
                        created_at: now,
                    });
                }
            }
            self.known_sacn_sources = next_sources;
        }
    }

    /// Return the live Enttec status for a universe's configured port.
    pub fn enttec_status_for_port(&self, port_cfg: &str) -> Option<EnttecPortStatus> {
        let query = if port_cfg.is_empty() {
            self.enttec_port.as_str()
        } else {
            port_cfg
        };
        let resolved =
            resolve_port_name(query, &self.discovered_ports).unwrap_or_else(|| query.to_string());
        self.enttec_managers
            .get(&resolved)
            .or_else(|| self.enttec_managers.get(query))
            .map(|m| m.status())
    }

    /// Stop transmitting, terminate sACN streams, and release UDP/serial handles.
    pub fn stop(&mut self) {
        self.running = false;
        self.engine = None;
        self.artnet_discovery = None;
        self.sacn_discovery = None;
        self.enttec_managers.clear();
        self.known_artnet_nodes.clear();
        self.known_sacn_sources.clear();
    }

    /// Return snapshot of discovered Art-Net nodes and controllers.
    pub fn artnet_devices(&self) -> Vec<ArtNetDeviceInfo> {
        self.artnet_discovery
            .as_ref()
            .map(ArtNetDiscovery::devices_snapshot)
            .unwrap_or_default()
    }

    /// Return snapshot of discovered sACN sources.
    pub fn sacn_sources(&self) -> Vec<SacnSourceInfo> {
        self.sacn_discovery
            .as_ref()
            .map(SacnDiscovery::sources_snapshot)
            .unwrap_or_default()
    }

    /// Return count of discovered Art-Net nodes subscribed to `wire_universe`.
    pub fn artnet_node_count(&self, wire_universe: u16) -> usize {
        self.artnet_discovery
            .as_ref()
            .map_or(0, |d| d.node_ips_for_universe(wire_universe).len())
    }

    /// Trigger an immediate `ArtPoll` broadcast.
    pub fn poll_artnet_now(&self) {
        if let Some(disc) = &self.artnet_discovery {
            disc.poll_now();
        }
    }

    /// Trigger an immediate sACN Universe Discovery broadcast.
    pub fn announce_sacn_now(&self) {
        if let Some(disc) = &self.sacn_discovery {
            disc.broadcast_now();
        }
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
    let mut target_changed = false;
    let mut config_changed = false;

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
        if ui
            .add(egui::TextEdit::singleline(&mut mgr.artnet_target).desired_width(150.0))
            .lost_focus()
        {
            target_changed = true;
        }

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
            config_changed = true;
        }
        if ui.button(tr("Save Config")).clicked() {
            mgr.save_config();
        }
        if mgr.dirty_config {
            ui.label(RichText::new("Unsaved").small().color(DARK.warning));
        }
    });

    if let Some(err) = &mgr.last_error {
        ui.label(RichText::new(err).color(DARK.danger).small());
    }

    for notif in &mgr.notifications {
        let color = match notif.level {
            DmxNotifLevel::Info => DARK.success,
            DmxNotifLevel::Warning => DARK.warning,
            DmxNotifLevel::Error => DARK.danger,
        };
        ui.label(RichText::new(&notif.message).small().color(color));
    }

    ui.separator();

    ui.horizontal(|ui| {
        ui.selectable_value(
            &mut mgr.active_tab,
            DmxOutputsTab::Universes,
            tr("Universes"),
        );
        let art_cnt = mgr.artnet_devices().len();
        let sacn_cnt = mgr.sacn_sources().len();
        let disc_label = if art_cnt + sacn_cnt > 0 {
            format!("Network Discovery ({})", art_cnt + sacn_cnt)
        } else {
            "Network Discovery".to_string()
        };
        ui.selectable_value(
            &mut mgr.active_tab,
            DmxOutputsTab::NetworkDiscovery,
            disc_label,
        );
        ui.selectable_value(&mut mgr.active_tab, DmxOutputsTab::DmxIn, "DMX-In");
    });

    ui.separator();

    match mgr.active_tab {
        DmxOutputsTab::Universes => {
            if show_universes_tab(ui, mgr, patched_counts) {
                config_changed = true;
            }
        }
        DmxOutputsTab::NetworkDiscovery => show_network_discovery_tab(ui, mgr),
        DmxOutputsTab::DmxIn => {
            egui::Frame::new()
                .fill(DARK.bg_card)
                .stroke(Stroke::new(1.0, DARK.border_subtle))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(Margin::same(12))
                .show(ui, |ui| {
                    ui.label(
                        RichText::new("DMX-In live routing")
                            .strong()
                            .color(DARK.text_primary),
                    );
                    ui.label(
                        RichText::new(
                            "Live Art-Net / sACN DMX-In reception and mapping editor will be wired here.",
                        )
                        .small()
                        .color(DARK.text_secondary),
                    );
                });
        }
    }

    if target_changed {
        config_changed = true;
    }
    if config_changed {
        mgr.dirty_config = true;
        if mgr.running {
            mgr.hot_reload();
        }
    }
}

fn show_universes_tab(
    ui: &mut egui::Ui,
    mgr: &mut DmxOutputManager,
    patched_counts: &HashMap<u16, usize>,
) -> bool {
    let ids: Vec<u16> = mgr.universes.iter().map(|(&id, _)| id).collect();
    let can_remove_any = ids.len() > 1;
    let mut to_remove = None;
    let mut changed = false;

    egui::ScrollArea::vertical().show(ui, |ui| {
        for uid in ids {
            let patched = patched_counts.get(&uid).copied().unwrap_or(0);
            let wire_u = mgr
                .universes
                .get(uid)
                .map_or(uid, |c| c.artnet.artnet_universe(uid));
            let unicast_nodes = mgr.artnet_node_count(wire_u);
            let enttec_status = mgr
                .universes
                .get(uid)
                .filter(|c| has_protocol(c, Protocol::DmxUsbPro))
                .and_then(|c| mgr.enttec_status_for_port(&c.dmx_usb_pro.port));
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
                                changed = true;
                            }
                            ui.add_enabled_ui(artnet_on, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Net:");
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut cfg.artnet.net)
                                                .range(0..=127),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                    ui.label("Sub:");
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut cfg.artnet.sub).range(0..=15),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    if ui
                                        .checkbox(&mut cfg.artnet.sync_active, "ArtSync")
                                        .changed()
                                    {
                                        changed = true;
                                    }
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
                                    if unicast_nodes > 0 {
                                        ui.label(
                                            RichText::new(format!("Unicast ({unicast_nodes})"))
                                                .small()
                                                .color(DARK.success),
                                        );
                                    } else {
                                        ui.label(
                                            RichText::new("Broadcast")
                                                .small()
                                                .color(DARK.text_muted),
                                        );
                                    }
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
                                changed = true;
                            }
                            ui.add_enabled_ui(sacn_on && uid > 0, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label("Priority:");
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut cfg.sacn.priority)
                                                .range(1..=200),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label("Sync Addr:");
                                    if ui
                                        .add(
                                            egui::DragValue::new(&mut cfg.sacn.sync_address)
                                                .range(0..=63999),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                });
                            });
                        });

                        // Column 3: Enttec DMX USB Pro / Mk2
                        cols[2].vertical(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new("Enttec USB Pro")
                                        .strong()
                                        .color(DARK.text_primary),
                                );
                                if let Some(status) = &enttec_status {
                                    match status {
                                        EnttecPortStatus::Connected { port } => {
                                            ui.label(
                                                RichText::new("● Connected")
                                                    .small()
                                                    .color(DARK.success),
                                            )
                                            .on_hover_text(port);
                                        }
                                        EnttecPortStatus::Reconnecting { port, error } => {
                                            ui.label(
                                                RichText::new("● Reconnecting…")
                                                    .small()
                                                    .color(DARK.warning),
                                            )
                                            .on_hover_text(format!("{port}: {error}"));
                                        }
                                        EnttecPortStatus::Disconnected { port, error } => {
                                            ui.label(
                                                RichText::new("● Disconnected")
                                                    .small()
                                                    .color(DARK.danger),
                                            )
                                            .on_hover_text(format!("{port}: {error}"));
                                        }
                                    }
                                }
                            });
                            let mut enttec_on = has_protocol(cfg, Protocol::DmxUsbPro);
                            if ui
                                .checkbox(&mut enttec_on, "Enable Enttec USB Pro")
                                .changed()
                            {
                                set_protocol_enabled(cfg, Protocol::DmxUsbPro, enttec_on);
                                changed = true;
                            }
                            ui.add_enabled_ui(enttec_on, |ui| {
                                egui::ComboBox::from_id_salt(("enttec_port", uid))
                                    .selected_text(if cfg.dmx_usb_pro.port.is_empty() {
                                        "Auto-detect"
                                    } else {
                                        cfg.dmx_usb_pro.port.as_str()
                                    })
                                    .show_ui(ui, |ui| {
                                        if ui
                                            .selectable_value(
                                                &mut cfg.dmx_usb_pro.port,
                                                "Auto-detect".into(),
                                                "Auto-detect",
                                            )
                                            .changed()
                                        {
                                            changed = true;
                                        }
                                        for p in &mgr.discovered_ports {
                                            let lbl = if p.is_mk2() {
                                                format!("{} (DMX USB PRO MK2)", p.port_name)
                                            } else if p.is_ftdi_enttec() {
                                                format!("{} (DMX USB PRO)", p.port_name)
                                            } else {
                                                p.port_name.clone()
                                            };
                                            if ui
                                                .selectable_value(
                                                    &mut cfg.dmx_usb_pro.port,
                                                    p.port_name.clone(),
                                                    lbl,
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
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
                                                if ui
                                                    .selectable_value(
                                                        &mut cfg.dmx_usb_pro.model,
                                                        model.into(),
                                                        model,
                                                    )
                                                    .changed()
                                                {
                                                    changed = true;
                                                }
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
                                            if ui
                                                .selectable_value(
                                                    &mut cfg.dmx_usb_pro.port_index,
                                                    1,
                                                    "Port 1",
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                            if ui
                                                .selectable_value(
                                                    &mut cfg.dmx_usb_pro.port_index,
                                                    2,
                                                    "Port 2",
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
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
        changed = true;
    }
    changed
}

fn format_universe_list(universes: &std::collections::BTreeSet<u16>) -> String {
    if universes.is_empty() {
        return "-".to_string();
    }
    universes
        .iter()
        .map(|u| u.to_string())
        .collect::<Vec<_>>()
        .join(", ")
}

fn show_network_discovery_tab(ui: &mut egui::Ui, mgr: &DmxOutputManager) {
    let artnet_devices = mgr.artnet_devices();
    let sacn_sources = mgr.sacn_sources();

    egui::ScrollArea::vertical().show(ui, |ui| {
        egui::Frame::new()
            .fill(DARK.bg_card)
            .stroke(Stroke::new(1.0, DARK.border_subtle))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("Art-Net Devices ({})", artnet_devices.len()))
                            .strong()
                            .color(DARK.accent),
                    );
                    if ui
                        .add_enabled(mgr.running, egui::Button::new("Poll Now").small())
                        .clicked()
                    {
                        mgr.poll_artnet_now();
                    }
                });
                ui.separator();
                if artnet_devices.is_empty() {
                    ui.label(
                        RichText::new(if mgr.running {
                            "No Art-Net nodes or controllers discovered yet."
                        } else {
                            "Start DMX Output to enable Art-Net discovery."
                        })
                        .small()
                        .color(DARK.text_muted),
                    );
                } else {
                    egui::Grid::new("artnet_devices_grid")
                        .striped(true)
                        .num_columns(5)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            for hdr in ["Name", "IP Address", "Type", "Universes", "Last Seen"] {
                                ui.label(RichText::new(hdr).small().strong());
                            }
                            ui.end_row();
                            for dev in &artnet_devices {
                                let kind_str = match dev.kind {
                                    ArtNetDeviceKind::Node => "Node",
                                    ArtNetDeviceKind::Controller => "Controller",
                                };
                                ui.label(&dev.name);
                                ui.label(RichText::new(dev.ip.to_string()).monospace());
                                ui.label(kind_str);
                                ui.label(
                                    RichText::new(format_universe_list(&dev.universes)).monospace(),
                                );
                                ui.label(format!("{}s ago", dev.last_seen_secs));
                                ui.end_row();
                            }
                        });
                }
            });

        ui.add_space(8.0);

        egui::Frame::new()
            .fill(DARK.bg_card)
            .stroke(Stroke::new(1.0, DARK.border_subtle))
            .corner_radius(CornerRadius::same(4))
            .inner_margin(Margin::same(10))
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(format!("sACN Sources ({})", sacn_sources.len()))
                            .strong()
                            .color(DARK.accent),
                    );
                    if ui
                        .add_enabled(mgr.running, egui::Button::new("Announce Now").small())
                        .clicked()
                    {
                        mgr.announce_sacn_now();
                    }
                });
                ui.separator();
                if sacn_sources.is_empty() {
                    ui.label(
                        RichText::new(if mgr.running {
                            "No external sACN Universe Discovery sources seen yet."
                        } else {
                            "Start DMX Output to enable sACN discovery."
                        })
                        .small()
                        .color(DARK.text_muted),
                    );
                } else {
                    egui::Grid::new("sacn_sources_grid")
                        .striped(true)
                        .num_columns(5)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            for hdr in
                                ["Source Name", "IP Address", "CID", "Universes", "Last Seen"]
                            {
                                ui.label(RichText::new(hdr).small().strong());
                            }
                            ui.end_row();
                            for src in &sacn_sources {
                                let cid_short = format!(
                                    "{:02x}{:02x}{:02x}{:02x}…",
                                    src.cid[0], src.cid[1], src.cid[2], src.cid[3]
                                );
                                ui.label(&src.source_name);
                                ui.label(RichText::new(src.ip.to_string()).monospace());
                                ui.label(RichText::new(cid_short).monospace().small());
                                ui.label(
                                    RichText::new(format_universe_list(&src.universes)).monospace(),
                                );
                                ui.label(format!("{}s ago", src.last_seen_secs));
                                ui.end_row();
                            }
                        });
                }
            });
    });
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
