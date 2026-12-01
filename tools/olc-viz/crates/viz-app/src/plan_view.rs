//! Vectorworks-style 2D orthographic lighting plan view.

use std::collections::BTreeMap;

use eframe::egui;
use viz_core::{Fixture, FixtureType, Patch, SceneryMesh, Stage};
use viz_render::dmx_eval::ResolvedFixture;
use viz_render::math::parse_hex_color;

const MIN_PPM: f32 = 8.0;
const MAX_PPM: f32 = 300.0;

/// Orthographic 2D top-down camera (world +X right, +Y upstage/up).
#[derive(Debug, Clone)]
pub struct PlanCamera {
    pub center: [f32; 2],
    pub pixels_per_meter: f32,
}

impl Default for PlanCamera {
    fn default() -> Self {
        Self {
            center: [0.0, 0.0],
            pixels_per_meter: 45.0,
        }
    }
}

impl PlanCamera {
    pub fn world_to_screen(&self, xy: [f32; 2], rect: egui::Rect) -> egui::Pos2 {
        let c = rect.center();
        egui::pos2(
            c.x + (xy[0] - self.center[0]) * self.pixels_per_meter,
            c.y - (xy[1] - self.center[1]) * self.pixels_per_meter,
        )
    }

    pub fn screen_to_world(&self, pos: egui::Pos2, rect: egui::Rect) -> [f32; 2] {
        let c = rect.center();
        let ppm = self.pixels_per_meter.max(1e-3);
        [
            self.center[0] + (pos.x - c.x) / ppm,
            self.center[1] - (pos.y - c.y) / ppm,
        ]
    }

    pub fn pan_px(&mut self, delta: egui::Vec2) {
        let ppm = self.pixels_per_meter.max(1e-3);
        self.center[0] -= delta.x / ppm;
        self.center[1] += delta.y / ppm;
    }

    pub fn zoom_at(&mut self, factor: f32, anchor_screen: egui::Pos2, rect: egui::Rect) {
        let before = self.screen_to_world(anchor_screen, rect);
        self.pixels_per_meter = (self.pixels_per_meter * factor).clamp(MIN_PPM, MAX_PPM);
        let after = self.screen_to_world(anchor_screen, rect);
        self.center[0] += before[0] - after[0];
        self.center[1] += before[1] - after[1];
    }

    /// Frame the stage and all fixtures comfortably inside `rect`.
    pub fn fit_scene(&mut self, stage: &Stage, fixtures: &[Fixture], rect: egui::Rect) {
        let mut min_x = -stage.width * 0.5;
        let mut max_x = stage.width * 0.5;
        let mut min_y = -stage.depth * 0.5;
        let mut max_y = stage.depth * 0.5;
        for f in fixtures {
            min_x = min_x.min(f.position.x - 0.5);
            max_x = max_x.max(f.position.x + 0.5);
            min_y = min_y.min(f.position.y - 0.5);
            max_y = max_y.max(f.position.y + 0.5);
        }
        let span_x = (max_x - min_x).max(2.0);
        let span_y = (max_y - min_y).max(2.0);
        self.center = [(min_x + max_x) * 0.5, (min_y + max_y) * 0.5];
        let avail_w = (rect.width() * 0.85).max(50.0);
        let avail_h = (rect.height() * 0.85).max(50.0);
        self.pixels_per_meter = (avail_w / span_x)
            .min(avail_h / span_y)
            .clamp(MIN_PPM, MAX_PPM);
    }
}

/// Display options for the 2D lighting plan (Vectorworks Label Legend style).
#[derive(Debug, Clone)]
pub struct PlanSettings {
    pub paper_theme: bool,
    pub show_channel: bool,
    pub show_address: bool,
    pub show_gel: bool,
    pub show_z_height: bool,
    pub show_focus_lines: bool,
    pub show_live_fill: bool,
    pub show_scenery: bool,
    pub show_summary: bool,
}

