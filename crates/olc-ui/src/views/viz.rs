//! Integrated 3D `wgpu` and 2D vector stage visualizer & CAD tools, supporting both
//! local `CoreApp` editing/playback, `viz-export` PDF/SVG/CSV, and remote `--mode viz`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_devices::{ChannelType, FixtureType as DevFixtureType};
use olc_show::{ShowFocusPoint, ShowTruss};
use viz_core::{
    DmxAddress, DmxChannel, DmxFrame, Drapery, DraperyKind, Fixture, FixtureModelQuality,
    FixtureType, FocusPoint, LightingPipe, Orientation, Patch, PipeKind, SceneryMesh, Shutters,
    Stage, Vec3,
};
use viz_export::{
    ExportOptions, FocusNotesOptions, render_focus_notes_csv, render_focus_notes_table_pdf,
    render_plan_pdf, render_plan_svg,
};
use viz_render::camera::OrbitCamera;
use viz_render::dmx_eval::evaluate_fixtures;
use viz_render::{RenderScene, ShadowQuality, VolumetricQuality, paint_callback};
use viz_source::zmq::{self, ZmqConfig};
use viz_source::{DmxSource, SharedState};

use crate::config::{AppMode, LaunchConfig};
use crate::theme::DARK;

/// Active CAD interaction tool in the 2D Plan view.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PlanTool {
    #[default]
    SelectMove,
    FocusAim,
    Measure,
}

/// Transient state for 3D and 2D visualizer & CAD viewports.
pub struct VizViewState {
    pub camera: OrbitCamera,
    pub shadow_quality: ShadowQuality,
    pub volumetric_quality: VolumetricQuality,
    pub exposure: f32,
    pub bloom_intensity: f32,
    pub show_scenery: bool,
    pub show_pipes: bool,
    pub plan_center: [f32; 2],
    pub plan_zoom: f32,
    pub plan_tool: PlanTool,
    pub snap_grid: bool,
    pub snap_step: f32,
    pub show_oip: bool,
    pub dragging_channel: Option<u32>,
    pub measure_start: Option<[f32; 2]>,
    pub measure_end: Option<[f32; 2]>,
    pub export_status: Option<String>,
    export_save_rx: Option<std::sync::mpsc::Receiver<Option<String>>>,
    scenery_cache_key: (usize, usize),
    scenery_cache: Arc<Vec<SceneryMesh>>,
    started_at: Instant,
    remote_state: Option<SharedState>,
    remote_endpoint: Option<String>,
}

impl Default for VizViewState {
    fn default() -> Self {
        Self {
            camera: OrbitCamera::iso(),
            shadow_quality: ShadowQuality::Low,
            volumetric_quality: VolumetricQuality::Medium,
            exposure: 1.0,
            bloom_intensity: 0.25,
            show_scenery: true,
            show_pipes: true,
            plan_center: [0.0, 0.0],
            plan_zoom: 42.0,
            plan_tool: PlanTool::SelectMove,
            snap_grid: true,
            snap_step: 0.25,
            show_oip: true,
            dragging_channel: None,
            measure_start: None,
            measure_end: None,
            export_status: None,
            export_save_rx: None,
            scenery_cache_key: (usize::MAX, usize::MAX),
            scenery_cache: Arc::new(Vec::new()),
            started_at: Instant::now(),
            remote_state: None,
            remote_endpoint: None,
        }
    }
}

impl VizViewState {
    /// Ensure a read-only `viz-source` ZeroMQ client is spawned when running in `Visualizer` mode.
    pub fn ensure_remote_connected(&mut self, config: &LaunchConfig) {
        if config.mode != AppMode::Visualizer || self.remote_state.is_some() {
            return;
        }
        let endpoint = config
            .connect_endpoint
            .clone()
            .unwrap_or_else(|| zmq::DEFAULT_ENDPOINT.to_string());
        let shared = SharedState::default();
        let _handle = zmq::spawn(shared.clone(), ZmqConfig::new(endpoint.clone()));
        self.remote_state = Some(shared);
        self.remote_endpoint = Some(endpoint);
    }

    fn remote_status_label(&self) -> Option<(String, Color32)> {
        let state = self.remote_state.as_ref()?;
        let status = state.status();
        let ep = self.remote_endpoint.as_deref().unwrap_or("remote");
        if status.connected {
            Some((
                format!(
                    "CONNECTED {ep} ({:.1} Hz, {} frames)",
                    status.hz, status.frames
                ),
                DARK.success,
            ))
        } else {
            Some((format!("WAITING {ep}"), DARK.warning))
        }
    }

    fn cached_scenery(&mut self, core: &CoreApp) -> Arc<Vec<SceneryMesh>> {
        let key = (core.show.scenery.len(), core.show.draperies.len());
        if self.scenery_cache_key != key {
            self.scenery_cache = Arc::new(build_viz_scenery(core));
            self.scenery_cache_key = key;
        }
        Arc::clone(&self.scenery_cache)
    }
}

