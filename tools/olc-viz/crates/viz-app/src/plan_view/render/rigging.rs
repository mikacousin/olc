//! Drapery, lighting pipes, alignment guides, and focus points.

use super::super::*;
use super::PlanRenderCtx;

pub(super) fn draw_rigging(ctx: &PlanRenderCtx<'_>, state: &mut PlanInteractionState) {
    let PlanRenderCtx {
        painter,
        rect,
        camera,
        settings,
        patch,
        pal,
        proj,
        proj_str,
        p_idx,
        proj_slot_offset,
        resolved,
        scenery,
        scene_assets,
        fixture_models,
        model_quality,
        selected_pipe,
        selected_drapery,
        selected_focus_point,
        selected_annotation,
        selected_scene_object,
        selected_underlay_uid,
        underlay_draws,
        dwg_preview,
        dwg_pipes_preview,
        dwg_draperies_preview,
        dwg_section_overlay,
        selected_fixtures,
        alt_held,
        shift_held,
        canvas_hovered,
        canvas_hover_pos,
        layer_order,
        underlay_st,
        stage_st,
        scenery_st,
        rigging_st,
        ann_st,
        snappable_pipes,
        detected_pipes,
        preview_fix,
        get_layer_state,
        resolve_point,
        sym_size,
        hover_pos,
        snap_plan_object,
    } = *ctx;
    let _ = (
        painter,
        rect,
        camera,
        settings,
        patch,
        pal,
        proj,
        proj_str,
        p_idx,
        proj_slot_offset,
        resolved,
        scenery,
        scene_assets,
        fixture_models,
        model_quality,
        selected_pipe,
        selected_drapery,
        selected_focus_point,
        selected_annotation,
        selected_scene_object,
        selected_underlay_uid,
        underlay_draws,
        dwg_preview,
        dwg_pipes_preview,
        dwg_draperies_preview,
        dwg_section_overlay,
        selected_fixtures,
        alt_held,
        shift_held,
        canvas_hovered,
        canvas_hover_pos,
        layer_order,
        underlay_st,
        stage_st,
        scenery_st,
        rigging_st,
        ann_st,
        snappable_pipes,
        detected_pipes,
        preview_fix,
        get_layer_state,
        resolve_point,
        sym_size,
        hover_pos,
        snap_plan_object,
    );
    // 2a. Parametric drapery (legs, borders, curtains, cycs, scrims)
    if settings.show_drapery && !patch.draperies.is_empty() {
        let sel_accent = egui::Color32::from_rgb(215, 130, 235);
        for d in &patch.draperies {
            let d_st = get_layer_state(d.effective_layer());
            if !d_st.visible {
                continue;
            }
            let mut eff = d.clone();
            if let Some(dd) = state.dragging_drapery.as_ref().filter(|dd| dd.uid == d.uid) {
                eff.x1 = dd.cur_p0[0];
                eff.y1 = dd.cur_p0[1];
                eff.x2 = dd.cur_p1[0];
                eff.y2 = dd.cur_p1[1];
            }
            let is_sel = selected_drapery == Some(d.uid.as_str());
            let base_col = if is_sel {
                sel_accent
            } else {
                let rgb = parse_hex_color(&eff.color);
                let lum = rgb[0] * 0.299 + rgb[1] * 0.587 + rgb[2] * 0.114;
                let col = if !settings.paper_theme && lum < 0.25 {
                    egui::Color32::from_rgb(155, 162, 182)
                } else if settings.paper_theme && lum > 0.78 {
                    egui::Color32::from_rgb(90, 102, 122)
                } else {
                    egui::Color32::from_rgb(
                        (rgb[0] * 255.0) as u8,
                        (rgb[1] * 255.0) as u8,
                        (rgb[2] * 255.0) as u8,
                    )
                };
                col.gamma_multiply(d_st.alpha)
            };
            let dashed = matches!(
                eff.kind,
                viz_core::DraperyKind::Border | viz_core::DraperyKind::Scrim
            );
            let width = if is_sel { 2.6 } else { 1.9 };
            let stroke = egui::Stroke::new(width, base_col);
            match proj {
                PlanProjection::Top => {
                    for poly in eff.top_polylines_2d() {
                        let screen_pts: Vec<egui::Pos2> = poly
                            .iter()
                            .map(|&pt| camera.world_to_screen(pt, rect))
                            .collect();
                        if dashed {
                            for pair in screen_pts.windows(2) {
                                draw_dashed_line(painter, pair[0], pair[1], stroke, 6.0, 4.0);
                            }
                        } else if screen_pts.len() >= 2 {
                            painter.add(egui::Shape::line(screen_pts, stroke));
                        }
                    }
                    let p0 = camera.world_to_screen([eff.x1, eff.y1], rect);
                    let p1 = camera.world_to_screen([eff.x2, eff.y2], rect);
                    if is_sel {
                        for ep in [p0, p1] {
                            let hr = egui::Rect::from_center_size(ep, egui::vec2(7.0, 7.0));
                            painter.rect_filled(hr, 1.0, pal.bg);
                            painter.rect_stroke(
                                hr,
                                1.0,
                                egui::Stroke::new(1.5, sel_accent),
                                egui::StrokeKind::Middle,
                            );
                        }
                    }
                    if camera.pixels_per_meter >= 18.0 && !eff.name.is_empty() {
                        let mid = camera.world_to_screen(eff.center_2d(), rect);
                        painter.text(
                            mid + egui::vec2(0.0, -9.0),
                            egui::Align2::CENTER_BOTTOM,
                            &eff.name,
                            egui::FontId::proportional(9.5),
                            base_col,
                        );
                    }
                }
                PlanProjection::Front | PlanProjection::Side => {
                    let z_bot = eff.z_bottom();
                    let z_top = eff.z_top;
                    let fill_alpha = (eff.opacity * 0.22 * d_st.alpha).clamp(0.04, 0.35);
                    let fill_col = base_col.gamma_multiply(fill_alpha);
                    for (a, b) in eff.panel_segments_2d() {
                        let s0 = camera.world_to_screen(proj.project([a[0], a[1], z_bot]), rect);
                        let s1 = camera.world_to_screen(proj.project([b[0], b[1], z_top]), rect);
                        let r = egui::Rect::from_two_pos(s0, s1);
                        painter.rect_filled(r, 0.0, fill_col);
                        if dashed {
                            draw_dashed_line(
                                painter,
                                r.left_top(),
                                r.right_top(),
                                stroke,
                                6.0,
                                4.0,
                            );
                            draw_dashed_line(
                                painter,
                                r.right_top(),
                                r.right_bottom(),
                                stroke,
                                6.0,
                                4.0,
                            );
                            draw_dashed_line(
                                painter,
                                r.right_bottom(),
                                r.left_bottom(),
                                stroke,
                                6.0,
                                4.0,
                            );
                            draw_dashed_line(
                                painter,
                                r.left_bottom(),
                                r.left_top(),
                                stroke,
                                6.0,
                                4.0,
                            );
                        } else {
                            painter.rect_stroke(r, 0.0, stroke, egui::StrokeKind::Middle);
                        }
                    }
                }
            }
        }
    }

    // 2b. Explicit (any orientation / projection) + auto-detected horizontal lighting pipes
    if settings.show_pipes && (!patch.pipes.is_empty() || !detected_pipes.is_empty()) {
        let cyan = egui::Color32::from_rgb(50, 145, 165);
        // Render explicit pipes (respecting each pipe's own layer visibility & alpha)
        for ep in &patch.pipes {
            let p_st = get_layer_state(ep.effective_layer());
            if !p_st.visible {
                continue;
            }
            let drag_ov = state.dragging_pipe.as_ref().filter(|dp| dp.uid == ep.uid);
            let (ep0, ep1) = match drag_ov {
                Some(dp) => (dp.cur_p0, dp.cur_p1),
                None => (ep.p0(), ep.p1()),
            };
            let is_sel_pipe = selected_pipe.is_some_and(|sel| sel == ep.uid);
            let col = if is_sel_pipe || drag_ov.is_some() {
                cyan
            } else {
                pal.stage_border.gamma_multiply(p_st.alpha)
            };
            let bar_stroke = egui::Stroke::new(if is_sel_pipe { 2.6 } else { 2.0 }, col);
            let cap_stroke = egui::Stroke::new(1.5, col);
            if ep.is_curved() {
                let segs = ((ep.arc_sweep_deg.abs() / 8.0).ceil() as usize).clamp(12, 64);
                if ep.kind == viz_core::PipeKind::CurvedTruss {
                    let hw = ep.truss_width * 0.5;
                    let inner: Vec<egui::Pos2> = ep
                        .sample_arc_points(segs, -hw)
                        .iter()
                        .map(|&p| camera.world_to_screen(proj.project(p), rect))
                        .collect();
                    let outer: Vec<egui::Pos2> = ep
                        .sample_arc_points(segs, hw)
                        .iter()
                        .map(|&p| camera.world_to_screen(proj.project(p), rect))
                        .collect();
                    painter.add(egui::Shape::line(inner.clone(), bar_stroke));
                    painter.add(egui::Shape::line(outer.clone(), bar_stroke));
                    let web_stroke = egui::Stroke::new(1.0, col.gamma_multiply(0.75));
                    for i in 0..segs {
                        painter.line_segment([inner[i], outer[i]], web_stroke);
                        painter.line_segment([inner[i], outer[i + 1]], web_stroke);
                    }
                    painter.line_segment([inner[segs], outer[segs]], web_stroke);
                } else {
                    let pts: Vec<egui::Pos2> = ep
                        .sample_arc_points(segs, 0.0)
                        .iter()
                        .map(|&p| camera.world_to_screen(proj.project(p), rect))
                        .collect();
                    painter.add(egui::Shape::line(pts, bar_stroke));
                }
                let c_sp = camera.world_to_screen(proj.project(ep.arc_center()), rect);
                painter.line_segment(
                    [c_sp - egui::vec2(5.0, 0.0), c_sp + egui::vec2(5.0, 0.0)],
                    cap_stroke,
                );
                painter.line_segment(
                    [c_sp - egui::vec2(0.0, 5.0), c_sp + egui::vec2(0.0, 5.0)],
                    cap_stroke,
                );
                if camera.pixels_per_meter >= 14.0 {
                    let lbl = format!(
                        "{} · Ø{:.1}m {:.0}° Z={:.2}m",
                        if ep.name.is_empty() {
                            ep.kind.short_badge()
                        } else {
                            ep.name.as_str()
                        },
                        ep.arc_radius * 2.0,
                        ep.arc_sweep_deg.abs(),
                        ep.z
                    );
                    painter.text(
                        c_sp + egui::vec2(0.0, 8.0),
                        egui::Align2::CENTER_TOP,
                        lbl,
                        egui::FontId::monospace(9.0),
                        if is_sel_pipe {
                            cyan
                        } else {
                            pal.text_muted.gamma_multiply(p_st.alpha)
                        },
                    );
                }
                continue;
            }
            if ep.is_vertical_rig() {
                if proj == PlanProjection::Top {
                    let cx = if ep.kind == viz_core::PipeKind::Boom {
                        ep.x_min
                    } else {
                        0.5 * (ep0[0] + ep1[0])
                    };
                    let cy = ep0[1];
                    let sp = camera.world_to_screen([cx, cy], rect);
                    if ep.kind == viz_core::PipeKind::Boom {
                        let r = egui::Rect::from_center_size(sp, egui::vec2(12.0, 12.0));
                        painter.rect_stroke(r, 1.0, bar_stroke, egui::StrokeKind::Inside);
                        painter.circle_filled(sp, 3.0, col);
                    } else {
                        let hw = (ep.truss_width * 0.5).max(0.20);
                        let p_l = camera.world_to_screen([cx - hw, cy], rect);
                        let p_r = camera.world_to_screen([cx + hw, cy], rect);
                        painter.line_segment([p_l, p_r], bar_stroke);
                        painter.circle_filled(p_l, 2.8, col);
                        painter.circle_filled(p_r, 2.8, col);
                    }
                    if camera.pixels_per_meter >= 14.0 {
                        let lbl = format!(
                            "{} · H={:.1}m ({}r)",
                            if ep.name.is_empty() {
                                ep.kind.short_badge()
                            } else {
                                ep.name.as_str()
                            },
                            ep.ladder_height,
                            ep.rung_count
                        );
                        painter.text(
                            sp + egui::vec2(8.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            lbl,
                            egui::FontId::monospace(9.0),
                            if is_sel_pipe {
                                cyan
                            } else {
                                pal.text_muted.gamma_multiply(p_st.alpha)
                            },
                        );
                    }
                } else {
                    let cx = if ep.kind == viz_core::PipeKind::Boom {
                        ep.x_min
                    } else {
                        0.5 * (ep0[0] + ep1[0])
                    };
                    let (zb, zt) = if ep.kind == viz_core::PipeKind::Boom {
                        (0.0, ep.ladder_height)
                    } else {
                        ((ep.z - ep.ladder_height).max(0.0), ep.z)
                    };
                    let hw = (ep.truss_width * 0.5).max(0.20);
                    let l0 = camera.world_to_screen(proj.project([cx - hw, ep0[1], zb]), rect);
                    let l1 = camera.world_to_screen(proj.project([cx - hw, ep0[1], zt]), rect);
                    let r0 = camera.world_to_screen(proj.project([cx + hw, ep0[1], zb]), rect);
                    let r1 = camera.world_to_screen(proj.project([cx + hw, ep0[1], zt]), rect);
                    painter.line_segment([l0, l1], bar_stroke);
                    painter.line_segment([r0, r1], bar_stroke);
                    for rz in ep.ladder_rung_z_levels() {
                        let a = camera.world_to_screen(proj.project([cx - hw, ep0[1], rz]), rect);
                        let b = camera.world_to_screen(proj.project([cx + hw, ep0[1], rz]), rect);
                        painter.line_segment([a, b], cap_stroke);
                    }
                }
                continue;
            }
            let p0 = camera.world_to_screen(proj.project(ep0), rect);
            let p1 = camera.world_to_screen(proj.project(ep1), rect);
            let seg = p1 - p0;
            let seg_len = seg.length();
            if seg_len < 2.0 {
                // Viewed end-on (e.g. X-pipe in Side view or Y-pipe in Front view)
                painter.circle_stroke(p0, 4.5, bar_stroke);
                if is_sel_pipe {
                    painter.circle_filled(p0, 3.0, cyan);
                }
            } else if ep.is_truss() {
                let d3 = [ep1[0] - ep0[0], ep1[1] - ep0[1], ep1[2] - ep0[2]];
                let len3 = (d3[0] * d3[0] + d3[1] * d3[1] + d3[2] * d3[2])
                    .sqrt()
                    .max(0.05);
                let perp_px = egui::vec2(-seg.y / seg_len, seg.x / seg_len);
                let half_px = (ep.truss_width * 0.5 * camera.pixels_per_meter).max(3.5);
                let a0 = p0 - perp_px * half_px;
                let b0 = p0 + perp_px * half_px;
                let a1 = p1 - perp_px * half_px;
                let b1 = p1 + perp_px * half_px;
                painter.line_segment([a0, a1], bar_stroke);
                painter.line_segment([b0, b1], bar_stroke);
                painter.line_segment([a0, b0], cap_stroke);
                painter.line_segment([a1, b1], cap_stroke);
                let n_bays = ((len3 / ep.bay_length.max(0.2)).round() as usize).clamp(2, 48);
                let web_stroke = egui::Stroke::new(1.0, col.gamma_multiply(0.75));
                for b in 0..n_bays {
                    let t0 = b as f32 / n_bays as f32;
                    let t1 = (b + 1) as f32 / n_bays as f32;
                    let pa0 = a0.lerp(a1, t0);
                    let pb0 = b0.lerp(b1, t0);
                    let pa1 = a0.lerp(a1, t1);
                    let pb1 = b0.lerp(b1, t1);
                    if b % 2 == 0 {
                        painter.line_segment([pa0, pb1], web_stroke);
                    } else {
                        painter.line_segment([pb0, pa1], web_stroke);
                    }
                    painter.line_segment([pa1, pb1], web_stroke);
                }
                if is_sel_pipe {
                    painter.circle_filled(p0, 3.5, cyan);
                    painter.circle_filled(p1, 3.5, cyan);
                }
            } else {
                let perp = egui::vec2(-seg.y / seg_len, seg.x / seg_len);
                painter.line_segment([p0 - perp * 1.5, p1 - perp * 1.5], bar_stroke);
                painter.line_segment([p0 + perp * 1.5, p1 + perp * 1.5], bar_stroke);
                painter.line_segment([p0 - perp * 4.5, p0 + perp * 4.5], cap_stroke);
                painter.line_segment([p1 - perp * 4.5, p1 + perp * 4.5], cap_stroke);
                if is_sel_pipe {
                    painter.circle_filled(p0, 3.5, cyan);
                    painter.circle_filled(p1, 3.5, cyan);
                }
            }
            if camera.pixels_per_meter >= 14.0 {
                let z_lbl = if (ep1[2] - ep0[2]).abs() > 0.05 {
                    format!("Z={:.1}..{:.1}m", ep0[2], ep1[2])
                } else {
                    format!("Z={:.2}m", ep0[2])
                };
                let lbl = if ep.name.is_empty() {
                    z_lbl
                } else {
                    format!("{} · {z_lbl}", ep.name)
                };
                painter.text(
                    p1 + egui::vec2(6.0, 0.0),
                    egui::Align2::LEFT_CENTER,
                    lbl,
                    egui::FontId::monospace(9.0),
                    if is_sel_pipe {
                        cyan
                    } else {
                        pal.text_muted.gamma_multiply(p_st.alpha)
                    },
                );
            }
        }
        // Render auto-detected pipes (under the built-in Rigging layer)
        if rigging_st.visible && matches!(proj, PlanProjection::Top | PlanProjection::Front) {
            let col = pal.pipe.gamma_multiply(rigging_st.alpha);
            let bar_stroke = egui::Stroke::new(2.0, col);
            let cap_stroke = egui::Stroke::new(1.5, col);
            for pipe in state.uncovered_auto_pipes_cached(patch) {
                let v = if proj == PlanProjection::Top {
                    pipe.y
                } else {
                    pipe.z
                };
                let p0 = camera.world_to_screen([pipe.x_min, v], rect);
                let p1 = camera.world_to_screen([pipe.x_max, v], rect);
                painter.line_segment(
                    [p0 + egui::vec2(0.0, -1.5), p1 + egui::vec2(0.0, -1.5)],
                    bar_stroke,
                );
                painter.line_segment(
                    [p0 + egui::vec2(0.0, 1.5), p1 + egui::vec2(0.0, 1.5)],
                    bar_stroke,
                );
                painter.line_segment(
                    [p0 + egui::vec2(0.0, -4.5), p0 + egui::vec2(0.0, 4.5)],
                    cap_stroke,
                );
                painter.line_segment(
                    [p1 + egui::vec2(0.0, -4.5), p1 + egui::vec2(0.0, 4.5)],
                    cap_stroke,
                );
                if camera.pixels_per_meter >= 14.0 {
                    painter.text(
                        p1 + egui::vec2(6.0, 0.0),
                        egui::Align2::LEFT_CENTER,
                        format!("Z={:.1}m", pipe.z),
                        egui::FontId::monospace(9.0),
                        pal.text_muted.gamma_multiply(rigging_st.alpha),
                    );
                }
            }
        }
    }

    // 2c. Alignment guides during fixture drag
    if state.dragging_group.is_some() {
        let g_stroke = egui::Stroke::new(1.2, pal.guide);
        if let Some(gx) = state.align_guides.0 {
            let sx = camera.world_to_screen([gx, 0.0], rect).x;
            draw_dashed_line(
                painter,
                egui::pos2(sx, rect.top()),
                egui::pos2(sx, rect.bottom()),
                g_stroke,
                6.0,
                4.0,
            );
        }
        if let Some(gy) = state.align_guides.1 {
            let sy = camera.world_to_screen([0.0, gy], rect).y;
            draw_dashed_line(
                painter,
                egui::pos2(rect.left(), sy),
                egui::pos2(rect.right(), sy),
                g_stroke,
                6.0,
                4.0,
            );
        }
    }

    // 2c. Named Focus Points (Vectorworks Spotlight crosshair target + label)
    if !patch.focus_points.is_empty() {
        let sel_accent = egui::Color32::from_rgb(245, 190, 65);
        for fp in &patch.focus_points {
            let fp_st = get_layer_state(fp.effective_layer());
            if !fp_st.visible {
                continue;
            }
            let eff_pos = state
                .dragging_focus_point
                .as_ref()
                .filter(|d| d.uid == fp.uid)
                .map_or_else(|| fp.pos(), |d| d.cur_pos);
            let sp = camera.world_to_screen(proj.project(eff_pos), rect);
            let is_sel = selected_focus_point == Some(fp.uid.as_str());
            let base_col = if is_sel {
                sel_accent
            } else {
                let rgb = parse_hex_color(&fp.color);
                egui::Color32::from_rgb(
                    (rgb[0] * 255.0) as u8,
                    (rgb[1] * 255.0) as u8,
                    (rgb[2] * 255.0) as u8,
                )
                .gamma_multiply(fp_st.alpha)
            };
            let r_px = (fp.radius * camera.pixels_per_meter).clamp(7.0, 22.0);
            let stroke = egui::Stroke::new(if is_sel { 2.2 } else { 1.4 }, base_col);
            painter.circle_filled(
                sp,
                r_px,
                base_col.gamma_multiply(if is_sel { 0.22 } else { 0.10 }),
            );
            painter.circle_stroke(sp, r_px, stroke);
            let arm = r_px * 1.35;
            painter.line_segment(
                [sp + egui::vec2(-arm, 0.0), sp + egui::vec2(arm, 0.0)],
                stroke,
            );
            painter.line_segment(
                [sp + egui::vec2(0.0, -arm), sp + egui::vec2(0.0, arm)],
                stroke,
            );
            painter.circle_filled(sp, 2.2, base_col);
            if !fp.name.is_empty() {
                let lbl = if proj == PlanProjection::Top {
                    fp.name.clone()
                } else {
                    format!("{} · Z={:.1}m", fp.name, eff_pos[2])
                };
                painter.text(
                    sp + egui::vec2(0.0, -(r_px + 4.0)),
                    egui::Align2::CENTER_BOTTOM,
                    lbl,
                    egui::FontId::proportional(if is_sel { 11.0 } else { 10.0 }),
                    base_col,
                );
            }
        }
    }
    if settings.tool == PlanTool::Focus && state.focus_create_mode {
        if let Some(hp) = hover_pos.filter(|p| rect.contains(*p)) {
            let raw = camera.screen_to_world(hp, rect);
            let pt = snap_world_point(raw, settings.snap, alt_held);
            let target = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
            let sp = camera.world_to_screen(proj.project(target), rect);
            let ghost_col = egui::Color32::from_rgb(240, 160, 48).gamma_multiply(0.8);
            let gs = egui::Stroke::new(1.4, ghost_col);
            painter.circle_stroke(sp, 11.0, gs);
            painter.line_segment(
                [sp + egui::vec2(-15.0, 0.0), sp + egui::vec2(15.0, 0.0)],
                gs,
            );
            painter.line_segment(
                [sp + egui::vec2(0.0, -15.0), sp + egui::vec2(0.0, 15.0)],
                gs,
            );
            painter.text(
                sp + egui::vec2(0.0, -16.0),
                egui::Align2::CENTER_BOTTOM,
                format!("+ FP (Z={:.1}m)", target[2]),
                egui::FontId::monospace(9.5),
                ghost_col,
            );
        }
    }
}
