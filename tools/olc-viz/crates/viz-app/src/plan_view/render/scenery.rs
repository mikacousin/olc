//! 2D scenery wireframe projection and stage deck rendering.

use super::super::*;
use super::PlanRenderCtx;

pub(super) fn draw_scenery_and_decks(
    ctx: &PlanRenderCtx<'_>,
    ui: &mut egui::Ui,
    state: &mut PlanInteractionState,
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
    // 2. Scenery 2D wireframe projection (decoupled 3D edge cache + async worker for >60k tris)
    if settings.show_scenery && scenery_st.visible && !scenery.is_empty() {
        let mut gh = DefaultHasher::new();
        (Arc::as_ptr(scenery) as usize).hash(&mut gh);
        scenery.len().hash(&mut gh);
        for m in scenery.iter() {
            m.layer.hash(&mut gh);
            m.vertices.len().hash(&mut gh);
            m.indices.len().hash(&mut gh);
        }
        let geom_key = gh.finish();

        // Poll any in-flight background edge extraction worker
        if let Some((pend_key, rx)) = &state.scenery_edges_pending {
            match rx.try_recv() {
                Ok((done_key, edges_3d)) => {
                    state.scenery_edges_pending = None;
                    if done_key == geom_key {
                        state.scenery_edges_key = Some(done_key);
                        state.scenery_edges_3d = Some(edges_3d);
                        state.scenery_mesh_key = [None, None, None];
                    }
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    state.scenery_edges_pending = None;
                }
                Err(mpsc::TryRecvError::Empty) => {
                    if *pend_key != geom_key {
                        state.scenery_edges_pending = None;
                    }
                }
            }
        }

        if state.scenery_edges_key != Some(geom_key) {
            let total_tris: usize = scenery.iter().map(|m| m.indices.len() / 3).sum();
            if total_tris <= SCENERY_EDGES_ASYNC_TRIS {
                state.scenery_edges_pending = None;
                state.scenery_edges_key = Some(geom_key);
                state.scenery_edges_3d = Some(Arc::new(extract_all_scenery_edges(scenery)));
                state.scenery_mesh_key = [None, None, None];
            } else if state
                .scenery_edges_pending
                .as_ref()
                .is_none_or(|(k, _)| *k != geom_key)
            {
                let (tx, rx) = mpsc::channel();
                let sc_arc = Arc::clone(scenery);
                let ctx = ui.ctx().clone();
                state.scenery_edges_pending = Some((geom_key, rx));
                std::thread::spawn(move || {
                    let edges = Arc::new(extract_all_scenery_edges(&sc_arc));
                    let _ = tx.send((geom_key, edges));
                    ctx.request_repaint();
                });
            }
        }

        let mut sh = DefaultHasher::new();
        geom_key.hash(&mut sh);
        proj_cache_idx(proj).hash(&mut sh);
        settings.paper_theme.hash(&mut sh);
        if let Some(edges_3d) = &state.scenery_edges_3d {
            for (layer_id, _) in edges_3d.iter() {
                let st =
                    patch.resolve_layer(layer_id, &settings.active_layer, settings.layer_options);
                layer_id.hash(&mut sh);
                st.visible.hash(&mut sh);
                st.alpha.to_bits().hash(&mut sh);
            }
        }
        let sc_key = sh.finish();

        if state.scenery_edges_key == Some(geom_key) {
            if let Some(edges_3d) = &state.scenery_edges_3d {
                if state.scenery_mesh_key[p_idx] != Some(sc_key)
                    || state.scenery_mesh_verts[p_idx].is_none()
                {
                    let sverts = project_scenery_edges_2d(
                        edges_3d,
                        proj,
                        pal.scenery,
                        patch,
                        &settings.active_layer,
                        settings.layer_options,
                    );
                    state.scenery_mesh_key[p_idx] = Some(sc_key);
                    state.scenery_mesh_verts[p_idx] = Some(Arc::new(sverts));
                }
            }
        }

        if state.scenery_mesh_key[p_idx] == Some(sc_key) {
            if let Some(sverts) = &state.scenery_mesh_verts[p_idx] {
                if !sverts.is_empty() {
                    painter.add(viz_render::plan_lines_paint_callback(
                        rect,
                        viz_render::PlanLinesScene {
                            slot: viz_render::SLOT_MVR_SCENERY + proj_slot_offset,
                            cache_key: sc_key,
                            vertices: Arc::clone(sverts),
                            origin: [0.0, 0.0],
                            scale: [1.0, 1.0],
                            rotation_deg: 0.0,
                            flip_x: false,
                            cam_center: camera.center,
                            pixels_per_meter: camera.pixels_per_meter,
                            rect_size: [rect.width(), rect.height()],
                            alpha: scenery_st.alpha,
                        },
                    ));
                }
            }
        } else if state.scenery_edges_pending.is_some() {
            let badge_pos = rect.left_top() + egui::vec2(10.0, 10.0);
            let badge_rect = egui::Rect::from_min_size(badge_pos, egui::vec2(196.0, 20.0));
            painter.rect_filled(badge_rect, 4.0, pal.bg.gamma_multiply(0.90));
            painter.rect_stroke(
                badge_rect,
                4.0,
                egui::Stroke::new(1.0, pal.stage_border.gamma_multiply(0.6)),
                egui::StrokeKind::Inside,
            );
            painter.text(
                badge_rect.center(),
                egui::Align2::CENTER_CENTER,
                "Building 2D scenery wireframe…",
                egui::FontId::proportional(11.0),
                pal.text_muted,
            );
        }
    }
    draw_stage_decks_2d(
        painter,
        camera,
        rect,
        settings,
        patch,
        pal,
        proj,
        selected_scene_object,
        get_layer_state,
    );
    if let Some(sel_so) = selected_scene_object {
        if let Some(obj) = patch.scene_objects.iter().find(|o| o.uid == sel_so) {
            if !(proj == PlanProjection::Top
                && matches!(obj.primitive.as_str(), "stage_deck" | "stairs" | "ramp"))
            {
                let corners = crate::ui_views::scene_object_world_bbox_corners(
                    obj,
                    scene_assets.get(&obj.asset_id),
                );
                let mut smin = egui::pos2(f32::INFINITY, f32::INFINITY);
                let mut smax = egui::pos2(f32::NEG_INFINITY, f32::NEG_INFINITY);
                for c in &corners {
                    let sp = camera.world_to_screen(proj.project(*c), rect);
                    smin.x = smin.x.min(sp.x);
                    smin.y = smin.y.min(sp.y);
                    smax.x = smax.x.max(sp.x);
                    smax.y = smax.y.max(sp.y);
                }
                let r = egui::Rect::from_min_max(smin, smax);
                let cyan = egui::Color32::from_rgb(70, 175, 245);
                painter.rect_filled(r, 2.0, cyan.gamma_multiply(0.10));
                painter.rect_stroke(
                    r,
                    2.0,
                    egui::Stroke::new(2.0, cyan),
                    egui::StrokeKind::Middle,
                );
                if !obj.name.is_empty() {
                    painter.text(
                        egui::pos2(r.center().x, r.top() - 4.0),
                        egui::Align2::CENTER_BOTTOM,
                        &obj.name,
                        egui::FontId::proportional(10.0),
                        cyan,
                    );
                }
            }
        }
    }
}