/// Convert `core.show.scenery` and `core.show.draperies` into `viz_core::SceneryMesh` geometry.
pub fn build_viz_scenery(core: &CoreApp) -> Vec<SceneryMesh> {
    let mut out = Vec::with_capacity(core.show.scenery.len() + core.show.draperies.len());
    for mesh in &core.show.scenery {
        out.push(SceneryMesh {
            name: mesh.name.clone(),
            layer: mesh.layer.clone(),
            color: mesh.color,
            material: None,
            vertices: mesh.vertices.clone(),
            normals: mesh.normals.clone(),
            indices: mesh.indices.clone(),
        });
    }
    for drap in &core.show.draperies {
        let hw = (drap.size[0] * 0.5).max(0.05);
        let hh = (drap.size[2] * 0.5).max(0.1);
        let [cx, cy, cz] = drap.position;
        out.push(SceneryMesh {
            name: drap.name.clone(),
            layer: drap.layer.clone(),
            color: drap.color,
            material: None,
            vertices: vec![
                [cx - hw, cy, cz - hh],
                [cx + hw, cy, cz - hh],
                [cx + hw, cy, cz + hh],
                [cx - hw, cy, cz + hh],
            ],
            normals: vec![[0.0, -1.0, 0.0]; 4],
            indices: vec![0, 1, 2, 0, 2, 3],
        });
    }
    out
}

/// Convert [`CoreApp`]'s patch, stage, optics, trusses, focus points, and levels into `viz_core::Patch` + DMX frames.
pub fn build_viz_patch_and_frames(core: &CoreApp) -> (Patch, HashMap<u16, DmxFrame>) {
    let output = core.arbitrate();
    let stage = Stage {
        width: core.show.stage.width,
        depth: core.show.stage.depth,
        ..Stage::default()
    };

    let pipes: Vec<LightingPipe> = core
        .show
        .trusses
        .iter()
        .map(|t| LightingPipe {
            uid: t.uuid.clone(),
            name: t.name.clone(),
            x_min: t.position[0] - 3.0,
            x_max: t.position[0] + 3.0,
            y: t.position[1],
            z: t.position[2],
            y2: None,
            z2: None,
            diameter: 0.05,
            layer: t.layer.clone(),
            kind: PipeKind::TrussBox,
            truss_width: 0.3,
            truss_height: 0.3,
            bay_length: 0.5,
            arc_radius: 4.0,
            arc_start_deg: 0.0,
            arc_sweep_deg: 180.0,
            rung_count: 6,
            ladder_height: 2.0,
            color: "#808898".to_string(),
        })
        .collect();

    let draperies: Vec<Drapery> = core
        .show
        .draperies
        .iter()
        .enumerate()
        .map(|(idx, d)| {
            let hw = (d.size[0] * 0.5).max(0.25);
            let dr_kind = match d.kind.to_ascii_lowercase().as_str() {
                "leg" => DraperyKind::Leg,
                "border" => DraperyKind::Border,
                "cyc" => DraperyKind::Cyc,
                "scrim" => DraperyKind::Scrim,
                _ => DraperyKind::Curtain,
            };
            Drapery {
                uid: format!("drap_{idx}"),
                name: d.name.clone(),
                kind: dr_kind,
                x1: d.position[0] - hw,
                y1: d.position[1],
                x2: d.position[0] + hw,
                y2: d.position[1],
                z_top: d.position[2] + d.size[2] * 0.5,
                height: d.size[2].max(1.0),
                pleated: true,
                pleat_depth: 0.15,
                opening: 0.0,
                color: format!(
                    "#{:02x}{:02x}{:02x}",
                    (d.color[0].clamp(0.0, 1.0) * 255.0) as u8,
                    (d.color[1].clamp(0.0, 1.0) * 255.0) as u8,
                    (d.color[2].clamp(0.0, 1.0) * 255.0) as u8
                ),
                layer: d.layer.clone(),
                opacity: 1.0,
            }
        })
        .collect();

    let focus_points: Vec<FocusPoint> = core
        .show
        .focus_points
        .iter()
        .map(|fp| FocusPoint {
            uid: fp.uuid.clone(),
            name: fp.name.clone(),
            x: fp.position[0],
            y: fp.position[1],
            z: fp.position[2],
            radius: 0.35,
            color: "#f0a030".to_string(),
            layer: String::new(),
        })
        .collect();

    let mut patch = Patch {
        stage,
        pipes,
        draperies,
        focus_points,
        ..Default::default()
    };

    let mut frames: HashMap<u16, DmxFrame> = HashMap::new();

    for (&id, dev) in core.show.patch.iter() {
        let intensity = output.channels.get(&id).copied().unwrap_or(0.0);
        let attrs = output.attributes.get(&id);
        let primary = dev.parts.first();

        let mut viz_channels = Vec::with_capacity(dev.channels.len());
        for ch in &dev.channels {
            let mut sim = ch.clone();
            if ch.channel_type == ChannelType::Intensity {
                sim.set_normalized(intensity);
            } else if let Some(attr_map) = attrs {
                let key = match ch.channel_type {
                    ChannelType::Pan => "pan".to_string(),
                    ChannelType::Tilt => "tilt".to_string(),
                    ChannelType::Zoom => "zoom".to_string(),
                    ChannelType::Focus => "focus".to_string(),
                    ChannelType::Iris => "iris".to_string(),
                    ChannelType::Strobe => "strobe".to_string(),
                    _ => ch.label.to_ascii_lowercase(),
                };
                if let Some(&val) = attr_map.get(&key) {
                    sim.set_normalized(val);
                }
            }

            if let Some(part) = primary {
                let bytes = if ch.channel_type == ChannelType::Intensity {
                    let curved = core.show.curves.evaluate(part.curve_id, sim.normalized());
                    let mut scaled = sim.clone();
                    scaled.set_normalized(curved * part.proportion.clamp(0.0, 1.0));
                    scaled.to_dmx_bytes()
                } else {
                    sim.to_dmx_bytes()
                };

                for (byte_idx, byte_val) in bytes.into_iter().enumerate() {
                    if let Ok(addr) = part.address.offset(ch.offset + byte_idx as u16) {
                        let buf = frames.entry(addr.universe).or_insert([0u8; 512]);
                        let slot = addr.zero_based_slot();
                        if byte_val > buf[slot] {
                            buf[slot] = byte_val;
                        }
                    }
                }

                if let Ok(addr) = part.address.offset(ch.offset) {
                    viz_channels.push(DmxChannel {
                        channel_type: map_channel_type(ch.channel_type, &ch.label),
                        label: ch.label.clone(),
                        universe: addr.universe,
                        address: addr.address,
                        fine: false,
                        ultra_fine: false,
                        default_value: None,
                        physical_min: None,
                        physical_max: None,
                        ranges: Vec::new(),
                    });
                }
            }
        }

        patch.fixtures.push(Fixture {
            id: format!("ch_{id}"),
            channel: Some(id),
            unit: Some(id),
            name: dev.name.clone(),
            model: dev.model.clone(),
            fixture_type: map_fixture_type(dev.fixture_type),
            gdtf: None,
            mode: Some(dev.mode_name.clone()),
            address: primary.map(|p| DmxAddress {
                universe: p.address.universe,
                channel: p.address.address,
            }),
            footprint: Some(dev.footprint()),
            position: Vec3::new(dev.position[0], dev.position[1], dev.position[2]),
            focus_point: {
                let fp = dev.focus_point.unwrap_or([0.0, 0.0, 0.0]);
                Vec3::new(fp[0], fp[1], fp[2])
            },
            focus_point_uid: String::new(),
            orientation: Orientation {
                yaw: dev.orientation[0],
                pitch: dev.orientation[1],
                roll: dev.orientation[2],
            },
            beam_angle: dev.beam_angle.clamp(1.0, 120.0),
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: dev.beam_ratio.clamp(0.05, 1.0),
            beam_rotation: dev.beam_rotation,
            shutters: Shutters::default(),
            static_gobo: dev.static_gobo.clone(),
            static_gobo_rotation: 0.0,
            static_iris: 100.0,
            beam_softness: 0.0,
            accessories: Vec::new(),
            gel: dev.gel.clone(),
            gel_color: String::new(),
            channels: viz_channels,
            virtual_patch: false,
            placed: true,
            layer: String::new(),
            notes: String::new(),
        });
    }

    (patch, frames)
}