impl Default for PlanSettings {
    fn default() -> Self {
        Self {
            paper_theme: true,
            show_channel: true,
            show_address: true,
            show_gel: true,
            show_z_height: false,
            show_focus_lines: false,
            show_live_fill: true,
            show_scenery: true,
            show_summary: true,
        }
    }
}

/// Aggregated row in the Instrument Summary legend.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InstrumentSummaryRow {
    pub fixture_type: FixtureType,
    pub name: String,
    pub footprint: Option<u16>,
    pub count: usize,
}

/// Group patch fixtures into an Instrument Summary table sorted by name.
pub fn build_instrument_summary(fixtures: &[Fixture]) -> Vec<InstrumentSummaryRow> {
    let mut grouped: BTreeMap<(String, u16), (FixtureType, Option<u16>, usize)> = BTreeMap::new();
    for f in fixtures {
        let label = if !f.name.trim().is_empty() {
            f.name.trim().to_string()
        } else {
            format!("{:?}", f.fixture_type)
        };
        let fp_key = f.footprint.unwrap_or(0);
        let entry = grouped
            .entry((label, fp_key))
            .or_insert((f.fixture_type, f.footprint, 0));
        entry.2 += 1;
    }
    grouped
        .into_iter()
        .map(|((name, _), (fixture_type, footprint, count))| InstrumentSummaryRow {
            fixture_type,
            name,
            footprint,
            count,
        })
        .collect()
}

struct PlanPalette {
    bg: egui::Color32,
    stage_fill: egui::Color32,
    stage_border: egui::Color32,
    grid_minor: egui::Color32,
    axis_x: egui::Color32,
    axis_y: egui::Color32,
    scenery: egui::Color32,
    symbol_fill: egui::Color32,
    symbol_stroke: egui::Color32,
    selected_stroke: egui::Color32,
    text_primary: egui::Color32,
    text_muted: egui::Color32,
    badge_bg: egui::Color32,
    focus_line: egui::Color32,
}

impl PlanPalette {
    fn for_theme(paper: bool) -> Self {
        if paper {
            Self {
                bg: egui::Color32::from_rgb(244, 244, 240),
                stage_fill: egui::Color32::from_rgb(252, 252, 250),
                stage_border: egui::Color32::from_rgb(60, 62, 68),
                grid_minor: egui::Color32::from_rgb(220, 222, 226),
                axis_x: egui::Color32::from_rgb(190, 65, 65),
                axis_y: egui::Color32::from_rgb(55, 145, 75),
                scenery: egui::Color32::from_rgb(145, 148, 156),
                symbol_fill: egui::Color32::from_rgb(232, 235, 240),
                symbol_stroke: egui::Color32::from_rgb(28, 30, 36),
                selected_stroke: egui::Color32::from_rgb(20, 110, 220),
                text_primary: egui::Color32::from_rgb(22, 24, 30),
                text_muted: egui::Color32::from_rgb(90, 95, 105),
                badge_bg: egui::Color32::from_rgb(255, 255, 255),
                focus_line: egui::Color32::from_rgb(200, 120, 20),
            }
        } else {
            Self {
                bg: egui::Color32::from_rgb(24, 26, 32),
                stage_fill: egui::Color32::from_rgb(32, 35, 43),
                stage_border: egui::Color32::from_rgb(130, 136, 150),
                grid_minor: egui::Color32::from_rgb(48, 52, 62),
                axis_x: egui::Color32::from_rgb(180, 72, 72),
                axis_y: egui::Color32::from_rgb(70, 165, 92),
                scenery: egui::Color32::from_rgb(95, 104, 120),
                symbol_fill: egui::Color32::from_rgb(56, 62, 74),
                symbol_stroke: egui::Color32::from_rgb(220, 224, 232),
                selected_stroke: egui::Color32::from_rgb(90, 180, 255),
                text_primary: egui::Color32::from_rgb(232, 235, 242),
                text_muted: egui::Color32::from_rgb(155, 162, 176),
                badge_bg: egui::Color32::from_rgb(30, 33, 40),
                focus_line: egui::Color32::from_rgb(245, 190, 75),
            }
        }
    }
}

