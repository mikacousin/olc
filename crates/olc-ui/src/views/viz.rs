//! Integrated 3D `wgpu` and 2D vector stage visualizer views, supporting both local
//! `CoreApp` output and read-only remote `--mode viz` streaming over `viz-source`.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_devices::{ChannelType, FixtureType as DevFixtureType};
use viz_core::{
    DmxAddress, DmxChannel, DmxFrame, Fixture, FixtureModelQuality, FixtureType, Orientation,
    Patch, Shutters, Stage, Vec3,
};
use viz_render::camera::OrbitCamera;
use viz_render::dmx_eval::evaluate_fixtures;
use viz_render::{RenderScene, ShadowQuality, VolumetricQuality, paint_callback};
use viz_source::zmq::{self, ZmqConfig};
use viz_source::{DmxSource, SharedState};

use crate::config::{AppMode, LaunchConfig};
use crate::theme::DARK;

/// Transient state for 3D and 2D visualizer viewports.
pub struct VizViewState {
    pub camera: OrbitCamera,
    pub shadow_quality: ShadowQuality,
    pub volumetric_quality: VolumetricQuality,
    pub exposure: f32,
    pub bloom_intensity: f32,
    pub plan_center: [f32; 2],
    pub plan_zoom: f32,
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
            plan_center: [0.0, 0.0],
            plan_zoom: 42.0,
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
}