fn deck_world_xy(pos: [f32; 3], yaw_deg: f32, lx: f32, ly: f32) -> [f32; 2] {
    let (s, c) = yaw_deg.to_radians().sin_cos();
    [pos[0] + lx * c - ly * s, pos[1] + lx * s + ly * c]
}

#[allow(clippy::too_many_arguments)]
fn draw_stage_decks_2d(
    painter: &egui::Painter,
    camera: &PlanCamera,
    rect: egui::Rect,
    settings: &PlanSettings,
    patch: &Patch,
    _pal: &PlanPalette,
    proj: PlanProjection,
    selected_scene_object: Option<&str>,
    get_layer_state: &(impl Fn(&str) -> viz_core::EffectiveLayerState + ?Sized),
) {
    let cyan = egui::Color32::from_rgb(70, 175, 245);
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
        {
            continue;
        }
        let st = get_layer_state(obj.effective_layer());
        if !st.visible {
            continue;
        }
        let is_sel = selected_scene_object == Some(obj.uid.as_str());
        let w = (obj.size[0] * obj.scale[0].abs()).max(0.05);
        let d = (obj.size[1] * obj.scale[1].abs()).max(0.05);
        let h = (obj.size[2] * obj.scale[2].abs()).max(0.02);
        let hx = w * 0.5;
        let hy = d * 0.5;
        let yaw = obj.rotation[2];

        let base_col = if is_sel {
            cyan
        } else {
            let [r, g, b] = obj.color;
            let c = egui::Color32::from_rgb(
                (r.clamp(0.0, 1.0) * 255.0) as u8,
                (g.clamp(0.0, 1.0) * 255.0) as u8,
                (b.clamp(0.0, 1.0) * 255.0) as u8,
            );
            if settings.paper_theme {
                c.lerp_to_gamma(egui::Color32::from_rgb(45, 50, 58), 0.65)
            } else {
                c.lerp_to_gamma(egui::Color32::from_rgb(205, 212, 224), 0.45)
            }
        }
        .gamma_multiply(st.alpha);
        let stroke = egui::Stroke::new(if is_sel { 2.2 } else { 1.4 }, base_col);
        let fill_col = if is_sel {
            cyan.gamma_multiply(0.12 * st.alpha)
        } else if settings.paper_theme {
            egui::Color32::from_rgba_unmultiplied(120, 128, 140, (24.0 * st.alpha) as u8)
        } else {
            egui::Color32::from_rgba_unmultiplied(160, 175, 195, (28.0 * st.alpha) as u8)
        };

        if proj == PlanProjection::Top {
            if matches!(obj.primitive.as_str(), "cylinder" | "cone" | "sphere") {
                let segs = 28usize;
                let pts: Vec<egui::Pos2> = (0..segs)
                    .map(|i| {
                        let a = (i as f32) * std::f32::consts::TAU / (segs as f32);
                        camera.world_to_screen(
                            deck_world_xy(obj.position, yaw, hx * a.cos(), hy * a.sin()),
                            rect,
                        )
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(pts, fill_col, stroke));
                let cx = camera.world_to_screen([obj.position[0], obj.position[1]], rect);
                painter.line_segment(
                    [cx - egui::vec2(4.0, 0.0), cx + egui::vec2(4.0, 0.0)],
                    egui::Stroke::new(1.0, base_col),
                );
                painter.line_segment(
                    [cx - egui::vec2(0.0, 4.0), cx + egui::vec2(0.0, 4.0)],
                    egui::Stroke::new(1.0, base_col),
                );
                continue;
            }
            let c_world = [
                deck_world_xy(obj.position, yaw, -hx, -hy),
                deck_world_xy(obj.position, yaw, hx, -hy),
                deck_world_xy(obj.position, yaw, hx, hy),
                deck_world_xy(obj.position, yaw, -hx, hy),
            ];
            let c_scr: Vec<egui::Pos2> = c_world
                .iter()
                .map(|&p| camera.world_to_screen(p, rect))
                .collect();
            let prim_fill = if obj.primitive == "wall" {
                base_col.gamma_multiply(0.24 * st.alpha)
            } else {
                fill_col
            };
            painter.add(egui::Shape::convex_polygon(
                c_scr.clone(),
                prim_fill,
                stroke,
            ));

            match obj.primitive.as_str() {
                "stage_deck" => {
                    if obj.skirt {
                        let inset = 0.06_f32.min(hx * 0.4).min(hy * 0.4);
                        let in_scr: Vec<egui::Pos2> = [
                            deck_world_xy(obj.position, yaw, -hx + inset, -hy + inset),
                            deck_world_xy(obj.position, yaw, hx - inset, -hy + inset),
                            deck_world_xy(obj.position, yaw, hx - inset, hy - inset),
                            deck_world_xy(obj.position, yaw, -hx + inset, hy - inset),
                        ]
                        .iter()
                        .map(|&p| camera.world_to_screen(p, rect))
                        .collect();
                        painter.add(egui::Shape::closed_line(
                            in_scr,
                            egui::Stroke::new(0.9, base_col.gamma_multiply(0.65)),
                        ));
                    }
                    // Vectorworks-style X diagonals
                    let diag_stroke = egui::Stroke::new(0.85, base_col.gamma_multiply(0.40));
                    painter.line_segment([c_scr[0], c_scr[2]], diag_stroke);
                    painter.line_segment([c_scr[1], c_scr[3]], diag_stroke);

                    // Railing edges (N=+Y, S=-Y, E=+X, W=-X)
                    let flags = obj.railings.to_ascii_uppercase();
                    let rail_stroke = egui::Stroke::new(3.0, base_col);
                    for (ch, idx_a, idx_b) in [('S', 0, 1), ('E', 1, 2), ('N', 2, 3), ('W', 3, 0)] {
                        if flags.contains(ch) {
                            painter.line_segment([c_scr[idx_a], c_scr[idx_b]], rail_stroke);
                            painter.circle_filled(c_scr[idx_a], 2.5, base_col);
                            painter.circle_filled(c_scr[idx_b], 2.5, base_col);
                        }
                    }

                    if camera.pixels_per_meter >= 16.0 {
                        let center =
                            camera.world_to_screen([obj.position[0], obj.position[1]], rect);
                        let lbl = format!("{w:.1}×{d:.1}m\nH=+{:.2}m", obj.position[2] + h);
                        painter.text(
                            center,
                            egui::Align2::CENTER_CENTER,
                            lbl,
                            egui::FontId::proportional(9.5),
                            base_col,
                        );
                    }
                }
                "stairs" => {
                    let n_steps = if obj.step_count > 0 {
                        (obj.step_count as usize).clamp(2, 32)
                    } else {
                        ((h / 0.20).round() as usize).clamp(2, 16)
                    };
                    let tread_stroke = egui::Stroke::new(1.0, base_col.gamma_multiply(0.70));
                    for s in 1..n_steps {
                        let ly = -hy + d * (s as f32 / n_steps as f32);
                        let a =
                            camera.world_to_screen(deck_world_xy(obj.position, yaw, -hx, ly), rect);
                        let b =
                            camera.world_to_screen(deck_world_xy(obj.position, yaw, hx, ly), rect);
                        painter.line_segment([a, b], tread_stroke);
                    }
                    // Upward arrow from -hy to +hy
                    let p_lo = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy * 0.65), rect);
                    let p_hi = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, 0.0, hy * 0.65), rect);
                    let p_al = camera.world_to_screen(
                        deck_world_xy(obj.position, yaw, -hx * 0.22, hy * 0.38),
                        rect,
                    );
                    let p_ar = camera.world_to_screen(
                        deck_world_xy(obj.position, yaw, hx * 0.22, hy * 0.38),
                        rect,
                    );
                    let arr_stroke = egui::Stroke::new(1.4, base_col);
                    painter.line_segment([p_lo, p_hi], arr_stroke);
                    painter.line_segment([p_hi, p_al], arr_stroke);
                    painter.line_segment([p_hi, p_ar], arr_stroke);

                    let flags = obj.railings.to_ascii_uppercase();
                    let rail_stroke = egui::Stroke::new(2.8, base_col);
                    if flags.contains('L') {
                        painter.line_segment([c_scr[3], c_scr[0]], rail_stroke);
                    }
                    if flags.contains('R') {
                        painter.line_segment([c_scr[1], c_scr[2]], rail_stroke);
                    }
                    if camera.pixels_per_meter >= 18.0 {
                        let center =
                            camera.world_to_screen([obj.position[0], obj.position[1]], rect);
                        painter.text(
                            center + egui::vec2(0.0, 12.0),
                            egui::Align2::CENTER_TOP,
                            format!("H={h:.2}m ({n_steps}st)"),
                            egui::FontId::proportional(9.0),
                            base_col,
                        );
                    }
                }
                "ramp" => {
                    let p_lo = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy * 0.65), rect);
                    let p_hi = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, 0.0, hy * 0.65), rect);
                    let p_al = camera.world_to_screen(
                        deck_world_xy(obj.position, yaw, -hx * 0.22, hy * 0.38),
                        rect,
                    );
                    let p_ar = camera.world_to_screen(
                        deck_world_xy(obj.position, yaw, hx * 0.22, hy * 0.38),
                        rect,
                    );
                    let arr_stroke = egui::Stroke::new(1.4, base_col);
                    painter.line_segment([p_lo, p_hi], arr_stroke);
                    painter.line_segment([p_hi, p_al], arr_stroke);
                    painter.line_segment([p_hi, p_ar], arr_stroke);
                    let flags = obj.railings.to_ascii_uppercase();
                    let rail_stroke = egui::Stroke::new(2.8, base_col);
                    if flags.contains('L') {
                        painter.line_segment([c_scr[3], c_scr[0]], rail_stroke);
                    }
                    if flags.contains('R') {
                        painter.line_segment([c_scr[1], c_scr[2]], rail_stroke);
                    }
                    if camera.pixels_per_meter >= 16.0 {
                        let slope_pct = (h / d.max(0.05)) * 100.0;
                        let center =
                            camera.world_to_screen([obj.position[0], obj.position[1]], rect);
                        painter.text(
                            center,
                            egui::Align2::CENTER_CENTER,
                            format!("H={h:.2}m\n({slope_pct:.0}%)"),
                            egui::FontId::proportional(9.0),
                            base_col,
                        );
                    }
                }
                "led_wall" | "video_screen" => {
                    // Front-facing chevron on -Y face + label
                    let p_f0 = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, -hx * 0.15, -hy), rect);
                    let p_f1 = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, hx * 0.15, -hy), rect);
                    let p_tip = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy - 0.25), rect);
                    painter.line_segment([p_f0, p_tip], stroke);
                    painter.line_segment([p_f1, p_tip], stroke);
                    if camera.pixels_per_meter >= 14.0 {
                        let center =
                            camera.world_to_screen([obj.position[0], obj.position[1]], rect);
                        let tag = if obj.primitive == "led_wall" {
                            "LED"
                        } else {
                            "SCR"
                        };
                        painter.text(
                            center + egui::vec2(0.0, -10.0),
                            egui::Align2::CENTER_BOTTOM,
                            format!("{tag} {w:.1}×{h:.1}m"),
                            egui::FontId::proportional(9.0),
                            base_col,
                        );
                    }
                }
                "line_array" | "speaker" | "monitor" => {
                    // Mark front baffle (-Y) + directional coverage arrow
                    painter.line_segment([c_scr[0], c_scr[1]], egui::Stroke::new(2.4, base_col));
                    let p_mid =
                        camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy), rect);
                    let p_tip = camera
                        .world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy - 0.45), rect);
                    painter.line_segment([p_mid, p_tip], stroke);
                    if obj.primitive == "line_array" && camera.pixels_per_meter >= 14.0 {
                        let boxes = if obj.step_count > 0 {
                            obj.step_count
                        } else {
                            ((h / 0.35).round() as u32).clamp(3, 12)
                        };
                        let center =
                            camera.world_to_screen([obj.position[0], obj.position[1]], rect);
                        painter.text(
                            center + egui::vec2(0.0, 10.0),
                            egui::Align2::CENTER_TOP,
                            format!("LA ×{boxes} · Z={:.1}m", obj.position[2]),
                            egui::FontId::proportional(8.5),
                            base_col,
                        );
                    }
                }
                _ => {}
            }
        } else {
            // Front or Side elevation
            let corners = crate::ui_views::scene_object_world_bbox_corners(obj, None);
            let mut umin = f32::INFINITY;
            let mut umax = f32::NEG_INFINITY;
            let mut zmin = f32::INFINITY;
            let mut zmax = f32::NEG_INFINITY;
            for c in &corners {
                let p2 = proj.project(*c);
                umin = umin.min(p2[0]);
                umax = umax.max(p2[0]);
                zmin = zmin.min(p2[1]);
                zmax = zmax.max(p2[1]);
            }
            let p_bl = camera.world_to_screen([umin, zmin], rect);
            let p_tr = camera.world_to_screen([umax, zmax], rect);
            let elev_rect = egui::Rect::from_two_pos(p_bl, p_tr);
            if obj.primitive == "cone" {
                let pts = vec![
                    elev_rect.left_bottom(),
                    elev_rect.right_bottom(),
                    egui::pos2(elev_rect.center().x, elev_rect.top()),
                ];
                painter.add(egui::Shape::convex_polygon(pts, fill_col, stroke));
            } else if obj.primitive == "sphere" {
                let rx = elev_rect.width() * 0.5;
                let ry = elev_rect.height() * 0.5;
                let c = elev_rect.center();
                let pts: Vec<egui::Pos2> = (0..24)
                    .map(|i| {
                        let a = (i as f32) * std::f32::consts::TAU / 24.0;
                        egui::pos2(c.x + rx * a.cos(), c.y + ry * a.sin())
                    })
                    .collect();
                painter.add(egui::Shape::convex_polygon(pts, fill_col, stroke));
            } else {
                painter.rect_filled(elev_rect, 0.0, fill_col);
                painter.rect_stroke(elev_rect, 0.0, stroke, egui::StrokeKind::Inside);
                if obj.primitive == "stage_deck" && !obj.skirt && h > 0.12 {
                    let deck_bot = camera.world_to_screen([umin, (zmax - 0.10).max(zmin)], rect);
                    painter.line_segment(
                        [
                            egui::pos2(elev_rect.left(), deck_bot.y),
                            egui::pos2(elev_rect.right(), deck_bot.y),
                        ],
                        stroke,
                    );
                } else if obj.primitive == "led_wall" {
                    let cols = (w / 0.5).round().clamp(1.0, 24.0) as usize;
                    let rows = (h / 0.5).round().clamp(1.0, 16.0) as usize;
                    let grid_s = egui::Stroke::new(0.6, base_col.gamma_multiply(0.45));
                    for c_i in 1..cols {
                        let x = elev_rect.left() + elev_rect.width() * (c_i as f32 / cols as f32);
                        painter.line_segment(
                            [
                                egui::pos2(x, elev_rect.top()),
                                egui::pos2(x, elev_rect.bottom()),
                            ],
                            grid_s,
                        );
                    }
                    for r_i in 1..rows {
                        let y = elev_rect.top() + elev_rect.height() * (r_i as f32 / rows as f32);
                        painter.line_segment(
                            [
                                egui::pos2(elev_rect.left(), y),
                                egui::pos2(elev_rect.right(), y),
                            ],
                            grid_s,
                        );
                    }
                } else if obj.primitive == "line_array" {
                    let boxes = if obj.step_count > 0 {
                        (obj.step_count as usize).clamp(2, 24)
                    } else {
                        ((h / 0.35).round() as usize).clamp(3, 12)
                    };
                    let box_s = egui::Stroke::new(0.8, base_col.gamma_multiply(0.65));
                    for b_i in 1..boxes {
                        let y = elev_rect.top() + elev_rect.height() * (b_i as f32 / boxes as f32);
                        painter.line_segment(
                            [
                                egui::pos2(elev_rect.left(), y),
                                egui::pos2(elev_rect.right(), y),
                            ],
                            box_s,
                        );
                    }
                }
            }
        }
    }
}
