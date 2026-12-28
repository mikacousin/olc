//! Vector symbol drawing and pipe clustering for PDF/SVG export.

use viz_core::{Fixture, FixtureShape};

use crate::footprint::ModelFootprint2D;
use crate::{PlanProjection, VectorCanvas};

pub(crate) struct ExportPipe {
    pub(crate) y: f32,
    pub(crate) z: f32,
    pub(crate) x_min: f32,
    pub(crate) x_max: f32,
}

pub(crate) fn detect_pipes(fixtures: &[Fixture]) -> Vec<ExportPipe> {
    struct Cluster {
        sum_y: f32,
        sum_z: f32,
        x_min: f32,
        x_max: f32,
        count: usize,
    }
    let mut clusters: Vec<Cluster> = Vec::new();
    for f in fixtures {
        if f.position.z <= 1.0 {
            continue;
        }
        let mut matched = false;
        for c in &mut clusters {
            let ay = c.sum_y / c.count as f32;
            let az = c.sum_z / c.count as f32;
            if (f.position.y - ay).abs() <= 0.15 && (f.position.z - az).abs() <= 0.25 {
                c.sum_y += f.position.y;
                c.sum_z += f.position.z;
                c.x_min = c.x_min.min(f.position.x);
                c.x_max = c.x_max.max(f.position.x);
                c.count += 1;
                matched = true;
                break;
            }
        }
        if !matched {
            clusters.push(Cluster {
                sum_y: f.position.y,
                sum_z: f.position.z,
                x_min: f.position.x,
                x_max: f.position.x,
                count: 1,
            });
        }
    }
    clusters
        .into_iter()
        .filter(|c| c.count >= 2 && (c.x_max - c.x_min) >= 0.2)
        .map(|c| ExportPipe {
            y: c.sum_y / c.count as f32,
            z: c.sum_z / c.count as f32,
            x_min: c.x_min - 0.45,
            x_max: c.x_max + 0.45,
        })
        .collect()
}