fn map_fixture_type(ft: DevFixtureType) -> FixtureType {
    match ft {
        DevFixtureType::Dimmer => FixtureType::Dimmer,
        DevFixtureType::MovingHead => FixtureType::MovingHead,
        DevFixtureType::LedPar => FixtureType::LedPar,
        DevFixtureType::Strobe => FixtureType::Strobe,
        DevFixtureType::Laser => FixtureType::Laser,
        DevFixtureType::Generic => FixtureType::Generic,
    }
}

fn map_channel_type(ct: ChannelType, label: &str) -> String {
    match ct {
        ChannelType::Intensity => "intensity".into(),
        ChannelType::Red => "red".into(),
        ChannelType::Green => "green".into(),
        ChannelType::Blue => "blue".into(),
        ChannelType::White => "white".into(),
        ChannelType::Amber => "amber".into(),
        ChannelType::Cyan => "cyan".into(),
        ChannelType::Magenta => "magenta".into(),
        ChannelType::Yellow => "yellow".into(),
        ChannelType::Pan => "pan".into(),
        ChannelType::Tilt => "tilt".into(),
        ChannelType::Zoom => "zoom".into(),
        ChannelType::Focus => "focus".into(),
        ChannelType::Iris => "iris".into(),
        ChannelType::Strobe => "strobe".into(),
        _ => label.to_ascii_lowercase(),
    }
}

