//! Scaled 2D lighting plot sheet layout and annotation rendering.

use std::collections::{BTreeMap, HashMap};

use viz_core::{Fixture, FixtureShape, Patch, SceneryMesh, TiltConvention};

use crate::footprint::{ModelFootprint2D, compute_model_footprint};
use crate::gel_cut_list::draw_gel_cut_row_compact;
use crate::symbols::{detect_pipes, draw_footprint_symbol, draw_symbol, fixture_angle_deg};
use crate::{
    ExportOptions, FontKind, GelCutListMode, PlanProjection, TextAlign, VectorCanvas,
    build_accessories_summary, paper_name, world_to_paper_mm,
};

pub(crate) fn draw_plan_sheet<C: VectorCanvas>(
    canvas: &mut C,
    patch: &Patch,
    scenery: &[SceneryMesh],
    opts: &ExportOptions,
    for_pdf: bool,
) -> bool {
    let mut needs_dedicated_gel_page = false;
    let (pw, ph) = opts.paper.size_mm();
    let margin = 10.0f32;
    let tb_w = 88.0f32.min((pw - 2.0 * margin) * 0.32);
    let tb_h = 34.0f32;
    let draw_x = margin + 4.0;
    let draw_y = margin + 4.0;
    let draw_w = (pw - 2.0 * margin - 8.0).max(40.0);
    let draw_h = (ph - 2.0 * margin - 8.0).max(40.0);

    let half_w = patch.stage.width * 0.5;
    let half_d = patch.stage.depth * 0.5;
    let (mut min_u, mut max_u, mut min_v, mut max_v) = match opts.projection {
        PlanProjection::Top => (-half_w, half_w, -half_d, half_d),
        PlanProjection::Front => (-half_w, half_w, 0.0, 8.0),
        PlanProjection::Side => (-half_d, half_d, 0.0, 8.0),
    };
    for f in &patch.fixtures {
        if !f.placed {
            continue;
        }
        let uv = opts
            .projection
            .project([f.position.x, f.position.y, f.position.z]);
        min_u = min_u.min(uv[0] - 0.8);
        max_u = max_u.max(uv[0] + 0.8);
        min_v = min_v.min(uv[1] - 0.8);
        max_v = max_v.max(uv[1] + 0.8);
    }

    let scene_w = (max_u - min_u).max(2.0);
    let scene_h = (max_v - min_v).max(2.0);
    let scale = opts
        .scale
        .resolve(scene_w + 1.5, scene_h + 1.5, draw_w, draw_h);
    let mm_per_m = 1000.0 / scale as f32;
    let center_u = (min_u + max_u) * 0.5;
    let center_v = (min_v + max_v) * 0.5;
    let vp_cx = draw_x + draw_w * 0.5;
    let vp_cy = draw_y + draw_h * 0.5;

    let to_mm = |uv: [f32; 2]| -> (f32, f32) {
        (
            vp_cx + (uv[0] - center_u) * mm_per_m,
            vp_cy - (uv[1] - center_v) * mm_per_m,
        )
    };

    let eff_layers = patch.effective_layers();
    let layer_is_printable = |id: &str| -> bool {
        eff_layers
            .iter()
            .find(|l| l.id == id)
            .or_else(|| eff_layers.iter().find(|l| l.id == viz_core::LAYER_LIGHTING))
            .is_none_or(|l| l.printable && l.visibility != viz_core::LayerVisibility::Hidden)
    };
    let layer_order_of = |id: &str| -> i32 {
        eff_layers
            .iter()
            .find(|l| l.id == id)
            .map_or(40, |l| l.order)
    };
    let mut printable_fixtures: Vec<&Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| f.placed && layer_is_printable(f.effective_layer()))
        .collect();
    printable_fixtures.sort_by_key(|f| layer_order_of(f.effective_layer()));

    // 1. Sheet background and technical border
    canvas.begin_layer("layer-sheet");
    canvas.rect(0.0, 0.0, pw, ph, Some("#ffffff"), None);
    canvas.rect(
        margin,
        margin,
        pw - 2.0 * margin,
        ph - 2.0 * margin,
        None,
        Some(("#1c1e24", 0.6)),
    );
    canvas.end_layer();

    // Clipped drawing layers
    canvas.push_clip(draw_x, draw_y, draw_w, draw_h);

    // 2. Metric grid (aligned to Stage User Origin)
    canvas.begin_layer("layer-grid");
    if layer_is_printable(viz_core::LAYER_STAGE) {
        let spacing = patch.stage.grid_spacing.max(0.5);
        let [u_orig, v_orig] = match opts.projection {
            PlanProjection::Top => patch.stage.user_origin,
            PlanProjection::Front => [patch.stage.user_origin[0], 0.0],
            PlanProjection::Side => [patch.stage.user_origin[1], 0.0],
        };
        let u0 = ((min_u - u_orig) / spacing).floor() as i32;
        let u1 = ((max_u - u_orig) / spacing).ceil() as i32;
        for iu in u0..=u1 {
            let u = u_orig + iu as f32 * spacing;
            let (x, y_top) = to_mm([u, max_v]);
            let (_, y_bot) = to_mm([u, min_v]);
            let (stroke, sw) = if iu == 0 {
                ("#37914b", 0.35)
            } else {
                ("#dcdee2", 0.2)
            };
            canvas.line(x, y_top, x, y_bot, stroke, sw, false);
        }
        let v0 = ((min_v - v_orig) / spacing).floor() as i32;
        let v1 = ((max_v - v_orig) / spacing).ceil() as i32;
        for iv in v0..=v1 {
            let v = v_orig + iv as f32 * spacing;
            let (x_l, y) = to_mm([min_u, v]);
            let (x_r, _) = to_mm([max_u, v]);
            let (stroke, sw) = if iv == 0 {
                ("#be4141", 0.35)
            } else {
                ("#dcdee2", 0.2)
            };
            canvas.line(x_l, y, x_r, y, stroke, sw, false);
        }
    }
    canvas.end_layer();

    // 2b. Vector underlay segments (DWG/DXF) matching current projection
    if !opts.underlay_lines.is_empty() && layer_is_printable(viz_core::LAYER_UNDERLAY) {
        canvas.begin_layer("layer-underlay");
        for (proj, a, b, hex) in &opts.underlay_lines {
            if *proj != opts.projection {
                continue;
            }
            let (x0, y0) = to_mm(*a);
            let (x1, y1) = to_mm(*b);
            canvas.line(x0, y0, x1, y1, hex.as_str(), 0.12, false);
        }
        canvas.end_layer();
    }

    // 3. Stage outline
    canvas.begin_layer("layer-stage");
    if patch.stage.enabled && layer_is_printable(viz_core::LAYER_STAGE) {
        match opts.projection {
            PlanProjection::Top => {
                let (x0, y0) = to_mm([-half_w, half_d]);
                let (x1, y1) = to_mm([half_w, -half_d]);
                canvas.rect(
                    x0,
                    y0,
                    (x1 - x0).abs(),
                    (y1 - y0).abs(),
                    None,
                    Some(("#3c3e44", 0.55)),
                );
            }
            PlanProjection::Front => {
                let (x0, y0) = to_mm([-half_w, 0.0]);
                let (x1, _) = to_mm([half_w, 0.0]);
                canvas.line(x0, y0, x1, y0, "#3c3e44", 0.6, false);
            }
            PlanProjection::Side => {
                let (x0, y0) = to_mm([-half_d, 0.0]);
                let (x1, _) = to_mm([half_d, 0.0]);
                canvas.line(x0, y0, x1, y0, "#3c3e44", 0.6, false);
            }
        }
    }
    canvas.end_layer();

    // 4. Scenery architectural wireframe (contours & sharp creases only)
    canvas.begin_layer("layer-scenery");
    if opts.show_scenery && layer_is_printable(viz_core::LAYER_SCENERY) {
        for mesh in scenery {
            if !layer_is_printable(mesh.effective_layer()) {
                continue;
            }
            for (a, b) in mesh.feature_edges(0.94) {
                let (x0, y0) = to_mm(opts.projection.project(a));
                let (x1, y1) = to_mm(opts.projection.project(b));
                canvas.line(x0, y0, x1, y1, "#91949c", 0.2, false);
            }
        }
    }
    canvas.end_layer();

    // 4a. Parametric Stage Decks, Stairs & Ramps
    canvas.begin_layer("layer-decks");
    if opts.show_scenery {
        let deck_xy = |pos: [f32; 3], yaw_deg: f32, lx: f32, ly: f32| -> [f32; 2] {
            let (s, c) = yaw_deg.to_radians().sin_cos();
            [pos[0] + lx * c - ly * s, pos[1] + lx * s + ly * c]
        };
        for obj in &patch.scene_objects {
            if !obj.visible
                || !matches!(
                    obj.primitive.as_str(),
                    "stage_deck"
                        | "stairs"
                        | "ramp"
                        | "box"
                        | "wall"
                        | "cylinder"
                        | "cone"
                        | "sphere"
                        | "plane"
                        | "led_wall"
                        | "video_screen"
                        | "line_array"
                        | "speaker"
                        | "monitor"
                )
                || !layer_is_printable(obj.effective_layer())
            {
                continue;
            }
            let w = (obj.size[0] * obj.scale[0].abs()).max(0.05);
            let d = (obj.size[1] * obj.scale[1].abs()).max(0.05);
            let h = (obj.size[2] * obj.scale[2].abs()).max(0.02);
            let hx = w * 0.5;
            let hy = d * 0.5;
            let yaw = obj.rotation[2];

            if opts.projection == PlanProjection::Top {
                if matches!(obj.primitive.as_str(), "cylinder" | "cone" | "sphere") {
                    let segs = 28usize;
                    let poly: Vec<(f32, f32)> = (0..segs)
                        .map(|i| {
                            let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                            to_mm(deck_xy(obj.position, yaw, hx * a.cos(), hy * a.sin()))
                        })
                        .collect();
                    canvas.polygon(&poly, Some("#f1f5f9"), Some(("#334155", 0.35)), false);
                    let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                    canvas.line(cx - 1.0, cy, cx + 1.0, cy, "#334155", 0.25, false);
                    canvas.line(cx, cy - 1.0, cx, cy + 1.0, "#334155", 0.25, false);
                    continue;
                }
                let pts_mm: Vec<(f32, f32)> = [
                    deck_xy(obj.position, yaw, -hx, -hy),
                    deck_xy(obj.position, yaw, hx, -hy),
                    deck_xy(obj.position, yaw, hx, hy),
                    deck_xy(obj.position, yaw, -hx, hy),
                ]
                .iter()
                .map(|&p| to_mm(p))
                .collect();
                let fill_hex = if obj.primitive == "wall" {
                    "#cbd5e1"
                } else {
                    "#f1f5f9"
                };
                canvas.polygon(&pts_mm, Some(fill_hex), Some(("#334155", 0.35)), false);
                match obj.primitive.as_str() {
                    "stage_deck" => {
                        if obj.skirt {
                            let inset = 0.06_f32.min(hx * 0.4).min(hy * 0.4);
                            let in_mm: Vec<(f32, f32)> = [
                                deck_xy(obj.position, yaw, -hx + inset, -hy + inset),
                                deck_xy(obj.position, yaw, hx - inset, -hy + inset),
                                deck_xy(obj.position, yaw, hx - inset, hy - inset),
                                deck_xy(obj.position, yaw, -hx + inset, hy - inset),
                            ]
                            .iter()
                            .map(|&p| to_mm(p))
                            .collect();
                            canvas.polygon(&in_mm, None, Some(("#64748b", 0.2)), false);
                        }
                        canvas.line(
                            pts_mm[0].0,
                            pts_mm[0].1,
                            pts_mm[2].0,
                            pts_mm[2].1,
                            "#94a3b8",
                            0.18,
                            false,
                        );
                        canvas.line(
                            pts_mm[1].0,
                            pts_mm[1].1,
                            pts_mm[3].0,
                            pts_mm[3].1,
                            "#94a3b8",
                            0.18,
                            false,
                        );
                        let flags = obj.railings.to_ascii_uppercase();
                        for (ch, ia, ib) in [('S', 0, 1), ('E', 1, 2), ('N', 2, 3), ('W', 3, 0)] {
                            if flags.contains(ch) {
                                canvas.line(
                                    pts_mm[ia].0,
                                    pts_mm[ia].1,
                                    pts_mm[ib].0,
                                    pts_mm[ib].1,
                                    "#0f172a",
                                    0.65,
                                    false,
                                );
                            }
                        }
                        let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                        canvas.text(
                            cx,
                            cy - 0.8,
                            &format!("{w:.1}x{d:.1}m"),
                            FontKind::Sans,
                            2.1,
                            TextAlign::Center,
                            "#1e293b",
                        );
                        canvas.text(
                            cx,
                            cy + 1.6,
                            &format!("H=+{:.2}m", obj.position[2] + h),
                            FontKind::Sans,
                            1.9,
                            TextAlign::Center,
                            "#475569",
                        );
                    }
                    "stairs" => {
                        let n_steps = if obj.step_count > 0 {
                            (obj.step_count as usize).clamp(2, 32)
                        } else {
                            ((h / 0.20).round() as usize).clamp(2, 16)
                        };
                        for s in 1..n_steps {
                            let ly = -hy + d * (s as f32 / n_steps as f32);
                            let (ax, ay) = to_mm(deck_xy(obj.position, yaw, -hx, ly));
                            let (bx, by) = to_mm(deck_xy(obj.position, yaw, hx, ly));
                            canvas.line(ax, ay, bx, by, "#475569", 0.22, false);
                        }
                        let (lx, ly) = to_mm(deck_xy(obj.position, yaw, 0.0, -hy * 0.6));
                        let (hx_mm, hy_mm) = to_mm(deck_xy(obj.position, yaw, 0.0, hy * 0.6));
                        canvas.line(lx, ly, hx_mm, hy_mm, "#1e293b", 0.3, false);
                        let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                        canvas.text(
                            cx,
                            cy + 1.2,
                            &format!("UP H={h:.2}m"),
                            FontKind::Sans,
                            1.9,
                            TextAlign::Center,
                            "#1e293b",
                        );
                    }
                    _ => {
                        if matches!(obj.primitive.as_str(), "led_wall" | "video_screen") {
                            let tag = if obj.primitive == "led_wall" {
                                "LED"
                            } else {
                                "SCR"
                            };
                            let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                            canvas.text(
                                cx,
                                cy - 1.2,
                                &format!("{tag} {w:.1}×{h:.1}m"),
                                FontKind::Sans,
                                1.9,
                                TextAlign::Center,
                                "#1e293b",
                            );
                        } else if obj.primitive == "line_array" {
                            let boxes = if obj.step_count > 0 {
                                obj.step_count
                            } else {
                                ((h / 0.35).round() as u32).clamp(3, 12)
                            };
                            let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                            canvas.text(
                                cx,
                                cy + 1.8,
                                &format!("LA ×{boxes} · Z={:.1}m", obj.position[2]),
                                FontKind::Sans,
                                1.8,
                                TextAlign::Center,
                                "#1e293b",
                            );
                        } else if obj.primitive == "ramp" {
                            let (lx, ly) = to_mm(deck_xy(obj.position, yaw, 0.0, -hy * 0.6));
                            let (hx_mm, hy_mm) = to_mm(deck_xy(obj.position, yaw, 0.0, hy * 0.6));
                            canvas.line(lx, ly, hx_mm, hy_mm, "#1e293b", 0.3, false);
                            let slope_pct = (h / d.max(0.05)) * 100.0;
                            let (cx, cy) = to_mm([obj.position[0], obj.position[1]]);
                            canvas.text(
                                cx,
                                cy + 0.5,
                                &format!("H={h:.2}m ({slope_pct:.0}%)"),
                                FontKind::Sans,
                                1.9,
                                TextAlign::Center,
                                "#1e293b",
                            );
                        }
                    }
                }
            } else {
                let p0 = to_mm(opts.projection.project([
                    obj.position[0] - hx,
                    obj.position[1] - hy,
                    obj.position[2],
                ]));
                let p1 = to_mm(opts.projection.project([
                    obj.position[0] + hx,
                    obj.position[1] + hy,
                    obj.position[2] + h,
                ]));
                let x_min = p0.0.min(p1.0);
                let x_max = p0.0.max(p1.0);
                let y_min = p0.1.min(p1.1);
                let y_max = p0.1.max(p1.1);
                canvas.polygon(
                    &[
                        (x_min, y_min),
                        (x_max, y_min),
                        (x_max, y_max),
                        (x_min, y_max),
                    ],
                    Some("#f1f5f9"),
                    Some(("#334155", 0.35)),
                    false,
                );
            }
        }
    }
    canvas.end_layer();

    // 4b. Parametric drapery (legs, borders, curtains, cycs, scrims)
    canvas.begin_layer("layer-drapery");
    if opts.show_drapery {
        for d in &patch.draperies {
            if !layer_is_printable(d.effective_layer()) {
                continue;
            }
            let dashed = matches!(
                d.kind,
                viz_core::DraperyKind::Border | viz_core::DraperyKind::Scrim
            );
            let stroke_col = match d.kind {
                viz_core::DraperyKind::Cyc => "#4b5568",
                viz_core::DraperyKind::Scrim => "#64748b",
                viz_core::DraperyKind::Border => "#475569",
                _ => "#222630",
            };
            match opts.projection {
                PlanProjection::Top => {
                    for poly in d.top_polylines_2d() {
                        for pair in poly.windows(2) {
                            let (x0, y0) = to_mm(pair[0]);
                            let (x1, y1) = to_mm(pair[1]);
                            canvas.line(x0, y0, x1, y1, stroke_col, 0.35, dashed);
                        }
                    }
                }
                PlanProjection::Front | PlanProjection::Side => {
                    let z_bot = d.z_bottom();
                    let z_top = d.z_top;
                    for (a, b) in d.panel_segments_2d() {
                        let p00 = to_mm(opts.projection.project([a[0], a[1], z_bot]));
                        let p10 = to_mm(opts.projection.project([b[0], b[1], z_bot]));
                        let p11 = to_mm(opts.projection.project([b[0], b[1], z_top]));
                        let p01 = to_mm(opts.projection.project([a[0], a[1], z_top]));
                        canvas.line(p00.0, p00.1, p10.0, p10.1, stroke_col, 0.3, dashed);
                        canvas.line(p10.0, p10.1, p11.0, p11.1, stroke_col, 0.3, dashed);
                        canvas.line(p11.0, p11.1, p01.0, p01.1, stroke_col, 0.3, dashed);
                        canvas.line(p01.0, p01.1, p00.0, p00.1, stroke_col, 0.3, dashed);
                    }
                }
            }
        }
    }
    canvas.end_layer();

    // 4c. Named Focus Points (crosshair target + label)
    canvas.begin_layer("layer-focus-points");
    for fp in &patch.focus_points {
        if !layer_is_printable(fp.effective_layer()) {
            continue;
        }
        let (cx, cy) = to_mm(opts.projection.project(fp.pos()));
        let r_mm = (fp.radius * 1000.0 / scale as f32).clamp(2.2, 7.5);
        let fp_col = if fp.color.trim().is_empty() {
            "#b45309"
        } else {
            fp.color.as_str()
        };
        canvas.circle(cx, cy, r_mm, None, Some((fp_col, 0.35)), false);
        canvas.line(
            cx - r_mm * 1.3,
            cy,
            cx + r_mm * 1.3,
            cy,
            fp_col,
            0.30,
            false,
        );
        canvas.line(
            cx,
            cy - r_mm * 1.3,
            cx,
            cy + r_mm * 1.3,
            fp_col,
            0.30,
            false,
        );
        if !fp.name.is_empty() {
            let lbl = if opts.projection == PlanProjection::Top {
                fp.name.clone()
            } else {
                format!("{} (Z={:.1}m)", fp.name, fp.z)
            };
            canvas.text(
                cx,
                cy - r_mm - 1.2,
                &lbl,
                FontKind::Sans,
                2.5,
                TextAlign::Center,
                fp_col,
            );
        }
    }
    canvas.end_layer();

    // 4d. Persistent 2D Dimensions, Stage Axes, Reference Markers, Callouts & Notes
    canvas.begin_layer("layer-annotations");
    let proj_tag = match opts.projection {
        PlanProjection::Top => "top",
        PlanProjection::Front => "front",
        PlanProjection::Side => "side",
    };
    for ann in &patch.annotations {
        if !ann.matches_projection(proj_tag) || !layer_is_printable(ann.effective_layer()) {
            continue;
        }
        draw_annotation_export(canvas, ann, &to_mm, opts.projection);
    }
    canvas.end_layer();

    // 5. Explicit (any orientation) + auto-detected horizontal pipes
    canvas.begin_layer("layer-pipes");
    if opts.show_pipes {
        for ep in &patch.pipes {
            if !layer_is_printable(ep.effective_layer()) {
                continue;
            }
            let stroke_col = if ep.color == "#1c1d22" {
                "#1c1d22"
            } else {
                "#3c424e"
            };
            match ep.kind {
                viz_core::PipeKind::CurvedPipe | viz_core::PipeKind::CurvedTruss => {
                    let is_truss = ep.kind == viz_core::PipeKind::CurvedTruss;
                    let sweep_rad = ep.arc_sweep_deg.abs().to_radians();
                    let arc_len = ep.arc_radius.max(0.3) * sweep_rad;
                    let segs = ((arc_len / ep.bay_length.max(0.2)).round() as usize).clamp(12, 64);
                    let pts = ep.sample_arc_points(segs, 0.0);
                    let [cx, cy, _] = ep.arc_center();
                    let half_w_m = if opts.projection == PlanProjection::Top {
                        (ep.truss_width * 0.5).max(0.08)
                    } else {
                        (ep.truss_height * 0.5).max(0.08)
                    };
                    if is_truss && opts.projection == PlanProjection::Top {
                        let inner: Vec<(f32, f32)> = pts
                            .iter()
                            .map(|p| {
                                let dx = p[0] - cx;
                                let dy = p[1] - cy;
                                let r = dx.hypot(dy).max(1e-4);
                                let ri = (r - half_w_m).max(0.05);
                                to_mm([cx + dx / r * ri, cy + dy / r * ri])
                            })
                            .collect();
                        let outer: Vec<(f32, f32)> = pts
                            .iter()
                            .map(|p| {
                                let dx = p[0] - cx;
                                let dy = p[1] - cy;
                                let r = dx.hypot(dy).max(1e-4);
                                let ro = r + half_w_m;
                                to_mm([cx + dx / r * ro, cy + dy / r * ro])
                            })
                            .collect();
                        for i in 0..pts.len().saturating_sub(1) {
                            canvas.line(
                                inner[i].0,
                                inner[i].1,
                                inner[i + 1].0,
                                inner[i + 1].1,
                                stroke_col,
                                0.42,
                                false,
                            );
                            canvas.line(
                                outer[i].0,
                                outer[i].1,
                                outer[i + 1].0,
                                outer[i + 1].1,
                                stroke_col,
                                0.42,
                                false,
                            );
                            canvas.line(
                                inner[i].0, inner[i].1, outer[i].0, outer[i].1, stroke_col, 0.22,
                                false,
                            );
                            if i % 2 == 0 {
                                canvas.line(
                                    inner[i].0,
                                    inner[i].1,
                                    outer[i + 1].0,
                                    outer[i + 1].1,
                                    stroke_col,
                                    0.22,
                                    false,
                                );
                            } else {
                                canvas.line(
                                    outer[i].0,
                                    outer[i].1,
                                    inner[i + 1].0,
                                    inner[i + 1].1,
                                    stroke_col,
                                    0.22,
                                    false,
                                );
                            }
                        }
                        if let (Some(il), Some(ol)) = (inner.last(), outer.last()) {
                            canvas.line(il.0, il.1, ol.0, ol.1, stroke_col, 0.22, false);
                        }
                    } else {
                        let mm_pts: Vec<(f32, f32)> = pts
                            .iter()
                            .map(|p| to_mm(opts.projection.project(*p)))
                            .collect();
                        let off = if is_truss {
                            (half_w_m * mm_per_m).max(0.7)
                        } else {
                            0.4
                        };
                        for pair in mm_pts.windows(2) {
                            let dx = pair[1].0 - pair[0].0;
                            let dy = pair[1].1 - pair[0].1;
                            let l = dx.hypot(dy);
                            if l > 0.05 {
                                let nx = -dy / l * off;
                                let ny = dx / l * off;
                                canvas.line(
                                    pair[0].0 + nx,
                                    pair[0].1 + ny,
                                    pair[1].0 + nx,
                                    pair[1].1 + ny,
                                    stroke_col,
                                    0.4,
                                    false,
                                );
                                canvas.line(
                                    pair[0].0 - nx,
                                    pair[0].1 - ny,
                                    pair[1].0 - nx,
                                    pair[1].1 - ny,
                                    stroke_col,
                                    0.4,
                                    false,
                                );
                            }
                        }
                    }
                    if opts.projection == PlanProjection::Top {
                        let (mcx, mcy) = to_mm([cx, cy]);
                        canvas.line(mcx - 1.2, mcy, mcx + 1.2, mcy, "#64748b", 0.25, false);
                        canvas.line(mcx, mcy - 1.2, mcx, mcy + 1.2, "#64748b", 0.25, false);
                    }
                    if let Some(last) = pts.last() {
                        let (lx, ly) = to_mm(opts.projection.project(*last));
                        let name_part = if ep.name.is_empty() {
                            String::new()
                        } else {
                            format!("{} · ", ep.name)
                        };
                        let lbl = format!(
                            "{name_part}Ø{:.1}m · {:.0}° · Z={:.1}m",
                            ep.arc_radius * 2.0,
                            ep.arc_sweep_deg.abs(),
                            ep.z
                        );
                        canvas.text(
                            lx + 1.5,
                            ly + 0.8,
                            &lbl,
                            FontKind::Mono,
                            2.3,
                            TextAlign::Start,
                            "#5a5f69",
                        );
                    }
                }
                viz_core::PipeKind::Ladder | viz_core::PipeKind::Boom => {
                    let is_boom = ep.kind == viz_core::PipeKind::Boom;
                    let rung_zs = ep.ladder_rung_z_levels();
                    let half_w_m = (ep.truss_width * 0.5).max(0.18);
                    let half_w_mm = (half_w_m * mm_per_m).max(1.4);
                    if opts.projection == PlanProjection::Top {
                        let (px, py) = to_mm([ep.x_min, ep.y]);
                        canvas.circle(px, py, 1.1, None, Some((stroke_col, 0.45)), false);
                        canvas.line(
                            px - half_w_mm,
                            py,
                            px + half_w_mm,
                            py,
                            stroke_col,
                            0.4,
                            false,
                        );
                        if is_boom {
                            canvas.polygon(
                                &[
                                    (px - 1.6, py - 1.6),
                                    (px + 1.6, py - 1.6),
                                    (px + 1.6, py + 1.6),
                                    (px - 1.6, py + 1.6),
                                ],
                                None,
                                Some((stroke_col, 0.3)),
                                false,
                            );
                        }
                        let lbl = if ep.name.is_empty() {
                            format!("{} H={:.1}m", ep.kind.short_badge(), ep.ladder_height)
                        } else {
                            format!("{} · H={:.1}m", ep.name, ep.ladder_height)
                        };
                        canvas.text(
                            px + half_w_mm + 1.2,
                            py + 0.8,
                            &lbl,
                            FontKind::Mono,
                            2.3,
                            TextAlign::Start,
                            "#5a5f69",
                        );
                    } else {
                        let h = ep.ladder_height.clamp(0.3, 12.0);
                        let (z_bot, z_top) = if is_boom {
                            (0.0_f32, h)
                        } else {
                            ((ep.z - h).max(0.0), ep.z)
                        };
                        let (bx, by) = to_mm(opts.projection.project([ep.x_min, ep.y, z_bot]));
                        let (tx, ty) = to_mm(opts.projection.project([ep.x_min, ep.y, z_top]));
                        if is_boom {
                            canvas.line(bx, by, tx, ty, stroke_col, 0.65, false);
                            canvas.line(
                                bx - half_w_mm,
                                by,
                                bx + half_w_mm,
                                by,
                                stroke_col,
                                0.55,
                                false,
                            );
                        } else {
                            canvas.line(
                                bx - half_w_mm,
                                by,
                                tx - half_w_mm,
                                ty,
                                stroke_col,
                                0.45,
                                false,
                            );
                            canvas.line(
                                bx + half_w_mm,
                                by,
                                tx + half_w_mm,
                                ty,
                                stroke_col,
                                0.45,
                                false,
                            );
                        }
                        for rz in &rung_zs {
                            let (rx, ry) = to_mm(opts.projection.project([ep.x_min, ep.y, *rz]));
                            canvas.line(
                                rx - half_w_mm,
                                ry,
                                rx + half_w_mm,
                                ry,
                                stroke_col,
                                0.35,
                                false,
                            );
                        }
                        let lbl = if ep.name.is_empty() {
                            format!("{} H={:.1}m", ep.kind.short_badge(), h)
                        } else {
                            format!("{} · H={:.1}m", ep.name, h)
                        };
                        canvas.text(
                            tx + half_w_mm + 1.2,
                            ty + 0.8,
                            &lbl,
                            FontKind::Mono,
                            2.3,
                            TextAlign::Start,
                            "#5a5f69",
                        );
                    }
                }
                viz_core::PipeKind::TrussBox
                | viz_core::PipeKind::TrussTri
                | viz_core::PipeKind::TrussFlat => {
                    let p0 = ep.p0();
                    let p1 = ep.p1();
                    let (x0, y0) = to_mm(opts.projection.project(p0));
                    let (x1, y1) = to_mm(opts.projection.project(p1));
                    let dx = x1 - x0;
                    let dy = y1 - y0;
                    let seg_len = dx.hypot(dy);
                    let half_w_m = if opts.projection == PlanProjection::Top {
                        (ep.truss_width * 0.5).max(0.08)
                    } else {
                        (ep.truss_height * 0.5).max(0.08)
                    };
                    let half_w_mm = (half_w_m * mm_per_m).max(0.9);
                    if seg_len < 0.8 {
                        canvas.polygon(
                            &[
                                (x0 - half_w_mm, y0 - half_w_mm),
                                (x0 + half_w_mm, y0 - half_w_mm),
                                (x0 + half_w_mm, y0 + half_w_mm),
                                (x0 - half_w_mm, y0 + half_w_mm),
                            ],
                            None,
                            Some((stroke_col, 0.45)),
                            false,
                        );
                    } else {
                        let nx = -dy / seg_len * half_w_mm;
                        let ny = dx / seg_len * half_w_mm;
                        canvas.line(x0 + nx, y0 + ny, x1 + nx, y1 + ny, stroke_col, 0.45, false);
                        canvas.line(x0 - nx, y0 - ny, x1 - nx, y1 - ny, stroke_col, 0.45, false);
                        if ep.kind == viz_core::PipeKind::TrussTri {
                            canvas.line(x0, y0, x1, y1, stroke_col, 0.25, true);
                        }
                        let world_len = ((p1[0] - p0[0]).powi(2)
                            + (p1[1] - p0[1]).powi(2)
                            + (p1[2] - p0[2]).powi(2))
                        .sqrt();
                        let bays =
                            ((world_len / ep.bay_length.max(0.15)).round() as usize).clamp(2, 60);
                        for i in 0..bays {
                            let t0 = i as f32 / bays as f32;
                            let t1 = (i + 1) as f32 / bays as f32;
                            let ax = x0 + dx * t0;
                            let ay = y0 + dy * t0;
                            let bx = x0 + dx * t1;
                            let by = y0 + dy * t1;
                            canvas.line(
                                ax + nx,
                                ay + ny,
                                ax - nx,
                                ay - ny,
                                stroke_col,
                                0.22,
                                false,
                            );
                            if i % 2 == 0 {
                                canvas.line(
                                    ax + nx,
                                    ay + ny,
                                    bx - nx,
                                    by - ny,
                                    stroke_col,
                                    0.22,
                                    false,
                                );
                            } else {
                                canvas.line(
                                    ax - nx,
                                    ay - ny,
                                    bx + nx,
                                    by + ny,
                                    stroke_col,
                                    0.22,
                                    false,
                                );
                            }
                        }
                        canvas.line(x1 + nx, y1 + ny, x1 - nx, y1 - ny, stroke_col, 0.22, false);
                        let lbl = if ep.name.is_empty() {
                            format!("{} · Z={:.1}m", ep.kind.short_badge(), ep.z)
                        } else {
                            format!("{} · Z={:.1}m", ep.name, ep.z)
                        };
                        canvas.text(
                            x1 + 1.5,
                            y1 + 0.8,
                            &lbl,
                            FontKind::Mono,
                            2.4,
                            TextAlign::Start,
                            "#5a5f69",
                        );
                    }
                }
                viz_core::PipeKind::Pipe => {
                    let p0 = ep.p0();
                    let p1 = ep.p1();
                    let (x0, y0) = to_mm(opts.projection.project(p0));
                    let (x1, y1) = to_mm(opts.projection.project(p1));
                    let dx = x1 - x0;
                    let dy = y1 - y0;
                    let seg_len = dx.hypot(dy);
                    if seg_len < 0.8 {
                        // Pipe viewed end-on: draw small circle
                        canvas.circle(x0, y0, 1.0, None, Some((stroke_col, 0.45)), false);
                    } else {
                        let nx = -dy / seg_len * 0.5;
                        let ny = dx / seg_len * 0.5;
                        canvas.line(x0 + nx, y0 + ny, x1 + nx, y1 + ny, stroke_col, 0.45, false);
                        canvas.line(x0 - nx, y0 - ny, x1 - nx, y1 - ny, stroke_col, 0.45, false);
                        let lbl = if ep.name.is_empty() {
                            format!("Z={:.1}m", ep.z)
                        } else {
                            format!("{} · Z={:.1}m", ep.name, ep.z)
                        };
                        canvas.text(
                            x1 + 1.5,
                            y1 + 0.8,
                            &lbl,
                            FontKind::Mono,
                            2.4,
                            TextAlign::Start,
                            "#5a5f69",
                        );
                    }
                }
            }
        }
        if matches!(opts.projection, PlanProjection::Top | PlanProjection::Front)
            && layer_is_printable(viz_core::LAYER_RIGGING)
        {
            let free_fixtures: Vec<Fixture> = patch
                .fixtures
                .iter()
                .filter(|f| {
                    let pos = [f.position.x, f.position.y, f.position.z];
                    !patch
                        .pipes
                        .iter()
                        .any(|p| p.contains_fixture(pos, 0.35, 0.50))
                })
                .cloned()
                .collect();
            for pipe in detect_pipes(&free_fixtures) {
                let v = if opts.projection == PlanProjection::Top {
                    pipe.y
                } else {
                    pipe.z
                };
                let (x0, y) = to_mm([pipe.x_min, v]);
                let (x1, _) = to_mm([pipe.x_max, v]);
                canvas.line(x0, y - 0.5, x1, y - 0.5, "#505662", 0.4, false);
                canvas.line(x0, y + 0.5, x1, y + 0.5, "#505662", 0.4, false);
                canvas.text(
                    x1 + 1.5,
                    y + 0.8,
                    &format!("Z={:.1}m", pipe.z),
                    FontKind::Mono,
                    2.4,
                    TextAlign::Start,
                    "#5a5f69",
                );
            }
        }
    }
    canvas.end_layer();

    // 6. Focus vectors
    canvas.begin_layer("layer-focus");
    if opts.show_focus_lines && layer_is_printable(viz_core::LAYER_ANNOTATIONS) {
        for f in &printable_fixtures {
            let (x0, y0) =
                to_mm(
                    opts.projection
                        .project([f.position.x, f.position.y, f.position.z]),
                );
            let (x1, y1) =
                to_mm(
                    opts.projection
                        .project([f.focus_point.x, f.focus_point.y, f.focus_point.z]),
                );
            if (x1 - x0).hypot(y1 - y0) > 1.5 {
                canvas.line(x0, y0, x1, y1, "#c87814", 0.25, true);
            }
        }
    }
    canvas.end_layer();

    // 7. Fixtures & Label Legend (real-scale GDTF footprints when available, schematic fallback)
    let footprints: HashMap<&str, ModelFootprint2D> = opts
        .gdtf_models
        .iter()
        .filter_map(|(k, m)| compute_model_footprint(m, opts.projection).map(|fp| (k.as_str(), fp)))
        .collect();

    let sym_r = (0.24 * mm_per_m).clamp(2.2, 6.0);
    canvas.begin_layer("layer-fixtures");
    for f in &printable_fixtures {
        let (cx, cy) = to_mm(
            opts.projection
                .project([f.position.x, f.position.y, f.position.z]),
        );
        let fill = if !f.gel_color.is_empty() && f.gel_color.starts_with('#') {
            f.gel_color.as_str()
        } else {
            "#e8ebf0"
        };
        let angle = fixture_angle_deg(f, opts.projection);
        if let Some(fp) = f.gdtf.as_deref().and_then(|g| footprints.get(g)) {
            draw_footprint_symbol(canvas, fp, cx, cy, angle, mm_per_m, fill);
            if f.fixture_type == viz_core::FixtureType::MovingHead
                && opts.projection == PlanProjection::Top
            {
                let ext = (fp.max_extent_m() * mm_per_m).max(sym_r);
                canvas.push_local(cx, cy, angle);
                canvas.polygon(
                    &[
                        (-ext * 0.20, ext * 0.92),
                        (0.0, ext * 1.22),
                        (ext * 0.20, ext * 0.92),
                    ],
                    Some("#1c1e24"),
                    Some(("#1c1e24", 0.20)),
                    true,
                );
                canvas.pop_local();
            }
        } else {
            draw_symbol(
                canvas,
                f.shape(),
                cx,
                cy,
                angle,
                sym_r,
                f.physical_scale(),
                f.beam_ratio,
                f.beam_rotation,
                fill,
            );
        }
        if opts.projection == PlanProjection::Top {
            let ext = f
                .gdtf
                .as_deref()
                .and_then(|g| footprints.get(g))
                .map_or_else(
                    || sym_r * f.physical_scale().0.max(1.0),
                    |fp| (fp.max_extent_m() * mm_per_m).max(sym_r),
                );
            canvas.push_local(cx, cy, angle);
            if f.has_accessory("barndoor") {
                canvas.line(
                    -ext * 0.42,
                    ext * 0.86,
                    -ext * 0.74,
                    ext * 1.24,
                    "#1c1e24",
                    0.35,
                    false,
                );
                canvas.line(
                    ext * 0.42,
                    ext * 0.86,
                    ext * 0.74,
                    ext * 1.24,
                    "#1c1e24",
                    0.35,
                    false,
                );
            }
            if f.has_accessory("top_hat") || f.has_accessory("half_hat") {
                canvas.line(
                    -ext * 0.42,
                    ext * 0.88,
                    -ext * 0.42,
                    ext * 1.18,
                    "#1c1e24",
                    0.35,
                    false,
                );
                canvas.line(
                    -ext * 0.42,
                    ext * 1.18,
                    ext * 0.42,
                    ext * 1.18,
                    "#1c1e24",
                    0.35,
                    false,
                );
                canvas.line(
                    ext * 0.42,
                    ext * 1.18,
                    ext * 0.42,
                    ext * 0.88,
                    "#1c1e24",
                    0.35,
                    false,
                );
            }
            canvas.pop_local();
        }
    }
    canvas.end_layer();

    canvas.begin_layer("layer-labels");
    for f in &printable_fixtures {
        let (cx, cy) = to_mm(
            opts.projection
                .project([f.position.x, f.position.y, f.position.z]),
        );
        let clearance = f
            .gdtf
            .as_deref()
            .and_then(|g| footprints.get(g))
            .map_or(sym_r, |fp| (fp.max_extent_m() * mm_per_m).max(sym_r));
        let rad = fixture_angle_deg(f, opts.projection).to_radians();
        let (s, c) = rad.sin_cos();
        // Sheet space (Y-down): +Y local = FRONT (lens), -Y local = REAR (cap)
        let fwd = (-s, -c);
        let back = (s, c);
        let side = (c, -s);
        let place_mm = |dir: (f32, f32), base_r: f32, pad: f32, half_w: f32, half_h: f32| {
            let dist = base_r + pad + dir.0.abs() * half_w + dir.1.abs() * half_h;
            (cx + dir.0 * dist, cy + dir.1 * dist)
        };

        let mut rear_cursor = clearance;
        if opts.show_channel {
            if let Some(ch) = f.channel {
                let badge_r = 2.1f32;
                let (bx, by) = (
                    cx + back.0 * (rear_cursor + badge_r + 0.5),
                    cy + back.1 * (rear_cursor + badge_r + 0.5),
                );
                rear_cursor += badge_r * 2.0 + 1.0;
                canvas.circle(
                    bx,
                    by,
                    badge_r,
                    Some("#ffffff"),
                    Some(("#1c1e24", 0.25)),
                    false,
                );
                canvas.text(
                    bx,
                    by + 0.75,
                    &ch.to_string(),
                    FontKind::Mono,
                    2.2,
                    TextAlign::Center,
                    "#16181e",
                );
            }
        }
        if opts.show_gel && !f.gel.is_empty() {
            let hw = (f.gel.chars().count() as f32 * 0.62).max(1.8);
            let (gx, gy) = place_mm(fwd, clearance, 0.9, hw, 1.1);
            canvas.text(
                gx,
                gy + 0.7,
                &f.gel,
                FontKind::Mono,
                2.0,
                TextAlign::Center,
                "#16181e",
            );
        }
        if opts.show_address {
            if let Some(addr) = f.address {
                if !f.virtual_patch {
                    let txt = format!("{}.{:03}", addr.universe, addr.channel);
                    let hw = (txt.len() as f32 * 0.62).max(2.0);
                    let (ax, ay) = place_mm(back, rear_cursor, 0.7, hw, 1.1);
                    canvas.text(
                        ax,
                        ay + 0.7,
                        &txt,
                        FontKind::Mono,
                        2.0,
                        TextAlign::Center,
                        "#5a5f69",
                    );
                }
            }
        }
        if f.fixture_type == viz_core::FixtureType::MovingHead && f.orientation.roll.abs() > 90.0 {
            let (fx, fy) = place_mm((-side.0, -side.1), clearance, 0.8, 1.5, 1.0);
            canvas.text(
                fx,
                fy + 0.6,
                "FL",
                FontKind::Mono,
                1.9,
                TextAlign::Center,
                "#c87814",
            );
        }
        if opts.show_angles && f.fixture_type != viz_core::FixtureType::MovingHead {
            let angles = f.rigging_angles();
            // WinAnsi-safe compact label (no Unicode arrows that fail in PDF Base-14 encoding)
            let lbl = match opts.tilt_convention {
                TiltConvention::FromHorizontal => {
                    format!("{:.0}°", angles.tilt_from_horizontal_deg)
                }
                TiltConvention::FromVertical => format!("{:.0}°V", angles.tilt_from_vertical_deg),
            };
            let hw = (lbl.chars().count() as f32 * 0.6).max(1.5);
            let (ax, ay) = place_mm((-side.0, -side.1), clearance, 0.8, hw, 1.0);
            canvas.text(
                ax,
                ay + 0.6,
                &lbl,
                FontKind::Mono,
                1.9,
                TextAlign::Center,
                "#c87814",
            );
        }
        if opts.show_z_height {
            let lbl = format!("Z{:.1}m", f.position.z);
            let hw = (lbl.len() as f32 * 0.6).max(2.0);
            let (zx, zy) = place_mm(side, clearance, 0.8, hw, 1.0);
            canvas.text(
                zx,
                zy + 0.6,
                &lbl,
                FontKind::Mono,
                1.9,
                TextAlign::Center,
                "#5a5f69",
            );
        }
    }
    canvas.end_layer();

    canvas.pop_clip();

    // 8. Graphical scale bar (bottom-left)
    canvas.begin_layer("layer-scalebar");
    let bar_meters = if scale <= 50 { 2 } else { 5 };
    let bar_w = world_to_paper_mm(bar_meters as f32, scale);
    let bx = margin + 6.0;
    let by = ph - margin - 8.0;
    let seg_w = bar_w / bar_meters as f32;
    for i in 0..bar_meters {
        let fill = if i % 2 == 0 { "#1c1e24" } else { "#ffffff" };
        canvas.rect(
            bx + i as f32 * seg_w,
            by,
            seg_w,
            2.0,
            Some(fill),
            Some(("#1c1e24", 0.25)),
        );
    }
    canvas.text(
        bx,
        by - 1.2,
        "0",
        FontKind::Mono,
        2.4,
        TextAlign::Start,
        "#1c1e24",
    );
    canvas.text(
        bx + bar_w,
        by - 1.2,
        &format!("{bar_meters} m (1:{scale})"),
        FontKind::Mono,
        2.4,
        TextAlign::End,
        "#1c1e24",
    );
    canvas.end_layer();

    // 9. Instrument Summary (above Title Block)
    let tb_x = pw - margin - tb_w;
    let tb_y = ph - margin - tb_h;
    if opts.show_summary && !printable_fixtures.is_empty() {
        struct SummaryAcc {
            shape: FixtureShape,
            fp: Option<u16>,
            gdtf: Option<String>,
            count: usize,
        }
        let mut grouped: BTreeMap<(String, u16), SummaryAcc> = BTreeMap::new();
        for f in &printable_fixtures {
            let label = if f.name.trim().is_empty() {
                format!("{:?}", f.fixture_type)
            } else {
                f.name.trim().to_string()
            };
            let entry = grouped
                .entry((label, f.footprint.unwrap_or(0)))
                .or_insert(SummaryAcc {
                    shape: f.shape(),
                    fp: f.footprint,
                    gdtf: f.gdtf.clone(),
                    count: 0,
                });
            if entry.gdtf.is_none() && f.gdtf.is_some() {
                entry.gdtf.clone_from(&f.gdtf);
            }
            entry.count += 1;
        }
        let rows: Vec<_> = grouped.into_iter().take(18).collect();
        let row_h = 4.2f32;
        let sum_h = 7.0 + rows.len() as f32 * row_h + 2.0;
        let sum_y = (tb_y - sum_h - 2.0).max(margin + 2.0);
        canvas.begin_layer("layer-summary");
        canvas.rect(
            tb_x,
            sum_y,
            tb_w,
            sum_h,
            Some("#ffffff"),
            Some(("#1c1e24", 0.4)),
        );
        canvas.text(
            tb_x + 2.5,
            sum_y + 4.5,
            &format!("Instrument Summary ({})", printable_fixtures.len()),
            FontKind::SansBold,
            2.8,
            TextAlign::Start,
            "#16181e",
        );
        for (i, ((name, _), acc)) in rows.iter().enumerate() {
            let ry = sum_y + 8.5 + i as f32 * row_h;
            if let Some(model_fp) = acc.gdtf.as_deref().and_then(|g| footprints.get(g)) {
                let mini_scale = 1.4 / model_fp.max_extent_m();
                draw_footprint_symbol(
                    canvas,
                    model_fp,
                    tb_x + 4.5,
                    ry - 0.8,
                    0.0,
                    mini_scale,
                    "#e8ebf0",
                );
            } else {
                draw_symbol(
                    canvas,
                    acc.shape,
                    tb_x + 4.5,
                    ry - 0.8,
                    0.0,
                    1.2,
                    (1.0, 1.0),
                    1.0,
                    0.0,
                    "#e8ebf0",
                );
            }
            let fp_str = acc.fp.map(|n| format!(" ({n}ch)")).unwrap_or_default();
            canvas.text(
                tb_x + 8.0,
                ry,
                &format!("{name}{fp_str}"),
                FontKind::Sans,
                2.4,
                TextAlign::Start,
                "#16181e",
            );
            canvas.text(
                tb_x + tb_w - 2.5,
                ry,
                &format!("×{}", acc.count),
                FontKind::Mono,
                2.4,
                TextAlign::End,
                "#5a5f69",
            );
        }
        canvas.end_layer();

        // 9b. Gel Cut List (above Instrument Summary — never truncated)
        let gel_rows = viz_core::gels::build_gel_cut_list_by_fixture(
            printable_fixtures
                .iter()
                .map(|f| (f.name.trim(), f.gel.as_str())),
        );
        if opts.gel_cut_list != GelCutListMode::Off && !gel_rows.is_empty() {
            let total_sheets: usize = gel_rows.iter().map(|r| r.count).sum();
            let g_row_h = 3.8f32;
            let avail_h = (sum_y - margin - 4.0).max(0.0);
            let max_fit_1col = (((avail_h - 9.0) / g_row_h).floor().max(0.0) as usize).min(14);
            let fits_on_sheet =
                opts.gel_cut_list == GelCutListMode::Auto && gel_rows.len() <= max_fit_1col;

            if fits_on_sheet {
                let g_h = 6.8 + gel_rows.len() as f32 * g_row_h + 1.8;
                let g_y = (sum_y - g_h - 2.0).max(margin + 2.0);
                canvas.begin_layer("layer-gel-summary");
                canvas.rect(
                    tb_x,
                    g_y,
                    tb_w,
                    g_h,
                    Some("#ffffff"),
                    Some(("#1c1e24", 0.4)),
                );
                canvas.text(
                    tb_x + 2.5,
                    g_y + 4.3,
                    &format!("Gel Cut List ({total_sheets})"),
                    FontKind::SansBold,
                    2.6,
                    TextAlign::Start,
                    "#16181e",
                );
                for (i, row) in gel_rows.iter().enumerate() {
                    let ry = g_y + 8.0 + i as f32 * g_row_h;
                    draw_gel_cut_row_compact(canvas, tb_x, tb_w, ry, row);
                }
                canvas.end_layer();
            } else if for_pdf {
                needs_dedicated_gel_page = true;
                if avail_h >= 10.0 {
                    let note_h = 8.0f32;
                    let note_y = (sum_y - note_h - 2.0).max(margin + 2.0);
                    canvas.begin_layer("layer-gel-summary");
                    canvas.rect(
                        tb_x,
                        note_y,
                        tb_w,
                        note_h,
                        Some("#ffffff"),
                        Some(("#1c1e24", 0.4)),
                    );
                    canvas.text(
                        tb_x + 2.5,
                        note_y + 5.0,
                        &format!(
                            "Gel Cut List: {total_sheets} sheets ({} filters) — see dedicated page",
                            gel_rows.len()
                        ),
                        FontKind::SansBold,
                        2.1,
                        TextAlign::Start,
                        "#16181e",
                    );
                    canvas.end_layer();
                }
            } else {
                // Single-page SVG: expand into multiple columns to show 100% of gels
                let rows_per_col = max_fit_1col.max(1);
                let num_cols = gel_rows.len().div_ceil(rows_per_col).max(1);
                let max_total_w = (tb_x + tb_w - (margin + 2.0)).max(tb_w);
                let col_w = (max_total_w / num_cols as f32).min(tb_w).max(38.0);
                let total_w = (col_w * num_cols as f32).min(max_total_w);
                let gx = (tb_x + tb_w - total_w).max(margin + 2.0);
                let actual_rows = gel_rows.len().min(rows_per_col);
                let g_h = 6.8 + actual_rows as f32 * g_row_h + 1.8;
                let g_y = (sum_y - g_h - 2.0).max(margin + 2.0);
                canvas.begin_layer("layer-gel-summary");
                canvas.rect(
                    gx,
                    g_y,
                    total_w,
                    g_h,
                    Some("#ffffff"),
                    Some(("#1c1e24", 0.4)),
                );
                canvas.text(
                    gx + 2.5,
                    g_y + 4.3,
                    &format!("Gel Cut List ({total_sheets})"),
                    FontKind::SansBold,
                    2.6,
                    TextAlign::Start,
                    "#16181e",
                );
                for (col_idx, chunk) in gel_rows.chunks(rows_per_col).enumerate() {
                    let cx = gx + col_idx as f32 * col_w;
                    if col_idx > 0 {
                        canvas.line(cx, g_y + 6.0, cx, g_y + g_h - 1.0, "#c8ccd4", 0.25, false);
                    }
                    for (i, row) in chunk.iter().enumerate() {
                        let ry = g_y + 8.0 + i as f32 * g_row_h;
                        draw_gel_cut_row_compact(canvas, cx, col_w, ry, row);
                    }
                }
                canvas.end_layer();
            }
        }

        // 9c. Accessories Summary (if any accessories or color frames exist)
        let acc_rows = build_accessories_summary(&printable_fixtures);
        if !acc_rows.is_empty() {
            let a_row_h = 3.8f32;
            let a_h = 6.8 + acc_rows.len() as f32 * a_row_h + 1.8;
            let gel_offset = if opts.gel_cut_list != GelCutListMode::Off && !gel_rows.is_empty() {
                if opts.gel_cut_list == GelCutListMode::Auto {
                    (6.8 + gel_rows.len() as f32 * 3.8 + 1.8) + 2.0
                } else {
                    10.0
                }
            } else {
                0.0
            };
            let a_y = sum_y - gel_offset - a_h - 2.0;
            if a_y >= margin + 2.0 {
                let total_acc: usize = acc_rows.iter().map(|(_, c)| *c).sum();
                canvas.begin_layer("layer-accessories-summary");
                canvas.rect(
                    tb_x,
                    a_y,
                    tb_w,
                    a_h,
                    Some("#ffffff"),
                    Some(("#1c1e24", 0.4)),
                );
                canvas.text(
                    tb_x + 2.5,
                    a_y + 4.3,
                    &format!("Accessories ({total_acc})"),
                    FontKind::SansBold,
                    2.6,
                    TextAlign::Start,
                    "#16181e",
                );
                for (i, (acc_name, acc_cnt)) in acc_rows.iter().enumerate() {
                    let ry = a_y + 8.0 + i as f32 * a_row_h;
                    canvas.text(
                        tb_x + 3.0,
                        ry,
                        acc_name,
                        FontKind::Sans,
                        2.3,
                        TextAlign::Start,
                        "#16181e",
                    );
                    canvas.text(
                        tb_x + tb_w - 2.5,
                        ry,
                        &format!("×{acc_cnt}"),
                        FontKind::Mono,
                        2.3,
                        TextAlign::End,
                        "#5a5f69",
                    );
                }
                canvas.end_layer();
            }
        }
    }

    // 10. Title Block (bottom-right)
    canvas.begin_layer("layer-titleblock");
    canvas.rect(
        tb_x,
        tb_y,
        tb_w,
        tb_h,
        Some("#ffffff"),
        Some(("#1c1e24", 0.55)),
    );
    canvas.line(
        tb_x,
        tb_y + 10.0,
        tb_x + tb_w,
        tb_y + 10.0,
        "#1c1e24",
        0.35,
        false,
    );
    canvas.line(
        tb_x,
        tb_y + 23.0,
        tb_x + tb_w,
        tb_y + 23.0,
        "#1c1e24",
        0.30,
        false,
    );

    let title = if opts.title_block.title.trim().is_empty() {
        "Lighting Plot"
    } else {
        opts.title_block.title.trim()
    };
    canvas.text(
        tb_x + 3.0,
        tb_y + 6.8,
        title,
        FontKind::SansBold,
        4.2,
        TextAlign::Start,
        "#16181e",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 15.0,
        &format!("Venue: {}", opts.title_block.venue),
        FontKind::Sans,
        2.6,
        TextAlign::Start,
        "#16181e",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 20.0,
        &format!("LD: {}", opts.title_block.designer),
        FontKind::Sans,
        2.6,
        TextAlign::Start,
        "#16181e",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 27.8,
        &format!(
            "Scale 1:{scale} · {} · {} · {} fixt.",
            paper_name(opts.paper),
            opts.projection.label(),
            patch.fixtures.len()
        ),
        FontKind::Mono,
        2.4,
        TextAlign::Start,
        "#5a5f69",
    );
    canvas.text(
        tb_x + 3.0,
        tb_y + 31.8,
        &format!("Date: {} · OpenLightingConsole", opts.title_block.date),
        FontKind::Mono,
        2.3,
        TextAlign::Start,
        "#5a5f69",
    );
    canvas.end_layer();
    needs_dedicated_gel_page
}

