//! 2D fixture symbol rendering, GDTF SVG footprints, thumbnails, and label LOD.

use super::*;

pub(super) struct PlanPalette {
    pub(super) bg: egui::Color32,
    pub(super) stage_fill: egui::Color32,
    pub(super) stage_border: egui::Color32,
    pub(super) grid_minor: egui::Color32,
    pub(super) axis_x: egui::Color32,
    pub(super) axis_y: egui::Color32,
    pub(super) scenery: egui::Color32,
    pub(super) symbol_fill: egui::Color32,
    pub(super) symbol_stroke: egui::Color32,
    pub(super) selected_stroke: egui::Color32,
    pub(super) text_primary: egui::Color32,
    pub(super) text_muted: egui::Color32,
    pub(super) badge_bg: egui::Color32,
    pub(super) focus_line: egui::Color32,
    pub(super) pipe: egui::Color32,
    pub(super) guide: egui::Color32,
    pub(super) ruler: egui::Color32,
}

impl PlanPalette {
    pub(super) fn for_theme(paper: bool) -> Self {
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
                pipe: egui::Color32::from_rgb(80, 86, 98),
                guide: egui::Color32::from_rgb(20, 145, 195),
                ruler: egui::Color32::from_rgb(195, 50, 95),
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
                pipe: egui::Color32::from_rgb(125, 134, 152),
                guide: egui::Color32::from_rgb(75, 210, 255),
                ruler: egui::Color32::from_rgb(255, 105, 155),
            }
        }
    }
}

/// Compute 2D orientation angle in radians (world-aligned: `+local Y` = front/up,
/// positive angle = counter-clockwise, matching 3D `mat4_rot_z`).
/// Moving heads always reflect their physical base mounting (`orientation.yaw`),
/// never their `focus_point`, so the plot matches real-world truss orientation.
pub(super) fn fixture_plan_angle(f: &Fixture, proj: PlanProjection) -> f32 {
    if f.fixture_type == viz_core::FixtureType::MovingHead || f.is_atmospheric() {
        return match proj {
            PlanProjection::Top => f.orientation.yaw.to_radians(),
            PlanProjection::Front | PlanProjection::Side => {
                if f.orientation.roll.abs() > 90.0 {
                    std::f32::consts::PI
                } else {
                    0.0
                }
            }
        };
    }
    let p = proj.project([f.position.x, f.position.y, f.position.z]);
    let t = proj.project([f.focus_point.x, f.focus_point.y, f.focus_point.z]);
    let du = t[0] - p[0];
    let dv = t[1] - p[1];
    if du * du + dv * dv > 0.01 {
        dv.atan2(du) - std::f32::consts::FRAC_PI_2
    } else if proj == PlanProjection::Top {
        f.orientation.yaw.to_radians()
    } else {
        0.0
    }
}

/// Transform a world-aligned local 2D point (`+X` right, `+Y` up/front) rotated
/// counter-clockwise by `angle` (matching 3D `mat4_rot_z`) into screen coordinates.
pub(super) fn rot_pt(center: egui::Pos2, local: [f32; 2], angle: f32, scale: f32) -> egui::Pos2 {
    let (s, c) = angle.sin_cos();
    let wx = local[0] * c - local[1] * s;
    let wy = local[0] * s + local[1] * c;
    egui::pos2(center.x + wx * scale, center.y - wy * scale)
}

/// Unit vectors `(front, back, right_side)` in screen space (Y-down) for a fixture
/// oriented by `angle` radians (`+Y` local = front/lens, `-Y` local = back/rear).
pub(super) fn fixture_label_axes(angle: f32) -> (egui::Vec2, egui::Vec2, egui::Vec2) {
    let (s, c) = angle.sin_cos();
    let fwd = egui::vec2(-s, -c);
    let back = egui::vec2(s, c);
    let side = egui::vec2(c, -s);
    (fwd, back, side)
}

/// Place a horizontal label of `size` outside `clearance + pad` along unit `dir`
/// using exact box support distance so it never overlaps the fixture at any angle.
pub(super) fn oriented_label_center(
    pos: egui::Pos2,
    dir: egui::Vec2,
    clearance: f32,
    pad: f32,
    size: egui::Vec2,
) -> egui::Pos2 {
    let dist = clearance + pad + dir.x.abs() * (size.x * 0.5) + dir.y.abs() * (size.y * 0.5);
    pos + dir * dist
}