/// Render the real-time 3D `wgpu` visualizer panel.
pub fn show_viz_3d(
    ui: &mut egui::Ui,
    core: &CoreApp,
    state: &mut VizViewState,
    config: &LaunchConfig,
) {
    state.ensure_remote_connected(config);

    ui.horizontal_wrapped(|ui| {
        if ui.button("Iso").clicked() {
            state.camera = OrbitCamera::iso();
        }
        if ui.button("Front").clicked() {
            state.camera = OrbitCamera::front();
        }
        if ui.button("Top").clicked() {
            state.camera = OrbitCamera::top();
        }
        if ui.button("Side").clicked() {
            state.camera = OrbitCamera::side();
        }
        ui.separator();
        egui::ComboBox::from_id_salt("viz_shadow_quality")
            .selected_text(format!("Shadows: {}", state.shadow_quality.label()))
            .show_ui(ui, |ui| {
                for q in [ShadowQuality::Off, ShadowQuality::Low, ShadowQuality::High] {
                    ui.selectable_value(&mut state.shadow_quality, q, q.label());
                }
            });
        egui::ComboBox::from_id_salt("viz_vol_quality")
            .selected_text(format!("Beams: {}", state.volumetric_quality.label()))
            .show_ui(ui, |ui| {
                for q in [
                    VolumetricQuality::Off,
                    VolumetricQuality::Simple,
                    VolumetricQuality::Medium,
                    VolumetricQuality::High,
                ] {
                    ui.selectable_value(&mut state.volumetric_quality, q, q.label());
                }
            });
        ui.label("Exp:");
        ui.add(
            egui::DragValue::new(&mut state.exposure)
                .range(0.1..=4.0)
                .speed(0.05),
        );
        ui.label("Bloom:");
        ui.add(
            egui::DragValue::new(&mut state.bloom_intensity)
                .range(0.0..=1.5)
                .speed(0.02),
        );
        ui.checkbox(&mut state.show_scenery, "Scenery");
        ui.checkbox(&mut state.show_pipes, "Pipes");

        if let Some((msg, color)) = state.remote_status_label() {
            ui.separator();
            ui.label(RichText::new(msg).monospace().small().color(color));
        }
    });

    ui.separator();

    let avail = ui.available_size();
    let size = Vec2::new(avail.x.max(200.0), avail.y.max(200.0));
    let (rect, resp) = ui.allocate_exact_size(size, Sense::click_and_drag());

    if resp.dragged() {
        let delta = resp.drag_delta();
        let shift = ui.input(|i| i.modifiers.shift);
        if shift || resp.dragged_by(egui::PointerButton::Middle) {
            state.camera.pan([delta.x, delta.y]);
        } else {
            state.camera.orbit([delta.x, delta.y]);
        }
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.0 {
            state.camera.zoom(scroll);
        }
    }

    let time_sec = state.started_at.elapsed().as_secs_f32();
    let (patch, local_frames, scenery, fixture_models) = if let Some(remote) = &state.remote_state {
        let p = remote.patch();
        let resolved = evaluate_fixtures(&p, time_sec, |u| remote.universe(u));
        (p, resolved, remote.scenery(), remote.fixture_models())
    } else {
        let (p, frames) = build_viz_patch_and_frames(core);
        let resolved = evaluate_fixtures(&p, time_sec, |u| frames.get(&u).copied());
        let scenery = state.cached_scenery(core);
        (Arc::new(p), resolved, scenery, Arc::new(HashMap::new()))
    };

    let pipes = if state.show_pipes {
        Arc::new(patch.pipes.clone())
    } else {
        Arc::new(Vec::new())
    };
    let aspect = (rect.width() / rect.height().max(1.0)).max(0.1);
    let scene = RenderScene {
        camera: state.camera.clone(),
        stage: patch.stage.clone(),
        fixtures: Arc::new(local_frames),
        selected_channel: core.selection.as_slice().first().copied(),
        aspect,
        gobo_images: Arc::new(HashMap::new()),
        scenery,
        show_scenery: state.show_scenery,
        fixture_models,
        model_quality: FixtureModelQuality::default(),
        pipes,
        shadow_quality: state.shadow_quality,
        volumetric_quality: state.volumetric_quality,
        exposure: state.exposure,
        bloom_intensity: state.bloom_intensity,
        planar_lines: Vec::new(),
        planar_quads: Vec::new(),
    };

    ui.painter().add(paint_callback(rect, scene));
}