pub(crate) fn draw_dim_segment_export<C: VectorCanvas + ?Sized>(
    canvas: &mut C,
    a_mm: (f32, f32),
    b_mm: (f32, f32),
    da_mm: (f32, f32),
    db_mm: (f32, f32),
    label: &str,
    col: &str,
) {
    // Extension lines
    canvas.line(a_mm.0, a_mm.1, da_mm.0, da_mm.1, col, 0.18, false);
    canvas.line(b_mm.0, b_mm.1, db_mm.0, db_mm.1, col, 0.18, false);
    // Dimension line
    canvas.line(da_mm.0, da_mm.1, db_mm.0, db_mm.1, col, 0.28, false);
    // 45° architectural ticks
    let dx = db_mm.0 - da_mm.0;
    let dy = db_mm.1 - da_mm.1;
    let len = dx.hypot(dy).max(1e-4);
    let ux = dx / len;
    let uy = dy / len;
    let nx = -uy;
    let ny = ux;
    let t = 1.1;
    for p in [da_mm, db_mm] {
        let tx = (ux + nx) * std::f32::consts::FRAC_1_SQRT_2 * t;
        let ty = (uy + ny) * std::f32::consts::FRAC_1_SQRT_2 * t;
        canvas.line(p.0 - tx, p.1 - ty, p.0 + tx, p.1 + ty, col, 0.35, false);
    }
    let mx = 0.5 * (da_mm.0 + db_mm.0) + nx * 1.4;
    let my = 0.5 * (da_mm.1 + db_mm.1) + ny * 1.4;
    canvas.text(mx, my, label, FontKind::Mono, 2.3, TextAlign::Center, col);
}

