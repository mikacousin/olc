//! Interactive tool overlays, calibration, DWG preview, ruler, and OSnap HUD.

use super::super::*;
use super::PlanRenderCtx;

pub(super) fn draw_overlays(
    ctx: &PlanRenderCtx<'_>,
    ui: &mut egui::Ui,
    state: &mut PlanInteractionState,
    hovered_fixture: Option<&Fixture>,
) {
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
    // 6. Live drag / marquee / focus / insert / numbering overlay
    if let Some((a, b)) = state.marquee {
        let mrect = egui::Rect::from_two_pos(a, b);
        painter.rect_filled(
            mrect,
            0.0,
            egui::Color32::from_rgba_unmultiplied(60, 145, 235, 36),
        );
        painter.rect_stroke(
            mrect,
            0.0,
            egui::Stroke::new(1.2, pal.selected_stroke),
            egui::StrokeKind::Middle,
        );
    }
    if let Some(grp) = &state.dragging_group {
        let p = grp.anchor_current();
        let sp = camera.world_to_screen(proj.project(p), rect);
        let suffix = if grp.initial_positions.len() > 1 {
            format!(" ({} fixt.)", grp.initial_positions.len())
        } else {
            String::new()
        };
        draw_cursor_hud(
            painter,
            sp + egui::vec2(14.0, -14.0),
            format!("({:.2}, {:.2}, {:.2}) m{suffix}", p[0], p[1], p[2]),
            pal.guide,
            pal,
        );
    } else if let Some(dp) = &state.dragging_pipe {
        let p = [
            0.5 * (dp.cur_p0[0] + dp.cur_p1[0]),
            0.5 * (dp.cur_p0[1] + dp.cur_p1[1]),
            0.5 * (dp.cur_p0[2] + dp.cur_p1[2]),
        ];
        let sp = camera.world_to_screen(proj.project(p), rect);
        let dx = dp.cur_p1[0] - dp.cur_p0[0];
        let dy = dp.cur_p1[1] - dp.cur_p0[1];
        let dz = dp.cur_p1[2] - dp.cur_p0[2];
        let len = (dx * dx + dy * dy + dz * dz).sqrt();
        let ang = dy.atan2(dx).to_degrees();
        draw_cursor_hud(
            painter,
            sp + egui::vec2(12.0, -14.0),
            format!("Pipe L={len:.2}m · {ang:.0}° · Z={:.2}m", p[2]),
            egui::Color32::from_rgb(50, 145, 165),
            pal,
        );
    } else if let Some((_, t)) = state.focus_preview.last() {
        let sp = camera.world_to_screen(proj.project(*t), rect);
        let count_tag = if state.focus_preview.len() > 1 {
            format!(" {}×", state.focus_preview.len())
        } else {
            String::new()
        };
        draw_cursor_hud(
            painter,
            sp + egui::vec2(10.0, -10.0),
            format!("Focus{count_tag} ({:.2}, {:.2}, {:.2}) m", t[0], t[1], t[2]),
            pal.focus_line,
            pal,
        );
    } else if settings.tool == PlanTool::Number {
        if let Some(hf) = hovered_fixture {
            if hf.channel.is_none() {
                let sp = camera.world_to_screen(
                    proj.project([hf.position.x, hf.position.y, hf.position.z]),
                    rect,
                );
                let badge_pos = sp + egui::vec2(0.0, -(sym_size + 12.0));
                painter.circle_filled(badge_pos, 10.0, egui::Color32::from_rgb(50, 145, 165));
                painter.text(
                    badge_pos,
                    egui::Align2::CENTER_CENTER,
                    format!("#{}", state.number_next),
                    egui::FontId::monospace(9.5),
                    egui::Color32::WHITE,
                );
            }
        }
    } else if settings.tool == PlanTool::Insert {
        let preview_gdtf_fp = if settings.use_gdtf_symbols {
            preview_fix
                .as_ref()
                .and_then(|pf| pf.gdtf.as_deref())
                .and_then(|g| {
                    let cache_key = (g.to_string(), proj_cache_idx(proj));
                    if !state.footprint_cache.contains_key(&cache_key) {
                        let model =
                            fixture_models
                                .get(&(g.to_string(), model_quality))
                                .or_else(|| {
                                    fixture_models
                                        .get(&(g.to_string(), FixtureModelQuality::Standard))
                                });
                        if let Some(m) = model {
                            state
                                .footprint_cache
                                .insert(cache_key.clone(), compute_model_footprint(m, proj));
                        }
                    }
                    state
                        .footprint_cache
                        .get(&cache_key)
                        .and_then(|opt| opt.as_ref())
                })
        } else {
            None
        };
        let default_angle = preview_fix
            .as_ref()
            .map_or(std::f32::consts::PI, |pf| fixture_plan_angle(pf, proj));
        let cyan = egui::Color32::from_rgb(50, 145, 165);

        if let Some(hp) = hover_pos {
            let snapped = resolve_point(camera, hp);
            let (mut aligned, gx, mut gy) = if alt_held {
                (snapped, None, None)
            } else {
                find_alignment_guides("", snapped, &patch.fixtures, proj, 0.12)
            };
            let mut insert_z = state.insert_height_z;
            let mut snapped_pipe_seg: Option<([f32; 2], [f32; 2], f32)> = None;
            if !alt_held && proj == PlanProjection::Top {
                if let Some((pidx, snapped_xy, pz)) =
                    snap_to_explicit_pipe(aligned, snappable_pipes, 0.25)
                {
                    aligned = snapped_xy;
                    insert_z = pz;
                    if let Some(ep) = snappable_pipes.get(pidx) {
                        let ep0 = ep.p0();
                        let ep1 = ep.p1();
                        snapped_pipe_seg = Some(([ep0[0], ep0[1]], [ep1[0], ep1[1]], pz));
                    }
                } else if let Some((pidx, py, pz)) =
                    snap_to_detected_pipe(aligned, detected_pipes, 0.22)
                {
                    aligned[1] = py;
                    gy = Some(py);
                    insert_z = pz;
                    if let Some(dp) = detected_pipes.get(pidx) {
                        snapped_pipe_seg = Some(([dp.x_min, dp.y], [dp.x_max, dp.y], dp.z));
                    }
                }
            }

            let g_stroke = egui::Stroke::new(1.0, pal.guide);
            if let Some(x) = gx {
                let sx = camera.world_to_screen([x, 0.0], rect).x;
                draw_dashed_line(
                    painter,
                    egui::pos2(sx, rect.top()),
                    egui::pos2(sx, rect.bottom()),
                    g_stroke,
                    6.0,
                    4.0,
                );
            }
            if let Some(y) = gy {
                let sy = camera.world_to_screen([0.0, y], rect).y;
                draw_dashed_line(
                    painter,
                    egui::pos2(rect.left(), sy),
                    egui::pos2(rect.right(), sy),
                    g_stroke,
                    6.0,
                    4.0,
                );
            }
            if let Some((sp0, sp1, _)) = snapped_pipe_seg {
                let p0 = camera.world_to_screen(sp0, rect);
                let p1 = camera.world_to_screen(sp1, rect);
                painter.line_segment([p0, p1], egui::Stroke::new(3.0, cyan));
            }

            let sp = camera.world_to_screen(aligned, rect);
            let world_pos = proj.unproject(aligned, [0.0, 0.0, insert_z]);
            let pipe_tag = snapped_pipe_seg
                .map(|(_, _, pz)| format!(" [Pipe Z={pz:.1}m]"))
                .unwrap_or_default();

            match (state.insert_mode, state.insert_anchor) {
                (InsertMode::Orient, Some(anchor)) => {
                    let anchor_sp = camera.world_to_screen(proj.project(anchor), rect);
                    let dx = world_pos[0] - anchor[0];
                    let dy = world_pos[1] - anchor[1];
                    let aim_angle = if dx.hypot(dy) > 0.05 {
                        dy.atan2(dx) - std::f32::consts::FRAC_PI_2
                    } else {
                        default_angle
                    };
                    draw_ghost_fixture(
                        painter,
                        preview_fix,
                        preview_gdtf_fp,
                        anchor_sp,
                        aim_angle,
                        camera.pixels_per_meter,
                        sym_size,
                        proj,
                    );
                    draw_dashed_line(
                        painter,
                        anchor_sp,
                        sp,
                        egui::Stroke::new(1.4, cyan),
                        6.0,
                        4.0,
                    );
                    painter.circle_filled(sp, 3.5, cyan);
                    draw_cursor_hud(
                        painter,
                        sp + egui::vec2(10.0, -10.0),
                        format!(
                            "Aim {:.0}° · ({:.2}, {:.2}) m  [Esc]",
                            aim_angle.to_degrees(),
                            world_pos[0],
                            world_pos[1]
                        ),
                        cyan,
                        pal,
                    );
                }
                (InsertMode::Line, Some(anchor)) => {
                    let count = state.insert_line_count.clamp(2, 32);
                    let positions = distribute_line_positions(anchor, world_pos, count);
                    let anchor_sp = camera.world_to_screen(proj.project(anchor), rect);
                    draw_dashed_line(
                        painter,
                        anchor_sp,
                        sp,
                        egui::Stroke::new(1.4, cyan),
                        6.0,
                        4.0,
                    );
                    for p in &positions {
                        let p_sp = camera.world_to_screen(proj.project(*p), rect);
                        draw_ghost_fixture(
                            painter,
                            preview_fix,
                            preview_gdtf_fp,
                            p_sp,
                            default_angle,
                            camera.pixels_per_meter,
                            sym_size,
                            proj,
                        );
                    }
                    let total_len = ((world_pos[0] - anchor[0]).powi(2)
                        + (world_pos[1] - anchor[1]).powi(2))
                    .sqrt();
                    let spacing = total_len / (count - 1) as f32;
                    draw_cursor_hud(
                        painter,
                        sp + egui::vec2(12.0, -12.0),
                        format!("{count}× · L={total_len:.2}m (Δ={spacing:.2}m){pipe_tag}  [Esc]"),
                        cyan,
                        pal,
                    );
                }
                _ => {
                    draw_ghost_fixture(
                        painter,
                        preview_fix,
                        preview_gdtf_fp,
                        sp,
                        default_angle,
                        camera.pixels_per_meter,
                        sym_size,
                        proj,
                    );
                    let mode_hint = match state.insert_mode {
                        InsertMode::Single => String::new(),
                        InsertMode::Orient => " (click 1/2: pos)".to_string(),
                        InsertMode::Line => {
                            format!(" (click 1/2: start · {}×)", state.insert_line_count)
                        }
                    };
                    draw_cursor_hud(
                        painter,
                        sp + egui::vec2(12.0, -12.0),
                        format!(
                            "+ ({:.2}, {:.2}, {:.2}) m{pipe_tag}{mode_hint}",
                            world_pos[0], world_pos[1], world_pos[2]
                        ),
                        cyan,
                        pal,
                    );
                }
            }
        }
    } else if settings.tool == PlanTool::InsertPipe {
        let cyan = egui::Color32::from_rgb(50, 145, 165);
        let cyan_soft = egui::Color32::from_rgba_unmultiplied(50, 145, 165, 175);
        if let Some(hp) = hover_pos {
            let snapped = resolve_point(camera, hp);
            let world_pos = proj.unproject(snapped, [0.0, 0.0, state.insert_height_z]);
            let sp = camera.world_to_screen(snapped, rect);
            let use_fixed = state.pipe_insert_mode == PipeInsertMode::Fixed;
            let draw_ghost_pipe = |ep0: [f32; 3], ep1: [f32; 3]| {
                let p0 = camera.world_to_screen(proj.project(ep0), rect);
                let p1 = camera.world_to_screen(proj.project(ep1), rect);
                let seg = p1 - p0;
                let seg_len = seg.length();
                if seg_len < 2.0 {
                    painter.circle_stroke(p0, 5.5, egui::Stroke::new(2.0, cyan));
                    painter.circle_filled(p0, 2.5, cyan_soft);
                } else {
                    let perp = egui::vec2(-seg.y / seg_len, seg.x / seg_len);
                    let bar_stroke = egui::Stroke::new(2.2, cyan_soft);
                    draw_dashed_line(
                        painter,
                        p0 - perp * 2.0,
                        p1 - perp * 2.0,
                        bar_stroke,
                        8.0,
                        4.0,
                    );
                    draw_dashed_line(
                        painter,
                        p0 + perp * 2.0,
                        p1 + perp * 2.0,
                        bar_stroke,
                        8.0,
                        4.0,
                    );
                    let cap = egui::Stroke::new(2.0, cyan);
                    painter.line_segment([p0 - perp * 6.0, p0 + perp * 6.0], cap);
                    painter.line_segment([p1 - perp * 6.0, p1 + perp * 6.0], cap);
                }
            };
            if matches!(
                state.pipe_insert_kind,
                viz_core::PipeKind::CurvedPipe | viz_core::PipeKind::CurvedTruss
            ) {
                let dummy = viz_core::LightingPipe {
                    kind: state.pipe_insert_kind,
                    x_min: world_pos[0],
                    x_max: world_pos[0],
                    y: world_pos[1],
                    z: world_pos[2],
                    truss_width: state.pipe_truss_width,
                    arc_radius: state.pipe_arc_radius,
                    arc_start_deg: state.pipe_arc_start_deg,
                    arc_sweep_deg: state.pipe_arc_sweep_deg,
                    ..Default::default()
                };
                let pts: Vec<egui::Pos2> = dummy
                    .sample_arc_points(28, 0.0)
                    .iter()
                    .map(|&p| camera.world_to_screen(proj.project(p), rect))
                    .collect();
                painter.add(egui::Shape::line(pts, egui::Stroke::new(2.0, cyan_soft)));
                painter.circle_filled(sp, 3.0, cyan);
            } else if matches!(
                state.pipe_insert_kind,
                viz_core::PipeKind::Ladder | viz_core::PipeKind::Boom
            ) {
                painter.circle_stroke(sp, 6.0, egui::Stroke::new(2.0, cyan));
                painter.circle_filled(sp, 2.5, cyan_soft);
            } else if use_fixed {
                let (p0, p1) = compute_pipe_fixed(
                    world_pos,
                    state.pipe_insert_length,
                    state.pipe_insert_angle_deg,
                );
                draw_ghost_pipe(p0, p1);
                painter.circle_filled(sp, 3.0, cyan);
                let len =
                    ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2) + (p1[2] - p0[2]).powi(2))
                        .sqrt();
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe L={len:.2}m · {:.0}° · Z={:.2}m",
                        state.pipe_insert_angle_deg, p0[2]
                    ),
                    cyan,
                    pal,
                );
            } else if let Some(anchor) = state.pipe_insert_anchor {
                let (p0, p1) =
                    compute_pipe_span(anchor, world_pos, shift_held && proj == PlanProjection::Top);
                draw_ghost_pipe(p0, p1);
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let dz = p1[2] - p0[2];
                let len = (dx * dx + dy * dy + dz * dz).sqrt();
                let ang = dy.atan2(dx).to_degrees();
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe L={len:.2}m · {ang:.0}° · Z={:.2}m  [Shift: 45° · Esc]",
                        p0[2]
                    ),
                    cyan,
                    pal,
                );
            } else {
                let cap = egui::Stroke::new(2.0, cyan);
                painter.line_segment([sp + egui::vec2(0.0, -7.0), sp + egui::vec2(0.0, 7.0)], cap);
                painter.line_segment([sp + egui::vec2(-7.0, 0.0), sp + egui::vec2(7.0, 0.0)], cap);
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe (click 1/2: start · X={:.2}, Y={:.2}, Z={:.2}m)",
                        world_pos[0], world_pos[1], world_pos[2]
                    ),
                    cyan,
                    pal,
                );
            }
        }
    } else if settings.tool == PlanTool::InsertDrapery && proj == PlanProjection::Top {
        let plum = egui::Color32::from_rgb(185, 105, 210);
        if let Some(hp) = hover_pos {
            let snapped = resolve_point(camera, hp);
            let sp = camera.world_to_screen(snapped, rect);
            let draw_ghost_drap = |x1: f32, y1: f32, x2: f32, y2: f32| {
                let preview = viz_core::Drapery {
                    uid: String::new(),
                    name: String::new(),
                    kind: state.drapery_insert_kind,
                    x1,
                    y1,
                    x2,
                    y2,
                    z_top: state.drapery_insert_z_top,
                    height: state.drapery_insert_height,
                    pleated: state.drapery_insert_pleated,
                    pleat_depth: 0.12,
                    opening: 0.0,
                    color: "#141418".into(),
                    opacity: 1.0,
                    layer: String::new(),
                };
                let stroke = egui::Stroke::new(2.0, plum.gamma_multiply(0.85));
                for poly in preview.top_polylines_2d() {
                    let pts: Vec<egui::Pos2> = poly
                        .iter()
                        .map(|&pt| camera.world_to_screen(pt, rect))
                        .collect();
                    if pts.len() >= 2 {
                        painter.add(egui::Shape::line(pts, stroke));
                    }
                }
            };
            let mirror = state.drapery_insert_mirror_pair
                && state.drapery_insert_kind == viz_core::DraperyKind::Leg;
            if state.drapery_insert_mode == PipeInsertMode::Fixed {
                let (p0, p1) = compute_pipe_fixed(
                    [snapped[0], snapped[1], state.drapery_insert_z_top],
                    state.drapery_insert_length,
                    state.drapery_insert_angle_deg,
                );
                draw_ghost_drap(p0[0], p0[1], p1[0], p1[1]);
                if mirror {
                    draw_ghost_drap(-p1[0], p1[1], -p0[0], p0[1]);
                }
                painter.circle_filled(sp, 3.0, plum);
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ {} {:.1}×{:.1}m{}",
                        state.drapery_insert_kind.label(),
                        state.drapery_insert_length,
                        state.drapery_insert_height,
                        if mirror { " (pair)" } else { "" }
                    ),
                    plum,
                    pal,
                );
            } else if let Some(anchor) = state.drapery_insert_anchor {
                let (p0, p1) = compute_pipe_span(
                    [anchor[0], anchor[1], state.drapery_insert_z_top],
                    [snapped[0], snapped[1], state.drapery_insert_z_top],
                    shift_held,
                );
                draw_ghost_drap(p0[0], p0[1], p1[0], p1[1]);
                if mirror {
                    draw_ghost_drap(-p1[0], p1[1], -p0[0], p0[1]);
                }
                let len = (p1[0] - p0[0]).hypot(p1[1] - p0[1]);
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "{} span L={len:.2}m (2nd click · R-click cancel)",
                        state.drapery_insert_kind.label()
                    ),
                    plum,
                    pal,
                );
            } else {
                painter.circle_stroke(sp, 5.5, egui::Stroke::new(1.5, plum));
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "{} start ({:.2}, {:.2})",
                        state.drapery_insert_kind.label(),
                        snapped[0],
                        snapped[1]
                    ),
                    plum,
                    pal,
                );
            }
        }
    } else if settings.tool == PlanTool::InsertStageDeck && proj == PlanProjection::Top {
        if let Some(hp) = hover_pos {
            let mut pt = resolve_point(camera, hp);
            if !alt_held {
                pt = super::tools::snap_deck_edge_2d(
                    pt,
                    state.deck_size,
                    state.deck_angle_deg,
                    &patch.scene_objects,
                );
            }
            let (nx, ny) = if state.deck_kind == StageDeckInsertKind::Deck {
                (
                    state.deck_grid_nx.clamp(1, 8),
                    state.deck_grid_ny.clamp(1, 8),
                )
            } else {
                (1, 1)
            };
            let w = state.deck_size[0];
            let d = state.deck_size[1];
            let h = state.deck_size[2];
            let (s, c) = state.deck_angle_deg.to_radians().sin_cos();
            let ghost_col = egui::Color32::from_rgb(90, 185, 255);
            let ghost_stroke = egui::Stroke::new(1.5, ghost_col.gamma_multiply(0.85));
            let ghost_fill = ghost_col.gamma_multiply(0.10);
            for ix in 0..nx {
                for iy in 0..ny {
                    let ox = (ix as f32) * w;
                    let oy = (iy as f32) * d;
                    let cx = pt[0] + ox * c - oy * s;
                    let cy = pt[1] + ox * s + oy * c;
                    let corners: Vec<egui::Pos2> = [
                        [-w * 0.5, -d * 0.5],
                        [w * 0.5, -d * 0.5],
                        [w * 0.5, d * 0.5],
                        [-w * 0.5, d * 0.5],
                    ]
                    .iter()
                    .map(|&[lx, ly]| {
                        camera.world_to_screen([cx + lx * c - ly * s, cy + lx * s + ly * c], rect)
                    })
                    .collect();
                    painter.add(egui::Shape::convex_polygon(
                        corners.clone(),
                        ghost_fill,
                        ghost_stroke,
                    ));
                    painter.line_segment([corners[0], corners[2]], ghost_stroke);
                    painter.line_segment([corners[1], corners[3]], ghost_stroke);
                }
            }
            let sp = camera.world_to_screen(pt, rect);
            draw_cursor_hud(
                painter,
                sp + egui::vec2(12.0, -14.0),
                format!(
                    "+ {} {}×{} {:.1}×{:.1}m H={:.2}m",
                    state.deck_kind.label(),
                    nx,
                    ny,
                    w,
                    d,
                    h
                ),
                ghost_col,
                pal,
            );
        }
    } else if settings.tool == PlanTool::InsertScenery && proj == PlanProjection::Top {
        if let Some(hp) = hover_pos {
            let pt = resolve_point(camera, hp);
            let kind = state.scenery_kind;
            let ghost_col = egui::Color32::from_rgb(245, 175, 65);
            let ghost_stroke = egui::Stroke::new(1.5, ghost_col.gamma_multiply(0.9));
            let ghost_fill = ghost_col.gamma_multiply(0.12);

            let (center, w, d, h, yaw_deg) =
                if state.scenery_mode == SceneryInsertMode::TwoPoint && kind.supports_two_point() {
                    if let Some(p0) = state.scenery_anchor {
                        let mut p1 = pt;
                        if shift_held && kind == SceneryInsertKind::Wall {
                            let dx = p1[0] - p0[0];
                            let dy = p1[1] - p0[1];
                            let len = dx.hypot(dy);
                            if len > 1e-4 {
                                let ang = (dy.atan2(dx).to_degrees() / 15.0).round() * 15.0;
                                let r = ang.to_radians();
                                p1 = [p0[0] + len * r.cos(), p0[1] + len * r.sin()];
                            }
                        }
                        let dx = p1[0] - p0[0];
                        let dy = p1[1] - p0[1];
                        match kind {
                            SceneryInsertKind::Wall => (
                                [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])],
                                dx.hypot(dy).max(0.2),
                                state.scenery_size[1].max(0.05),
                                state.scenery_size[2].max(0.2),
                                dy.atan2(dx).to_degrees(),
                            ),
                            SceneryInsertKind::Box | SceneryInsertKind::Plane => (
                                [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])],
                                dx.abs().max(0.1),
                                dy.abs().max(0.1),
                                state.scenery_size[2].max(0.02),
                                0.0,
                            ),
                            _ => {
                                let diam = (2.0 * dx.hypot(dy)).max(0.2);
                                let h = if kind == SceneryInsertKind::Sphere {
                                    diam
                                } else {
                                    state.scenery_size[2].max(0.1)
                                };
                                (p0, diam, diam, h, 0.0)
                            }
                        }
                    } else {
                        (
                            pt,
                            state.scenery_size[0],
                            state.scenery_size[1],
                            state.scenery_size[2],
                            state.scenery_yaw_deg,
                        )
                    }
                } else {
                    (
                        pt,
                        state.scenery_size[0],
                        state.scenery_size[1],
                        state.scenery_size[2],
                        state.scenery_yaw_deg,
                    )
                };

            let sp = camera.world_to_screen(center, rect);
            if kind.is_round() {
                let edge = camera.world_to_screen([center[0] + w * 0.5, center[1]], rect);
                let r_px = (edge.x - sp.x).abs().max(4.0);
                painter.circle(sp, r_px, ghost_fill, ghost_stroke);
                painter.line_segment(
                    [sp - egui::vec2(5.0, 0.0), sp + egui::vec2(5.0, 0.0)],
                    ghost_stroke,
                );
                painter.line_segment(
                    [sp - egui::vec2(0.0, 5.0), sp + egui::vec2(0.0, 5.0)],
                    ghost_stroke,
                );
            } else {
                let (s, c) = yaw_deg.to_radians().sin_cos();
                let corners: Vec<egui::Pos2> = [
                    [-w * 0.5, -d * 0.5],
                    [w * 0.5, -d * 0.5],
                    [w * 0.5, d * 0.5],
                    [-w * 0.5, d * 0.5],
                ]
                .iter()
                .map(|&[lx, ly]| {
                    camera.world_to_screen(
                        [center[0] + lx * c - ly * s, center[1] + lx * s + ly * c],
                        rect,
                    )
                })
                .collect();
                painter.add(egui::Shape::convex_polygon(
                    corners,
                    ghost_fill,
                    ghost_stroke,
                ));
            }
            let lbl = if state.scenery_mode == SceneryInsertMode::TwoPoint
                && state.scenery_anchor.is_none()
                && kind.supports_two_point()
            {
                format!("+ {} · Click start", kind.label())
            } else if kind.is_round() {
                format!("+ {} Ø{w:.2}m · H={h:.2}m", kind.label())
            } else if kind == SceneryInsertKind::Wall {
                format!("+ Wall L={w:.2}m · D={d:.2}m · H={h:.2}m")
            } else {
                format!("+ {} {w:.2}×{d:.2}m · H={h:.2}m", kind.label())
            };
            draw_cursor_hud(painter, sp + egui::vec2(12.0, -14.0), lbl, ghost_col, pal);
        }
    } else if settings.tool == PlanTool::InsertAV && proj == PlanProjection::Top {
        if let Some(hp) = hover_pos {
            let pt = resolve_point(camera, hp);
            let kind = state.av_kind;
            let ghost_col = egui::Color32::from_rgb(120, 215, 195);
            let ghost_stroke = egui::Stroke::new(1.5, ghost_col.gamma_multiply(0.9));
            let ghost_fill = ghost_col.gamma_multiply(0.14);

            let (center, w, d, h, yaw_deg) =
                if state.av_mode == SceneryInsertMode::TwoPoint && kind.supports_two_point() {
                    if let Some(p0) = state.av_anchor {
                        let mut p1 = pt;
                        if shift_held {
                            let dx = p1[0] - p0[0];
                            let dy = p1[1] - p0[1];
                            let len = dx.hypot(dy);
                            if len > 1e-4 {
                                let ang = (dy.atan2(dx).to_degrees() / 15.0).round() * 15.0;
                                let r = ang.to_radians();
                                p1 = [p0[0] + len * r.cos(), p0[1] + len * r.sin()];
                            }
                        }
                        let dx = p1[0] - p0[0];
                        let dy = p1[1] - p0[1];
                        (
                            [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1])],
                            dx.hypot(dy).max(0.5),
                            state.av_size[1].max(0.06),
                            state.av_size[2].max(0.5),
                            dy.atan2(dx).to_degrees(),
                        )
                    } else {
                        (
                            pt,
                            state.av_size[0],
                            state.av_size[1],
                            state.av_size[2],
                            state.av_yaw_deg,
                        )
                    }
                } else {
                    (
                        pt,
                        state.av_size[0],
                        state.av_size[1],
                        state.av_size[2],
                        state.av_yaw_deg,
                    )
                };

            let draw_ghost_box = |c_xy: [f32; 2], y_deg: f32| {
                let (s, c) = y_deg.to_radians().sin_cos();
                let corners: Vec<egui::Pos2> = [
                    [-w * 0.5, -d * 0.5],
                    [w * 0.5, -d * 0.5],
                    [w * 0.5, d * 0.5],
                    [-w * 0.5, d * 0.5],
                ]
                .iter()
                .map(|&[lx, ly]| {
                    camera.world_to_screen(
                        [c_xy[0] + lx * c - ly * s, c_xy[1] + lx * s + ly * c],
                        rect,
                    )
                })
                .collect();
                painter.add(egui::Shape::convex_polygon(
                    corners,
                    ghost_fill,
                    ghost_stroke,
                ));
            };
            draw_ghost_box(center, yaw_deg);
            if state.av_mirror_pair && kind.supports_mirror() && center[0].abs() > 0.2 {
                draw_ghost_box([-center[0], center[1]], -yaw_deg);
            }
            let sp = camera.world_to_screen(center, rect);
            let lbl = if state.av_mode == SceneryInsertMode::TwoPoint
                && state.av_anchor.is_none()
                && kind.supports_two_point()
            {
                format!("+ {} · Click start", kind.label())
            } else if kind == AvInsertKind::LineArray {
                format!("+ Line Array ×{} · Z={:.1}m", state.av_boxes, state.av_z)
            } else {
                format!("+ {} {w:.1}×{h:.1}m · Z={:.1}m", kind.label(), state.av_z)
            };
            draw_cursor_hud(painter, sp + egui::vec2(12.0, -14.0), lbl, ghost_col, pal);
        }
    } else if settings.tool == PlanTool::Focus
        && state.focus_mode == FocusMode::Spread
        && !selected_fixtures.is_empty()
    {
        if let Some(hp) = hover_pos {
            let raw = camera.screen_to_world(hp, rect);
            let pt = snap_world_point(raw, settings.snap, alt_held);
            let end = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
            let sp = camera.world_to_screen(pt, rect);
            if let Some(anchor) = state.focus_spread_anchor {
                let anchor_sp = camera.world_to_screen(proj.project(anchor), rect);
                let f_stroke = egui::Stroke::new(1.6, pal.focus_line);
                draw_dashed_line(painter, anchor_sp, sp, f_stroke, 6.0, 4.0);
                painter.circle_filled(anchor_sp, 3.5, pal.focus_line);
                painter.circle_filled(sp, 3.5, pal.focus_line);
                let len = ((end[0] - anchor[0]).powi(2) + (end[1] - anchor[1]).powi(2)).sqrt();
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(12.0, -12.0),
                    format!(
                        "Spread {}× · L={len:.2}m (Z={:.1}m)  [Esc]",
                        selected_fixtures.len(),
                        state.focus_height_z
                    ),
                    pal.focus_line,
                    pal,
                );
            } else {
                painter.circle_stroke(sp, 5.0, egui::Stroke::new(1.2, pal.focus_line));
                draw_cursor_hud(
                    painter,
                    sp + egui::vec2(10.0, -10.0),
                    format!("Spread {}× (click 1/2: start)", selected_fixtures.len()),
                    pal.focus_line,
                    pal,
                );
            }
        }
    }

    // 6a. User Origin (0,0) interactive placement preview & HUD
    if state.setting_user_origin {
        let accent = egui::Color32::from_rgb(56, 189, 248);
        if let Some(hp) = hover_pos.filter(|p| rect.contains(*p)) {
            let cur_w = state
                .hover_world
                .unwrap_or_else(|| camera.screen_to_world(hp, rect));
            let sp = camera.world_to_screen(cur_w, rect);
            let ch_stroke = egui::Stroke::new(1.5, accent);
            painter.circle_stroke(sp, 7.0, ch_stroke);
            painter.line_segment(
                [sp + egui::vec2(-12.0, 0.0), sp + egui::vec2(12.0, 0.0)],
                ch_stroke,
            );
            painter.line_segment(
                [sp + egui::vec2(0.0, -12.0), sp + egui::vec2(0.0, 12.0)],
                ch_stroke,
            );
            draw_cursor_hud(
                painter,
                sp + egui::vec2(12.0, -12.0),
                format!(
                    "Click new User Origin (0,0) · world ({:.2}, {:.2}) m  [Esc]",
                    cur_w[0], cur_w[1]
                ),
                accent,
                pal,
            );
        }
    }

    // 6b. Underlay calibration interactive guide & HUD
    if let Some(calib) = state.underlay_calib {
        let accent = egui::Color32::from_rgb(55, 200, 225);
        if let Some(hp) = hover_pos.filter(|p| rect.contains(*p)) {
            let cur_w = camera.screen_to_world(hp, rect);
            let ch_stroke = egui::Stroke::new(1.2, accent);
            painter.line_segment(
                [hp + egui::vec2(-10.0, 0.0), hp + egui::vec2(10.0, 0.0)],
                ch_stroke,
            );
            painter.line_segment(
                [hp + egui::vec2(0.0, -10.0), hp + egui::vec2(0.0, 10.0)],
                ch_stroke,
            );
            let hud_text = match calib {
                UnderlayCalibMode::SetOrigin => {
                    format!(
                        "Click stage origin (0,0) · ({:.2}, {:.2})  [Esc]",
                        cur_w[0], cur_w[1]
                    )
                }
                UnderlayCalibMode::CalibrateScale { p1: None } => {
                    "Calibrate 1/2: click start of known dimension  [Esc]".to_string()
                }
                UnderlayCalibMode::CalibrateScale { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    draw_dashed_line(painter, s1, hp, egui::Stroke::new(1.8, accent), 6.0, 4.0);
                    painter.circle_filled(s1, 4.0, accent);
                    let d = (cur_w[0] - p1[0]).hypot(cur_w[1] - p1[1]);
                    format!("Calibrate 2/2: {d:.2} m measured  [Esc]")
                }
                UnderlayCalibMode::AlignHorizontal { p1: None } => {
                    "Align Horiz 1/2: click 1st point on horizontal line  [Esc]".to_string()
                }
                UnderlayCalibMode::AlignHorizontal { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    draw_dashed_line(painter, s1, hp, egui::Stroke::new(1.8, accent), 6.0, 4.0);
                    painter.circle_filled(s1, 4.0, accent);
                    let ang = (cur_w[1] - p1[1]).atan2(cur_w[0] - p1[0]).to_degrees();
                    format!("Align Horiz 2/2: {ang:+.1}°  [Esc]")
                }
                UnderlayCalibMode::ExtractSectionCrop { p1: None } => {
                    "Extract Section 1/2: drag or click 1st corner of section crop  [Esc]"
                        .to_string()
                }
                UnderlayCalibMode::ExtractSectionCrop { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    let crop_rect = egui::Rect::from_two_pos(s1, hp);
                    painter.rect_filled(crop_rect, 0.0, accent.gamma_multiply(0.10));
                    let c_stroke = egui::Stroke::new(1.8, accent);
                    let tl = crop_rect.left_top();
                    let tr = crop_rect.right_top();
                    let br = crop_rect.right_bottom();
                    let bl = crop_rect.left_bottom();
                    draw_dashed_line(painter, tl, tr, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, tr, br, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, br, bl, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, bl, tl, c_stroke, 6.0, 4.0);
                    let w_m = (cur_w[0] - p1[0]).abs();
                    let h_m = (cur_w[1] - p1[1]).abs();
                    format!("Extract Section 2/2: {w_m:.2} × {h_m:.2} m  [Esc]")
                }
                UnderlayCalibMode::ExcludeArea { p1: None } => {
                    "Hide Area 1/2: drag or click 1st corner to mask legend/section  [Esc]"
                        .to_string()
                }
                UnderlayCalibMode::ExcludeArea { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    let ex_rect = egui::Rect::from_two_pos(s1, hp);
                    let red_or = egui::Color32::from_rgb(235, 95, 75);
                    painter.rect_filled(ex_rect, 0.0, red_or.gamma_multiply(0.12));
                    let c_stroke = egui::Stroke::new(1.8, red_or);
                    let tl = ex_rect.left_top();
                    let tr = ex_rect.right_top();
                    let br = ex_rect.right_bottom();
                    let bl = ex_rect.left_bottom();
                    draw_dashed_line(painter, tl, tr, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, tr, br, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, br, bl, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, bl, tl, c_stroke, 6.0, 4.0);
                    "Hide Area 2/2: release to mask area from plan  [Esc]".to_string()
                }
                UnderlayCalibMode::SelectFixtureExample { p1: None } => {
                    "Find Similar Shape 1/2: drag box around 1 fixture symbol  [Esc]".to_string()
                }
                UnderlayCalibMode::SelectFixtureExample { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    let sel_rect = egui::Rect::from_two_pos(s1, hp);
                    let amber = egui::Color32::from_rgb(240, 185, 60);
                    painter.rect_filled(sel_rect, 0.0, amber.gamma_multiply(0.12));
                    let c_stroke = egui::Stroke::new(1.8, amber);
                    let tl = sel_rect.left_top();
                    let tr = sel_rect.right_top();
                    let br = sel_rect.right_bottom();
                    let bl = sel_rect.left_bottom();
                    draw_dashed_line(painter, tl, tr, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, tr, br, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, br, bl, c_stroke, 6.0, 4.0);
                    draw_dashed_line(painter, bl, tl, c_stroke, 6.0, 4.0);
                    "Find Similar Shape 2/2: release to match all occurrences  [Esc]".to_string()
                }
                UnderlayCalibMode::Move {
                    grab_world,
                    start_origin,
                    snap_x,
                    snap_y,
                } => {
                    let g_stroke = egui::Stroke::new(1.2, accent);
                    if let Some(gx) = snap_x {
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
                    if let Some(gy) = snap_y {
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
                    if grab_world.is_some() {
                        let cur_orig = selected_underlay_uid
                            .and_then(|uid| patch.underlays.iter().find(|u| u.uid == uid))
                            .or_else(|| patch.underlays.first())
                            .map_or(start_origin, |u| u.origin);
                        let dx = cur_orig[0] - start_origin[0];
                        let dy = cur_orig[1] - start_origin[1];
                        let mut snap_tags = Vec::new();
                        if let Some(gx) = snap_x {
                            snap_tags.push(format!("X={gx:.1}m"));
                        }
                        if let Some(gy) = snap_y {
                            snap_tags.push(format!("Y={gy:.1}m"));
                        }
                        if snap_tags.is_empty() {
                            format!("Move Δ({dx:+.2}, {dy:+.2}) m  [Shift: axis · Alt: free]")
                        } else {
                            format!(
                                "Move Δ({dx:+.2}, {dy:+.2}) m · Snap {}",
                                snap_tags.join(" ")
                            )
                        }
                    } else {
                        "Drag underlay to move (OSnap grab · snaps to X=0, Y=0, stage edges)  [Esc]"
                            .to_string()
                    }
                }
            };
            draw_cursor_hud(painter, hp + egui::vec2(14.0, -14.0), hud_text, accent, pal);
        }
    }

    // 6c. DWG fixture discovery candidate preview markers (when discovery dialog is open)
    if !dwg_preview.is_empty() {
        for cand in dwg_preview {
            let z = cand.effective_z();
            let pt = match proj {
                PlanProjection::Top => [cand.pos[0], cand.pos[1]],
                PlanProjection::Front => [cand.pos[0], z],
                PlanProjection::Side => [cand.pos[1], z],
            };
            let sp = camera.world_to_screen(pt, rect);
            if !rect.contains(sp) {
                continue;
            }
            let col = match cand.z_source {
                crate::dwg_detect::ZSource::SectionExact => egui::Color32::from_rgb(70, 220, 125),
                crate::dwg_detect::ZSource::SectionPipe => egui::Color32::from_rgb(55, 210, 195),
                crate::dwg_detect::ZSource::SectionAmbiguous => {
                    egui::Color32::from_rgb(245, 200, 65)
                }
                crate::dwg_detect::ZSource::Floor => egui::Color32::from_rgb(80, 165, 250),
                crate::dwg_detect::ZSource::ExistingPipe | crate::dwg_detect::ZSource::DefaultZ => {
                    egui::Color32::from_rgb(80, 215, 235)
                }
            };
            painter.circle_stroke(sp, 6.5, egui::Stroke::new(2.0, col));
            painter.circle_filled(sp, 2.5, col);
            if proj == PlanProjection::Top {
                let rad = cand.yaw_deg.to_radians();
                let tip = sp + egui::vec2(-rad.sin(), -rad.cos()) * 12.0;
                painter.line_segment([sp, tip], egui::Stroke::new(1.8, col));
            }
        }
    }
    if !dwg_pipes_preview.is_empty() {
        let p_col = egui::Color32::from_rgb(55, 210, 195);
        for dp in dwg_pipes_preview {
            if !dp.enabled {
                continue;
            }
            match proj {
                PlanProjection::Top => {
                    let s0 = camera.world_to_screen([dp.x_min, dp.y], rect);
                    let s1 = camera.world_to_screen([dp.x_max, dp.y], rect);
                    draw_dashed_line(painter, s0, s1, egui::Stroke::new(2.0, p_col), 6.0, 4.0);
                }
                PlanProjection::Front => {
                    let s0 = camera.world_to_screen([dp.x_min, dp.z], rect);
                    let s1 = camera.world_to_screen([dp.x_max, dp.z], rect);
                    draw_dashed_line(painter, s0, s1, egui::Stroke::new(2.0, p_col), 6.0, 4.0);
                }
                PlanProjection::Side => {
                    let sp = camera.world_to_screen([dp.y, dp.z], rect);
                    painter.circle_stroke(sp, 4.5, egui::Stroke::new(2.0, p_col));
                }
            }
        }
    }

    if !dwg_draperies_preview.is_empty() && proj == PlanProjection::Top {
        let d_col = egui::Color32::from_rgb(175, 130, 235);
        for dd in dwg_draperies_preview {
            if !dd.enabled {
                continue;
            }
            let s0 = camera.world_to_screen([dd.x1, dd.y1], rect);
            let s1 = camera.world_to_screen([dd.x2, dd.y2], rect);
            draw_dashed_line(painter, s0, s1, egui::Stroke::new(2.2, d_col), 5.0, 3.0);
        }
    }

    // 6d. Live section alignment overlay (Wizard Step 2 in Side / Front projection)
    if let Some(sec_ov) = dwg_section_overlay {
        if matches!(proj, PlanProjection::Side | PlanProjection::Front) {
            let mut coords = sec_ov.top_coords.clone();
            coords.sort_by(|a, b| a.total_cmp(b));
            let mut dedup: Vec<f32> = Vec::new();
            for c in coords {
                if dedup.last().is_none_or(|prev| (c - *prev).abs() > 0.15) {
                    dedup.push(c);
                }
            }
            let guide_stroke = egui::Stroke::new(
                1.0,
                egui::Color32::from_rgba_unmultiplied(100, 190, 235, 85),
            );
            for c in dedup {
                let sp = camera.world_to_screen([c, 0.0], rect);
                if sp.x >= rect.left() && sp.x <= rect.right() {
                    draw_dashed_line(
                        painter,
                        egui::pos2(sp.x, rect.top()),
                        egui::pos2(sp.x, rect.bottom()),
                        guide_stroke,
                        5.0,
                        5.0,
                    );
                }
            }
            for &([coord, z], is_fixture) in &sec_ov.section_anchors {
                let sp = camera.world_to_screen([coord, z], rect);
                if !rect.contains(sp) {
                    continue;
                }
                let col = if is_fixture {
                    egui::Color32::from_rgb(70, 220, 125)
                } else {
                    egui::Color32::from_rgb(55, 210, 195)
                };
                let r = 4.5;
                let pts = vec![
                    egui::pos2(sp.x, sp.y - r),
                    egui::pos2(sp.x + r, sp.y),
                    egui::pos2(sp.x, sp.y + r),
                    egui::pos2(sp.x - r, sp.y),
                ];
                painter.add(egui::Shape::convex_polygon(
                    pts,
                    col.gamma_multiply(0.25),
                    egui::Stroke::new(1.5, col),
                ));
            }
        }
    }

    // 7. Ruler / dimension measurement overlay
    if let Some((a, b)) = state.ruler {
        let pa = camera.world_to_screen(a, rect);
        let pb = camera.world_to_screen(b, rect);
        let r_stroke = egui::Stroke::new(1.8, pal.ruler);
        painter.line_segment([pa, pb], r_stroke);
        painter.circle_filled(pa, 3.5, pal.ruler);
        painter.circle_filled(pb, 3.5, pal.ruler);

        let dx = b[0] - a[0];
        let dy = b[1] - a[1];
        let dist = (dx * dx + dy * dy).sqrt();
        let angle_deg = dy.atan2(dx).to_degrees();
        let mid = egui::pos2((pa.x + pb.x) * 0.5, (pa.y + pb.y) * 0.5);
        let label = format!("{dist:.2} m  (ΔX {dx:+.2}, ΔY {dy:+.2}, {angle_deg:.0}°)");
        let badge = egui::Rect::from_center_size(
            mid + egui::vec2(0.0, -16.0),
            egui::vec2(label.len() as f32 * 6.3 + 12.0, 18.0),
        );
        painter.rect_filled(badge, 3.0, pal.badge_bg.gamma_multiply(0.95));
        painter.rect_stroke(
            badge,
            3.0,
            egui::Stroke::new(1.0, pal.ruler),
            egui::StrokeKind::Middle,
        );
        painter.text(
            badge.center(),
            egui::Align2::CENTER_CENTER,
            label,
            egui::FontId::monospace(10.0),
            pal.ruler,
        );
    }

    // 7b. CAD full-canvas crosshair + pickbox & active DXF/DWG OSnap glyph
    if settings.show_crosshair && canvas_hovered {
        if let Some(hp) = canvas_hover_pos.filter(|p| rect.contains(*p)) {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
            let cx_pos = state
                .last_osnap
                .map_or(hp, |h| camera.world_to_screen(h.world, rect));
            let line_col = if settings.paper_theme {
                egui::Color32::from_rgba_unmultiplied(30, 35, 45, 75)
            } else {
                egui::Color32::from_rgba_unmultiplied(210, 220, 235, 70)
            };
            let box_col = if settings.paper_theme {
                egui::Color32::from_rgba_unmultiplied(25, 30, 40, 170)
            } else {
                egui::Color32::from_rgba_unmultiplied(220, 228, 240, 180)
            };
            let hair_stroke = egui::Stroke::new(1.0, line_col);
            let gap = if settings.tool == PlanTool::SelectMove && state.underlay_calib.is_none() {
                4.5
            } else {
                0.0
            };
            // Horizontal crosshair lines
            if cx_pos.x - gap > rect.left() {
                painter.line_segment(
                    [
                        egui::pos2(rect.left(), cx_pos.y),
                        egui::pos2(cx_pos.x - gap, cx_pos.y),
                    ],
                    hair_stroke,
                );
            }
            if cx_pos.x + gap < rect.right() {
                painter.line_segment(
                    [
                        egui::pos2(cx_pos.x + gap, cx_pos.y),
                        egui::pos2(rect.right(), cx_pos.y),
                    ],
                    hair_stroke,
                );
            }
            // Vertical crosshair lines
            if cx_pos.y - gap > rect.top() {
                painter.line_segment(
                    [
                        egui::pos2(cx_pos.x, rect.top()),
                        egui::pos2(cx_pos.x, cx_pos.y - gap),
                    ],
                    hair_stroke,
                );
            }
            if cx_pos.y + gap < rect.bottom() {
                painter.line_segment(
                    [
                        egui::pos2(cx_pos.x, cx_pos.y + gap),
                        egui::pos2(cx_pos.x, rect.bottom()),
                    ],
                    hair_stroke,
                );
            }
            // Pickbox in SelectMove mode
            if gap > 0.0 {
                let pb = egui::Rect::from_center_size(cx_pos, egui::vec2(gap * 2.0, gap * 2.0));
                painter.rect_stroke(
                    pb,
                    0.0,
                    egui::Stroke::new(1.1, box_col),
                    egui::StrokeKind::Middle,
                );
            }
        }
    }
    if let Some(hit) = state.last_osnap {
        let sp = camera.world_to_screen(hit.world, rect);
        if rect.contains(sp) {
            crate::osnap::draw_osnap_marker(painter, sp, hit.kind, settings.paper_theme);
        }
    }
}