/// Draw a normalized USITT/DIN 2D fixture symbol centered at `center`, oriented by `angle`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_fixture_symbol(
    painter: &egui::Painter,
    shape: FixtureShape,
    center: egui::Pos2,
    angle: f32,
    size: f32,
    scale_xy: (f32, f32),
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let (body_s, barrel_s) = scale_xy;
    let thin = egui::Stroke::new((stroke.width * 0.65).max(0.7), stroke.color);
    let bold = egui::Stroke::new(stroke.width + 0.8, stroke.color);
    match shape {
        FixtureShape::Par64 => {
            draw_par64_symbol(
                painter,
                center,
                angle,
                size,
                beam_ratio,
                beam_rot_deg,
                fill,
                stroke,
            );
        }
        FixtureShape::Pinspot => {
            // Compact F1 (PAR 36 Pinspot): small rounded can (~0.62× PAR 64) + rear 6V transformer block
            let s = size * 0.64;
            let hw = 0.50f32;
            let rear_cy = -0.22f32;
            let front_y = 0.72f32;
            let mut body = Vec::with_capacity(11);
            body.push(rot_pt(center, [-hw, front_y], angle, s));
            for i in 0..=8 {
                let theta = std::f32::consts::PI + (i as f32 / 8.0) * std::f32::consts::PI;
                body.push(rot_pt(
                    center,
                    [theta.cos() * hw, rear_cy + theta.sin() * hw],
                    angle,
                    s,
                ));
            }
            body.push(rot_pt(center, [hw, front_y], angle, s));
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Rear 6V transformer box
            let tx = vec![
                rot_pt(center, [-0.42, -0.96], angle, s),
                rot_pt(center, [0.42, -0.96], angle, s),
                rot_pt(center, [0.42, -0.58], angle, s),
                rot_pt(center, [-0.42, -0.58], angle, s),
            ];
            painter.add(egui::Shape::convex_polygon(tx, fill, thin));
            // Front lens collar
            let f0 = rot_pt(center, [-0.58, front_y], angle, s);
            let f1 = rot_pt(center, [0.58, front_y], angle, s);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Beamlight => {
            // Vectorworks-style BT 250W / parabolic beamlight:
            // wide flared parabolic dish + rear 24V transformer box + front gel frame + central lamp shield
            let s = size * 1.04;
            let front_y = 0.56f32;
            let bowl_rx = 0.78f32;
            let bowl_ry = 0.88f32;
            let bowl_cy = front_y;
            let mut dish = Vec::with_capacity(14);
            for i in 0..=12 {
                let theta = std::f32::consts::PI + (i as f32 / 12.0) * std::f32::consts::PI;
                let px = theta.cos() * bowl_rx;
                let py = bowl_cy + theta.sin() * bowl_ry;
                dish.push(rot_pt(center, [px, py], angle, s));
            }
            painter.add(egui::Shape::convex_polygon(dish, fill, stroke));
            // Rear 24V transformer housing
            let tx = vec![
                rot_pt(center, [-0.46, -0.78], angle, s),
                rot_pt(center, [0.46, -0.78], angle, s),
                rot_pt(center, [0.46, -0.26], angle, s),
                rot_pt(center, [-0.46, -0.26], angle, s),
            ];
            painter.add(egui::Shape::convex_polygon(tx, fill, thin));
            // Central lamp-shield cap (parabolic secondary reflector that casts the dark spot)
            let cap_r = 0.22f32;
            let cap_cy = 0.24f32;
            let mut cap_prev = rot_pt(center, [-cap_r, cap_cy], angle, s);
            for i in 1..=6 {
                let t = i as f32 / 6.0;
                let theta = std::f32::consts::PI * (1.0 - t);
                let cur = rot_pt(
                    center,
                    [theta.cos() * cap_r, cap_cy + theta.sin() * cap_r * 0.75],
                    angle,
                    s,
                );
                painter.line_segment([cap_prev, cur], thin);
                cap_prev = cur;
            }
            let stem_a = rot_pt(center, [0.0, -0.26], angle, s);
            let stem_b = rot_pt(center, [0.0, cap_cy], angle, s);
            painter.line_segment([stem_a, stem_b], thin);
            // Front gel-frame bar
            let f0 = rot_pt(center, [-0.88, front_y + 0.14], angle, s);
            let f1 = rot_pt(center, [0.88, front_y + 0.14], angle, s);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Pc => {
            // USITT/DIN PC (scaled by wattage: 500W / 1kW / 2kW)
            let s = size * body_s;
            let body = vec![
                rot_pt(center, [-0.58, -0.78], angle, s),
                rot_pt(center, [0.58, -0.78], angle, s),
                rot_pt(center, [0.66, 0.56], angle, s),
                rot_pt(center, [-0.66, 0.56], angle, s),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            let steps = 8usize;
            let mut prev = rot_pt(center, [-0.54, 0.56], angle, s);
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                let lx = -0.54 + 1.08 * t;
                let ly = 0.56 + (t * std::f32::consts::PI).sin() * 0.24;
                let cur = rot_pt(center, [lx, ly], angle, s);
                painter.line_segment([prev, cur], stroke);
                prev = cur;
            }
            let f0 = rot_pt(center, [-0.76, 0.82], angle, s);
            let f1 = rot_pt(center, [0.76, 0.82], angle, s);
            painter.line_segment([f0, f1], bold);
            let c0 = rot_pt(center, [-0.54, 0.56], angle, s);
            let c1 = rot_pt(center, [0.54, 0.56], angle, s);
            painter.line_segment([c0, c1], thin);
        }
        FixtureShape::Fresnel => {
            // USITT/DIN Fresnel (scaled by wattage: 1kW / 5kW)
            let s = size * body_s;
            let body = vec![
                rot_pt(center, [-0.66, -0.72], angle, s),
                rot_pt(center, [0.66, -0.72], angle, s),
                rot_pt(center, [0.66, 0.62], angle, s),
                rot_pt(center, [-0.66, 0.62], angle, s),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            let rings: &[(f32, f32)] = if body_s > 1.25 {
                &[(0.02, 0.54), (0.20, 0.46), (0.38, 0.36), (0.54, 0.22)]
            } else {
                &[(0.14, 0.50), (0.34, 0.40), (0.52, 0.26)]
            };
            for &(y_off, half_w) in rings {
                let p0 = rot_pt(center, [-half_w, y_off], angle, s);
                let p1 = rot_pt(center, [half_w, y_off], angle, s);
                painter.line_segment([p0, p1], thin);
            }
            let f0 = rot_pt(center, [-0.80, 0.78], angle, s);
            let f1 = rot_pt(center, [0.80, 0.78], angle, s);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Profile => {
            // USITT/DIN Profile / Découpe (613SX/614SX 1kW vs 713SX/714SX 2kW; short vs long barrel)
            let bs = size * body_s;
            let barrel_tip = 0.14 + 0.88 * barrel_s;
            let rear = vec![
                rot_pt(center, [-0.42, -1.05], angle, bs),
                rot_pt(center, [0.42, -1.05], angle, bs),
                rot_pt(center, [0.56, -0.18], angle, bs),
                rot_pt(center, [-0.56, -0.18], angle, bs),
            ];
            painter.add(egui::Shape::convex_polygon(rear, fill, stroke));
            let gate = vec![
                rot_pt(center, [-0.58, -0.18], angle, bs),
                rot_pt(center, [0.58, -0.18], angle, bs),
                rot_pt(center, [0.58, 0.14], angle, bs),
                rot_pt(center, [-0.58, 0.14], angle, bs),
            ];
            painter.add(egui::Shape::convex_polygon(gate, fill, stroke));
            let sl0 = rot_pt(center, [-0.84, -0.02], angle, bs);
            let sl1 = rot_pt(center, [-0.58, -0.02], angle, bs);
            let sr0 = rot_pt(center, [0.58, -0.02], angle, bs);
            let sr1 = rot_pt(center, [0.84, -0.02], angle, bs);
            painter.line_segment([sl0, sl1], stroke);
            painter.line_segment([sr0, sr1], stroke);
            let barrel = vec![
                rot_pt(center, [-0.38, 0.14], angle, bs),
                rot_pt(center, [0.38, 0.14], angle, bs),
                rot_pt(center, [0.34, barrel_tip], angle, bs),
                rot_pt(center, [-0.34, barrel_tip], angle, bs),
            ];
            painter.add(egui::Shape::convex_polygon(barrel, fill, stroke));
            let g0 = rot_pt(center, [-0.54, barrel_tip + 0.06], angle, bs);
            let g1 = rot_pt(center, [0.54, barrel_tip + 0.06], angle, bs);
            painter.line_segment([g0, g1], bold);
        }
        FixtureShape::Cyc => {
            // Pro asymmetric Cycliode (ADB ACP 1001 style): wide trough + curved parabolic rear + asymmetric reflector ribs
            let steps = 8usize;
            let mut body = Vec::with_capacity(steps + 3);
            body.push(rot_pt(center, [-1.05, 0.48], angle, size));
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let lx = -1.05 + 2.10 * t;
                let ly = -0.34 - (t * std::f32::consts::PI).sin() * 0.28;
                body.push(rot_pt(center, [lx, ly], angle, size));
            }
            body.push(rot_pt(center, [1.05, 0.48], angle, size));
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Asymmetric internal reflector lines
            for y_off in [-0.14f32, 0.08, 0.28] {
                let p0 = rot_pt(center, [-0.88, y_off], angle, size);
                let p1 = rot_pt(center, [0.88, y_off], angle, size);
                painter.line_segment([p0, p1], thin);
            }
            // Bold front aperture / gel frame
            let f0 = rot_pt(center, [-1.12, 0.54], angle, size);
            let f1 = rot_pt(center, [1.12, 0.54], angle, size);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Fogger => {
            // Pro Smoke / Fog machine: rectangular chassis + rear fluid tank + front nozzle + 3 wavy plumes
            let body = vec![
                rot_pt(center, [-0.62, -0.92], angle, size),
                rot_pt(center, [0.62, -0.92], angle, size),
                rot_pt(center, [0.62, 0.58], angle, size),
                rot_pt(center, [-0.62, 0.58], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Rear fluid tank compartment
            let tank = vec![
                rot_pt(center, [-0.46, -0.82], angle, size),
                rot_pt(center, [0.46, -0.82], angle, size),
                rot_pt(center, [0.46, -0.28], angle, size),
                rot_pt(center, [-0.46, -0.28], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(tank, fill, thin));
            // Front tapered nozzle
            let nozzle = vec![
                rot_pt(center, [-0.24, 0.58], angle, size),
                rot_pt(center, [0.24, 0.58], angle, size),
                rot_pt(center, [0.14, 0.86], angle, size),
                rot_pt(center, [-0.14, 0.86], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(nozzle, fill, stroke));
            // 3 wavy smoke plumes ahead of nozzle
            for dx in [-0.30f32, 0.0, 0.30] {
                let p0 = rot_pt(center, [dx * 0.5, 0.94], angle, size);
                let p1 = rot_pt(center, [dx + 0.08, 1.12], angle, size);
                let p2 = rot_pt(center, [dx - 0.06, 1.30], angle, size);
                painter.line_segment([p0, p1], thin);
                painter.line_segment([p1, p2], thin);
            }
        }
        FixtureShape::Hazer => {
            // Pro Tour Hazer flight-case: compact square case + angled front vent louver + fine mist lines
            let body = vec![
                rot_pt(center, [-0.76, -0.76], angle, size),
                rot_pt(center, [0.76, -0.76], angle, size),
                rot_pt(center, [0.76, 0.64], angle, size),
                rot_pt(center, [-0.76, 0.64], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // Inner flight-case rim / fan grille
            let grille = vec![
                rot_pt(center, [-0.52, -0.10], angle, size),
                rot_pt(center, [0.52, -0.10], angle, size),
                rot_pt(center, [0.52, 0.48], angle, size),
                rot_pt(center, [-0.52, 0.48], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(grille, fill, thin));
            // Angled front air deflector
            let d0 = rot_pt(center, [-0.64, 0.64], angle, size);
            let d1 = rot_pt(center, [0.64, 0.64], angle, size);
            painter.line_segment([d0, d1], bold);
            // 3 parallel fine mist dashes ahead of deflector
            for y_off in [0.84f32, 1.02, 1.20] {
                let w = 0.38 + (y_off - 0.84) * 0.55;
                let m0 = rot_pt(center, [-w, y_off], angle, size);
                let m1 = rot_pt(center, [w, y_off], angle, size);
                painter.line_segment([m0, m1], thin);
            }
        }
        FixtureShape::Blinder4 => {
            // Pro 4-Lite Blinder: wide flat housing divided into 4 PAR-36 cells + thick front face
            let body = vec![
                rot_pt(center, [-1.05, -0.46], angle, size),
                rot_pt(center, [1.05, -0.46], angle, size),
                rot_pt(center, [1.05, 0.46], angle, size),
                rot_pt(center, [-1.05, 0.46], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            // 3 vertical cell dividers (4 cells across) + center horizontal seam
            for x in [-0.525f32, 0.0, 0.525] {
                let p0 = rot_pt(center, [x, -0.46], angle, size);
                let p1 = rot_pt(center, [x, 0.46], angle, size);
                painter.line_segment([p0, p1], thin);
            }
            let h0 = rot_pt(center, [-1.05, 0.0], angle, size);
            let h1 = rot_pt(center, [1.05, 0.0], angle, size);
            painter.line_segment([h0, h1], thin);
            let f0 = rot_pt(center, [-1.05, 0.46], angle, size);
            let f1 = rot_pt(center, [1.05, 0.46], angle, size);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::LedBar => {
            // Pro 1m Linear LED Bar: slim elongated batten + 6 circular LED emitter dots + end brackets
            let body = vec![
                rot_pt(center, [-1.55, -0.26], angle, size),
                rot_pt(center, [1.55, -0.26], angle, size),
                rot_pt(center, [1.55, 0.26], angle, size),
                rot_pt(center, [-1.55, 0.26], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(body, fill, stroke));
            let cell_r = (size * 0.14).max(1.2);
            for i in 0..6 {
                let lx = -1.25 + (i as f32) * 0.50;
                let c = rot_pt(center, [lx, 0.02], angle, size);
                painter.circle_stroke(c, cell_r, thin);
            }
            // Front lens edge
            let f0 = rot_pt(center, [-1.55, 0.26], angle, size);
            let f1 = rot_pt(center, [1.55, 0.26], angle, size);
            painter.line_segment([f0, f1], bold);
        }
        FixtureShape::Strobe => {
            // Pro Strobe: wide rectangular chassis + thick front + centered 3-segment lightning bolt
            let pts = vec![
                rot_pt(center, [-1.05, -0.48], angle, size),
                rot_pt(center, [1.05, -0.48], angle, size),
                rot_pt(center, [1.05, 0.48], angle, size),
                rot_pt(center, [-1.05, 0.48], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let f0 = rot_pt(center, [-1.05, 0.48], angle, size);
            let f1 = rot_pt(center, [1.05, 0.48], angle, size);
            painter.line_segment([f0, f1], bold);
            // Lightning bolt zigzag inside housing
            let z0 = rot_pt(center, [-0.18, -0.32], angle, size);
            let z1 = rot_pt(center, [0.16, -0.02], angle, size);
            let z2 = rot_pt(center, [-0.12, 0.04], angle, size);
            let z3 = rot_pt(center, [0.22, 0.34], angle, size);
            painter.line_segment([z0, z1], stroke);
            painter.line_segment([z1, z2], stroke);
            painter.line_segment([z2, z3], stroke);
        }
        FixtureShape::MovingHead => {
            let b = 0.85;
            let base_pts = vec![
                rot_pt(center, [-b, -b], angle, size),
                rot_pt(center, [b, -b], angle, size),
                rot_pt(center, [b, b], angle, size),
                rot_pt(center, [-b, b], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(base_pts, fill, stroke));
            // Rear LCD / DMX connector bar at -local Y (rigging alignment reference)
            let lcd_pts = vec![
                rot_pt(center, [-0.40, -b], angle, size),
                rot_pt(center, [0.40, -b], angle, size),
                rot_pt(center, [0.40, -b + 0.22], angle, size),
                rot_pt(center, [-0.40, -b + 0.22], angle, size),
            ];
            painter.add(egui::Shape::convex_polygon(lcd_pts, fill, thin));
            painter.circle_filled(center, size * 0.56, fill);
            painter.circle_stroke(center, size * 0.56, stroke);
            // Prominent FRONT arrow at +local Y (+Tilt direction)
            let tip = rot_pt(center, [0.0, 1.15], angle, size);
            let l = rot_pt(center, [-0.30, 0.62], angle, size);
            let r = rot_pt(center, [0.30, 0.62], angle, size);
            painter.add(egui::Shape::convex_polygon(
                vec![l, tip, r],
                stroke.color,
                stroke,
            ));
        }
        FixtureShape::LedPar => {
            let mut pts = Vec::with_capacity(8);
            for i in 0..8 {
                let a = (i as f32 + 0.5) * std::f32::consts::TAU / 8.0;
                pts.push(rot_pt(
                    center,
                    [a.cos() * 0.85, a.sin() * 0.85],
                    angle,
                    size,
                ));
            }
            painter.add(egui::Shape::convex_polygon(pts, fill, stroke));
            let p0 = rot_pt(center, [-0.55, 0.65], angle, size);
            let p1 = rot_pt(center, [0.55, 0.65], angle, size);
            painter.line_segment([p0, p1], bold);
        }
        FixtureShape::Laser => {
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
        FixtureShape::Generic => {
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

/// USITT / Vectorworks Spotlight 2D PAR 64 symbol:
/// rounded semicircular rear cap, parallel barrel sides, protruding flat gel-frame bar,
/// and an optional ovality axis indicator when `beam_ratio > 1.05`.
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_par64_symbol(
    painter: &egui::Painter,
    center: egui::Pos2,
    angle: f32,
    size: f32,
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let half_w = 0.56f32;
    let rear_cy = -0.36f32;
    let front_y = 0.78f32;

    // 1. Barrel + semicircular rear cap (convex polygon)
    let arc_steps = 10usize;
    let mut body = Vec::with_capacity(arc_steps + 3);
    body.push(rot_pt(center, [-half_w, front_y], angle, size));
    for i in 0..=arc_steps {
        let theta = std::f32::consts::PI + (i as f32 / arc_steps as f32) * std::f32::consts::PI;
        let lx = theta.cos() * half_w;
        let ly = rear_cy + theta.sin() * half_w;
        body.push(rot_pt(center, [lx, ly], angle, size));
    }
    body.push(rot_pt(center, [half_w, front_y], angle, size));
    painter.add(egui::Shape::convex_polygon(body, fill, stroke));

    // 2. Rear cap seam line separating dome from barrel
    let thin = egui::Stroke::new((stroke.width * 0.65).max(0.7), stroke.color);
    let seam_l = rot_pt(center, [-half_w, rear_cy], angle, size);
    let seam_r = rot_pt(center, [half_w, rear_cy], angle, size);
    painter.line_segment([seam_l, seam_r], thin);

    // 3. Protruding square gel-frame holder (wider than barrel, ~245 mm vs 220 mm)
    let frame_w = 0.74f32;
    let frame_pts = vec![
        rot_pt(center, [-frame_w, front_y], angle, size),
        rot_pt(center, [frame_w, front_y], angle, size),
        rot_pt(center, [frame_w, front_y + 0.18], angle, size),
        rot_pt(center, [-frame_w, front_y + 0.18], angle, size),
    ];
    painter.add(egui::Shape::convex_polygon(frame_pts, fill, stroke));

    // 4. Ovality major-axis indicator inside barrel when elliptical
    if beam_ratio > 1.05 && size >= 6.5 {
        let rot_rad = beam_rot_deg.to_radians();
        let (sr, cr) = rot_rad.sin_cos();
        let axis_r = 0.34f32;
        let cy_bar = 0.18f32;
        let a0 = rot_pt(center, [-sr * axis_r, cy_bar + cr * axis_r], angle, size);
        let a1 = rot_pt(center, [sr * axis_r, cy_bar - cr * axis_r], angle, size);
        painter.line_segment([a0, a1], thin);
    }
}

pub(super) fn format_dmx_address(f: &Fixture) -> Option<String> {
    let addr = f.address?;
    if f.virtual_patch {
        None
    } else {
        Some(format!("{}.{:03}", addr.universe, addr.channel))
    }
}

pub(super) fn draw_dashed_line(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    stroke: egui::Stroke,
    dash_px: f32,
    gap_px: f32,
) {
    let delta = b - a;
    let len = delta.length();
    if len < 1.0 {
        return;
    }
    let dir = delta / len;
    let step = (dash_px + gap_px).max(2.0);
    let mut t = 0.0;
    while t < len {
        let t1 = (t + dash_px).min(len);
        painter.line_segment([a + dir * t, a + dir * t1], stroke);
        t += step;
    }
}

pub(super) fn proj_cache_idx(proj: PlanProjection) -> u8 {
    match proj {
        PlanProjection::Top => 0,
        PlanProjection::Front => 1,
        PlanProjection::Side => 2,
    }
}

/// Minimum `pixels_per_meter` zoom level to draw detailed GDTF SVG polylines.
/// Below this threshold, only the filled outer hull + outline is drawn (LOD).
pub(super) const GDTF_SVG_LOD_MIN_PPM: f32 = 18.0;
/// Minimum zoom to draw primary channel badges (`18..32` = channel only; `>= 32` = all labels).
pub(super) const LABEL_PRIMARY_MIN_PPM: f32 = 18.0;
pub(super) const LABEL_DETAIL_MIN_PPM: f32 = 32.0;

#[inline]
pub(super) fn should_draw_primary_labels(ppm: f32) -> bool {
    ppm >= LABEL_PRIMARY_MIN_PPM
}

#[inline]
pub(super) fn should_draw_detail_labels(ppm: f32, is_selected: bool) -> bool {
    ppm >= LABEL_DETAIL_MIN_PPM || (is_selected && ppm >= LABEL_PRIMARY_MIN_PPM)
}

#[inline]
pub(super) fn paint_cached_galley(
    painter: &egui::Painter,
    anchor: egui::Pos2,
    align: egui::Align2,
    galley: &Arc<egui::Galley>,
    fallback_color: egui::Color32,
) {
    let pos = align.anchor_size(anchor, galley.size()).min;
    painter.galley(pos, Arc::clone(galley), fallback_color);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum GdtfSvgStrokeMode {
    /// Draw full SVG polylines on CPU via `egui::Painter` (selected/dragged fixtures & large previews).
    CpuStrokes,
    /// Draw pre-decimated structural SVG polylines (<=180 segments) for fast, accurate thumbnails.
    ThumbStrokes,
    /// Fill outer hull only; static SVG polylines are rendered by the GPU display list.
    GpuBatched,
    /// Zoomed-out LOD: draw filled outer hull with outer border, skip internal SVG lines.
    LodOutlineOnly,
}

/// Select the optimal CPU SVG stroke mode based on real screen extent in pixels
/// (used by thumbnails, legend icons, and insert ghosts).
pub(super) fn select_cpu_gdtf_svg_mode(fp: &ModelFootprint2D, ppm: f32) -> GdtfSvgStrokeMode {
    let extent_px = fp.max_extent_m().max(0.05) * ppm;
    if extent_px < 10.0 {
        return GdtfSvgStrokeMode::LodOutlineOnly;
    }
    if extent_px < 48.0 && !fp.thumb_strokes.is_empty() {
        return GdtfSvgStrokeMode::ThumbStrokes;
    }
    GdtfSvgStrokeMode::CpuStrokes
}

/// Resolve and cache a GDTF 2D footprint for `(gdtf_id, proj)` on demand.
pub(super) fn resolve_cached_footprint<'a>(
    footprint_cache: &'a mut HashMap<(String, u8), Option<ModelFootprint2D>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    gdtf_id: &str,
    model_quality: FixtureModelQuality,
    proj: PlanProjection,
) -> Option<&'a ModelFootprint2D> {
    let cache_key = (gdtf_id.to_string(), proj_cache_idx(proj));
    if !footprint_cache.contains_key(&cache_key) {
        let model = fixture_models
            .get(&(gdtf_id.to_string(), model_quality))
            .or_else(|| fixture_models.get(&(gdtf_id.to_string(), FixtureModelQuality::Standard)));
        if let Some(m) = model {
            footprint_cache.insert(cache_key.clone(), compute_model_footprint(m, proj));
        }
    }
    footprint_cache.get(&cache_key).and_then(|opt| opt.as_ref())
}

pub(super) fn draw_gdtf_footprint_2d(
    painter: &egui::Painter,
    fp: &ModelFootprint2D,
    center: egui::Pos2,
    angle: f32,
    ppm: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let mode = select_cpu_gdtf_svg_mode(fp, ppm);
    draw_gdtf_footprint_2d_with_mode(painter, fp, center, angle, ppm, fill, stroke, mode);
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_gdtf_footprint_2d_with_mode(
    painter: &egui::Painter,
    fp: &ModelFootprint2D,
    center: egui::Pos2,
    angle: f32,
    ppm: f32,
    fill: egui::Color32,
    stroke: egui::Stroke,
    svg_mode: GdtfSvgStrokeMode,
) {
    let to_screen = |uv: [f32; 2]| -> egui::Pos2 { rot_pt(center, uv, angle, ppm) };
    let outer: Vec<egui::Pos2> = fp.outline.iter().copied().map(to_screen).collect();
    if fp.svg_strokes.is_empty() {
        if outer.len() >= 3 {
            painter.add(egui::Shape::convex_polygon(outer, fill, stroke));
        }
        if fp.head_outline.len() >= 3 && svg_mode != GdtfSvgStrokeMode::LodOutlineOnly {
            let inner: Vec<egui::Pos2> = fp.head_outline.iter().copied().map(to_screen).collect();
            let inner_stroke = egui::Stroke::new((stroke.width * 0.75).max(0.8), stroke.color);
            painter.add(egui::Shape::convex_polygon(
                inner,
                egui::Color32::TRANSPARENT,
                inner_stroke,
            ));
        }
        let front_r = fp.max_v.max(0.10);
        let p0 = rot_pt(center, [0.0, front_r * 0.75], angle, ppm);
        let p1 = rot_pt(center, [0.0, front_r * 1.15], angle, ppm);
        painter.line_segment([p0, p1], stroke);
    } else {
        // Niveau 1: DMX/gel fill on outer hull + official GDTF 2D SVG polylines.
        if outer.len() >= 3 {
            let hull_stroke = if svg_mode == GdtfSvgStrokeMode::LodOutlineOnly {
                stroke
            } else {
                egui::Stroke::NONE
            };
            painter.add(egui::Shape::convex_polygon(outer, fill, hull_stroke));
        }
        let strokes_to_draw = match svg_mode {
            GdtfSvgStrokeMode::CpuStrokes => Some(fp.svg_strokes.as_slice()),
            GdtfSvgStrokeMode::ThumbStrokes => Some(if fp.thumb_strokes.is_empty() {
                fp.svg_strokes.as_slice()
            } else {
                fp.thumb_strokes.as_slice()
            }),
            GdtfSvgStrokeMode::GpuBatched | GdtfSvgStrokeMode::LodOutlineOnly => None,
        };
        if let Some(strokes) = strokes_to_draw {
            // Draw individual segments (instead of Shape::line/closed_line) to avoid
            // unclamped miter-join spikes on 180° hairpin paths from CAD/Illustrator SVGs.
            let svg_stroke = egui::Stroke::new((stroke.width * 0.85).max(0.8), stroke.color);
            for poly in strokes {
                let pts: Vec<egui::Pos2> = poly.points.iter().copied().map(to_screen).collect();
                for seg in pts.windows(2) {
                    painter.line_segment([seg[0], seg[1]], svg_stroke);
                }
                if poly.closed && pts.len() >= 3 {
                    painter.line_segment([pts[pts.len() - 1], pts[0]], svg_stroke);
                }
            }
        }
    }
}

/// Build the world-space 2D GPU line vertex list for all static (unselected, non-dragged)
/// fixtures that have GDTF 2D SVG strokes.
#[allow(clippy::too_many_arguments)]
pub(super) fn build_fixture_svg_strokes_gpu(
    patch: &Patch,
    proj: PlanProjection,
    settings: &PlanSettings,
    symbol_stroke: egui::Color32,
    footprint_cache: &HashMap<(String, u8), Option<ModelFootprint2D>>,
    selected_fixtures: &[String],
    dragging_group: Option<&DragGroupState>,
) -> Vec<viz_render::PlanLineVertex> {
    let mut verts = Vec::new();
    if !settings.use_gdtf_symbols {
        return verts;
    }
    let proj_idx = proj_cache_idx(proj);
    let plot_only_col = egui::Color32::from_rgb(50, 145, 165);
    for f in &patch.fixtures {
        if !f.placed {
            continue;
        }
        if selected_fixtures.iter().any(|id| id == &f.id) {
            continue;
        }
        if dragging_group.is_some_and(|g| g.position_of(&f.id).is_some()) {
            continue;
        }
        let fix_st = patch.resolve_layer(
            f.effective_layer(),
            &settings.active_layer,
            settings.layer_options,
        );
        if !fix_st.visible {
            continue;
        }
        let Some(gdtf) = f.gdtf.as_deref() else {
            continue;
        };
        let Some(fp) = footprint_cache
            .get(&(gdtf.to_string(), proj_idx))
            .and_then(|opt| opt.as_ref())
        else {
            continue;
        };
        if fp.svg_strokes.is_empty() {
            continue;
        }
        let mut col = if f.channel.is_none() {
            plot_only_col
        } else {
            symbol_stroke
        };
        if fix_st.alpha < 0.99 {
            col = col.gamma_multiply(fix_st.alpha);
        }
        let rgba = col.to_array();
        let [fu, fv] = proj.project([f.position.x, f.position.y, f.position.z]);
        let angle = fixture_plan_angle(f, proj);
        let (s, c) = angle.sin_cos();
        let to_world = |local: [f32; 2]| -> [f32; 2] {
            [
                fu + local[0] * c - local[1] * s,
                fv + local[0] * s + local[1] * c,
            ]
        };
        for poly in &fp.svg_strokes {
            for seg in poly.points.windows(2) {
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(seg[0]),
                    rgba,
                ));
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(seg[1]),
                    rgba,
                ));
            }
            if poly.closed && poly.points.len() >= 3 {
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(poly.points[poly.points.len() - 1]),
                    rgba,
                ));
                verts.push(viz_render::PlanLineVertex::from_rgba_u8(
                    to_world(poly.points[0]),
                    rgba,
                ));
            }
        }
    }
    verts
}

/// Paint a centered, auto-fitted 2D CAD symbol thumbnail for a catalog entry inside `rect`.
#[allow(clippy::too_many_arguments)]
pub fn draw_fixture_thumbnail(
    painter: &egui::Painter,
    rect: egui::Rect,
    entry: &CatalogEntry,
    footprint_cache: &mut HashMap<(String, u8), Option<ModelFootprint2D>>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    use_gdtf_symbols: bool,
    fill: egui::Color32,
    stroke: egui::Stroke,
) {
    let preview = entry.preview_fixture();
    let proj = PlanProjection::Top;
    let angle = fixture_plan_angle(&preview, proj);
    let center = rect.center();
    let clipped = painter.with_clip_rect(rect);

    let gdtf_fp = if use_gdtf_symbols {
        preview.gdtf.as_deref().and_then(|g| {
            resolve_cached_footprint(footprint_cache, fixture_models, g, model_quality, proj)
        })
    } else {
        None
    };

    if let Some(fp) = gdtf_fp {
        let max_ext = fp.max_extent_m().max(0.12);
        let ppm = (rect.size().min_elem() * 0.36) / max_ext;
        draw_gdtf_footprint_2d(&clipped, fp, center, angle, ppm, fill, stroke);
        if preview.fixture_type == viz_core::FixtureType::MovingHead {
            let arrow_r = max_ext * ppm;
            let tip = rot_pt(center, [0.0, 1.20], angle, arrow_r);
            let l = rot_pt(center, [-0.20, 0.90], angle, arrow_r);
            let r = rot_pt(center, [0.20, 0.90], angle, arrow_r);
            clipped.add(egui::Shape::convex_polygon(
                vec![l, tip, r],
                stroke.color,
                stroke,
            ));
        }
    } else {
        let shape = preview.shape();
        let pscale = preview.physical_scale();
        let max_scale = pscale.0.max(pscale.1).max(1.0);
        let base_factor = if matches!(shape, FixtureShape::LedBar) {
            0.22
        } else {
            0.34
        };
        let sym_size = ((rect.size().min_elem() * base_factor) / max_scale).max(4.0);
        draw_fixture_symbol(
            &clipped,
            shape,
            center,
            angle,
            sym_size,
            pscale,
            preview.beam_ratio,
            preview.beam_rotation,
            fill,
            stroke,
        );
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_ghost_fixture(
    painter: &egui::Painter,
    preview_fix: Option<&Fixture>,
    gdtf_fp: Option<&ModelFootprint2D>,
    center: egui::Pos2,
    angle: f32,
    ppm: f32,
    sym_size: f32,
    proj: PlanProjection,
) {
    let cyan = egui::Color32::from_rgb(50, 145, 165);
    let fill = egui::Color32::from_rgba_unmultiplied(50, 145, 165, 55);
    let stroke = egui::Stroke::new(1.4, cyan);
    if let Some(fp) = gdtf_fp {
        draw_gdtf_footprint_2d(painter, fp, center, angle, ppm, fill, stroke);
        if preview_fix.is_some_and(|f| f.fixture_type == viz_core::FixtureType::MovingHead)
            && proj == PlanProjection::Top
        {
            let arrow_r = (fp.max_extent_m() * ppm).max(sym_size);
            let tip = rot_pt(center, [0.0, 1.22], angle, arrow_r);
            let l = rot_pt(center, [-0.20, 0.92], angle, arrow_r);
            let r = rot_pt(center, [0.20, 0.92], angle, arrow_r);
            painter.add(egui::Shape::convex_polygon(vec![l, tip, r], cyan, stroke));
        }
    } else if let Some(pf) = preview_fix {
        let pscale = pf.physical_scale();
        draw_fixture_symbol(
            painter,
            pf.shape(),
            center,
            angle,
            sym_size,
            pscale,
            pf.beam_ratio,
            pf.beam_rotation,
            fill,
            stroke,
        );
    } else {
        painter.circle_filled(center, sym_size * 0.85, fill);
        painter.circle_stroke(center, sym_size * 0.85, stroke);
    }
    painter.line_segment(
        [
            center + egui::vec2(-5.0, 0.0),
            center + egui::vec2(5.0, 0.0),
        ],
        stroke,
    );
    painter.line_segment(
        [
            center + egui::vec2(0.0, -5.0),
            center + egui::vec2(0.0, 5.0),
        ],
        stroke,
    );
}