pub(crate) fn fixture_angle_deg(f: &Fixture, proj: PlanProjection) -> f32 {
    if f.fixture_type == viz_core::FixtureType::MovingHead || f.is_atmospheric() {
        return match proj {
            PlanProjection::Top => f.orientation.yaw,
            PlanProjection::Front | PlanProjection::Side => {
                if f.orientation.roll.abs() > 90.0 {
                    180.0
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
        dv.atan2(du).to_degrees() - 90.0
    } else if proj == PlanProjection::Top {
        f.orientation.yaw
    } else {
        0.0
    }
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_symbol<C: VectorCanvas>(
    canvas: &mut C,
    shape: FixtureShape,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    r: f32,
    scale_xy: (f32, f32),
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: &str,
) {
    if shape == FixtureShape::Par64 {
        draw_par64_symbol(canvas, cx, cy, angle_deg, r, beam_ratio, beam_rot_deg, fill);
        return;
    }
    let (body_s, barrel_s) = scale_xy;
    canvas.push_local(cx, cy, angle_deg);
    match shape {
        FixtureShape::Par64 => unreachable!(),
        FixtureShape::Pinspot => {
            let s = r * 0.64;
            let hw = s * 0.50;
            let rear_cy = -s * 0.22;
            let front_y = s * 0.72;
            let mut body = Vec::with_capacity(11);
            body.push((-hw, front_y));
            for i in 0..=8 {
                let theta = std::f32::consts::PI + (i as f32 / 8.0) * std::f32::consts::PI;
                body.push((theta.cos() * hw, rear_cy + theta.sin() * hw));
            }
            body.push((hw, front_y));
            canvas.polygon(&body, Some(fill), Some(("#1c1e24", 0.35)), true);
            canvas.local_rect(
                -s * 0.42,
                -s * 0.96,
                s * 0.84,
                s * 0.38,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.local_line(-s * 0.58, front_y, s * 0.58, front_y, "#1c1e24", 0.45);
        }
        FixtureShape::Beamlight => {
            // Vectorworks-style BT 250W / parabolic beamlight
            let s = r * 1.04;
            let front_y = s * 0.56;
            let bowl_rx = s * 0.78;
            let bowl_ry = s * 0.88;
            let mut dish = Vec::with_capacity(13);
            for i in 0..=12 {
                let theta = std::f32::consts::PI + (i as f32 / 12.0) * std::f32::consts::PI;
                dish.push((theta.cos() * bowl_rx, front_y + theta.sin() * bowl_ry));
            }
            canvas.polygon(&dish, Some(fill), Some(("#1c1e24", 0.35)), true);
            // Rear 24V transformer box
            canvas.local_rect(
                -s * 0.46,
                -s * 0.78,
                s * 0.92,
                s * 0.52,
                Some(fill),
                Some(("#1c1e24", 0.24)),
            );
            // Central lamp-shield cap + stem
            let cap_r = s * 0.22;
            let cap_cy = s * 0.24;
            let mut prev = (-cap_r, cap_cy);
            for i in 1..=6 {
                let t = i as f32 / 6.0;
                let theta = std::f32::consts::PI * (1.0 - t);
                let cur = (theta.cos() * cap_r, cap_cy + theta.sin() * cap_r * 0.75);
                canvas.local_line(prev.0, prev.1, cur.0, cur.1, "#1c1e24", 0.24);
                prev = cur;
            }
            canvas.local_line(0.0, -s * 0.26, 0.0, cap_cy, "#1c1e24", 0.22);
            // Front gel-frame bar
            canvas.local_line(
                -s * 0.88,
                front_y + s * 0.14,
                s * 0.88,
                front_y + s * 0.14,
                "#1c1e24",
                0.45,
            );
        }
        FixtureShape::Pc => {
            let s = r * body_s;
            canvas.polygon(
                &[
                    (-s * 0.58, -s * 0.78),
                    (s * 0.58, -s * 0.78),
                    (s * 0.66, s * 0.56),
                    (-s * 0.66, s * 0.56),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
            let steps = 8usize;
            let mut prev = (-s * 0.54, s * 0.56);
            for i in 1..=steps {
                let t = i as f32 / steps as f32;
                let cur = (
                    -s * 0.54 + s * 1.08 * t,
                    s * 0.56 + (t * std::f32::consts::PI).sin() * s * 0.24,
                );
                canvas.local_line(prev.0, prev.1, cur.0, cur.1, "#1c1e24", 0.32);
                prev = cur;
            }
            canvas.local_line(-s * 0.76, s * 0.82, s * 0.76, s * 0.82, "#1c1e24", 0.45);
        }
        FixtureShape::Fresnel => {
            let s = r * body_s;
            canvas.local_rect(
                -s * 0.66,
                -s * 0.72,
                s * 1.32,
                s * 1.34,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            let rings: &[(f32, f32)] = if body_s > 1.25 {
                &[(0.02, 0.54), (0.20, 0.46), (0.38, 0.36), (0.54, 0.22)]
            } else {
                &[(0.14, 0.50), (0.34, 0.40), (0.52, 0.26)]
            };
            for &(y_off, half_w) in rings {
                canvas.local_line(
                    -s * half_w,
                    s * y_off,
                    s * half_w,
                    s * y_off,
                    "#1c1e24",
                    0.22,
                );
            }
            canvas.local_line(-s * 0.80, s * 0.78, s * 0.80, s * 0.78, "#1c1e24", 0.45);
        }
        FixtureShape::Profile => {
            let bs = r * body_s;
            let barrel_tip = 0.14 + 0.88 * barrel_s;
            canvas.polygon(
                &[
                    (-bs * 0.42, -bs * 1.05),
                    (bs * 0.42, -bs * 1.05),
                    (bs * 0.56, -bs * 0.18),
                    (-bs * 0.56, -bs * 0.18),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
            canvas.local_rect(
                -bs * 0.58,
                -bs * 0.18,
                bs * 1.16,
                bs * 0.32,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_line(
                -bs * 0.84,
                -bs * 0.02,
                -bs * 0.58,
                -bs * 0.02,
                "#1c1e24",
                0.30,
            );
            canvas.local_line(
                bs * 0.58,
                -bs * 0.02,
                bs * 0.84,
                -bs * 0.02,
                "#1c1e24",
                0.30,
            );
            canvas.polygon(
                &[
                    (-bs * 0.38, bs * 0.14),
                    (bs * 0.38, bs * 0.14),
                    (bs * 0.34, bs * barrel_tip),
                    (-bs * 0.34, bs * barrel_tip),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
            canvas.local_line(
                -bs * 0.54,
                bs * (barrel_tip + 0.06),
                bs * 0.54,
                bs * (barrel_tip + 0.06),
                "#1c1e24",
                0.45,
            );
        }
        FixtureShape::Cyc => {
            let steps = 8usize;
            let mut body = Vec::with_capacity(steps + 3);
            body.push((-r * 1.05, r * 0.48));
            for i in 0..=steps {
                let t = i as f32 / steps as f32;
                let lx = -1.05 + 2.10 * t;
                let ly = -0.34 - (t * std::f32::consts::PI).sin() * 0.28;
                body.push((r * lx, r * ly));
            }
            body.push((r * 1.05, r * 0.48));
            canvas.polygon(&body, Some(fill), Some(("#1c1e24", 0.35)), true);
            for y_off in [-0.14f32, 0.08, 0.28] {
                canvas.local_line(-r * 0.88, r * y_off, r * 0.88, r * y_off, "#1c1e24", 0.22);
            }
            canvas.local_line(-r * 1.12, r * 0.54, r * 1.12, r * 0.54, "#1c1e24", 0.45);
        }
        FixtureShape::Fogger => {
            canvas.local_rect(
                -r * 0.62,
                -r * 0.92,
                r * 1.24,
                r * 1.50,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_rect(
                -r * 0.46,
                -r * 0.82,
                r * 0.92,
                r * 0.54,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.polygon(
                &[
                    (-r * 0.24, r * 0.58),
                    (r * 0.24, r * 0.58),
                    (r * 0.14, r * 0.86),
                    (-r * 0.14, r * 0.86),
                ],
                Some(fill),
                Some(("#1c1e24", 0.32)),
                true,
            );
            for dx in [-0.30f32, 0.0, 0.30] {
                canvas.local_line(
                    r * dx * 0.5,
                    r * 0.94,
                    r * (dx + 0.08),
                    r * 1.12,
                    "#1c1e24",
                    0.22,
                );
                canvas.local_line(
                    r * (dx + 0.08),
                    r * 1.12,
                    r * (dx - 0.06),
                    r * 1.30,
                    "#1c1e24",
                    0.22,
                );
            }
        }
        FixtureShape::Hazer => {
            canvas.local_rect(
                -r * 0.76,
                -r * 0.76,
                r * 1.52,
                r * 1.40,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_rect(
                -r * 0.52,
                -r * 0.10,
                r * 1.04,
                r * 0.58,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.local_line(-r * 0.64, r * 0.64, r * 0.64, r * 0.64, "#1c1e24", 0.45);
            for y_off in [0.84f32, 1.02, 1.20] {
                let w = 0.38 + (y_off - 0.84) * 0.55;
                canvas.local_line(-r * w, r * y_off, r * w, r * y_off, "#1c1e24", 0.22);
            }
        }
        FixtureShape::Blinder4 => {
            canvas.local_rect(
                -r * 1.05,
                -r * 0.46,
                r * 2.10,
                r * 0.92,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            for x in [-0.525f32, 0.0, 0.525] {
                canvas.local_line(r * x, -r * 0.46, r * x, r * 0.46, "#1c1e24", 0.22);
            }
            canvas.local_line(-r * 1.05, 0.0, r * 1.05, 0.0, "#1c1e24", 0.22);
            canvas.local_line(-r * 1.05, r * 0.46, r * 1.05, r * 0.46, "#1c1e24", 0.45);
        }
        FixtureShape::LedBar => {
            canvas.local_rect(
                -r * 1.55,
                -r * 0.26,
                r * 3.10,
                r * 0.52,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            for i in 0..6 {
                let lx = -1.25 + (i as f32) * 0.50;
                canvas.circle(
                    r * lx,
                    r * 0.02,
                    r * 0.14,
                    None,
                    Some(("#1c1e24", 0.22)),
                    true,
                );
            }
            canvas.local_line(-r * 1.55, r * 0.26, r * 1.55, r * 0.26, "#1c1e24", 0.45);
        }
        FixtureShape::Strobe => {
            canvas.local_rect(
                -r * 1.05,
                -r * 0.48,
                r * 2.10,
                r * 0.96,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.local_line(-r * 1.05, r * 0.48, r * 1.05, r * 0.48, "#1c1e24", 0.45);
            canvas.local_line(-r * 0.18, -r * 0.32, r * 0.16, -r * 0.02, "#1c1e24", 0.28);
            canvas.local_line(r * 0.16, -r * 0.02, -r * 0.12, r * 0.04, "#1c1e24", 0.28);
            canvas.local_line(-r * 0.12, r * 0.04, r * 0.22, r * 0.34, "#1c1e24", 0.28);
        }
        FixtureShape::MovingHead => {
            let s = r * 0.85;
            canvas.local_rect(
                -s,
                -s,
                s * 2.0,
                s * 2.0,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            // Rear LCD / connector bar (-local Y)
            canvas.local_rect(
                -r * 0.40,
                -s,
                r * 0.80,
                r * 0.22,
                Some(fill),
                Some(("#1c1e24", 0.22)),
            );
            canvas.circle(0.0, 0.0, r * 0.52, None, Some(("#1c1e24", 0.30)), true);
            // Prominent FRONT triangle (+local Y = +Tilt direction)
            canvas.polygon(
                &[(-r * 0.30, r * 0.62), (0.0, r * 1.15), (r * 0.30, r * 0.62)],
                Some("#1c1e24"),
                Some(("#1c1e24", 0.25)),
                true,
            );
        }
        FixtureShape::LedPar => {
            canvas.circle(
                0.0,
                0.0,
                r * 0.85,
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
            canvas.local_line(-r * 0.55, r * 0.45, r * 0.55, r * 0.45, "#1c1e24", 0.30);
        }
        FixtureShape::Laser => {
            canvas.local_rect(
                -r * 0.7,
                -r * 0.7,
                r * 1.4,
                r * 1.4,
                Some(fill),
                Some(("#1c1e24", 0.35)),
            );
            canvas.polygon(
                &[(-r * 0.3, r * 0.45), (0.0, r * 1.25), (r * 0.3, r * 0.45)],
                Some(fill),
                Some(("#1c1e24", 0.30)),
                true,
            );
        }
        FixtureShape::Generic => {
            canvas.polygon(
                &[
                    (-r * 0.45, -r * 0.95),
                    (r * 0.45, -r * 0.95),
                    (r * 0.78, r * 0.85),
                    (-r * 0.78, r * 0.85),
                ],
                Some(fill),
                Some(("#1c1e24", 0.35)),
                true,
            );
        }
    }
    canvas.pop_local();
}

#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_par64_symbol<C: VectorCanvas>(
    canvas: &mut C,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    r: f32,
    beam_ratio: f32,
    beam_rot_deg: f32,
    fill: &str,
) {
    canvas.push_local(cx, cy, angle_deg);
    let half_w = r * 0.56;
    let rear_cy = -r * 0.36;
    let front_y = r * 0.78;

    // 1. Barrel + semicircular rear cap
    let arc_steps = 10usize;
    let mut body = Vec::with_capacity(arc_steps + 3);
    body.push((-half_w, front_y));
    for i in 0..=arc_steps {
        let theta = std::f32::consts::PI + (i as f32 / arc_steps as f32) * std::f32::consts::PI;
        body.push((theta.cos() * half_w, rear_cy + theta.sin() * half_w));
    }
    body.push((half_w, front_y));
    canvas.polygon(&body, Some(fill), Some(("#1c1e24", 0.35)), true);

    // 2. Rear cap seam line
    canvas.local_line(-half_w, rear_cy, half_w, rear_cy, "#1c1e24", 0.22);

    // 3. Protruding square gel-frame holder (wider than barrel)
    let frame_w = r * 0.74;
    canvas.local_rect(
        -frame_w,
        front_y,
        frame_w * 2.0,
        r * 0.18,
        Some(fill),
        Some(("#1c1e24", 0.35)),
    );

    // 4. Ovality major-axis indicator inside barrel when elliptical
    if beam_ratio > 1.05 && r >= 1.8 {
        let (sr, cr) = beam_rot_deg.to_radians().sin_cos();
        let axis_r = r * 0.34;
        let cy_bar = r * 0.18;
        canvas.local_line(
            -sr * axis_r,
            cy_bar + cr * axis_r,
            sr * axis_r,
            cy_bar - cr * axis_r,
            "#1c1e24",
            0.22,
        );
    }
    canvas.pop_local();
}

pub(crate) fn draw_footprint_symbol<C: VectorCanvas>(
    canvas: &mut C,
    fp: &ModelFootprint2D,
    cx: f32,
    cy: f32,
    angle_deg: f32,
    mm_per_m: f32,
    fill: &str,
) {
    canvas.push_local(cx, cy, angle_deg);
    let outer: Vec<(f32, f32)> = fp
        .outline
        .iter()
        .map(|&[u, v]| (u * mm_per_m, v * mm_per_m))
        .collect();
    if fp.svg_strokes.is_empty() {
        // Niveau 2: 3D-projected outer & head convex hulls + front-edge tick
        canvas.polygon(&outer, Some(fill), Some(("#1c1e24", 0.35)), true);
        if fp.head_outline.len() >= 3 {
            let inner: Vec<(f32, f32)> = fp
                .head_outline
                .iter()
                .map(|&[u, v]| (u * mm_per_m, v * mm_per_m))
                .collect();
            canvas.polygon(&inner, None, Some(("#1c1e24", 0.25)), true);
        }
        let front_r = fp.max_v.max(0.10) * mm_per_m;
        canvas.local_line(0.0, front_r * 0.75, 0.0, front_r * 1.15, "#1c1e24", 0.30);
    } else {
        // Niveau 1: soft fill on outer hull + individual SVG segments (no miter spikes)
        canvas.polygon(&outer, Some(fill), None, true);
        for poly in &fp.svg_strokes {
            let pts: Vec<(f32, f32)> = poly
                .points
                .iter()
                .map(|&[u, v]| (u * mm_per_m, v * mm_per_m))
                .collect();
            for seg in pts.windows(2) {
                canvas.local_line(seg[0].0, seg[0].1, seg[1].0, seg[1].1, "#1c1e24", 0.25);
            }
            if poly.closed && pts.len() >= 3 {
                let last = pts[pts.len() - 1];
                canvas.local_line(last.0, last.1, pts[0].0, pts[0].1, "#1c1e24", 0.25);
            }
        }
    }
    canvas.pop_local();
}
