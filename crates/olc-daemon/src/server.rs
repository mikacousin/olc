//! Async ZeroMQ PUB/REP server and OSC polling loop for `olcd`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use olc_controllers::{OscRouter, OscUdpEndpoint};
use olc_core::CoreApp;
use olc_dmx::{
    DmxOutput, EnttecOutput, SharedSerialWriter, TransportError, UdpArtNetOutput, UdpSacnOutput,
    UniverseMap, discover_enttec_ports, open_enttec_serial, resolve_port_name,
};
use parking_lot::Mutex;
use serde_json::json;
use thiserror::Error;
use tokio::sync::watch;
use zeromq::{PubSocket, RepSocket, Socket, SocketRecv, SocketSend, ZmqError, ZmqMessage};

use crate::bridge::{build_patch_snapshot, render_app_dmx_frames};
use crate::config::DaemonConfig;
use crate::ipc::{
    DaemonRequest, DaemonResponse, encode_pub_frame, encode_shutdown_frame, parse_request,
};

/// Errors produced by the `olcd` daemon server.
#[derive(Debug, Error)]
pub enum DaemonError {
    #[error("ZeroMQ error: {0}")]
    Zmq(#[from] ZmqError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("show file error: {0}")]
    File(#[from] olc_files::FileError),
    #[error("DMX transport error: {0}")]
    Dmx(#[from] TransportError),
}

/// Shared mutable console state managed by the daemon.
pub struct DaemonState {
    pub app: CoreApp,
    pub osc_router: OscRouter,
    pub patch_version: u64,
    pub frame_counter: u64,
}

impl DaemonState {
    /// Wrap `app` with default OSC router and initial counters.
    pub fn new(app: CoreApp) -> Self {
        Self {
            app,
            osc_router: OscRouter::new(),
            patch_version: 1,
            frame_counter: 0,
        }
    }

    /// Process a [`DaemonRequest`] and return `(json_payload, should_shutdown)`.
    pub fn handle_request(&mut self, req: DaemonRequest) -> (serde_json::Value, bool) {
        match req {
            DaemonRequest::GetPatch => (build_patch_snapshot(&self.app, self.patch_version), false),
            DaemonRequest::Status => {
                let output = self.app.arbitrate();
                let resp = DaemonResponse::ok(
                    "ok",
                    false,
                    Some(json!({
                        "show": self.app.show.name,
                        "active_sequence": self.app.active_sequence,
                        "grand_master": self.app.show.grand_master,
                        "blackout": self.app.blackout,
                        "patch_version": self.patch_version,
                        "channels": output.channels,
                    })),
                );
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Exec { line } => {
                let upper = line.to_ascii_uppercase();
                let resp = match self.app.execute(&line) {
                    Ok(outcome) => {
                        if outcome.changed && (upper.contains("PATCH") || upper.contains("UNPATCH"))
                        {
                            self.patch_version += 1;
                        }
                        DaemonResponse::ok(outcome.status_message, outcome.changed, None)
                    }
                    Err(err) => DaemonResponse::err(err.to_string()),
                };
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Go { sequence } => {
                let cue = self.app.go(sequence);
                let resp = DaemonResponse::ok(
                    cue.map_or_else(|| "No next cue".into(), |c| format!("Go Cue {c}")),
                    cue.is_some(),
                    cue.map(|c| json!({ "cue": c })),
                );
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Back { sequence } => {
                let cue = self.app.back(sequence);
                let resp = DaemonResponse::ok(
                    cue.map_or_else(|| "No previous cue".into(), |c| format!("Back Cue {c}")),
                    cue.is_some(),
                    cue.map(|c| json!({ "cue": c })),
                );
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Pause { sequence } => {
                self.app.pause(sequence);
                let resp = DaemonResponse::ok("Paused", true, None);
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Goto { sequence, cue } => {
                let reached = self.app.goto(sequence, cue);
                let resp = match reached {
                    Some(c) => {
                        DaemonResponse::ok(format!("Goto Cue {c}"), true, Some(json!({ "cue": c })))
                    }
                    None => DaemonResponse::err(format!("Cue {cue} not found")),
                };
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::GrandMaster { level } => {
                self.app.set_grand_master(level);
                let resp = DaemonResponse::ok("Updated Grand Master", true, None);
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Blackout { active } => {
                self.app.set_blackout(active);
                let resp = DaemonResponse::ok(
                    if active {
                        "Blackout active"
                    } else {
                        "Blackout cleared"
                    },
                    true,
                    None,
                );
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Undo => {
                let undone = self.app.undo().map(str::to_string);
                let resp = DaemonResponse::ok(
                    undone
                        .clone()
                        .unwrap_or_else(|| "Nothing to undo".to_string()),
                    undone.is_some(),
                    None,
                );
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Redo => {
                let redone = self.app.redo().map(str::to_string);
                let resp = DaemonResponse::ok(
                    redone
                        .clone()
                        .unwrap_or_else(|| "Nothing to redo".to_string()),
                    redone.is_some(),
                    None,
                );
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::SelectChannels { channels } => {
                self.app.selection.select(channels.iter().copied());
                let resp = DaemonResponse::ok(
                    format!("Selected {} channel(s)", self.app.selection.len()),
                    true,
                    Some(json!({ "selection": self.app.selection.as_slice() })),
                );
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::MoveDevice {
                id,
                position,
                orientation,
            } => {
                let resp = if let Some(dev) = self.app.show.patch.get_mut(id) {
                    dev.position = position;
                    if let Some(ori) = orientation {
                        dev.orientation = ori;
                    }
                    self.patch_version += 1;
                    DaemonResponse::ok(format!("Moved device {id}"), true, None)
                } else {
                    DaemonResponse::err(format!("Unknown device {id}"))
                };
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::SetFocusPoint { id, target } => {
                let resp = if let Some(dev) = self.app.show.patch.get_mut(id) {
                    dev.focus_point = Some(target);
                    self.patch_version += 1;
                    DaemonResponse::ok(format!("Focused device {id}"), true, None)
                } else {
                    DaemonResponse::err(format!("Unknown device {id}"))
                };
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::AddFocusPoint { name, position } => {
                let idx = self.app.show.focus_points.len() + 1;
                self.app.show.focus_points.push(olc_show::ShowFocusPoint {
                    uuid: format!("viz-fp-{idx}"),
                    name: name.clone(),
                    position,
                });
                self.patch_version += 1;
                let resp = DaemonResponse::ok(format!("Added focus point {name}"), true, None);
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::AddTruss {
                name,
                position,
                orientation,
            } => {
                let idx = self.app.show.trusses.len() + 1;
                self.app.show.trusses.push(olc_show::ShowTruss {
                    uuid: format!("viz-truss-{idx}"),
                    name: name.clone(),
                    layer: "Rigging".to_string(),
                    position,
                    orientation,
                });
                self.patch_version += 1;
                let resp = DaemonResponse::ok(format!("Added truss {name}"), true, None);
                (serde_json::to_value(resp).unwrap_or_default(), false)
            }
            DaemonRequest::Shutdown => {
                let resp = DaemonResponse::ok("Shutting down", true, None);
                (serde_json::to_value(resp).unwrap_or_default(), true)
            }
        }
    }
}

/// Bound daemon sockets ready to run the async event loop.
pub struct BoundDaemon {
    pub config: DaemonConfig,
    pub pub_endpoint: String,
    pub rep_endpoint: String,
    pub state: Arc<Mutex<DaemonState>>,
    pub_socket: PubSocket,
    rep_socket: RepSocket,
    osc_socket: Option<OscUdpEndpoint>,
    dmx_outputs: Vec<Box<dyn DmxOutput>>,
    universe_map: Option<UniverseMap>,
}

impl BoundDaemon {
    /// Bind ZeroMQ PUB/REP sockets (and optional OSC / DMX outputs) for `config`.
    pub async fn bind(config: DaemonConfig, app: CoreApp) -> Result<Self, DaemonError> {
        let mut pub_socket = PubSocket::new();
        let pub_bound = pub_socket.bind(&config.pub_endpoint).await?;
        let pub_endpoint = pub_bound.to_string();

        let mut rep_socket = RepSocket::new();
        let rep_bound = rep_socket.bind(&config.rep_endpoint).await?;
        let rep_endpoint = rep_bound.to_string();

        let osc_socket = match config.osc_bind {
            Some(addr) => Some(OscUdpEndpoint::bind(addr)?),
            None => None,
        };

        let mut enable_sacn = config.enable_sacn;
        let mut artnet_target = config.artnet_target;
        let mut enttec_targets: Vec<(u16, String, u8)> = Vec::new();

        let mut loaded_umap = None;
        if let Some(uni_path) = &config.universes_config {
            match olc_dmx::load_universe_map(uni_path) {
                Ok(umap) => {
                    for (&uid, ucfg) in umap.iter() {
                        if ucfg.protocols().contains(&olc_dmx::Protocol::Sacn) {
                            enable_sacn = true;
                        }
                        if ucfg.protocols().contains(&olc_dmx::Protocol::ArtNet)
                            && artnet_target.is_none()
                        {
                            artnet_target = "255.255.255.255:6454".parse().ok();
                        }
                        if ucfg.protocols().contains(&olc_dmx::Protocol::DmxUsbPro) {
                            let port = if ucfg.dmx_usb_pro.port.is_empty() {
                                "auto".to_string()
                            } else {
                                ucfg.dmx_usb_pro.port.clone()
                            };
                            let port_index = ucfg.dmx_usb_pro.port_index.clamp(1, 2);
                            enttec_targets.push((uid, port, port_index));
                        }
                    }
                    loaded_umap = Some(umap);
                }
                Err(err) => {
                    eprintln!("olcd: failed to load {}: {err}", uni_path.display());
                }
            }
        }
        if enttec_targets.is_empty()
            && let Some(port_cfg) = &config.enttec_port
        {
            enttec_targets.push((config.enttec_universe, port_cfg.clone(), 1));
        }

        let mut dmx_outputs: Vec<Box<dyn DmxOutput>> = Vec::new();
        let unspecified = "0.0.0.0:0"
            .parse()
            .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidInput, err))?;
        if enable_sacn {
            let mut sacn = UdpSacnOutput::bind(unspecified, "olcd", 100, 0, None)?;
            if let Some(umap) = &loaded_umap {
                sacn.apply_universe_map(umap);
            }
            dmx_outputs.push(Box::new(sacn));
        }
        if let Some(target) = artnet_target {
            let mut artnet = UdpArtNetOutput::bind(unspecified, target)?;
            if let Some(umap) = &loaded_umap {
                artnet.apply_universe_map(umap);
            }
            dmx_outputs.push(Box::new(artnet));
        }
        if !enttec_targets.is_empty() {
            let detected = discover_enttec_ports();
            let mut opened_writers: HashMap<String, SharedSerialWriter> = HashMap::new();
            for (uid, port_cfg, port_index) in enttec_targets {
                let query = if port_cfg.eq_ignore_ascii_case("auto") {
                    "Auto-detect"
                } else {
                    port_cfg.as_str()
                };
                if let Some(resolved) = resolve_port_name(query, &detected) {
                    if let Some(writer) = opened_writers.get(&resolved) {
                        dmx_outputs.push(Box::new(EnttecOutput::new(
                            uid,
                            port_index,
                            writer.clone(),
                        )));
                    } else {
                        let is_mk2 = detected
                            .iter()
                            .any(|p| p.port_name == resolved && p.is_mk2());
                        match open_enttec_serial(&resolved, is_mk2) {
                            Ok(writer) => {
                                opened_writers.insert(resolved, writer.clone());
                                dmx_outputs
                                    .push(Box::new(EnttecOutput::new(uid, port_index, writer)));
                            }
                            Err(err) => {
                                eprintln!("olcd: failed to open Enttec port {resolved}: {err}");
                            }
                        }
                    }
                } else {
                    eprintln!("olcd: no matching Enttec DMX USB Pro port found for '{port_cfg}'");
                }
            }
        }

        Ok(Self {
            config,
            pub_endpoint,
            rep_endpoint,
            state: Arc::new(Mutex::new(DaemonState::new(app))),
            pub_socket,
            rep_socket,
            osc_socket,
            dmx_outputs,
            universe_map: loaded_umap,
        })
    }

    /// Run the daemon loop until `shutdown_rx` becomes `true` or a `Shutdown` RPC arrives.
    pub async fn run(mut self, mut shutdown_rx: watch::Receiver<bool>) -> Result<(), DaemonError> {
        let dt = 1.0 / self.config.fps.max(1.0);
        let mut interval = tokio::time::interval(Duration::from_secs_f32(dt));

        loop {
            tokio::select! {
                _ = interval.tick() => {
                    let messages = {
                        let mut guard = self.state.lock();
                        if let Some(osc) = &self.osc_socket {
                            while let Ok(Some((pkt, _src))) = osc.try_recv() {
                                let DaemonState { app, osc_router, .. } = &mut *guard;
                                let _ = osc_router.dispatch_packet(&pkt, app);
                            }
                        }
                        guard.app.tick(dt);
                        guard.frame_counter += 1;
                        let frames = render_app_dmx_frames(&mut guard.app);
                        let mut active_universes: Vec<u16> = frames.keys().copied().collect();
                        active_universes.sort_unstable();

                        let mut encoded = Vec::with_capacity(frames.len());
                        for &u in &active_universes {
                            if let Some(buf) = frames.get(&u) {
                                let allowed = self
                                    .universe_map
                                    .as_ref()
                                    .and_then(|m| m.get(u))
                                    .map(|c| c.protocols());
                                for out in &mut self.dmx_outputs {
                                    let send_ok = match (allowed, out.protocol()) {
                                        (Some(protos), Some(p)) => protos.contains(&p),
                                        _ => true,
                                    };
                                    if send_ok {
                                        let _ = out.send_frame(u, buf);
                                    }
                                }
                                encoded.push(encode_pub_frame(
                                    u,
                                    buf,
                                    self.config.fps,
                                    guard.frame_counter,
                                    &active_universes,
                                    guard.patch_version,
                                ));
                            }
                        }
                        for out in &mut self.dmx_outputs {
                            let _ = out.flush_sync();
                        }
                        encoded
                    };

                    for msg in messages {
                        let _ = self.pub_socket.send(msg).await;
                    }
                }
                recv_res = self.rep_socket.recv() => {
                    let msg = recv_res?;
                    let raw = msg.get(0).map_or(&[][..], |b| b.as_ref());
                    let (reply_json, should_shutdown) = match parse_request(raw) {
                        Ok(req) => self.state.lock().handle_request(req),
                        Err(err) => (
                            serde_json::to_value(DaemonResponse::err(err)).unwrap_or_default(),
                            false,
                        ),
                    };
                    let reply_bytes = serde_json::to_vec(&reply_json).unwrap_or_default();
                    self.rep_socket.send(ZmqMessage::from(reply_bytes)).await?;
                    if should_shutdown {
                        break;
                    }
                }
                res = shutdown_rx.changed() => {
                    if res.is_err() || *shutdown_rx.borrow() {
                        break;
                    }
                }
            }
        }

        for out in &mut self.dmx_outputs {
            out.shutdown();
        }
        let _ = self.pub_socket.send(encode_shutdown_frame()).await;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use zeromq::ReqSocket;

    use super::*;

    #[tokio::test]
    async fn daemon_handles_exec_get_patch_status_and_shutdown_over_zmq() {
        let cfg = DaemonConfig {
            pub_endpoint: "tcp://127.0.0.1:0".into(),
            rep_endpoint: "tcp://127.0.0.1:0".into(),
            ..DaemonConfig::default()
        };
        let daemon = BoundDaemon::bind(cfg, CoreApp::default())
            .await
            .expect("bind daemon");
        let rep_ep = daemon.rep_endpoint.clone();
        let (_tx, rx) = watch::channel(false);

        let handle = tokio::spawn(async move { daemon.run(rx).await });

        let mut req = ReqSocket::new();
        req.connect(&rep_ep).await.expect("connect req");

        req.send(ZmqMessage::from(
            br#"{"cmd":"exec","line":"1 PATCH 1 / 1"}"#.to_vec(),
        ))
        .await
        .expect("send patch");
        let reply = req.recv().await.expect("recv patch");
        let patch_resp: DaemonResponse =
            serde_json::from_slice(reply.get(0).expect("frame").as_ref()).expect("json");
        assert!(patch_resp.ok);

        req.send(ZmqMessage::from(
            br#"{"cmd":"exec","line":"1 AT 50"}"#.to_vec(),
        ))
        .await
        .expect("send level");
        let _ = req.recv().await.expect("recv level");

        req.send(ZmqMessage::from(b"get_patch".to_vec()))
            .await
            .expect("send get_patch");
        let patch_raw = req.recv().await.expect("recv get_patch");
        let patch_json: serde_json::Value =
            serde_json::from_slice(patch_raw.get(0).expect("frame").as_ref()).expect("json");
        assert_eq!(patch_json["devices"][0]["id"], 1);
        assert_eq!(patch_json["version"], 2);

        req.send(ZmqMessage::from(br#"{"cmd":"status"}"#.to_vec()))
            .await
            .expect("send status");
        let status_raw = req.recv().await.expect("recv status");
        let status_resp: DaemonResponse =
            serde_json::from_slice(status_raw.get(0).expect("frame").as_ref()).expect("json");
        assert!(status_resp.ok);
        let data = status_resp.data.expect("status data");
        assert_eq!(data["channels"]["1"], 0.5);

        req.send(ZmqMessage::from(br#"{"cmd":"shutdown"}"#.to_vec()))
            .await
            .expect("send shutdown");
        let _ = req.recv().await.expect("recv shutdown");

        handle.await.expect("join").expect("daemon exit ok");
    }

    #[test]
    fn handles_bidirectional_viz_commands() {
        let mut state = DaemonState::new(CoreApp::default());
        let _ = state.handle_request(DaemonRequest::Exec {
            line: "1 PATCH 1 / 1".into(),
        });
        let base_ver = state.patch_version;

        let (sel_val, _) =
            state.handle_request(DaemonRequest::SelectChannels { channels: vec![1] });
        assert_eq!(sel_val["ok"], true);
        assert_eq!(state.app.selection.as_slice(), &[1]);

        let (mv_val, _) = state.handle_request(DaemonRequest::MoveDevice {
            id: 1,
            position: [2.0, -1.0, 5.0],
            orientation: Some([0.0, 15.0, 0.0]),
        });
        assert_eq!(mv_val["ok"], true);
        assert_eq!(
            state.app.show.patch.get(1).expect("dev 1").position,
            [2.0, -1.0, 5.0]
        );

        let (fp_val, _) = state.handle_request(DaemonRequest::SetFocusPoint {
            id: 1,
            target: [0.0, 0.0, 0.0],
        });
        assert_eq!(fp_val["ok"], true);
        assert_eq!(
            state.app.show.patch.get(1).expect("dev 1").focus_point,
            Some([0.0, 0.0, 0.0])
        );

        let _ = state.handle_request(DaemonRequest::AddFocusPoint {
            name: "Center".into(),
            position: [0.0, 0.0, 0.0],
        });
        assert_eq!(state.app.show.focus_points.len(), 1);

        let _ = state.handle_request(DaemonRequest::AddTruss {
            name: "LX1".into(),
            position: [0.0, -2.0, 6.0],
            orientation: [0.0, 0.0, 0.0],
        });
        assert_eq!(state.app.show.trusses.len(), 1);
        assert_eq!(state.patch_version, base_ver + 4);
    }

    #[tokio::test]
    async fn daemon_filters_by_universe_map_and_calls_flush_sync_and_shutdown() {
        use olc_dmx::{DmxFrame, Protocol, UniverseConfig};
        use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

        struct MockOutput {
            proto: Protocol,
            sent: Arc<Mutex<Vec<u16>>>,
            syncs: Arc<AtomicUsize>,
            shutdown: Arc<AtomicBool>,
        }
        impl DmxOutput for MockOutput {
            fn protocol(&self) -> Option<Protocol> {
                Some(self.proto)
            }
            fn send_frame(
                &mut self,
                universe: u16,
                _frame: &DmxFrame,
            ) -> Result<(), TransportError> {
                self.sent.lock().push(universe);
                Ok(())
            }
            fn flush_sync(&mut self) -> Result<(), TransportError> {
                self.syncs.fetch_add(1, Ordering::SeqCst);
                Ok(())
            }
            fn shutdown(&mut self) {
                self.shutdown.store(true, Ordering::SeqCst);
            }
        }

        let mut app = CoreApp::default();
        app.live.set_intensity(1, 0.5);
        app.live.set_intensity(2, 0.5);
        // Patch ch 1 on U1, ch 2 on U2
        let dim = olc_devices::builtin::dimmer_definition();
        let _ = app.show.patch.add_device(
            olc_devices::LightingDevice::from_definition(
                1,
                "D1",
                &dim,
                None,
                Some(olc_devices::DmxAddress::new(1, 1).unwrap()),
            )
            .unwrap(),
        );
        let _ = app.show.patch.add_device(
            olc_devices::LightingDevice::from_definition(
                2,
                "D2",
                &dim,
                None,
                Some(olc_devices::DmxAddress::new(2, 1).unwrap()),
            )
            .unwrap(),
        );

        let mut umap = UniverseMap::new();
        let mut u1 = UniverseConfig::new(1);
        u1.enable(Protocol::Sacn).unwrap();
        let mut u2 = UniverseConfig::new(2);
        u2.enable(Protocol::ArtNet).unwrap();
        umap.insert(u1);
        umap.insert(u2);

        let sacn_sent = Arc::new(Mutex::new(Vec::new()));
        let sacn_syncs = Arc::new(AtomicUsize::new(0));
        let sacn_down = Arc::new(AtomicBool::new(false));
        let art_sent = Arc::new(Mutex::new(Vec::new()));

        let cfg = DaemonConfig {
            pub_endpoint: "tcp://127.0.0.1:0".into(),
            rep_endpoint: "tcp://127.0.0.1:0".into(),
            fps: 44.0,
            ..Default::default()
        };
        let mut daemon = BoundDaemon::bind(cfg, app).await.expect("bind daemon");
        daemon.universe_map = Some(umap);
        daemon.dmx_outputs = vec![
            Box::new(MockOutput {
                proto: Protocol::Sacn,
                sent: Arc::clone(&sacn_sent),
                syncs: Arc::clone(&sacn_syncs),
                shutdown: Arc::clone(&sacn_down),
            }),
            Box::new(MockOutput {
                proto: Protocol::ArtNet,
                sent: Arc::clone(&art_sent),
                syncs: Arc::new(AtomicUsize::new(0)),
                shutdown: Arc::new(AtomicBool::new(false)),
            }),
        ];

        let (tx, rx) = watch::channel(false);
        let handle = tokio::spawn(async move { daemon.run(rx).await });
        tokio::time::sleep(Duration::from_millis(80)).await;
        let _ = tx.send(true);
        handle.await.expect("join").expect("run ok");

        assert!(sacn_sent.lock().iter().all(|&u| u == 1));
        assert!(!sacn_sent.lock().is_empty());
        assert!(art_sent.lock().iter().all(|&u| u == 2));
        assert!(!art_sent.lock().is_empty());
        assert!(sacn_syncs.load(Ordering::SeqCst) > 0);
        assert!(sacn_down.load(Ordering::SeqCst));
    }
}