/// Compute horizontal aiming angle in screen space (0 = pointing downstage / +screen Y).
fn fixture_plan_angle(f: &Fixture) -> f32 {
    let dx = f.focus_point.x - f.position.x;
    let dy = f.focus_point.y - f.position.y;
    if dx * dx + dy * dy > 0.01 {
        // Screen +X = world +X, screen +Y = world -Y
        let sx = dx;
        let sy = -dy;
        sy.atan2(sx) - std::f32::consts::FRAC_PI_2
    } else {
        -f.orientation.yaw.to_radians()
    }
}

fn rot_pt(center: egui::Pos2, local: [f32; 2], angle: f32, scale: f32) -> egui::Pos2 {
    let (s, c) = angle.sin_cos();
    let rx = local[0] * c - local[1] * s;
    let ry = local[0] * s + local[1] * c;
    egui::pos2(center.x + rx * scale, center.y + ry * scale)
}

/// Draw a normalized 2D fixture symbol centered at `center`, oriented by `angle`.
fn draw_fixture_symbol(
    painter: &egui::Painter,
    ftype: FixtureType,
    center: egui::Pos2,
    angle: f32,
    size: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    match ftype {
        FixtureType::MovingHead => {
            // Square base + circular head + front lens indicator
            let b = 0.85;
            let base_pts = vec![
                rot_pt(center, [-b, -b], angle, size),
                rot_pt(center, [b, -b], angle, size),
                rot_pt(center, [b, b], angle, size),
                rot_pt(center, [-b, b], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(base_pts, fill, stroke));
            painter.circle_filled(center, size * 0.62, fill);
            painter.circle_stroke(center, size * 0.62, stroke);
            // Front direction arrow notch (+local Y = front)
            let tip = rot_pt(center, [0.0, 1.05], angle, size);
            let l = rot_pt(center, [-0.28, 0.58], angle, size);
            let r = rot_pt(center, [0.28, 0.58], angle, size);
            painter.add(egui::Shape::convex_polygon(vec![l, tip, r], stroke.color, stroke));
        }
        FixtureType::LedPar => {
            // Octagonal PAR can + front lens arc
            let mut pts = Vec::with_capacity(8);
            for i in 0..8 {
                let a = (i as f32 + 0.5) * std::f32::consts::TAU / 8.0;
                pts.push(rot_pt(center, [a.cos() * 0.85, a.sin() * 0.85], angle, size));
            }
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let p0 = rot_pt(center, [-0.55, 0.65], angle, size);
            let p1 = rot_pt(center, [0.55, 0.65], angle, size);
            painter.line_segment([p0, p1], egui::Stroke::new(stroke.width + 0.8, stroke.color));
        }
        FixtureType::Strobe => {
            let pts = vec![
                rot_pt(center, [-1.05, -0.45], angle, size),
                rot_pt(center, [1.05, -0.45], angle, size),
                rot_pt(center, [1.05, 0.45], angle, size),
                rot_pt(center, [-1.05, 0.45], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let p0 = rot_pt(center, [-0.85, 0.45], angle, size);
            let p1 = rot_pt(center, [0.85, 0.45], angle, size);
            painter.line_segment([p0, p1], egui::Stroke::new(stroke.width + 1.0, stroke.color));
        }
        FixtureType::Laser => {
            let pts = vec![
                rot_pt(center, [-0.75, -0.55], angle, size),
                rot_pt(center, [0.75, -0.55], angle, size),
                rot_pt(center, [0.75, 0.45], angle, size),
                rot_pt(center, [-0.75, 0.45], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let tip = rot_pt(center, [0.0, 1.0], angle, size);
            let l = rot_pt(center, [-0.3, 0.45], angle, size);
            let r = rot_pt(center, [0.3, 0.45], angle, size);
            painter.add(egui::Shape::convex_polygon(vec![l, tip, r], fill, stroke));
        }
        FixtureType::Dimmer | FixtureType::Generic => {
            // Classic theatrical ERS / PC tapered trapezoid body
            let pts = vec![
                rot_pt(center, [-0.45, -0.95], angle, size),
                rot_pt(center, [0.45, -0.95], angle, size),
                rot_pt(center, [0.78, 0.85], angle, size),
                rot_pt(center, [-0.78, 0.85], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
        }
    }
}

fn format_dmx_address(f: &Fixture) -> Option<String> {
    let addr = f.address?;
    if f.virtual_patch {
        None
    } else {
        Some(format!("{}.{:03}", addr.universe, addr.channel))
    }
}

/// Render the interactive 2D lighting plan view into `ui`.
#[allow(clippy::too_many_arguments)]
pub fn show_plan_2d(
    ui: &mut egui::Ui,
    camera: &mut PlanCamera,
    settings: &PlanSettings,
    patch: &Patch,
    resolved: &[ResolvedFixture],
    scenery: &[SceneryMesh],
    selected_fixture: &mut Option<u32>,
    fit_requested: &mut bool,
) {
    let avail = ui.available_size();
    let (rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
    if *fit_requested {
        camera.fit_scene(&patch.stage, &patch.fixtures, rect);
        *fit_requested = false;
    }

    // Pan & Zoom (mouse + touchpad)
    if response.dragged_by(egui::PointerButton::Primary)
        || response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
    {
        camera.pan_px(response.drag_delta());
    }
    if response.hovered() {
        let (scroll, zoom_delta, modifiers, pointer) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers,
                i.pointer.hover_pos(),
            )
        });
        let anchor = pointer.unwrap_or_else(|| rect.center());
        if (zoom_delta - 1.0).abs() > 1e-4 {
            camera.zoom_at(zoom_delta, anchor, rect);
        } else if scroll.length_sq() > 1e-4 {
            if modifiers.shift {
                camera.pan_px(scroll);
            } else if scroll.y.abs() > 0.01 {
                let factor = (scroll.y * 0.0025).exp();
                camera.zoom_at(factor, anchor, rect);
            }
        }
    }

    // Click selection
    if response.clicked_by(egui::PointerButton::Primary) {
        if let Some(pos) = response.interact_pointer_pos() {
            let mut best: Option<(u32, f32)> = None;
            for f in &patch.fixtures {
                if let Some(ch) = f.channel {
                    let sp = camera.world_to_screen([f.position.x, f.position.y], rect);
                    let d = sp.distance(pos);
                    if d < 22.0 && best.is_none_or(|(_, bd)| d < bd) {
                        best = Some((ch, d));
                    }
                }
            }
            *selected_fixture = best.map(|(ch, _)| ch);
        }
    }

    let pal = PlanPalette::for_theme(settings.paper_theme);
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg);

    // 1. Stage rectangle & metric grid
    let half_w = patch.stage.width * 0.5;
    let half_d = patch.stage.depth * 0.5;
    let tl = camera.world_to_screen([-half_w, half_d], rect);
    let br = camera.world_to_screen([half_w, -half_d], rect);
    let stage_rect = egui::Rect::from_two_pos(tl, br);
    if patch.stage.enabled {
        painter.rect_filled(stage_rect, 0.0, pal.stage_fill);
    }

    let spacing = patch.stage.grid_spacing.max(0.25);
    let grid_stroke = egui::Stroke::new(1.0, pal.grid_minor);
    let x_steps = (half_w / spacing).floor() as i32;
    for ix in -x_steps..=x_steps {
        let x = ix as f32 * spacing;
        let p0 = camera.world_to_screen([x, -half_d], rect);
        let p1 = camera.world_to_screen([x, half_d], rect);
        let stroke = if ix == 0 {
            egui::Stroke::new(1.3, pal.axis_y)
        } else {
            grid_stroke
        };
        painter.line_segment([p0, p1], stroke);
        if camera.pixels_per_meter * spacing >= 26.0 {
            painter.text(
                egui::pos2(p0.x, stage_rect.bottom() + 4.0),
                egui::Align2::CENTER_TOP,
                format!("{x:.0}m"),
                egui::FontId::monospace(9.5),
                pal.text_muted,
            );
        }
    }
    let y_steps = (half_d / spacing).floor() as i32;
    for iy in -y_steps..=y_steps {
        let y = iy as f32 * spacing;
        let p0 = camera.world_to_screen([-half_w, y], rect);
        let p1 = camera.world_to_screen([half_w, y], rect);
        let stroke = if iy == 0 {
            egui::Stroke::new(1.3, pal.axis_x)
        } else {
            grid_stroke
        };
        painter.line_segment([p0, p1], stroke);
        if camera.pixels_per_meter * spacing >= 26.0 {
            painter.text(
                egui::pos2(stage_rect.left() - 4.0, p0.y),
                egui::Align2::RIGHT_CENTER,
                format!("{y:.0}m"),
                egui::FontId::monospace(9.5),
                pal.text_muted,
            );
        }
    }
    if patch.stage.enabled {
        painter.rect_stroke(
            stage_rect,
            0.0,
            egui::Stroke::new(1.5, pal.stage_border),
            egui::StrokeKind::Middle,
        );
    }

    // 2. Scenery 2D wireframe projection
    if settings.show_scenery && !scenery.is_empty() {
        let sc_stroke = egui::Stroke::new(1.0, pal.scenery);
        for mesh in scenery {
            for tri in mesh.indices.chunks_exact(3) {
                let (Some(&a), Some(&b), Some(&c)) = (
                    mesh.vertices.get(tri[0] as usize),
                    mesh.vertices.get(tri[1] as usize),
                    mesh.vertices.get(tri[2] as usize),
                ) else {
                    continue;
                };
                let pa = camera.world_to_screen([a[0], a[1]], rect);
                let pb = camera.world_to_screen([b[0], b[1]], rect);
                let pc = camera.world_to_screen([c[0], c[1]], rect);
                painter.line_segment([pa, pb], sc_stroke);
                painter.line_segment([pb, pc], sc_stroke);
                painter.line_segment([pc, pa], sc_stroke);
            }
        }
    }

    // 3. Fixtures: focus lines, 2D symbols, and Vectorworks Label Legend
    let sym_size = (camera.pixels_per_meter * 0.24).clamp(7.0, 22.0);
    let hover_pos = response.hover_pos();
    let mut hovered_fixture: Option<&Fixture> = None;

    for (idx, f) in patch.fixtures.iter().enumerate() {
        let pos = camera.world_to_screen([f.position.x, f.position.y], rect);
        if !rect.expand(40.0).contains(pos) {
            continue;
        }
        let is_sel = f.channel.is_some() && f.channel == *selected_fixture;
        if let Some(hp) = hover_pos {
            if pos.distance(hp) < (sym_size + 6.0) {
                hovered_fixture = Some(f);
            }
        }

        // Focus vector line
        if settings.show_focus_lines || is_sel {
            let f_pos = camera.world_to_screen([f.focus_point.x, f.focus_point.y], rect);
            if pos.distance(f_pos) > 4.0 {
                let f_stroke = egui::Stroke::new(if is_sel { 1.6 } else { 0.9 }, pal.focus_line);
                painter.line_segment([pos, f_pos], f_stroke);
                let cr = 4.0;
                painter.line_segment(
                    [f_pos + egui::vec2(-cr, 0.0), f_pos + egui::vec2(cr, 0.0)],
                    f_stroke,
                );
                painter.line_segment(
                    [f_pos + egui::vec2(0.0, -cr), f_pos + egui::vec2(0.0, cr)],
                    f_stroke,
                );
            }
        }

        // Symbol fill (live DMX output > gel color > default neutral fill)
        let mut fill = pal.symbol_fill;
        if settings.show_live_fill {
            if let Some(rf) = resolved.get(idx) {
                if rf.intensity > 0.02 {
                    let r = (rf.color[0] * rf.intensity * 255.0).clamp(0.0, 255.0) as u8;
                    let g = (rf.color[1] * rf.intensity * 255.0).clamp(0.0, 255.0) as u8;
                    let b = (rf.color[2] * rf.intensity * 255.0).clamp(0.0, 255.0) as u8;
                    fill = egui::Color32::from_rgb(r, g, b);
                }
            }
        } else if !f.gel_color.is_empty() {
            let rgb = parse_hex_color(&f.gel_color);
            fill = egui::Color32::from_rgb(
                (rgb[0] * 255.0) as u8,
                (rgb[1] * 255.0) as u8,
                (rgb[2] * 255.0) as u8,
            );
        }

        let stroke = if is_sel {
            egui::Stroke::new(2.2, pal.selected_stroke)
        } else {
            egui::Stroke::new(1.2, pal.symbol_stroke)
        };
        let angle = fixture_plan_angle(f);
        draw_fixture_symbol(&painter, f.fixture_type, pos, angle, sym_size, fill, stroke);

        if is_sel {
            painter.circle_stroke(pos, sym_size + 4.5, stroke);
        }

        // Label Legend (only legible when zoomed enough)
        if camera.pixels_per_meter >= 18.0 {
            if settings.show_channel {
                if let Some(ch) = f.channel {
                    let ch_pos = pos + egui::vec2(0.0, -(sym_size + 8.0));
                    let ch_txt = format!("{ch}");
                    let badge_r = if ch >= 100 { 10.0 } else { 8.5 };
                    painter.circle_filled(ch_pos, badge_r, pal.badge_bg);
                    painter.circle_stroke(
                        ch_pos,
                        badge_r,
                        egui::Stroke::new(1.0, if is_sel { pal.selected_stroke } else { pal.symbol_stroke }),
                    );
                    painter.text(
                        ch_pos,
                        egui::Align2::CENTER_CENTER,
                        ch_txt,
                        egui::FontId::monospace(9.5),
                        pal.text_primary,
                    );
                }
            }

            let mut bottom_y = pos.y + sym_size + 3.0;
            if settings.show_address {
                if let Some(addr_str) = format_dmx_address(f) {
                    painter.text(
                        egui::pos2(pos.x, bottom_y),
                        egui::Align2::CENTER_TOP,
                        addr_str,
                        egui::FontId::monospace(9.0),
                        pal.text_muted,
                    );
                    bottom_y += 11.0;
                }
            }
            if settings.show_gel && !f.gel.is_empty() {
                painter.text(
                    egui::pos2(pos.x, bottom_y),
                    egui::Align2::CENTER_TOP,
                    &f.gel,
                    egui::FontId::monospace(9.0),
                    pal.text_primary,
                );
            }
            if settings.show_z_height {
                painter.text(
                    pos + egui::vec2(sym_size + 4.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    format!("Z{:.1}m", f.position.z),
                    egui::FontId::monospace(8.5),
                    pal.text_muted,
                );
            }
        }
    }

    // 4. Hover tooltip with full fixture details
    if let Some(f) = hovered_fixture {
        response.on_hover_ui_at_pointer(|ui| {
            let ch_str = f
                .channel
                .map(|c| format!("#{c} "))
                .unwrap_or_default();
            ui.strong(format!("{ch_str}{}", f.name));
            if let Some(addr) = format_dmx_address(f) {
                ui.label(format!("DMX: {addr}"));
            }
            if let Some(mode) = &f.mode {
                ui.label(format!("Mode: {mode}"));
            }
            ui.label(format!(
                "Pos: ({:.2}, {:.2}, {:.2}) m",
                f.position.x, f.position.y, f.position.z
            ));
            if !f.gel.is_empty() {
                ui.label(format!("Gel: {}", f.gel));
            }
        });
    }

    // 5. Floating Instrument Summary overlay (bottom-right)
    if settings.show_summary && !patch.fixtures.is_empty() {
        let rows = build_instrument_summary(&patch.fixtures);
        let box_w = 240.0f32.min(rect.width() * 0.4);
        let row_h = 18.0f32;
        let box_h = (26.0 + rows.len().min(12) as f32 * row_h + 8.0).min(rect.height() * 0.45);
        let summary_rect = egui::Rect::from_min_size(
            egui::pos2(rect.right() - box_w - 10.0, rect.bottom() - box_h - 10.0),
            egui::vec2(box_w, box_h),
        );
        painter.rect_filled(summary_rect, 4.0, pal.badge_bg.gamma_multiply(0.92));
        painter.rect_stroke(
            summary_rect,
            4.0,
            egui::Stroke::new(1.0, pal.stage_border),
            egui::StrokeKind::Middle,
        );
        painter.text(
            summary_rect.left_top() + egui::vec2(8.0, 6.0),
            egui::Align2::LEFT_TOP,
            format!("Instrument Summary ({})", patch.fixtures.len()),
            egui::FontId::proportional(11.0),
            pal.text_primary,
        );
        let mut y = summary_rect.top() + 26.0;
        for row in rows.iter().take(12) {
            let icon_c = egui::pos2(summary_rect.left() + 14.0, y + 6.0);
            draw_fixture_symbol(
                &painter,
                row.fixture_type,
                icon_c,
                0.0,
                5.5,
                pal.symbol_fill,
                egui::Stroke::new(1.0, pal.symbol_stroke),
            );
            let fp = row
                .footprint
                .map(|n| format!(" ({n}ch)"))
                .unwrap_or_default();
            painter.text(
                egui::pos2(summary_rect.left() + 26.0, y + 6.0),
                egui::Align2::LEFT_CENTER,
                format!("{}{fp}", row.name),
                egui::FontId::proportional(10.0),
                pal.text_primary,
            );
            painter.text(
                egui::pos2(summary_rect.right() - 8.0, y + 6.0),
                egui::Align2::RIGHT_CENTER,
                format!("×{}", row.count),
                egui::FontId::monospace(10.0),
                pal.text_muted,
            );
            y += row_h;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use viz_core::{Orientation, Vec3};

    #[test]
    fn plan_camera_world_screen_roundtrip() {
        let cam = PlanCamera {
            center: [1.5, -2.0],
            pixels_per_meter: 50.0,
        };
        let rect = egui::Rect::from_min_size(egui::pos2(0.0, 0.0), egui::vec2(800.0, 600.0));
        let world = [3.25, 1.75];
        let sp = cam.world_to_screen(world, rect);
        let back = cam.screen_to_world(sp, rect);
        assert!((back[0] - world[0]).abs() < 1e-4);
        assert!((back[1] - world[1]).abs() < 1e-4);
    }

    #[test]
    fn instrument_summary_groups_by_name_and_footprint() {
        let make = |name: &str, ftype: FixtureType, fp: Option<u16>| Fixture {
            id: name.into(),
            channel: Some(1),
            unit: None,
            name: name.into(),
            fixture_type: ftype,
            gdtf: None,
            mode: None,
            address: None,
            footprint: fp,
            position: Vec3::ZERO,
            focus_point: Vec3::ZERO,
            orientation: Orientation::default(),
            beam_angle: 25.0,
            static_gobo: String::new(),
            gel: String::new(),
            gel_color: String::new(),
            channels: Vec::new(),
            virtual_patch: false,
        };
        let fixtures = vec![
            make("Robin T1", FixtureType::MovingHead, Some(49)),
            make("Robin T1", FixtureType::MovingHead, Some(49)),
            make("PAR LED", FixtureType::LedPar, Some(7)),
        ];
        let summary = build_instrument_summary(&fixtures);
        assert_eq!(summary.len(), 2);
        assert_eq!(summary[0].name, "PAR LED");
        assert_eq!(summary[0].count, 1);
        assert_eq!(summary[1].name, "Robin T1");
        assert_eq!(summary[1].count, 2);
    }
}