fn spawn_viz_export_dialog(
    state: &mut VizViewState,
    ctx: &egui::Context,
    filter_name: &'static str,
    ext: &'static str,
    default_name: &'static str,
    bytes: Vec<u8>,
) {
    if state.export_save_rx.is_some() {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    state.export_save_rx = Some(rx);
    let repaint_ctx = ctx.clone();
    std::thread::spawn(move || {
        let status = rfd::FileDialog::new()
            .add_filter(filter_name, &[ext])
            .set_file_name(default_name)
            .save_file()
            .map(|mut p| {
                if p.extension().is_none() {
                    p.set_extension(ext);
                }
                write_export_bytes(&p, &bytes)
            });
        let _ = tx.send(status);
        repaint_ctx.request_repaint();
    });
}

/// Render the interactive 2D stage plot, CAD tools, OIP inspector, and `viz-export` actions.
pub fn show_viz_2d(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut VizViewState,
    config: &LaunchConfig,
) {
    state.ensure_remote_connected(config);
    if let Some(rx) = state.export_save_rx.take() {
        match rx.try_recv() {
            Ok(Some(status)) => {
                state.export_status = Some(status);
            }
            Ok(None) | Err(std::sync::mpsc::TryRecvError::Disconnected) => {}
            Err(std::sync::mpsc::TryRecvError::Empty) => {
                state.export_save_rx = Some(rx);
                ui.ctx()
                    .request_repaint_after(std::time::Duration::from_millis(100));
            }
        }
    }

    let (patch, _) = build_viz_patch_and_frames(core);
    let scenery_vec = state.cached_scenery(core);

    ui.horizontal_wrapped(|ui| {
        if ui.button("Reset View").clicked() {
            state.plan_center = [0.0, 0.0];
            state.plan_zoom = 42.0;
        }
        if config.mode == AppMode::Console {
            ui.separator();
            ui.selectable_value(&mut state.plan_tool, PlanTool::SelectMove, "Select / Move");
            ui.selectable_value(&mut state.plan_tool, PlanTool::FocusAim, "Focus / Aim");
            ui.selectable_value(&mut state.plan_tool, PlanTool::Measure, "Measure");
            ui.checkbox(&mut state.snap_grid, "Snap 0.25m");
            ui.separator();
            if ui.button("+ Truss").clicked() {
                let idx = core.show.trusses.len() + 1;
                core.show.trusses.push(ShowTruss {
                    uuid: format!("truss_{idx}"),
                    name: format!("Truss {idx}"),
                    layer: String::new(),
                    position: [0.0, (idx as f32 - 1.0) * 2.0 - 2.0, 6.0],
                    orientation: [0.0, 0.0, 0.0],
                });
            }
            if ui.button("+ Focus Pt").clicked() {
                let idx = core.show.focus_points.len() + 1;
                core.show.focus_points.push(ShowFocusPoint {
                    uuid: format!("fp_{idx}"),
                    name: format!("FP {idx}"),
                    position: [0.0, 0.0, 0.0],
                });
            }
            ui.checkbox(&mut state.show_oip, "OIP");
        }

        ui.separator();
        ui.menu_button("Export ▾", |ui| {
            if ui.button("Light Plot PDF (A3)...").clicked() {
                let mut opts = ExportOptions::default();
                opts.title_block.title.clone_from(&core.show.name);
                let bytes = render_plan_pdf(&patch, &scenery_vec, &opts);
                spawn_viz_export_dialog(state, ui.ctx(), "PDF", "pdf", "light_plot.pdf", bytes);
                ui.close();
            }
            if ui.button("Light Plot SVG...").clicked() {
                let mut opts = ExportOptions::default();
                opts.title_block.title.clone_from(&core.show.name);
                let svg = render_plan_svg(&patch, &scenery_vec, &opts);
                spawn_viz_export_dialog(
                    state,
                    ui.ctx(),
                    "SVG",
                    "svg",
                    "light_plot.svg",
                    svg.into_bytes(),
                );
                ui.close();
            }
            if ui.button("Focus Notes PDF...").clicked() {
                let opts = FocusNotesOptions {
                    title: format!("{} — Focus Notes", core.show.name),
                    ..Default::default()
                };
                let bytes = render_focus_notes_table_pdf(&patch, &opts);
                spawn_viz_export_dialog(state, ui.ctx(), "PDF", "pdf", "focus_notes.pdf", bytes);
                ui.close();
            }
            if ui.button("Focus Notes CSV...").clicked() {
                let opts = FocusNotesOptions::default();
                let csv = render_focus_notes_csv(&patch, &opts);
                spawn_viz_export_dialog(
                    state,
                    ui.ctx(),
                    "CSV",
                    "csv",
                    "focus_notes.csv",
                    csv.into_bytes(),
                );
                ui.close();
            }
        });

        ui.label(
            RichText::new(format!("Scale: {:.0} px/m", state.plan_zoom))
                .monospace()
                .small()
                .color(DARK.text_secondary),
        );
        if let Some(st) = &state.export_status {
            ui.separator();
            ui.label(RichText::new(st).small().color(DARK.accent));
        }
        if let Some((msg, color)) = state.remote_status_label() {
            ui.separator();
            ui.label(RichText::new(msg).monospace().small().color(color));
        }
    });

    ui.separator();

    let oip_width = if config.mode == AppMode::Console && state.show_oip {
        236.0
    } else {
        0.0
    };
    let avail = ui.available_size();
    let canvas_w = (avail.x - oip_width - if oip_width > 0.0 { 8.0 } else { 0.0 }).max(200.0);
    let canvas_h = avail.y.max(200.0);

    ui.horizontal_top(|ui| {
        let (rect, resp) =
            ui.allocate_exact_size(Vec2::new(canvas_w, canvas_h), Sense::click_and_drag());

        let world_to_screen = |wx: f32, wy: f32, center: [f32; 2], zoom: f32| -> egui::Pos2 {
            egui::pos2(
                rect.center().x + (wx - center[0]) * zoom,
                rect.center().y - (wy - center[1]) * zoom,
            )
        };
        let screen_to_world = |sp: egui::Pos2, center: [f32; 2], zoom: f32| -> [f32; 2] {
            [
                center[0] + (sp.x - rect.center().x) / zoom,
                center[1] - (sp.y - rect.center().y) / zoom,
            ]
        };

        if resp.hovered() {
            let scroll = ui.input(|i| i.smooth_scroll_delta.y);
            if scroll.abs() > 0.0 {
                state.plan_zoom = (state.plan_zoom * (1.0 + scroll * 0.002)).clamp(10.0, 220.0);
            }
        }

        // Handle CAD tool mouse interactions in Console mode
        if config.mode == AppMode::Console {
            let pointer_pos = resp.interact_pointer_pos();
            match state.plan_tool {
                PlanTool::SelectMove => {
                    if resp.drag_started()
                        && let Some(sp) = pointer_pos
                    {
                        state.dragging_channel = patch.fixtures.iter().find_map(|f| {
                            let fp = world_to_screen(
                                f.position.x,
                                f.position.y,
                                state.plan_center,
                                state.plan_zoom,
                            );
                            (fp.distance(sp) < 16.0).then_some(f.channel).flatten()
                        });
                        if let Some(ch) = state.dragging_channel {
                            core.selection.select([ch]);
                        }
                    }
                    if resp.dragged() {
                        if let (Some(ch), Some(sp)) = (state.dragging_channel, pointer_pos) {
                            let mut w = screen_to_world(sp, state.plan_center, state.plan_zoom);
                            if state.snap_grid {
                                let step = state.snap_step.max(0.05);
                                w[0] = (w[0] / step).round() * step;
                                w[1] = (w[1] / step).round() * step;
                            }
                            if let Some(dev) = core.show.patch.get_mut(ch) {
                                dev.position[0] = w[0];
                                dev.position[1] = w[1];
                            }
                        } else {
                            let d = resp.drag_delta();
                            state.plan_center[0] -= d.x / state.plan_zoom;
                            state.plan_center[1] += d.y / state.plan_zoom;
                        }
                    }
                    if resp.drag_stopped() {
                        state.dragging_channel = None;
                    }
                }
                PlanTool::FocusAim => {
                    if (resp.clicked() || resp.dragged())
                        && let Some(sp) = pointer_pos
                    {
                        let mut w = screen_to_world(sp, state.plan_center, state.plan_zoom);
                        if state.snap_grid {
                            let step = state.snap_step.max(0.05);
                            w[0] = (w[0] / step).round() * step;
                            w[1] = (w[1] / step).round() * step;
                        }
                        let sel: Vec<u32> = core.selection.as_slice().to_vec();
                        for ch in sel {
                            if let Some(dev) = core.show.patch.get_mut(ch) {
                                dev.focus_point = Some([w[0], w[1], 0.0]);
                            }
                        }
                    }
                }
                PlanTool::Measure => {
                    if resp.drag_started()
                        && let Some(sp) = pointer_pos
                    {
                        let w = screen_to_world(sp, state.plan_center, state.plan_zoom);
                        state.measure_start = Some(w);
                        state.measure_end = Some(w);
                    }
                    if resp.dragged()
                        && let Some(sp) = pointer_pos
                    {
                        state.measure_end =
                            Some(screen_to_world(sp, state.plan_center, state.plan_zoom));
                    }
                }
            }
        } else if resp.dragged() {
            let d = resp.drag_delta();
            state.plan_center[0] -= d.x / state.plan_zoom;
            state.plan_center[1] += d.y / state.plan_zoom;
        }

        let time_sec = state.started_at.elapsed().as_secs_f32();
        let (patch_cur, resolved) = if let Some(remote) = &state.remote_state {
            let p = remote.patch();
            let res = evaluate_fixtures(&p, time_sec, |u| remote.universe(u));
            (p, res)
        } else {
            let (p, frames) = build_viz_patch_and_frames(core);
            let res = evaluate_fixtures(&p, time_sec, |u| frames.get(&u).copied());
            (Arc::new(p), res)
        };

        let painter = ui.painter_at(rect);
        painter.rect_filled(rect, CornerRadius::same(4), DARK.bg_input);

        // Metric grid (1m spacing)
        let half_w = (rect.width() * 0.5 / state.plan_zoom).ceil() as i32 + 1;
        let half_h = (rect.height() * 0.5 / state.plan_zoom).ceil() as i32 + 1;
        let cx = state.plan_center[0].round() as i32;
        let cy = state.plan_center[1].round() as i32;
        for gx in (cx - half_w)..=(cx + half_w) {
            let sx = world_to_screen(gx as f32, 0.0, state.plan_center, state.plan_zoom).x;
            painter.line_segment(
                [egui::pos2(sx, rect.top()), egui::pos2(sx, rect.bottom())],
                Stroke::new(1.0, DARK.border_subtle),
            );
        }
        for gy in (cy - half_h)..=(cy + half_h) {
            let sy = world_to_screen(0.0, gy as f32, state.plan_center, state.plan_zoom).y;
            painter.line_segment(
                [egui::pos2(rect.left(), sy), egui::pos2(rect.right(), sy)],
                Stroke::new(1.0, DARK.border_subtle),
            );
        }

        // Stage perimeter
        let st = &patch_cur.stage;
        let st_tl = world_to_screen(
            -st.width * 0.5,
            st.depth * 0.5,
            state.plan_center,
            state.plan_zoom,
        );
        let st_br = world_to_screen(
            st.width * 0.5,
            -st.depth * 0.5,
            state.plan_center,
            state.plan_zoom,
        );
        painter.rect_stroke(
            Rect::from_min_max(st_tl, st_br),
            CornerRadius::ZERO,
            Stroke::new(1.5, DARK.border_hover),
            egui::StrokeKind::Inside,
        );

        // Trusses / Pipes
        for pipe in &patch_cur.pipes {
            let p1 = world_to_screen(pipe.x_min, pipe.y, state.plan_center, state.plan_zoom);
            let p2 = world_to_screen(
                pipe.x_max,
                pipe.y2.unwrap_or(pipe.y),
                state.plan_center,
                state.plan_zoom,
            );
            painter.line_segment([p1, p2], Stroke::new(3.0, Color32::from_rgb(110, 120, 138)));
        }

        // Draperies
        for drap in &patch_cur.draperies {
            let p1 = world_to_screen(drap.x1, drap.y1, state.plan_center, state.plan_zoom);
            let p2 = world_to_screen(drap.x2, drap.y2, state.plan_center, state.plan_zoom);
            painter.line_segment([p1, p2], Stroke::new(2.0, Color32::from_rgb(80, 82, 92)));
        }

        // Focus points
        for fp in &patch_cur.focus_points {
            let p = world_to_screen(fp.x, fp.y, state.plan_center, state.plan_zoom);
            painter.line_segment(
                [egui::pos2(p.x - 6.0, p.y), egui::pos2(p.x + 6.0, p.y)],
                Stroke::new(1.5, DARK.warning),
            );
            painter.line_segment(
                [egui::pos2(p.x, p.y - 6.0), egui::pos2(p.x, p.y + 6.0)],
                Stroke::new(1.5, DARK.warning),
            );
            painter.text(
                egui::pos2(p.x + 8.0, p.y - 4.0),
                egui::Align2::LEFT_BOTTOM,
                &fp.name,
                egui::FontId::monospace(10.0),
                DARK.warning,
            );
        }

        // Fixtures with live luminous halo + focus aim line
        let clicked_pos = if resp.clicked()
            && config.mode == AppMode::Console
            && state.plan_tool == PlanTool::SelectMove
        {
            resp.interact_pointer_pos()
        } else {
            None
        };

        for (fix, res) in patch_cur.fixtures.iter().zip(resolved.iter()) {
            let sp = world_to_screen(
                fix.position.x,
                fix.position.y,
                state.plan_center,
                state.plan_zoom,
            );
            let is_selected = fix.channel.is_some_and(|ch| core.selection.contains(ch));

            if let Some(cp) = clicked_pos
                && cp.distance(sp) < 16.0
                && let Some(ch) = fix.channel
            {
                core.selection.select([ch]);
            }

            if is_selected && (fix.focus_point.x.abs() > 1e-3 || fix.focus_point.y.abs() > 1e-3) {
                let fp_sp = world_to_screen(
                    fix.focus_point.x,
                    fix.focus_point.y,
                    state.plan_center,
                    state.plan_zoom,
                );
                painter.line_segment([sp, fp_sp], Stroke::new(1.2, DARK.accent));
            }

            if res.intensity > 0.01 {
                let r = (res.color[0].clamp(0.0, 1.0) * 255.0) as u8;
                let g = (res.color[1].clamp(0.0, 1.0) * 255.0) as u8;
                let b = (res.color[2].clamp(0.0, 1.0) * 255.0) as u8;
                let alpha = (res.intensity.clamp(0.0, 1.0) * 110.0) as u8;
                painter.circle_filled(
                    sp,
                    (14.0 + res.intensity * 18.0).min(36.0),
                    Color32::from_rgba_unmultiplied(r, g, b, alpha),
                );
            }

            painter.circle_filled(sp, 7.0, DARK.bg_card);
            painter.circle_stroke(
                sp,
                7.0,
                Stroke::new(
                    if is_selected { 2.2 } else { 1.2 },
                    if is_selected {
                        DARK.selected
                    } else {
                        DARK.text_primary
                    },
                ),
            );
            if let Some(ch) = fix.channel {
                let lbl = if fix.gel.is_empty() {
                    format!("{ch}")
                } else {
                    format!("{ch} ({})", fix.gel)
                };
                painter.text(
                    egui::pos2(sp.x, sp.y + 13.0),
                    egui::Align2::CENTER_TOP,
                    lbl,
                    egui::FontId::monospace(10.5),
                    if is_selected {
                        DARK.selected
                    } else {
                        DARK.text_secondary
                    },
                );
            }
        }

        // Ruler measurement overlay
        if let (Some(a), Some(b)) = (state.measure_start, state.measure_end) {
            let sa = world_to_screen(a[0], a[1], state.plan_center, state.plan_zoom);
            let sb = world_to_screen(b[0], b[1], state.plan_center, state.plan_zoom);
            painter.line_segment([sa, sb], Stroke::new(1.8, DARK.warning));
            let dist = ((b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2)).sqrt();
            let mid = egui::pos2((sa.x + sb.x) * 0.5, (sa.y + sb.y) * 0.5 - 8.0);
            painter.text(
                mid,
                egui::Align2::CENTER_BOTTOM,
                format!("{dist:.2} m"),
                egui::FontId::monospace(11.0),
                DARK.warning,
            );
        }

        // Right-side OIP (Object Info Palette)
        if oip_width > 0.0 {
            egui::Frame::new()
                .fill(DARK.bg_panel)
                .stroke(Stroke::new(1.0, DARK.border_subtle))
                .corner_radius(4)
                .inner_margin(egui::Margin::same(8))
                .show(ui, |ui| {
                    ui.set_width(oip_width - 18.0);
                    ui.set_min_height(canvas_h - 18.0);
                    render_oip_panel(ui, core);
                });
        }
    });
}

fn render_oip_panel(ui: &mut egui::Ui, core: &mut CoreApp) {
    ui.label(
        RichText::new("Object Info (OIP)")
            .strong()
            .color(DARK.accent),
    );
    ui.separator();
    let Some(&ch) = core.selection.as_slice().first() else {
        ui.label(
            RichText::new("Select a fixture on the 2D plan to inspect & edit.")
                .small()
                .color(DARK.text_secondary),
        );
        return;
    };
    let Some(dev) = core.show.patch.get_mut(ch) else {
        ui.label(
            RichText::new(format!("Channel {ch} is not patched."))
                .small()
                .color(DARK.text_secondary),
        );
        return;
    };

    ui.label(RichText::new(format!("Channel {ch} · {}", dev.model)).strong());
    ui.add_space(4.0);
    ui.label(RichText::new("Name:").small().color(DARK.text_secondary));
    ui.text_edit_singleline(&mut dev.name);

    ui.add_space(4.0);
    ui.label(
        RichText::new("Position (m):")
            .small()
            .color(DARK.text_secondary),
    );
    ui.horizontal(|ui| {
        ui.label("X");
        ui.add(egui::DragValue::new(&mut dev.position[0]).speed(0.05));
        ui.label("Y");
        ui.add(egui::DragValue::new(&mut dev.position[1]).speed(0.05));
        ui.label("Z");
        ui.add(egui::DragValue::new(&mut dev.position[2]).speed(0.05));
    });

    ui.add_space(4.0);
    ui.label(
        RichText::new("Orientation (°):")
            .small()
            .color(DARK.text_secondary),
    );
    ui.horizontal(|ui| {
        ui.label("Y");
        ui.add(egui::DragValue::new(&mut dev.orientation[0]).speed(1.0));
        ui.label("P");
        ui.add(egui::DragValue::new(&mut dev.orientation[1]).speed(1.0));
        ui.label("R");
        ui.add(egui::DragValue::new(&mut dev.orientation[2]).speed(1.0));
    });

    ui.add_space(4.0);
    ui.label(
        RichText::new("Focus Point (m):")
            .small()
            .color(DARK.text_secondary),
    );
    let mut fp = dev.focus_point.unwrap_or([0.0, 0.0, 0.0]);
    let mut fp_changed = false;
    ui.horizontal(|ui| {
        ui.label("X");
        fp_changed |= ui
            .add(egui::DragValue::new(&mut fp[0]).speed(0.05))
            .changed();
        ui.label("Y");
        fp_changed |= ui
            .add(egui::DragValue::new(&mut fp[1]).speed(0.05))
            .changed();
        ui.label("Z");
        fp_changed |= ui
            .add(egui::DragValue::new(&mut fp[2]).speed(0.05))
            .changed();
    });
    if fp_changed {
        dev.focus_point = Some(fp);
    }

    ui.add_space(4.0);
    ui.horizontal(|ui| {
        ui.label("Beam (°):");
        ui.add(
            egui::DragValue::new(&mut dev.beam_angle)
                .range(1.0..=120.0)
                .speed(0.5),
        );
    });
    ui.horizontal(|ui| {
        ui.label("Gel:");
        ui.add(egui::TextEdit::singleline(&mut dev.gel).desired_width(120.0));
    });
    ui.add_space(6.0);
    if ui.button("Reset Orientation").clicked() {
        dev.orientation = [0.0, 0.0, 0.0];
    }
}

fn write_export_bytes(path: &std::path::Path, bytes: &[u8]) -> String {
    match std::fs::write(path, bytes) {
        Ok(()) => format!(
            "Exported {}",
            path.file_name().and_then(|s| s.to_str()).unwrap_or("file")
        ),
        Err(err) => format!("Export error: {err}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use olc_show::ShowMesh;

    #[test]
    fn builds_viz_patch_scenery_and_dmx_frames_from_core_app() {
        let mut core = CoreApp::default();
        core.show.stage.width = 16.0;
        core.show.stage.depth = 12.0;
        core.show.trusses.push(ShowTruss {
            uuid: "t1".into(),
            name: "LX1".into(),
            layer: String::new(),
            position: [0.0, 2.0, 6.5],
            orientation: [0.0, 0.0, 0.0],
        });
        core.show.focus_points.push(ShowFocusPoint {
            uuid: "fp1".into(),
            name: "DSC".into(),
            position: [0.0, -3.0, 0.0],
        });
        core.show.scenery.push(ShowMesh {
            name: "Wall".into(),
            layer: String::new(),
            color: [0.5, 0.5, 0.5],
            vertices: vec![[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 0.0, 1.0]],
            normals: vec![[0.0, -1.0, 0.0]; 3],
            indices: vec![0, 1, 2],
            ..Default::default()
        });
        core.execute("1 PATCH 1 / 1").expect("patch");
        core.execute("1 AT 50").expect("level");
        if let Some(dev) = core.show.patch.get_mut(1) {
            dev.beam_angle = 36.0;
            dev.focus_point = Some([0.0, -3.0, 0.0]);
        }

        let (patch, frames) = build_viz_patch_and_frames(&core);
        assert_eq!(patch.stage.width, 16.0);
        assert_eq!(patch.pipes.len(), 1);
        assert_eq!(patch.focus_points.len(), 1);
        assert_eq!(patch.fixtures.len(), 1);
        assert!((patch.fixtures[0].beam_angle - 36.0).abs() < 1e-4);
        let u1 = frames.get(&1).expect("universe 1");
        assert!((i16::from(u1[0]) - 128).abs() <= 1);

        let scenery = build_viz_scenery(&core);
        assert_eq!(scenery.len(), 1);
        assert_eq!(scenery[0].name, "Wall");
    }

    #[test]
    fn viz_export_generates_non_empty_svg_pdf_and_focus_csv() {
        let mut core = CoreApp::default();
        core.execute("1 PATCH 1 / 1").expect("patch");
        let (patch, _) = build_viz_patch_and_frames(&core);
        let scenery = build_viz_scenery(&core);

        let svg = render_plan_svg(&patch, &scenery, &ExportOptions::default());
        assert!(svg.contains("<svg"));

        let pdf = render_plan_pdf(&patch, &scenery, &ExportOptions::default());
        assert!(pdf.starts_with(b"%PDF-1.4"));

        let csv = render_focus_notes_csv(&patch, &FocusNotesOptions::default());
        assert!(csv.contains("Channel"));
    }
}
