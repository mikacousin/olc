//! 2D Vectorworks-style dimension, axis, and callout picking and rendering.

use super::*;

pub(super) fn pick_annotation_at(
    cursor: egui::Pos2,
    camera: &PlanCamera,
    rect: egui::Rect,
    annotations: &[viz_core::PlanAnnotation],
    max_px: f32,
) -> Option<(usize, Option<usize>)> {
    use viz_core::AnnotationKind;
    let to_sc = |pt: [f32; 2]| camera.world_to_screen(pt, rect);
    let mut best: Option<(usize, Option<usize>, f32)> = None;
    let mut consider = |idx: usize, handle: Option<usize>, d: f32, limit: f32| {
        if d <= limit && best.is_none_or(|(_, _, bd)| d < bd) {
            best = Some((idx, handle, d));
        }
    };

    for (idx, ann) in annotations.iter().enumerate() {
        let spts: Vec<egui::Pos2> = ann.points.iter().map(|&pt| to_sc(pt)).collect();
        // 1. Vertex handles first (tighter radius)
        for (hi, &sp) in spts.iter().enumerate() {
            consider(idx, Some(hi), (sp - cursor).length(), max_px * 0.75);
        }

        // 2. Actual drawn geometry (offset dim lines, extension lines, arcs, callout/note labels)
        match ann.kind {
            AnnotationKind::DimLinear if ann.points.len() >= 2 => {
                let (p0, p1) = (ann.points[0], ann.points[1]);
                let horiz = (p1[0] - p0[0]).abs() >= (p1[1] - p0[1]).abs();
                let (d0, d1) = if horiz {
                    let y = if ann.offset >= 0.0 {
                        p0[1].max(p1[1]) + ann.offset
                    } else {
                        p0[1].min(p1[1]) + ann.offset
                    };
                    ([p0[0], y], [p1[0], y])
                } else {
                    let x = if ann.offset >= 0.0 {
                        p0[0].max(p1[0]) + ann.offset
                    } else {
                        p0[0].min(p1[0]) + ann.offset
                    };
                    ([x, p0[1]], [x, p1[1]])
                };
                let (a, b, da, db) = (to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1));
                consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, a, da),
                    max_px * 0.85,
                );
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, b, db),
                    max_px * 0.85,
                );
            }
            AnnotationKind::DimAligned if ann.points.len() >= 2 => {
                let (p0, p1) = (ann.points[0], ann.points[1]);
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let dist = dx.hypot(dy).max(1e-4);
                let nx = -dy / dist * ann.offset;
                let ny = dx / dist * ann.offset;
                let (d0, d1) = ([p0[0] + nx, p0[1] + ny], [p1[0] + nx, p1[1] + ny]);
                let (a, b, da, db) = (to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1));
                consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, a, da),
                    max_px * 0.85,
                );
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, b, db),
                    max_px * 0.85,
                );
            }
            AnnotationKind::DimChain if ann.points.len() >= 2 => {
                let first = ann.points[0];
                let last = *ann.points.last().unwrap();
                let horiz = (last[0] - first[0]).abs() >= (last[1] - first[1]).abs();
                let ref_c = if horiz {
                    if ann.offset >= 0.0 {
                        ann.points
                            .iter()
                            .map(|p| p[1])
                            .fold(f32::NEG_INFINITY, f32::max)
                            + ann.offset
                    } else {
                        ann.points
                            .iter()
                            .map(|p| p[1])
                            .fold(f32::INFINITY, f32::min)
                            + ann.offset
                    }
                } else if ann.offset >= 0.0 {
                    ann.points
                        .iter()
                        .map(|p| p[0])
                        .fold(f32::NEG_INFINITY, f32::max)
                        + ann.offset
                } else {
                    ann.points
                        .iter()
                        .map(|p| p[0])
                        .fold(f32::INFINITY, f32::min)
                        + ann.offset
                };
                for seg in ann.points.windows(2) {
                    let (p0, p1) = (seg[0], seg[1]);
                    let (d0, d1) = if horiz {
                        ([p0[0], ref_c], [p1[0], ref_c])
                    } else {
                        ([ref_c, p0[1]], [ref_c, p1[1]])
                    };
                    let (a, b, da, db) = (to_sc(p0), to_sc(p1), to_sc(d0), to_sc(d1));
                    consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                    consider(
                        idx,
                        None,
                        dist_point_to_seg_px(cursor, a, da),
                        max_px * 0.85,
                    );
                    consider(
                        idx,
                        None,
                        dist_point_to_seg_px(cursor, b, db),
                        max_px * 0.85,
                    );
                }
            }
            AnnotationKind::DimBaseline if ann.points.len() >= 2 => {
                let p0 = ann.points[0];
                let last = *ann.points.last().unwrap();
                let horiz = (last[0] - p0[0]).abs() >= (last[1] - p0[1]).abs();
                let sign = if ann.offset >= 0.0 { 1.0 } else { -1.0 };
                let step = ann.offset.abs().max(0.45);
                for (i, &pi) in ann.points.iter().enumerate().skip(1) {
                    let off = sign * (ann.offset.abs() + (i as f32 - 1.0) * step * 0.75);
                    let (d0, d1) = if horiz {
                        ([p0[0], p0[1] + off], [pi[0], p0[1] + off])
                    } else {
                        ([p0[0] + off, p0[1]], [p0[0] + off, pi[1]])
                    };
                    let (a, b, da, db) = (to_sc(p0), to_sc(pi), to_sc(d0), to_sc(d1));
                    consider(idx, None, dist_point_to_seg_px(cursor, da, db), max_px);
                    consider(
                        idx,
                        None,
                        dist_point_to_seg_px(cursor, a, da),
                        max_px * 0.85,
                    );
                    consider(
                        idx,
                        None,
                        dist_point_to_seg_px(cursor, b, db),
                        max_px * 0.85,
                    );
                }
            }
            AnnotationKind::DimAngular if ann.points.len() >= 3 => {
                let (v, r1, r2) = (ann.points[0], ann.points[1], ann.points[2]);
                let a1 = (r1[1] - v[1]).atan2(r1[0] - v[0]);
                let a2 = (r2[1] - v[1]).atan2(r2[0] - v[0]);
                let mut sweep = a2 - a1;
                while sweep <= -std::f32::consts::PI {
                    sweep += std::f32::consts::TAU;
                }
                while sweep > std::f32::consts::PI {
                    sweep -= std::f32::consts::TAU;
                }
                let r = ann.offset.abs().max(0.4);
                let d1 = (r1[0] - v[0]).hypot(r1[1] - v[1]).max(r * 1.15);
                let d2 = (r2[0] - v[0]).hypot(r2[1] - v[1]).max(r * 1.15);
                let vs = to_sc(v);
                let e1 = to_sc([v[0] + a1.cos() * d1, v[1] + a1.sin() * d1]);
                let e2 = to_sc([v[0] + a2.cos() * d2, v[1] + a2.sin() * d2]);
                consider(idx, None, dist_point_to_seg_px(cursor, vs, e1), max_px);
                consider(idx, None, dist_point_to_seg_px(cursor, vs, e2), max_px);
                let arc_pts: Vec<egui::Pos2> = (0..=16)
                    .map(|i| {
                        let a = a1 + sweep * (i as f32 / 16.0);
                        to_sc([v[0] + a.cos() * r, v[1] + a.sin() * r])
                    })
                    .collect();
                for pair in arc_pts.windows(2) {
                    consider(
                        idx,
                        None,
                        dist_point_to_seg_px(cursor, pair[0], pair[1]),
                        max_px,
                    );
                }
            }
            AnnotationKind::DimRadial if ann.points.len() >= 2 => {
                let (c, rim) = (ann.points[0], ann.points[1]);
                let p_start = if ann.diameter {
                    to_sc([2.0 * c[0] - rim[0], 2.0 * c[1] - rim[1]])
                } else {
                    to_sc(c)
                };
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, p_start, to_sc(rim)),
                    max_px,
                );
            }
            AnnotationKind::DimElevation | AnnotationKind::Note if !spts.is_empty() => {
                let p0 = spts[0];
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, p0, p0 + egui::vec2(64.0, 0.0)),
                    max_px * 1.2,
                );
            }
            AnnotationKind::Callout if spts.len() >= 2 => {
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, spts[0], spts[1]),
                    max_px,
                );
                consider(
                    idx,
                    None,
                    dist_point_to_seg_px(cursor, spts[1], spts[1] + egui::vec2(72.0, 0.0)),
                    max_px * 1.2,
                );
            }
            _ => {
                for pair in spts.windows(2) {
                    consider(
                        idx,
                        None,
                        dist_point_to_seg_px(cursor, pair[0], pair[1]),
                        max_px,
                    );
                }
            }
        }
    }
    best.map(|(idx, h, _)| (idx, h))
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_dim_seg_2d(
    painter: &egui::Painter,
    a: egui::Pos2,
    b: egui::Pos2,
    da: egui::Pos2,
    db: egui::Pos2,
    label: &str,
    col: egui::Color32,
    width: f32,
) {
    let ext = egui::Stroke::new((width * 0.65).max(0.8), col.gamma_multiply(0.7));
    let main = egui::Stroke::new(width, col);
    painter.line_segment([a, da], ext);
    painter.line_segment([b, db], ext);
    painter.line_segment([da, db], main);
    let d = db - da;
    let len = d.length().max(1e-3);
    let u = d / len;
    let n = egui::vec2(-u.y, u.x);
    let tick = (u + n) * (std::f32::consts::FRAC_1_SQRT_2 * 5.0);
    let tick_stroke = egui::Stroke::new((width * 1.25).max(1.4), col);
    painter.line_segment([da - tick, da + tick], tick_stroke);
    painter.line_segment([db - tick, db + tick], tick_stroke);
    let mid = egui::pos2(0.5 * (da.x + db.x), 0.5 * (da.y + db.y)) + n * 9.0;
    painter.text(
        mid,
        egui::Align2::CENTER_CENTER,
        label,
        egui::FontId::monospace(10.0),
        col,
    );
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_annotation_2d(
    painter: &egui::Painter,
    camera: &PlanCamera,
    rect: egui::Rect,
    ann: &viz_core::PlanAnnotation,
    proj: PlanProjection,
    is_sel: bool,
    pal: &PlanPalette,
    alpha: f32,
) {
    use viz_core::AnnotationKind;
    let base_col = if is_sel {
        pal.selected_stroke
    } else if !ann.color.trim().is_empty() {
        let rgb = parse_hex_color(&ann.color);
        egui::Color32::from_rgb(
            (rgb[0] * 255.0) as u8,
            (rgb[1] * 255.0) as u8,
            (rgb[2] * 255.0) as u8,
        )
        .gamma_multiply(alpha)
    } else {
        let def = match ann.kind {
            AnnotationKind::CenterLine | AnnotationKind::PlasterLine => {
                if pal.bg.r() > 128 {
                    egui::Color32::from_rgb(15, 118, 110)
                } else {
                    egui::Color32::from_rgb(45, 212, 191)
                }
            }
            AnnotationKind::RefMarker => {
                if pal.bg.r() > 128 {
                    egui::Color32::from_rgb(124, 58, 237)
                } else {
                    egui::Color32::from_rgb(196, 181, 253)
                }
            }
            AnnotationKind::Callout | AnnotationKind::Note => pal.text_primary,
            _ => {
                if pal.bg.r() > 128 {
                    egui::Color32::from_rgb(29, 78, 216)
                } else {
                    egui::Color32::from_rgb(96, 165, 250)
                }
            }
        };
        def.gamma_multiply(alpha)
    };
    let w = if is_sel { 2.0 } else { 1.3 };
    let to_sc = |pt: [f32; 2]| camera.world_to_screen(pt, rect);

    match ann.kind {
        AnnotationKind::DimLinear if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let p1 = ann.points[1];
            let horiz = (p1[0] - p0[0]).abs() >= (p1[1] - p0[1]).abs();
            let (d0, d1, dist) = if horiz {
                let y = if ann.offset >= 0.0 {
                    p0[1].max(p1[1]) + ann.offset
                } else {
                    p0[1].min(p1[1]) + ann.offset
                };
                ([p0[0], y], [p1[0], y], (p1[0] - p0[0]).abs())
            } else {
                let x = if ann.offset >= 0.0 {
                    p0[0].max(p1[0]) + ann.offset
                } else {
                    p0[0].min(p1[0]) + ann.offset
                };
                ([x, p0[1]], [x, p1[1]], (p1[1] - p0[1]).abs())
            };
            let lbl = if ann.text.is_empty() {
                format!("{dist:.2} m")
            } else {
                ann.text.clone()
            };
            draw_dim_seg_2d(
                painter,
                to_sc(p0),
                to_sc(p1),
                to_sc(d0),
                to_sc(d1),
                &lbl,
                base_col,
                w,
            );
        }
        AnnotationKind::DimAligned if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let p1 = ann.points[1];
            let dx = p1[0] - p0[0];
            let dy = p1[1] - p0[1];
            let dist = dx.hypot(dy).max(1e-4);
            let nx = -dy / dist * ann.offset;
            let ny = dx / dist * ann.offset;
            let d0 = [p0[0] + nx, p0[1] + ny];
            let d1 = [p1[0] + nx, p1[1] + ny];
            let lbl = if ann.text.is_empty() {
                format!("{dist:.2} m")
            } else {
                ann.text.clone()
            };
            draw_dim_seg_2d(
                painter,
                to_sc(p0),
                to_sc(p1),
                to_sc(d0),
                to_sc(d1),
                &lbl,
                base_col,
                w,
            );
        }
        AnnotationKind::DimChain if ann.points.len() >= 2 => {
            let first = ann.points[0];
            let last = *ann.points.last().unwrap();
            let horiz = (last[0] - first[0]).abs() >= (last[1] - first[1]).abs();
            let ref_c = if horiz {
                if ann.offset >= 0.0 {
                    ann.points
                        .iter()
                        .map(|p| p[1])
                        .fold(f32::NEG_INFINITY, f32::max)
                        + ann.offset
                } else {
                    ann.points
                        .iter()
                        .map(|p| p[1])
                        .fold(f32::INFINITY, f32::min)
                        + ann.offset
                }
            } else if ann.offset >= 0.0 {
                ann.points
                    .iter()
                    .map(|p| p[0])
                    .fold(f32::NEG_INFINITY, f32::max)
                    + ann.offset
            } else {
                ann.points
                    .iter()
                    .map(|p| p[0])
                    .fold(f32::INFINITY, f32::min)
                    + ann.offset
            };
            for seg in ann.points.windows(2) {
                let (p0, p1) = (seg[0], seg[1]);
                let (d0, d1, dist) = if horiz {
                    ([p0[0], ref_c], [p1[0], ref_c], (p1[0] - p0[0]).abs())
                } else {
                    ([ref_c, p0[1]], [ref_c, p1[1]], (p1[1] - p0[1]).abs())
                };
                draw_dim_seg_2d(
                    painter,
                    to_sc(p0),
                    to_sc(p1),
                    to_sc(d0),
                    to_sc(d1),
                    &format!("{dist:.2} m"),
                    base_col,
                    w,
                );
            }
        }
        AnnotationKind::DimBaseline if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let last = *ann.points.last().unwrap();
            let horiz = (last[0] - p0[0]).abs() >= (last[1] - p0[1]).abs();
            let sign = if ann.offset >= 0.0 { 1.0 } else { -1.0 };
            let step = ann.offset.abs().max(0.45);
            for (idx, &pi) in ann.points.iter().enumerate().skip(1) {
                let off = sign * (ann.offset.abs() + (idx as f32 - 1.0) * step * 0.75);
                let (d0, d1, dist) = if horiz {
                    let y = p0[1] + off;
                    ([p0[0], y], [pi[0], y], (pi[0] - p0[0]).abs())
                } else {
                    let x = p0[0] + off;
                    ([x, p0[1]], [x, pi[1]], (pi[1] - p0[1]).abs())
                };
                draw_dim_seg_2d(
                    painter,
                    to_sc(p0),
                    to_sc(pi),
                    to_sc(d0),
                    to_sc(d1),
                    &format!("{dist:.2} m"),
                    base_col,
                    w,
                );
            }
        }
        AnnotationKind::DimAngular if ann.points.len() == 1 => {
            let vs = to_sc(ann.points[0]);
            let st = egui::Stroke::new(w, base_col);
            painter.circle_filled(vs, 3.0, base_col);
            painter.circle_stroke(vs, 6.5, st);
            painter.text(
                vs + egui::vec2(8.0, -8.0),
                egui::Align2::LEFT_BOTTOM,
                "Vertex",
                egui::FontId::monospace(9.5),
                base_col,
            );
        }
        AnnotationKind::DimAngular if ann.points.len() == 2 => {
            let v = ann.points[0];
            let r1 = ann.points[1];
            let vs = to_sc(v);
            let r1s = to_sc(r1);
            let st = egui::Stroke::new(w, base_col);
            painter.circle_filled(vs, 3.0, base_col);
            painter.line_segment([vs, r1s], st);
            let ang = (r1[1] - v[1]).atan2(r1[0] - v[0]).to_degrees();
            painter.text(
                r1s + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                format!("Ray 1 ({ang:.1}°)"),
                egui::FontId::monospace(9.5),
                base_col,
            );
        }
        AnnotationKind::DimAngular if ann.points.len() >= 3 => {
            let v = ann.points[0];
            let r1 = ann.points[1];
            let r2 = ann.points[2];
            let a1 = (r1[1] - v[1]).atan2(r1[0] - v[0]);
            let a2 = (r2[1] - v[1]).atan2(r2[0] - v[0]);
            let mut sweep = a2 - a1;
            while sweep <= -std::f32::consts::PI {
                sweep += std::f32::consts::TAU;
            }
            while sweep > std::f32::consts::PI {
                sweep -= std::f32::consts::TAU;
            }
            let r = ann.offset.abs().max(0.4);
            let d1 = (r1[0] - v[0]).hypot(r1[1] - v[1]).max(r * 1.15);
            let d2 = (r2[0] - v[0]).hypot(r2[1] - v[1]).max(r * 1.15);
            let vs = to_sc(v);
            let st = egui::Stroke::new(w, base_col);
            let ext = egui::Stroke::new((w * 0.7).max(0.8), base_col.gamma_multiply(0.75));
            painter.circle_filled(vs, 2.5, base_col);
            painter.line_segment(
                [vs, to_sc([v[0] + a1.cos() * d1, v[1] + a1.sin() * d1])],
                ext,
            );
            painter.line_segment(
                [vs, to_sc([v[0] + a2.cos() * d2, v[1] + a2.sin() * d2])],
                ext,
            );
            let arc_pts: Vec<egui::Pos2> = (0..=20)
                .map(|i| {
                    let a = a1 + sweep * (i as f32 / 20.0);
                    to_sc([v[0] + a.cos() * r, v[1] + a.sin() * r])
                })
                .collect();
            painter.add(egui::Shape::line(arc_pts, st));
            let mid_a = a1 + sweep * 0.5;
            let lp = to_sc([
                v[0] + mid_a.cos() * (r * 1.28),
                v[1] + mid_a.sin() * (r * 1.28),
            ]);
            let lbl = if ann.text.is_empty() {
                format!("{:.1}°", sweep.abs().to_degrees())
            } else {
                ann.text.clone()
            };
            painter.text(
                lp,
                egui::Align2::CENTER_CENTER,
                lbl,
                egui::FontId::monospace(10.0),
                base_col,
            );
        }
        AnnotationKind::DimRadial if ann.points.len() >= 2 => {
            let c = ann.points[0];
            let rim = ann.points[1];
            let radius = (rim[0] - c[0]).hypot(rim[1] - c[1]);
            let cs = to_sc(c);
            let rs = to_sc(rim);
            let st = egui::Stroke::new(w, base_col);
            painter.circle_filled(cs, 2.5, base_col);
            if ann.diameter {
                let opp = to_sc([2.0 * c[0] - rim[0], 2.0 * c[1] - rim[1]]);
                painter.line_segment([opp, rs], st);
            } else {
                painter.line_segment([cs, rs], st);
            }
            let lbl = if ann.text.is_empty() {
                if ann.diameter {
                    format!("Ø {:.2} m", radius * 2.0)
                } else {
                    format!("R {:.2} m", radius)
                }
            } else {
                ann.text.clone()
            };
            painter.text(
                rs + egui::vec2(6.0, -6.0),
                egui::Align2::LEFT_BOTTOM,
                lbl,
                egui::FontId::monospace(10.0),
                base_col,
            );
        }
        AnnotationKind::DimElevation if !ann.points.is_empty() => {
            let p = ann.points[0];
            let ps = to_sc(p);
            let r = 8.0;
            let st = egui::Stroke::new(w, base_col);
            painter.circle_stroke(ps, r, st);
            painter.line_segment(
                [
                    ps + egui::vec2(-r * 1.4, 0.0),
                    ps + egui::vec2(r * 3.0, 0.0),
                ],
                st,
            );
            painter.line_segment(
                [
                    ps + egui::vec2(0.0, -r * 1.4),
                    ps + egui::vec2(0.0, r * 1.4),
                ],
                st,
            );
            // Filled opposite quadrants for classic architectural elevation benchmark
            painter.rect_filled(
                egui::Rect::from_min_max(ps + egui::vec2(-r * 0.65, -r * 0.65), ps),
                0.0,
                base_col,
            );
            painter.rect_filled(
                egui::Rect::from_min_max(ps, ps + egui::vec2(r * 0.65, r * 0.65)),
                0.0,
                base_col,
            );
            let z_val = if proj == PlanProjection::Top {
                ann.elevation_z.unwrap_or(0.0)
            } else {
                p[1]
            };
            let lbl = if ann.text.is_empty() {
                if z_val.abs() < 0.005 {
                    "±0.00 m".to_string()
                } else {
                    format!("{z_val:+.2} m")
                }
            } else {
                ann.text.clone()
            };
            let galley = painter.layout_no_wrap(lbl, egui::FontId::monospace(10.0), base_col);
            let box_rect = egui::Rect::from_min_size(
                ps + egui::vec2(r * 1.3, -galley.size().y - 4.0),
                galley.size() + egui::vec2(6.0, 3.0),
            );
            painter.rect_filled(box_rect, 2.5, pal.badge_bg.gamma_multiply(0.88));
            painter.galley(box_rect.min + egui::vec2(3.0, 1.5), galley, base_col);
        }
        AnnotationKind::CenterLine | AnnotationKind::PlasterLine if ann.points.len() >= 2 => {
            let p0 = to_sc(ann.points[0]);
            let p1 = to_sc(ann.points[1]);
            let st = egui::Stroke::new(w, base_col);
            let dash = if ann.kind == AnnotationKind::CenterLine {
                14.0
            } else {
                10.0
            };
            draw_dashed_line(painter, p0, p1, st, dash, 5.0);
            let tag = if !ann.text.is_empty() {
                ann.text.as_str()
            } else if ann.kind == AnnotationKind::CenterLine {
                "CL"
            } else {
                "PL"
            };
            for end in [p0, p1] {
                painter.circle_filled(end, 10.0, pal.bg);
                painter.circle_stroke(end, 10.0, st);
                painter.text(
                    end,
                    egui::Align2::CENTER_CENTER,
                    tag,
                    egui::FontId::proportional(9.5),
                    base_col,
                );
            }
        }
        AnnotationKind::RefMarker if ann.points.len() >= 2 => {
            let p0 = to_sc(ann.points[0]);
            let p1 = to_sc(ann.points[1]);
            let st = egui::Stroke::new(w, base_col);
            painter.line_segment([p0, p1], st);
            let d = p1 - p0;
            if d.length() > 8.0 {
                let u = d.normalized();
                let n = egui::vec2(-u.y, u.x);
                let tip = p1;
                painter.add(egui::Shape::convex_polygon(
                    vec![tip, tip - u * 9.0 + n * 4.5, tip - u * 9.0 - n * 4.5],
                    base_col,
                    egui::Stroke::NONE,
                ));
            }
            painter.circle_filled(p0, 11.0, pal.bg);
            painter.circle_stroke(p0, 11.0, st);
            let tag = if ann.text.is_empty() {
                "A-A"
            } else {
                ann.text.as_str()
            };
            painter.text(
                p0,
                egui::Align2::CENTER_CENTER,
                tag,
                egui::FontId::proportional(9.5),
                base_col,
            );
        }
        AnnotationKind::Callout if ann.points.len() >= 2 => {
            let p0 = to_sc(ann.points[0]);
            let p1 = to_sc(ann.points[1]);
            let st = egui::Stroke::new(w, base_col);
            painter.line_segment([p0, p1], st);
            let d = p0 - p1;
            if d.length() > 6.0 {
                let u = d.normalized();
                let n = egui::vec2(-u.y, u.x);
                painter.add(egui::Shape::convex_polygon(
                    vec![p0, p0 - u * 8.0 + n * 3.5, p0 - u * 8.0 - n * 3.5],
                    base_col,
                    egui::Stroke::NONE,
                ));
            }
            let lbl = if ann.text.is_empty() {
                "Note"
            } else {
                ann.text.as_str()
            };
            let galley =
                painter.layout_no_wrap(lbl.to_string(), egui::FontId::proportional(11.0), base_col);
            let box_rect = egui::Rect::from_min_size(
                p1 + egui::vec2(2.0, -galley.size().y * 0.5 - 3.0),
                galley.size() + egui::vec2(8.0, 6.0),
            );
            painter.rect_filled(box_rect, 3.0, pal.badge_bg.gamma_multiply(0.92));
            painter.rect_stroke(box_rect, 3.0, st, egui::StrokeKind::Inside);
            painter.galley(box_rect.min + egui::vec2(4.0, 3.0), galley, base_col);
        }
        AnnotationKind::Note if !ann.points.is_empty() => {
            let p0 = to_sc(ann.points[0]);
            let lbl = if ann.text.is_empty() {
                "Note"
            } else {
                ann.text.as_str()
            };
            let galley =
                painter.layout_no_wrap(lbl.to_string(), egui::FontId::proportional(11.5), base_col);
            let box_rect = egui::Rect::from_min_size(
                p0 + egui::vec2(-3.0, -galley.size().y * 0.5 - 2.0),
                galley.size() + egui::vec2(6.0, 4.0),
            );
            painter.rect_filled(box_rect, 2.5, pal.badge_bg.gamma_multiply(0.86));
            painter.galley(box_rect.min + egui::vec2(3.0, 2.0), galley, base_col);
        }
        _ => {}
    }

    if is_sel {
        for &pt in &ann.points {
            let sp = to_sc(pt);
            let hr = egui::Rect::from_center_size(sp, egui::vec2(7.0, 7.0));
            painter.rect_filled(hr, 1.0, pal.bg);
            painter.rect_stroke(
                hr,
                1.0,
                egui::Stroke::new(1.5, pal.selected_stroke),
                egui::StrokeKind::Middle,
            );
        }
    }
}