/// Convert [`CoreApp`]'s patch and arbitrated levels into a `viz_core::Patch` and DMX frames.
pub fn build_viz_patch_and_frames(core: &CoreApp) -> (Patch, HashMap<u16, DmxFrame>) {
    let output = core.arbitrate();
    let mut patch = Patch {
        stage: Stage::default(),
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
            focus_point: Vec3::ZERO,
            focus_point_uid: String::new(),
            orientation: Orientation {
                yaw: dev.orientation[0],
                pitch: dev.orientation[1],
                roll: dev.orientation[2],
            },
            beam_angle: 25.0,
            beam_angle_min: None,
            beam_angle_max: None,
            luminous_flux: None,
            beam_ratio: 0.45,
            beam_rotation: 0.0,
            shutters: Shutters::default(),
            static_gobo: String::new(),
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
    let (patch, local_frames, empty_scenery, empty_models) =
        if let Some(remote) = &state.remote_state {
            let p = remote.patch();
            let resolved = evaluate_fixtures(&p, time_sec, |u| remote.universe(u));
            (p, resolved, remote.scenery(), remote.fixture_models())
        } else {
            let (p, frames) = build_viz_patch_and_frames(core);
            let resolved = evaluate_fixtures(&p, time_sec, |u| frames.get(&u).copied());
            (
                Arc::new(p),
                resolved,
                Arc::new(Vec::new()),
                Arc::new(HashMap::new()),
            )
        };

    let aspect = (rect.width() / rect.height().max(1.0)).max(0.1);
    let scene = RenderScene {
        camera: state.camera.clone(),
        stage: patch.stage.clone(),
        fixtures: Arc::new(local_frames),
        selected_channel: core.selection.as_slice().first().copied(),
        aspect,
        gobo_images: Arc::new(HashMap::new()),
        scenery: empty_scenery,
        show_scenery: true,
        fixture_models: empty_models,
        model_quality: FixtureModelQuality::default(),
        pipes: Arc::new(patch.pipes.clone()),
        shadow_quality: state.shadow_quality,
        volumetric_quality: state.volumetric_quality,
        exposure: state.exposure,
        bloom_intensity: state.bloom_intensity,
        planar_lines: Vec::new(),
        planar_quads: Vec::new(),
    };

    ui.painter().add(paint_callback(rect, scene));
}

/// Render the interactive 2D stage plot panel.
pub fn show_viz_2d(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut VizViewState,
    config: &LaunchConfig,
) {
    state.ensure_remote_connected(config);

    ui.horizontal_wrapped(|ui| {
        if ui.button("Reset View").clicked() {
            state.plan_center = [0.0, 0.0];
            state.plan_zoom = 42.0;
        }
        ui.label(
            RichText::new(format!("Scale: {:.0} px/m", state.plan_zoom))
                .monospace()
                .small()
                .color(DARK.text_secondary),
        );
        if let Some((msg, color)) = state.remote_status_label() {
            ui.separator();
            ui.label(RichText::new(msg).monospace().small().color(color));
        }
    });

    ui.separator();

    let avail = ui.available_size();
    let (rect, resp) = ui.allocate_exact_size(
        Vec2::new(avail.x.max(200.0), avail.y.max(200.0)),
        Sense::click_and_drag(),
    );

    if resp.dragged() {
        let d = resp.drag_delta();
        state.plan_center[0] -= d.x / state.plan_zoom;
        state.plan_center[1] += d.y / state.plan_zoom;
    }
    if resp.hovered() {
        let scroll = ui.input(|i| i.smooth_scroll_delta.y);
        if scroll.abs() > 0.0 {
            state.plan_zoom = (state.plan_zoom * (1.0 + scroll * 0.002)).clamp(10.0, 220.0);
        }
    }

    let time_sec = state.started_at.elapsed().as_secs_f32();
    let (patch, resolved) = if let Some(remote) = &state.remote_state {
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

    let world_to_screen = |wx: f32, wy: f32| -> egui::Pos2 {
        egui::pos2(
            rect.center().x + (wx - state.plan_center[0]) * state.plan_zoom,
            rect.center().y - (wy - state.plan_center[1]) * state.plan_zoom,
        )
    };

    // Metric grid (1m spacing)
    let half_w = (rect.width() * 0.5 / state.plan_zoom).ceil() as i32 + 1;
    let half_h = (rect.height() * 0.5 / state.plan_zoom).ceil() as i32 + 1;
    let cx = state.plan_center[0].round() as i32;
    let cy = state.plan_center[1].round() as i32;
    for gx in (cx - half_w)..=(cx + half_w) {
        let sx = world_to_screen(gx as f32, 0.0).x;
        painter.line_segment(
            [egui::pos2(sx, rect.top()), egui::pos2(sx, rect.bottom())],
            Stroke::new(1.0, DARK.border_subtle),
        );
    }
    for gy in (cy - half_h)..=(cy + half_h) {
        let sy = world_to_screen(0.0, gy as f32).y;
        painter.line_segment(
            [egui::pos2(rect.left(), sy), egui::pos2(rect.right(), sy)],
            Stroke::new(1.0, DARK.border_subtle),
        );
    }

    // Stage perimeter
    let st = &patch.stage;
    let st_tl = world_to_screen(-st.width * 0.5, st.depth * 0.5);
    let st_br = world_to_screen(st.width * 0.5, -st.depth * 0.5);
    painter.rect_stroke(
        Rect::from_min_max(st_tl, st_br),
        CornerRadius::ZERO,
        Stroke::new(1.5, DARK.border_hover),
        egui::StrokeKind::Inside,
    );

    // Fixtures with live luminous halo
    let clicked_pos = if resp.clicked() && config.mode == AppMode::Console {
        resp.interact_pointer_pos()
    } else {
        None
    };

    for (fix, res) in patch.fixtures.iter().zip(resolved.iter()) {
        let sp = world_to_screen(fix.position.x, fix.position.y);
        let is_selected = fix.channel.is_some_and(|ch| core.selection.contains(ch));

        if let Some(cp) = clicked_pos
            && cp.distance(sp) < 16.0
            && let Some(ch) = fix.channel
        {
            core.selection.select([ch]);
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
            painter.text(
                egui::pos2(sp.x, sp.y + 13.0),
                egui::Align2::CENTER_TOP,
                format!("{ch}"),
                egui::FontId::monospace(10.5),
                if is_selected {
                    DARK.selected
                } else {
                    DARK.text_secondary
                },
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_viz_patch_and_dmx_frames_from_core_app() {
        let mut core = CoreApp::default();
        core.execute("1 PATCH 1 / 1").expect("patch");
        core.execute("1 AT 50").expect("level");

        let (patch, frames) = build_viz_patch_and_frames(&core);
        assert_eq!(patch.fixtures.len(), 1);
        assert_eq!(patch.fixtures[0].channel, Some(1));
        let u1 = frames.get(&1).expect("universe 1");
        assert!((i16::from(u1[0]) - 128).abs() <= 1);
    }
}