pub(crate) fn draw_annotation_export<C: VectorCanvas + ?Sized, F: Fn([f32; 2]) -> (f32, f32)>(
    canvas: &mut C,
    ann: &viz_core::PlanAnnotation,
    to_mm: &F,
    proj: PlanProjection,
) {
    use viz_core::AnnotationKind;
    let col = if ann.color.trim().is_empty() {
        match ann.kind {
            AnnotationKind::CenterLine | AnnotationKind::PlasterLine => "#0f766e",
            AnnotationKind::RefMarker => "#7c3aed",
            AnnotationKind::Callout | AnnotationKind::Note => "#1e293b",
            _ => "#1d4ed8",
        }
    } else {
        ann.color.as_str()
    };

    match ann.kind {
        AnnotationKind::DimLinear if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let p1 = ann.points[1];
            let horiz = (p1[0] - p0[0]).abs() >= (p1[1] - p0[1]).abs();
            let (d0, d1, dist) = if horiz {
                let y_ref = if ann.offset >= 0.0 {
                    p0[1].max(p1[1]) + ann.offset
                } else {
                    p0[1].min(p1[1]) + ann.offset
                };
                ([p0[0], y_ref], [p1[0], y_ref], (p1[0] - p0[0]).abs())
            } else {
                let x_ref = if ann.offset >= 0.0 {
                    p0[0].max(p1[0]) + ann.offset
                } else {
                    p0[0].min(p1[0]) + ann.offset
                };
                ([x_ref, p0[1]], [x_ref, p1[1]], (p1[1] - p0[1]).abs())
            };
            let lbl = if ann.text.is_empty() {
                format!("{dist:.2} m")
            } else {
                ann.text.clone()
            };
            draw_dim_segment_export(
                canvas,
                to_mm(p0),
                to_mm(p1),
                to_mm(d0),
                to_mm(d1),
                &lbl,
                col,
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
            draw_dim_segment_export(
                canvas,
                to_mm(p0),
                to_mm(p1),
                to_mm(d0),
                to_mm(d1),
                &lbl,
                col,
            );
        }
        AnnotationKind::DimChain if ann.points.len() >= 2 => {
            let first = ann.points[0];
            let Some(&last) = ann.points.last() else {
                return;
            };
            let horiz = (last[0] - first[0]).abs() >= (last[1] - first[1]).abs();
            let ref_coord = if horiz {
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
                    (
                        [p0[0], ref_coord],
                        [p1[0], ref_coord],
                        (p1[0] - p0[0]).abs(),
                    )
                } else {
                    (
                        [ref_coord, p0[1]],
                        [ref_coord, p1[1]],
                        (p1[1] - p0[1]).abs(),
                    )
                };
                draw_dim_segment_export(
                    canvas,
                    to_mm(p0),
                    to_mm(p1),
                    to_mm(d0),
                    to_mm(d1),
                    &format!("{dist:.2} m"),
                    col,
                );
            }
        }
        AnnotationKind::DimBaseline if ann.points.len() >= 2 => {
            let p0 = ann.points[0];
            let Some(&last) = ann.points.last() else {
                return;
            };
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
                draw_dim_segment_export(
                    canvas,
                    to_mm(p0),
                    to_mm(pi),
                    to_mm(d0),
                    to_mm(d1),
                    &format!("{dist:.2} m"),
                    col,
                );
            }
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
            let vm = to_mm(v);
            let e1 = to_mm([v[0] + a1.cos() * d1, v[1] + a1.sin() * d1]);
            let e2 = to_mm([v[0] + a2.cos() * d2, v[1] + a2.sin() * d2]);
            canvas.line(vm.0, vm.1, e1.0, e1.1, col, 0.2, false);
            canvas.line(vm.0, vm.1, e2.0, e2.1, col, 0.2, false);
            let segs = 20usize;
            for i in 0..segs {
                let t0 = a1 + sweep * (i as f32 / segs as f32);
                let t1 = a1 + sweep * ((i + 1) as f32 / segs as f32);
                let p0m = to_mm([v[0] + t0.cos() * r, v[1] + t0.sin() * r]);
                let p1m = to_mm([v[0] + t1.cos() * r, v[1] + t1.sin() * r]);
                canvas.line(p0m.0, p0m.1, p1m.0, p1m.1, col, 0.28, false);
            }
            let mid_a = a1 + sweep * 0.5;
            let lm = to_mm([
                v[0] + mid_a.cos() * (r * 1.28),
                v[1] + mid_a.sin() * (r * 1.28),
            ]);
            let lbl = if ann.text.is_empty() {
                format!("{:.1}°", sweep.abs().to_degrees())
            } else {
                ann.text.clone()
            };
            canvas.text(
                lm.0,
                lm.1,
                &lbl,
                FontKind::Mono,
                2.3,
                TextAlign::Center,
                col,
            );
        }
        AnnotationKind::DimRadial if ann.points.len() >= 2 => {
            let c = ann.points[0];
            let rim = ann.points[1];
            let radius = (rim[0] - c[0]).hypot(rim[1] - c[1]);
            let cm = to_mm(c);
            let rm = to_mm(rim);
            canvas.circle(cm.0, cm.1, 0.7, Some(col), None, false);
            if ann.diameter {
                let opp = to_mm([2.0 * c[0] - rim[0], 2.0 * c[1] - rim[1]]);
                canvas.line(opp.0, opp.1, rm.0, rm.1, col, 0.28, false);
            } else {
                canvas.line(cm.0, cm.1, rm.0, rm.1, col, 0.28, false);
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
            canvas.text(
                rm.0 + 1.8,
                rm.1 - 1.2,
                &lbl,
                FontKind::Mono,
                2.3,
                TextAlign::Start,
                col,
            );
        }
        AnnotationKind::DimElevation if !ann.points.is_empty() => {
            let p = ann.points[0];
            let pm = to_mm(p);
            let r = 2.0;
            canvas.circle(pm.0, pm.1, r, None, Some((col, 0.3)), false);
            canvas.line(pm.0 - r * 1.4, pm.1, pm.0 + r * 3.0, pm.1, col, 0.25, false);
            canvas.line(pm.0, pm.1 - r * 1.4, pm.0, pm.1 + r * 1.4, col, 0.25, false);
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
            canvas.text(
                pm.0 + r * 1.5,
                pm.1 - 1.0,
                &lbl,
                FontKind::Mono,
                2.3,
                TextAlign::Start,
                col,
            );
        }
        AnnotationKind::CenterLine | AnnotationKind::PlasterLine if ann.points.len() >= 2 => {
            let p0 = to_mm(ann.points[0]);
            let p1 = to_mm(ann.points[1]);
            canvas.line(p0.0, p0.1, p1.0, p1.1, col, 0.32, true);
            let tag = if !ann.text.is_empty() {
                ann.text.as_str()
            } else if ann.kind == AnnotationKind::CenterLine {
                "CL"
            } else {
                "PL"
            };
            for end in [p0, p1] {
                canvas.circle(end.0, end.1, 2.5, Some("#ffffff"), Some((col, 0.3)), false);
                canvas.text(
                    end.0,
                    end.1 + 0.8,
                    tag,
                    FontKind::Sans,
                    2.2,
                    TextAlign::Center,
                    col,
                );
            }
        }
        AnnotationKind::RefMarker if ann.points.len() >= 2 => {
            let p0 = to_mm(ann.points[0]);
            let p1 = to_mm(ann.points[1]);
            canvas.line(p0.0, p0.1, p1.0, p1.1, col, 0.32, false);
            canvas.circle(p0.0, p0.1, 2.8, Some("#ffffff"), Some((col, 0.35)), false);
            let tag = if ann.text.is_empty() {
                "A-A"
            } else {
                ann.text.as_str()
            };
            canvas.text(
                p0.0,
                p0.1 + 0.9,
                tag,
                FontKind::Sans,
                2.3,
                TextAlign::Center,
                col,
            );
        }
        AnnotationKind::Callout if ann.points.len() >= 2 => {
            let p0 = to_mm(ann.points[0]);
            let p1 = to_mm(ann.points[1]);
            canvas.line(p0.0, p0.1, p1.0, p1.1, col, 0.25, false);
            canvas.circle(p0.0, p0.1, 0.8, Some(col), None, false);
            let lbl = if ann.text.is_empty() {
                "Note"
            } else {
                ann.text.as_str()
            };
            canvas.text(
                p1.0 + 1.2,
                p1.1 - 0.6,
                lbl,
                FontKind::Sans,
                2.5,
                TextAlign::Start,
                col,
            );
        }
        AnnotationKind::Note if !ann.points.is_empty() => {
            let p0 = to_mm(ann.points[0]);
            let lbl = if ann.text.is_empty() {
                "Note"
            } else {
                ann.text.as_str()
            };
            canvas.text(p0.0, p0.1, lbl, FontKind::Sans, 2.6, TextAlign::Start, col);
        }
        _ => {}
    }
}
