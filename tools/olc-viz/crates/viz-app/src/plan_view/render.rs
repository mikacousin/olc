//! 2D lighting plan canvas renderer (stage, underlay, scenery, rigging, fixtures, annotations, HUD).

use super::*;

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_plan_canvas(
    ui: &mut egui::Ui,
    outer_rect: egui::Rect,
    rect: egui::Rect,
    response: egui::Response,
    camera: &PlanCamera,
    settings: &PlanSettings,
    state: &mut PlanInteractionState,
    patch: &Patch,
    resolved: &[ResolvedFixture],
    scenery: &Arc<Vec<SceneryMesh>>,
    scene_assets: &HashMap<String, viz_core::SceneAsset>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    selected_pipe: Option<&str>,
    selected_drapery: Option<&str>,
    selected_focus_point: Option<&str>,
    selected_annotation: Option<&str>,
    selected_scene_object: Option<&str>,
    selected_underlay_uid: Option<&str>,
    underlay_draws: &[PlanUnderlayDrawItem],
    dwg_preview: &[crate::dwg_detect::DetectedFixture3D],
    dwg_pipes_preview: &[crate::dwg_detect::DetectedPipe3D],
    dwg_draperies_preview: &[crate::dwg_detect::DetectedDrapery3D],
    dwg_section_overlay: Option<&crate::dwg_detect::SectionAlignmentReport>,
    selected_fixtures: &[String],
    proj: PlanProjection,
    proj_str: &str,
    alt_held: bool,
    shift_held: bool,
    canvas_hovered: bool,
    canvas_hover_pos: Option<egui::Pos2>,
    layer_order: &HashMap<String, i32>,
    underlay_st: viz_core::EffectiveLayerState,
    stage_st: viz_core::EffectiveLayerState,
    scenery_st: viz_core::EffectiveLayerState,
    rigging_st: viz_core::EffectiveLayerState,
    ann_st: viz_core::EffectiveLayerState,
    snappable_pipes: &[viz_core::LightingPipe],
    detected_pipes: &[DetectedPipe],
    preview_fix: Option<&Fixture>,
    get_layer_state: &impl Fn(&str) -> viz_core::EffectiveLayerState,
    resolve_point: &impl Fn(&PlanCamera, egui::Pos2) -> [f32; 2],
    snap_plan_object: &impl Fn(&PlanCamera, egui::Pos2) -> ([f32; 2], Option<f32>, Option<&'static str>),
) {
    let pal = PlanPalette::for_theme(settings.paper_theme);
    let p_idx = proj_cache_idx(proj) as usize;
    let proj_slot_offset = (p_idx as u32) * 1000;
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0.0, pal.bg);

    // 1. Stage fill & metric grid (drawn beneath underlay so opaque stage_fill never hides DWG/PDF)
    let mut deferred_stage_border: Option<(egui::Rect, f32, f32, f32)> = None;
    if stage_st.visible {
        let half_w = patch.stage.width * 0.5;
        let half_d = patch.stage.depth * 0.5;
        let max_h = patch
            .fixtures
            .iter()
            .map(|f| f.position.z + 1.0)
            .fold(8.0f32, f32::max);
        let (u_min, u_max, v_min, v_max) = match proj {
            PlanProjection::Top => (-half_w, half_w, -half_d, half_d),
            PlanProjection::Front => (-half_w, half_w, 0.0, max_h),
            PlanProjection::Side => (-half_d, half_d, 0.0, max_h),
        };
        let tl = camera.world_to_screen([u_min, v_max], rect);
        let br = camera.world_to_screen([u_max, v_min], rect);
        let stage_rect = egui::Rect::from_two_pos(tl, br);
        let sa = stage_st.alpha;
        if patch.stage.enabled && proj == PlanProjection::Top {
            painter.rect_filled(stage_rect, 0.0, pal.stage_fill.gamma_multiply(sa));
        }

        let spacing = patch.stage.grid_spacing.max(0.25);
        let [u_orig, v_orig] = proj_user_origin(proj, patch.stage.user_origin);
        let u0 = ((u_min - u_orig) / spacing).floor() as i32;
        let u1 = ((u_max - u_orig) / spacing).ceil() as i32;
        let v0 = ((v_min - v_orig) / spacing).floor() as i32;
        let v1 = ((v_max - v_orig) / spacing).ceil() as i32;

        // GPU-cached metric grid & axes (SLOT_STAGE_GRID)
        let mut gh = DefaultHasher::new();
        u_min.to_bits().hash(&mut gh);
        u_max.to_bits().hash(&mut gh);
        v_min.to_bits().hash(&mut gh);
        v_max.to_bits().hash(&mut gh);
        u_orig.to_bits().hash(&mut gh);
        v_orig.to_bits().hash(&mut gh);
        spacing.to_bits().hash(&mut gh);
        settings.paper_theme.hash(&mut gh);
        let grid_key = gh.finish();
        if state.grid_mesh_key[p_idx] != Some(grid_key) || state.grid_mesh_verts[p_idx].is_none() {
            let minor_rgba = pal.grid_minor.to_array();
            let axis_x_rgba = pal.axis_x.to_array();
            let axis_y_rgba = pal.axis_y.to_array();
            let cap = ((u1 - u0 + 1).max(0) + (v1 - v0 + 1).max(0)) as usize * 2;
            let mut gverts = Vec::with_capacity(cap);
            for iu in u0..=u1 {
                let u = u_orig + iu as f32 * spacing;
                if u < u_min - 1e-3 || u > u_max + 1e-3 {
                    continue;
                }
                let col = if iu == 0 { axis_y_rgba } else { minor_rgba };
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u, v_min], col));
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u, v_max], col));
            }
            for iv in v0..=v1 {
                let v = v_orig + iv as f32 * spacing;
                if v < v_min - 1e-3 || v > v_max + 1e-3 {
                    continue;
                }
                let col = if iv == 0 { axis_x_rgba } else { minor_rgba };
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u_min, v], col));
                gverts.push(viz_render::PlanLineVertex::from_rgba_u8([u_max, v], col));
            }
            state.grid_mesh_key[p_idx] = Some(grid_key);
            state.grid_mesh_verts[p_idx] = Some(Arc::new(gverts));
        }
        if let Some(gverts) = &state.grid_mesh_verts[p_idx] {
            if !gverts.is_empty() {
                painter.add(viz_render::plan_lines_paint_callback(
                    rect,
                    viz_render::PlanLinesScene {
                        slot: viz_render::SLOT_STAGE_GRID + proj_slot_offset,
                        cache_key: grid_key,
                        vertices: Arc::clone(gverts),
                        origin: [0.0, 0.0],
                        scale: [1.0, 1.0],
                        rotation_deg: 0.0,
                        flip_x: false,
                        cam_center: camera.center,
                        pixels_per_meter: camera.pixels_per_meter,
                        rect_size: [rect.width(), rect.height()],
                        alpha: sa,
                    },
                ));
            }
        }
        if camera.pixels_per_meter * spacing >= 26.0 {
            for iu in u0..=u1 {
                let u_rel = iu as f32 * spacing;
                let u = u_orig + u_rel;
                if u < u_min - 1e-3 || u > u_max + 1e-3 {
                    continue;
                }
                let p0 = camera.world_to_screen([u, v_min], rect);
                painter.text(
                    egui::pos2(p0.x, stage_rect.bottom() + 4.0),
                    egui::Align2::CENTER_TOP,
                    format!("{u_rel:.0}m"),
                    egui::FontId::monospace(9.5),
                    pal.text_muted.gamma_multiply(sa),
                );
            }
            for iv in v0..=v1 {
                let v_rel = iv as f32 * spacing;
                let v = v_orig + v_rel;
                if v < v_min - 1e-3 || v > v_max + 1e-3 {
                    continue;
                }
                let p0 = camera.world_to_screen([u_min, v], rect);
                painter.text(
                    egui::pos2(stage_rect.left() - 4.0, p0.y),
                    egui::Align2::RIGHT_CENTER,
                    format!("{v_rel:.0}m"),
                    egui::FontId::monospace(9.5),
                    pal.text_muted.gamma_multiply(sa),
                );
            }
        }
        // User Origin (0,0) visual target marker (Top view)
        if proj == PlanProjection::Top && patch.stage.has_custom_origin() {
            let orig_sp = camera.world_to_screen(patch.stage.user_origin, rect);
            if rect.contains(orig_sp) {
                let col = egui::Color32::from_rgb(56, 189, 248);
                let st = egui::Stroke::new(1.5, col);
                painter.circle_stroke(orig_sp, 6.5, st);
                painter.line_segment(
                    [orig_sp + egui::vec2(-10.0, 0.0), orig_sp + egui::vec2(10.0, 0.0)],
                    st,
                );
                painter.line_segment(
                    [orig_sp + egui::vec2(0.0, -10.0), orig_sp + egui::vec2(0.0, 10.0)],
                    st,
                );
                painter.text(
                    orig_sp + egui::vec2(9.0, -9.0),
                    egui::Align2::LEFT_BOTTOM,
                    "(0,0)",
                    egui::FontId::monospace(9.5),
                    col,
                );
            }
        }
        if patch.stage.enabled {
            deferred_stage_border = Some((stage_rect, u_min, u_max, sa));
        }
    }

    // 1b. Calibrated background underlays (PDF / PNG / JPG or DXF / DWG vector) matching current projection
    if underlay_st.visible {
        for (idx, ul) in patch.underlays.iter().enumerate() {
            if !ul.visible || !plane_matches_proj(ul.plane, proj) {
                continue;
            }
            let Some(draw_item) = underlay_draws.iter().find(|d| d.uid == ul.uid) else {
                continue;
            };
            if let Some((tex_id, [pw, ph])) = draw_item.raster {
                let corners = crate::underlay::underlay_corners_world(ul, pw, ph);
                let (_, uvs_arr) = crate::underlay::underlay_quad_local_and_uv(ul, pw, ph);
                let sc: [egui::Pos2; 4] = [
                    camera.world_to_screen(corners[0], rect),
                    camera.world_to_screen(corners[1], rect),
                    camera.world_to_screen(corners[2], rect),
                    camera.world_to_screen(corners[3], rect),
                ];
                let alpha = (underlay_st.alpha * 255.0).round().clamp(0.0, 255.0) as u8;
                let tint = egui::Color32::from_white_alpha(alpha);
                let uvs = [
                    egui::pos2(uvs_arr[0][0], uvs_arr[0][1]),
                    egui::pos2(uvs_arr[1][0], uvs_arr[1][1]),
                    egui::pos2(uvs_arr[2][0], uvs_arr[2][1]),
                    egui::pos2(uvs_arr[3][0], uvs_arr[3][1]),
                ];
                let mut mesh = egui::Mesh::with_texture(tex_id);
                for i in 0..4 {
                    mesh.vertices.push(egui::epaint::Vertex {
                        pos: sc[i],
                        uv: uvs[i],
                        color: tint,
                    });
                }
                mesh.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
                painter.add(egui::Shape::mesh(mesh));
            } else if let Some((cache_key, ref verts)) = draw_item.dxf_gpu {
                if !verts.is_empty() {
                    painter.add(viz_render::plan_lines_paint_callback(
                        rect,
                        viz_render::PlanLinesScene {
                            slot: viz_render::SLOT_DXF_UNDERLAY_BASE + idx as u32 + proj_slot_offset,
                            cache_key,
                            vertices: Arc::clone(verts),
                            origin: ul.origin,
                            scale: [ul.scale_x.max(1e-6), ul.scale_y.max(1e-6)],
                            rotation_deg: ul.rotation_deg,
                            flip_x: ul.flip_x,
                            cam_center: camera.center,
                            pixels_per_meter: camera.pixels_per_meter,
                            rect_size: [rect.width(), rect.height()],
                            alpha: underlay_st.alpha,
                        },
                    ));
                }
            }
        }
    }

    // 1c. Stage border outline drawn above the underlay for clear spatial reference
    if let Some((stage_rect, u_min, u_max, sa)) = deferred_stage_border {
        if proj == PlanProjection::Top {
            painter.rect_stroke(
                stage_rect,
                0.0,
                egui::Stroke::new(1.5, pal.stage_border.gamma_multiply(sa)),
                egui::StrokeKind::Middle,
            );
        } else {
            let fl0 = camera.world_to_screen([u_min, 0.0], rect);
            let fl1 = camera.world_to_screen([u_max, 0.0], rect);
            painter.line_segment(
                [fl0, fl1],
                egui::Stroke::new(2.0, pal.stage_border.gamma_multiply(sa)),
            );
        }
    }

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
        &painter,
        camera,
        rect,
        settings,
        patch,
        &pal,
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
                painter.rect_stroke(r, 2.0, egui::Stroke::new(2.0, cyan), egui::StrokeKind::Middle);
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

    // 2a. Export Page Boundary (dashed drafting sheet outline)
    if settings.show_page_frame && ann_st.visible {
        let (pc, [sw_m, sh_m], denom) = compute_page_frame_meters(
            settings.page_paper,
            settings.page_scale_denom,
            &patch.stage,
            &patch.fixtures,
            proj,
        );
        let tl = camera.world_to_screen([pc[0] - sw_m * 0.5, pc[1] + sh_m * 0.5], rect);
        let br = camera.world_to_screen([pc[0] + sw_m * 0.5, pc[1] - sh_m * 0.5], rect);
        let sheet_rect = egui::Rect::from_two_pos(tl, br);
        let frame_col = pal.stage_border.gamma_multiply(0.55);
        let f_stroke = egui::Stroke::new(1.1, frame_col);
        draw_dashed_line(&painter, sheet_rect.left_top(), sheet_rect.right_top(), f_stroke, 8.0, 5.0);
        draw_dashed_line(&painter, sheet_rect.right_top(), sheet_rect.right_bottom(), f_stroke, 8.0, 5.0);
        draw_dashed_line(&painter, sheet_rect.right_bottom(), sheet_rect.left_bottom(), f_stroke, 8.0, 5.0);
        draw_dashed_line(&painter, sheet_rect.left_bottom(), sheet_rect.left_top(), f_stroke, 8.0, 5.0);
        // Subtle printable inner margin
        let margin_px = 0.012 * denom as f32 * camera.pixels_per_meter;
        if sheet_rect.width() > margin_px * 3.0 && sheet_rect.height() > margin_px * 4.0 {
            let inner = egui::Rect::from_min_max(
                sheet_rect.min + egui::vec2(margin_px, margin_px),
                sheet_rect.max - egui::vec2(margin_px, margin_px * 2.1),
            );
            painter.rect_stroke(
                inner,
                0.0,
                egui::Stroke::new(0.7, pal.grid_minor.gamma_multiply(0.8)),
                egui::StrokeKind::Inside,
            );
        }
        painter.text(
            sheet_rect.left_top() + egui::vec2(5.0, 3.0),
            egui::Align2::LEFT_TOP,
            format!(
                "{} · 1:{denom} · {sw_m:.1}×{sh_m:.1} m",
                paper_label(settings.page_paper)
            ),
            egui::FontId::monospace(9.0),
            frame_col,
        );
    }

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
                                draw_dashed_line(&painter, pair[0], pair[1], stroke, 6.0, 4.0);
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
                            draw_dashed_line(&painter, r.left_top(), r.right_top(), stroke, 6.0, 4.0);
                            draw_dashed_line(&painter, r.right_top(), r.right_bottom(), stroke, 6.0, 4.0);
                            draw_dashed_line(&painter, r.right_bottom(), r.left_bottom(), stroke, 6.0, 4.0);
                            draw_dashed_line(&painter, r.left_bottom(), r.left_top(), stroke, 6.0, 4.0);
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
                painter.line_segment([c_sp - egui::vec2(5.0, 0.0), c_sp + egui::vec2(5.0, 0.0)], cap_stroke);
                painter.line_segment([c_sp - egui::vec2(0.0, 5.0), c_sp + egui::vec2(0.0, 5.0)], cap_stroke);
                if camera.pixels_per_meter >= 14.0 {
                    let lbl = format!(
                        "{} · Ø{:.1}m {:.0}° Z={:.2}m",
                        if ep.name.is_empty() { ep.kind.short_badge() } else { ep.name.as_str() },
                        ep.arc_radius * 2.0,
                        ep.arc_sweep_deg.abs(),
                        ep.z
                    );
                    painter.text(
                        c_sp + egui::vec2(0.0, 8.0),
                        egui::Align2::CENTER_TOP,
                        lbl,
                        egui::FontId::monospace(9.0),
                        if is_sel_pipe { cyan } else { pal.text_muted.gamma_multiply(p_st.alpha) },
                    );
                }
                continue;
            }
            if ep.is_vertical_rig() {
                if proj == PlanProjection::Top {
                    let cx = if ep.kind == viz_core::PipeKind::Boom { ep.x_min } else { 0.5 * (ep0[0] + ep1[0]) };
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
                            if ep.name.is_empty() { ep.kind.short_badge() } else { ep.name.as_str() },
                            ep.ladder_height,
                            ep.rung_count
                        );
                        painter.text(
                            sp + egui::vec2(8.0, 0.0),
                            egui::Align2::LEFT_CENTER,
                            lbl,
                            egui::FontId::monospace(9.0),
                            if is_sel_pipe { cyan } else { pal.text_muted.gamma_multiply(p_st.alpha) },
                        );
                    }
                } else {
                    let cx = if ep.kind == viz_core::PipeKind::Boom { ep.x_min } else { 0.5 * (ep0[0] + ep1[0]) };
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
                let len3 = (d3[0] * d3[0] + d3[1] * d3[1] + d3[2] * d3[2]).sqrt().max(0.05);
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
                let lbl = if !ep.name.is_empty() {
                    format!("{} · {z_lbl}", ep.name)
                } else {
                    z_lbl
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
                &painter,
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
                &painter,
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
                .map(|d| d.cur_pos)
                .unwrap_or_else(|| fp.pos());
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
            painter.circle_filled(sp, r_px, base_col.gamma_multiply(if is_sel { 0.22 } else { 0.10 }));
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
        if let Some(hp) = response.hover_pos().filter(|p| rect.contains(*p)) {
            let raw = camera.screen_to_world(hp, rect);
            let pt = snap_world_point(raw, settings.snap, alt_held);
            let target = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
            let sp = camera.world_to_screen(proj.project(target), rect);
            let ghost_col = egui::Color32::from_rgb(240, 160, 48).gamma_multiply(0.8);
            let gs = egui::Stroke::new(1.4, ghost_col);
            painter.circle_stroke(sp, 11.0, gs);
            painter.line_segment([sp + egui::vec2(-15.0, 0.0), sp + egui::vec2(15.0, 0.0)], gs);
            painter.line_segment([sp + egui::vec2(0.0, -15.0), sp + egui::vec2(0.0, 15.0)], gs);
            painter.text(
                sp + egui::vec2(0.0, -16.0),
                egui::Align2::CENTER_BOTTOM,
                format!("+ FP (Z={:.1}m)", target[2]),
                egui::FontId::monospace(9.5),
                ghost_col,
            );
        }
    }

    // 3. Fixtures: focus lines, 2D symbols, and Vectorworks Label Legend
    let sym_size = (camera.pixels_per_meter * 0.24).clamp(7.0, 22.0);
    let hover_pos = response.hover_pos();
    let mut hovered_fixture: Option<&Fixture> = None;

    // Live Spread-focus preview while moving mouse between click 1 and click 2
    let spread_live_preview: Vec<(String, [f32; 3])> = if settings.tool == PlanTool::Focus
        && state.focus_mode == FocusMode::Spread
    {
        if let (Some(anchor), Some(hp)) = (state.focus_spread_anchor, hover_pos) {
            let selected_items: Vec<(String, [f32; 3])> = selected_fixtures
                .iter()
                .filter_map(|id| {
                    patch
                        .fixtures
                        .iter()
                        .find(|f| &f.id == id)
                        .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                })
                .collect();
            let raw = camera.screen_to_world(hp, rect);
            let pt = snap_world_point(raw, settings.snap, alt_held);
            let end = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
            compute_multi_focus_targets(&selected_items, FocusMode::Spread, anchor, Some(end))
        } else {
            Vec::new()
        }
    } else {
        Vec::new()
    };

    // Pre-shape fixture label galleys once per (patch.version, theme, label toggles)
    if should_draw_primary_labels(camera.pixels_per_meter) && !patch.fixtures.is_empty() {
        let mut lh = DefaultHasher::new();
        patch.version.hash(&mut lh);
        settings.paper_theme.hash(&mut lh);
        (settings.tilt_convention as u8).hash(&mut lh);
        settings.show_channel.hash(&mut lh);
        settings.show_address.hash(&mut lh);
        settings.show_gel.hash(&mut lh);
        settings.show_z_height.hash(&mut lh);
        settings.show_angles.hash(&mut lh);
        let label_key = lh.finish();
        if state.label_cache_key != Some(label_key)
            || state.cached_fixture_labels.len() != patch.fixtures.len()
        {
            let font_ch = egui::FontId::monospace(9.5);
            let font_sub = egui::FontId::monospace(9.0);
            let font_meta = egui::FontId::monospace(8.5);
            state.cached_fixture_labels = patch
                .fixtures
                .iter()
                .map(|f| CachedFixtureLabels {
                    channel: if settings.show_channel {
                        f.channel.map(|ch| {
                            painter.layout_no_wrap(
                                format!("{ch}"),
                                font_ch.clone(),
                                pal.text_primary,
                            )
                        })
                    } else {
                        None
                    },
                    address: if settings.show_address {
                        format_dmx_address(f).map(|addr_str| {
                            painter.layout_no_wrap(addr_str, font_sub.clone(), pal.text_muted)
                        })
                    } else {
                        None
                    },
                    gel: if settings.show_gel && !f.gel.is_empty() {
                        Some(painter.layout_no_wrap(
                            f.gel.clone(),
                            font_sub.clone(),
                            pal.text_primary,
                        ))
                    } else {
                        None
                    },
                    z_height: if settings.show_z_height {
                        Some(painter.layout_no_wrap(
                            format!("Z{:.1}m", f.position.z),
                            font_meta.clone(),
                            pal.text_muted,
                        ))
                    } else {
                        None
                    },
                    angles: if settings.show_angles
                        && f.fixture_type != viz_core::FixtureType::MovingHead
                    {
                        let angles = f.rigging_angles();
                        Some(painter.layout_no_wrap(
                            angles.format_short(settings.tilt_convention),
                            font_meta.clone(),
                            pal.focus_line,
                        ))
                    } else {
                        None
                    },
                })
                .collect();
            state.label_cache_key = Some(label_key);
        }
    }

    let mut fixture_draw_order: Vec<usize> = (0..patch.fixtures.len())
        .filter(|&i| patch.fixtures[i].placed)
        .collect();
    fixture_draw_order.sort_by_key(|&i| {
        layer_order
            .get(patch.fixtures[i].effective_layer())
            .copied()
            .unwrap_or(40)
    });

    // Real-time 3D-to-stage beam footprint projection (underneath fixture symbols)
    // Active for selected fixtures in Focus mode, or for all visible fixtures when Beam Footprints is enabled.
    if settings.tool == PlanTool::Focus || settings.show_beam_footprints {
        let max_range = (patch.stage.width.hypot(patch.stage.depth) * 2.2).max(24.0);
        for &idx in &fixture_draw_order {
            let f = &patch.fixtures[idx];
            let fix_st = get_layer_state(f.effective_layer());
            if !fix_st.visible {
                continue;
            }
            let is_sel = selected_fixtures.iter().any(|id| id == &f.id);
            if !settings.show_beam_footprints && !is_sel {
                continue;
            }
            let eff_pos = state
                .dragging_group
                .as_ref()
                .and_then(|g| g.position_of(&f.id))
                .unwrap_or([f.position.x, f.position.y, f.position.z]);
            let eff_focus = spread_live_preview
                .iter()
                .chain(state.focus_preview.iter())
                .find(|(id, _)| *id == f.id)
                .map(|(_, t)| *t)
                .unwrap_or([f.focus_point.x, f.focus_point.y, f.focus_point.z]);
            let plane_z = if eff_pos[2] > 0.25 { 0.0 } else { eff_focus[2] };
            let eff_angle = if f.static_iris < 99.9 {
                (f.beam_angle * (f.static_iris.clamp(5.0, 100.0) / 100.0)).max(2.0)
            } else {
                f.beam_angle
            };
            let eff_shutters = if f.shape() == FixtureShape::Profile || f.has_accessory("barndoor")
            {
                f.shutters
            } else {
                viz_core::Shutters::default()
            };
            let footprint_xy = viz_core::project_beam_footprint_xy(
                eff_pos,
                eff_focus,
                eff_angle,
                f.beam_ratio,
                f.beam_rotation,
                f.shape(),
                &eff_shutters,
                plane_z,
                max_range,
            );
            if footprint_xy.len() < 3 {
                continue;
            }
            let base_rgb = if !f.gel_color.is_empty() {
                let rgb = parse_hex_color(&f.gel_color);
                [
                    (rgb[0] * 255.0) as u8,
                    (rgb[1] * 255.0) as u8,
                    (rgb[2] * 255.0) as u8,
                ]
            } else if settings.paper_theme {
                [225, 165, 45]
            } else {
                [255, 210, 105]
            };
            let fill_alpha = if is_sel { 0.20 } else { 0.11 } * fix_st.alpha;
            let stroke_alpha = if is_sel { 0.72 } else { 0.42 } * fix_st.alpha;
            let fill_col = egui::Color32::from_rgba_unmultiplied(
                base_rgb[0],
                base_rgb[1],
                base_rgb[2],
                (fill_alpha * 255.0) as u8,
            );
            let stroke_col = egui::Color32::from_rgba_unmultiplied(
                base_rgb[0],
                base_rgb[1],
                base_rgb[2],
                (stroke_alpha * 255.0) as u8,
            );
            let beam_stroke = egui::Stroke::new(if is_sel { 1.4 } else { 0.9 }, stroke_col);
            let fix_screen = camera.world_to_screen(proj.project(eff_pos), rect);

            match proj {
                PlanProjection::Top => {
                    let screen_pts: Vec<egui::Pos2> = footprint_xy
                        .iter()
                        .map(|&[wx, wy]| camera.world_to_screen([wx, wy], rect))
                        .collect();
                    painter.add(egui::Shape::convex_polygon(
                        screen_pts.clone(),
                        fill_col,
                        beam_stroke,
                    ));
                    // Parabolic beamlight (e.g. BT 250W) focus-dependent central dark spot
                    let [hole_r, hole_d] = f.parabolic_center_hole(f.beam_angle);
                    if hole_r > 0.08 && hole_d > 0.05 {
                        let inv_n = 1.0 / (screen_pts.len() as f32);
                        let center = screen_pts.iter().fold(egui::Vec2::ZERO, |acc, p| {
                            acc + egui::vec2(p.x, p.y)
                        }) * inv_n;
                        let hole_pts: Vec<egui::Pos2> = screen_pts
                            .iter()
                            .map(|p| {
                                egui::pos2(
                                    center.x + (p.x - center.x) * hole_r,
                                    center.y + (p.y - center.y) * hole_r,
                                )
                            })
                            .collect();
                        let hole_fill_a = (hole_d * (if is_sel { 0.34 } else { 0.22 }) * fix_st.alpha * 255.0) as u8;
                        let hole_fill = if settings.paper_theme {
                            egui::Color32::from_rgba_unmultiplied(40, 42, 48, hole_fill_a)
                        } else {
                            egui::Color32::from_rgba_unmultiplied(12, 14, 20, hole_fill_a)
                        };
                        painter.add(egui::Shape::convex_polygon(
                            hole_pts.clone(),
                            hole_fill,
                            egui::Stroke::NONE,
                        ));
                        let hole_stroke = egui::Stroke::new(
                            if is_sel { 1.1 } else { 0.8 },
                            egui::Color32::from_rgba_unmultiplied(
                                base_rgb[0],
                                base_rgb[1],
                                base_rgb[2],
                                (stroke_alpha * 0.75 * 255.0) as u8,
                            ),
                        );
                        for i in 0..hole_pts.len() {
                            draw_dashed_line(
                                &painter,
                                hole_pts[i],
                                hole_pts[(i + 1) % hole_pts.len()],
                                hole_stroke,
                                4.0,
                                3.0,
                            );
                        }
                    }
                    // Subtle outer cone tangent edges from fixture to footprint silhouette
                    let focus_screen = camera.world_to_screen(proj.project(eff_focus), rect);
                    let axis = focus_screen - fix_screen;
                    if axis.length_sq() > 25.0 {
                        let base_ang = axis.y.atan2(axis.x);
                        let mut min_da = f32::INFINITY;
                        let mut max_da = f32::NEG_INFINITY;
                        let mut left_pt = screen_pts[0];
                        let mut right_pt = screen_pts[0];
                        for &p in &screen_pts {
                            let v = p - fix_screen;
                            if v.length_sq() < 1.0 {
                                continue;
                            }
                            let mut da = v.y.atan2(v.x) - base_ang;
                            while da > std::f32::consts::PI {
                                da -= std::f32::consts::TAU;
                            }
                            while da < -std::f32::consts::PI {
                                da += std::f32::consts::TAU;
                            }
                            if da < min_da {
                                min_da = da;
                                left_pt = p;
                            }
                            if da > max_da {
                                max_da = da;
                                right_pt = p;
                            }
                        }
                        let cone_stroke = egui::Stroke::new(
                            if is_sel { 1.0 } else { 0.7 },
                            stroke_col.gamma_multiply(0.55),
                        );
                        painter.line_segment([fix_screen, left_pt], cone_stroke);
                        painter.line_segment([fix_screen, right_pt], cone_stroke);
                    }
                }
                PlanProjection::Front | PlanProjection::Side => {
                    let mut min_pt = egui::pos2(f32::INFINITY, 0.0);
                    let mut max_pt = egui::pos2(f32::NEG_INFINITY, 0.0);
                    for &[wx, wy] in &footprint_xy {
                        let p = camera.world_to_screen(proj.project([wx, wy, plane_z]), rect);
                        if p.x < min_pt.x {
                            min_pt = p;
                        }
                        if p.x > max_pt.x {
                            max_pt = p;
                        }
                    }
                    if min_pt.x.is_finite() && max_pt.x.is_finite() {
                        painter.add(egui::Shape::convex_polygon(
                            vec![fix_screen, min_pt, max_pt],
                            fill_col,
                            beam_stroke,
                        ));
                    }
                }
            }
        }
    }

    for idx in fixture_draw_order {
        let f = &patch.fixtures[idx];
        let fix_st = get_layer_state(f.effective_layer());
        if !fix_st.visible {
            continue;
        }
        let eff_pos = state
            .dragging_group
            .as_ref()
            .and_then(|g| g.position_of(&f.id))
            .unwrap_or([f.position.x, f.position.y, f.position.z]);
        let eff_focus = spread_live_preview
            .iter()
            .chain(state.focus_preview.iter())
            .find(|(id, _)| *id == f.id)
            .map(|(_, t)| *t)
            .unwrap_or([f.focus_point.x, f.focus_point.y, f.focus_point.z]);
        let pos = camera.world_to_screen(proj.project(eff_pos), rect);
        if !rect.expand(40.0).contains(pos) {
            continue;
        }
        let is_sel = selected_fixtures.iter().any(|id| id == &f.id);
        if fix_st.interactive {
            if let Some(hp) = hover_pos {
                if pos.distance(hp) < (sym_size + 6.0) {
                    hovered_fixture = Some(f);
                }
            }
        }

        // Focus vector line
        if (settings.show_focus_lines && ann_st.visible) || is_sel {
            let f_pos = camera.world_to_screen(proj.project(eff_focus), rect);
            if pos.distance(f_pos) > 4.0 {
                let f_stroke = egui::Stroke::new(
                    if is_sel { 1.6 } else { 0.9 },
                    pal.focus_line.gamma_multiply(fix_st.alpha * ann_st.alpha),
                );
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
        if fix_st.alpha < 0.99 {
            fill = fill.gamma_multiply(fix_st.alpha);
        }

        let mut stroke = if is_sel {
            egui::Stroke::new(2.2, pal.selected_stroke)
        } else if f.channel.is_none() {
            egui::Stroke::new(1.3, egui::Color32::from_rgb(50, 145, 165))
        } else {
            egui::Stroke::new(1.2, pal.symbol_stroke)
        };
        if !is_sel && fix_st.alpha < 0.99 {
            stroke.color = stroke.color.gamma_multiply(fix_st.alpha);
        }
        let angle = fixture_plan_angle(f, proj);
        let clearance;
        let gdtf_fp = if settings.use_gdtf_symbols {
            f.gdtf.as_deref().and_then(|g| {
                let cache_key = (g.to_string(), proj_cache_idx(proj));
                if !state.footprint_cache.contains_key(&cache_key) {
                    let model = fixture_models
                        .get(&(g.to_string(), model_quality))
                        .or_else(|| {
                            fixture_models.get(&(g.to_string(), FixtureModelQuality::Standard))
                        });
                    if let Some(m) = model {
                        state
                            .footprint_cache
                            .insert(cache_key.clone(), compute_model_footprint(m, proj));
                    }
                }
                state.footprint_cache.get(&cache_key).and_then(|opt| opt.as_ref())
            })
        } else {
            None
        };

        if let Some(fp) = gdtf_fp {
            let is_dragged = state
                .dragging_group
                .as_ref()
                .is_some_and(|g| g.position_of(&f.id).is_some());
            let svg_mode = if camera.pixels_per_meter < GDTF_SVG_LOD_MIN_PPM {
                GdtfSvgStrokeMode::LodOutlineOnly
            } else if is_sel || is_dragged {
                GdtfSvgStrokeMode::CpuStrokes
            } else {
                GdtfSvgStrokeMode::GpuBatched
            };
            draw_gdtf_footprint_2d_with_mode(
                &painter,
                fp,
                pos,
                angle,
                camera.pixels_per_meter,
                fill,
                stroke,
                svg_mode,
            );
            clearance = (fp.max_extent_m() * camera.pixels_per_meter).max(sym_size);
            // Clear FRONT mounting arrow on GDTF moving heads in Top view
            if f.fixture_type == viz_core::FixtureType::MovingHead && proj == PlanProjection::Top {
                let arrow_r = clearance;
                let tip = rot_pt(pos, [0.0, 1.22], angle, arrow_r);
                let l = rot_pt(pos, [-0.20, 0.92], angle, arrow_r);
                let r = rot_pt(pos, [0.20, 0.92], angle, arrow_r);
                painter.add(egui::Shape::convex_polygon(vec![l, tip, r], stroke.color, stroke));
            }
        } else {
            let pscale = f.physical_scale();
            clearance = sym_size * pscale.0.max(1.0);
            draw_fixture_symbol(
                &painter,
                f.shape(),
                pos,
                angle,
                sym_size,
                pscale,
                f.beam_ratio,
                f.beam_rotation,
                fill,
                stroke,
            );
        }

        if proj == PlanProjection::Top && camera.pixels_per_meter >= 14.0 {
            let acc_stroke = egui::Stroke::new(stroke.width.max(1.1), stroke.color);
            if f.has_accessory("barndoor") {
                let l0 = rot_pt(pos, [-0.42, 0.86], angle, clearance);
                let l1 = rot_pt(pos, [-0.74, 1.24], angle, clearance);
                let r0 = rot_pt(pos, [0.42, 0.86], angle, clearance);
                let r1 = rot_pt(pos, [0.74, 1.24], angle, clearance);
                painter.line_segment([l0, l1], acc_stroke);
                painter.line_segment([r0, r1], acc_stroke);
            }
            if f.has_accessory("top_hat") || f.has_accessory("half_hat") {
                let p0 = rot_pt(pos, [-0.42, 0.88], angle, clearance);
                let p1 = rot_pt(pos, [-0.42, 1.18], angle, clearance);
                let p2 = rot_pt(pos, [0.42, 1.18], angle, clearance);
                let p3 = rot_pt(pos, [0.42, 0.88], angle, clearance);
                painter.line_segment([p0, p1], acc_stroke);
                painter.line_segment([p1, p2], acc_stroke);
                painter.line_segment([p2, p3], acc_stroke);
            }
            if camera.pixels_per_meter >= 20.0 {
                let has_iris = f.has_accessory("iris") || f.static_iris < 99.9;
                let has_gobo = f.has_accessory("gobo_holder") || !f.static_gobo.is_empty();
                let mut badge = String::new();
                if has_iris {
                    badge.push('I');
                }
                if has_gobo {
                    badge.push('G');
                }
                if !badge.is_empty() {
                    let bp = rot_pt(pos, [0.58, -0.58], angle, clearance);
                    painter.text(
                        bp,
                        egui::Align2::CENTER_CENTER,
                        badge,
                        egui::FontId::monospace(8.0),
                        stroke.color,
                    );
                }
            }
        }

        // Subtle "FL" badge for floor-mounted moving heads (roll ≈ 180°)
        if f.fixture_type == viz_core::FixtureType::MovingHead
            && f.orientation.roll.abs() > 90.0
            && camera.pixels_per_meter >= 18.0
        {
            painter.text(
                pos + egui::vec2(-(clearance + 4.0), 0.0),
                egui::Align2::RIGHT_CENTER,
                "FL",
                egui::FontId::monospace(8.5),
                pal.focus_line,
            );
        }

        if is_sel {
            painter.circle_stroke(pos, clearance + 4.5, stroke);
        }

        // Label Legend (2-tier LOD using pre-shaped cached Arc<egui::Galley>)
        // Oriented to fixture: channel badge (+ address) at REAR, gel(s) at FRONT, Z/angles on sides.
        if should_draw_primary_labels(camera.pixels_per_meter) {
            if let Some(labels) = state.cached_fixture_labels.get(idx) {
                let (fwd, back, side) = fixture_label_axes(angle);
                let mut rear_cursor = clearance;
                if let (Some(ch), Some(ch_galley)) = (f.channel, &labels.channel) {
                    let badge_r = if ch >= 100 { 10.0 } else { 8.5 };
                    let ch_pos = pos + back * (rear_cursor + badge_r + 2.0);
                    rear_cursor += badge_r * 2.0 + 3.5;
                    painter.circle_filled(ch_pos, badge_r, pal.badge_bg);
                    painter.circle_stroke(
                        ch_pos,
                        badge_r,
                        egui::Stroke::new(
                            1.0,
                            if is_sel {
                                pal.selected_stroke
                            } else {
                                pal.symbol_stroke
                            },
                        ),
                    );
                    paint_cached_galley(
                        &painter,
                        ch_pos,
                        egui::Align2::CENTER_CENTER,
                        ch_galley,
                        pal.text_primary,
                    );
                }

                if should_draw_detail_labels(camera.pixels_per_meter, is_sel) {
                    if let Some(gel_galley) = &labels.gel {
                        let gel_pos =
                            oriented_label_center(pos, fwd, clearance, 3.0, gel_galley.size());
                        paint_cached_galley(
                            &painter,
                            gel_pos,
                            egui::Align2::CENTER_CENTER,
                            gel_galley,
                            pal.text_primary,
                        );
                    }
                    if let Some(addr_galley) = &labels.address {
                        let addr_pos =
                            oriented_label_center(pos, back, rear_cursor, 2.5, addr_galley.size());
                        paint_cached_galley(
                            &painter,
                            addr_pos,
                            egui::Align2::CENTER_CENTER,
                            addr_galley,
                            pal.text_muted,
                        );
                    }
                    if let Some(z_galley) = &labels.z_height {
                        let z_pos =
                            oriented_label_center(pos, side, clearance, 3.0, z_galley.size());
                        paint_cached_galley(
                            &painter,
                            z_pos,
                            egui::Align2::CENTER_CENTER,
                            z_galley,
                            pal.text_muted,
                        );
                    }
                    if let Some(ang_galley) = &labels.angles {
                        let ang_pos =
                            oriented_label_center(pos, -side, clearance, 3.0, ang_galley.size());
                        paint_cached_galley(
                            &painter,
                            ang_pos,
                            egui::Align2::CENTER_CENTER,
                            ang_galley,
                            pal.focus_line,
                        );
                    }
                }
            }
        }
    }

    // 3b. GPU-batched static GDTF 2D SVG fixture symbol strokes (0 CPU line tessellation)
    if settings.use_gdtf_symbols && camera.pixels_per_meter >= GDTF_SVG_LOD_MIN_PPM {
        let mut fh = DefaultHasher::new();
        patch.version.hash(&mut fh);
        proj_cache_idx(proj).hash(&mut fh);
        settings.paper_theme.hash(&mut fh);
        settings.active_layer.hash(&mut fh);
        (settings.layer_options as u8).hash(&mut fh);
        state.footprint_cache.len().hash(&mut fh);
        selected_fixtures.hash(&mut fh);
        if let Some(dg) = &state.dragging_group {
            dg.initial_positions.len().hash(&mut fh);
            for (id, _) in &dg.initial_positions {
                id.hash(&mut fh);
            }
        }
        let f_key = fh.finish();
        if state.fixture_strokes_key[p_idx] != Some(f_key)
            || state.fixture_strokes_verts[p_idx].is_none()
        {
            let fverts = build_fixture_svg_strokes_gpu(
                patch,
                proj,
                settings,
                pal.symbol_stroke,
                &state.footprint_cache,
                selected_fixtures,
                state.dragging_group.as_ref(),
            );
            state.fixture_strokes_key[p_idx] = Some(f_key);
            state.fixture_strokes_verts[p_idx] = Some(Arc::new(fverts));
        }
        if let Some(fverts) = &state.fixture_strokes_verts[p_idx] {
            if !fverts.is_empty() {
                painter.add(viz_render::plan_lines_paint_callback(
                    rect,
                    viz_render::PlanLinesScene {
                        slot: viz_render::SLOT_FIXTURE_STROKES + proj_slot_offset,
                        cache_key: f_key,
                        vertices: Arc::clone(fverts),
                        origin: [0.0, 0.0],
                        scale: [1.0, 1.0],
                        rotation_deg: 0.0,
                        flip_x: false,
                        cam_center: camera.center,
                        pixels_per_meter: camera.pixels_per_meter,
                        rect_size: [rect.width(), rect.height()],
                        alpha: 1.0,
                    },
                ));
            }
        }
    }

    // 3b. Persistent 2D Dimensions, Stage Axes, Reference Markers, Callouts & Notes
    // Drawn AFTER fixtures, pipes, draperies, and scenery so annotations & floating text stay readable.
    if !patch.annotations.is_empty() {
        for ann in &patch.annotations {
            if !ann.matches_projection(proj_str) {
                continue;
            }
            let a_st = get_layer_state(ann.effective_layer());
            if !a_st.visible {
                continue;
            }
            let mut eff = ann.clone();
            if let Some(da) = state
                .dragging_annotation
                .as_ref()
                .filter(|da| da.uid == ann.uid)
            {
                eff.points = da.cur_points.clone();
            }
            let is_sel = selected_annotation == Some(ann.uid.as_str());
            draw_annotation_2d(&painter, camera, rect, &eff, proj, is_sel, &pal, a_st.alpha);
        }
    }
    if settings.tool == PlanTool::Annotate {
        if let Some(hp) = response.hover_pos().filter(|p| rect.contains(*p)) {
            let (cur_pt, snapped_z, snap_tag) = snap_plan_object(camera, hp);
            let mut preview_pts = state.annotate_points.clone();
            preview_pts.push(cur_pt);
            let ghost = viz_core::PlanAnnotation {
                uid: String::new(),
                kind: state.annotate_kind,
                points: preview_pts,
                offset: state.annotate_offset,
                diameter: state.annotate_diameter,
                elevation_z: (state.annotate_kind == viz_core::AnnotationKind::DimElevation
                    && proj == PlanProjection::Top)
                    .then_some(snapped_z.unwrap_or(state.annotate_elevation_z)),
                text: state.annotate_text.clone(),
                projection: proj_str.to_string(),
                color: String::new(),
                layer: viz_core::LAYER_ANNOTATIONS.to_string(),
            };
            draw_annotation_2d(&painter, camera, rect, &ghost, proj, false, &pal, 0.85);
            if let Some(tag) = snap_tag {
                let sp = camera.world_to_screen(cur_pt, rect);
                let snap_col = egui::Color32::from_rgb(56, 189, 248);
                let r = 5.5;
                painter.add(egui::Shape::closed_line(
                    vec![
                        sp + egui::vec2(0.0, -r),
                        sp + egui::vec2(r, 0.0),
                        sp + egui::vec2(0.0, r),
                        sp + egui::vec2(-r, 0.0),
                    ],
                    egui::Stroke::new(1.6, snap_col),
                ));
                let badge = match snapped_z {
                    Some(z) => format!("{tag} · Z={z:.2}m"),
                    None => tag.to_string(),
                };
                draw_cursor_hud(&painter, sp + egui::vec2(10.0, 12.0), badge, snap_col, &pal);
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
            if f.fixture_type != viz_core::FixtureType::MovingHead {
                let angles = f.rigging_angles();
                ui.label(format!(
                    "Aim: {}",
                    angles.format_detail(settings.tilt_convention)
                ));
            }
            if !f.gel.is_empty() {
                ui.label(format!("Gel: {}", f.gel));
            }
        });
    }

    // 5. Floating Instrument Summary overlay (bottom-right)
    if settings.show_summary && !patch.fixtures.is_empty() {
        if state.summary_cache_version != Some(patch.version) {
            state.cached_instrument_summary = build_instrument_summary(&patch.fixtures);
            state.cached_gel_cut_list = viz_core::gels::build_gel_cut_list_by_fixture(
                patch.fixtures.iter().map(|f| (f.name.trim(), f.gel.as_str())),
            );
            state.summary_cache_version = Some(patch.version);
        }
        let rows = &state.cached_instrument_summary;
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
        let icon_stroke = egui::Stroke::new(1.0, pal.symbol_stroke);
        for row in rows.iter().take(12) {
            let icon_c = egui::pos2(summary_rect.left() + 14.0, y + 6.0);
            let legend_fp = if settings.use_gdtf_symbols {
                row.gdtf.as_deref().and_then(|g| {
                    let key = (g.to_string(), proj_cache_idx(proj));
                    state.footprint_cache.get(&key).and_then(|opt| opt.as_ref())
                })
            } else {
                None
            };
            if let Some(fp) = legend_fp {
                let mini_ppm = 5.5 / fp.max_extent_m();
                draw_gdtf_footprint_2d(
                    &painter,
                    fp,
                    icon_c,
                    0.0,
                    mini_ppm,
                    pal.symbol_fill,
                    icon_stroke,
                );
            } else {
                draw_fixture_symbol(
                    &painter,
                    row.shape,
                    icon_c,
                    0.0,
                    5.0,
                    (1.0, 1.0),
                    1.0,
                    0.0,
                    pal.symbol_fill,
                    icon_stroke,
                );
            }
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

        // 5b. Floating Gel Cut List overlay (scrollable egui::Area — never truncated)
        let gel_rows = &state.cached_gel_cut_list;
        if !gel_rows.is_empty() {
            let total_sheets: usize = gel_rows.iter().map(|r| r.count).sum();
            let avail_h = (summary_rect.top() - rect.top() - 16.0).max(0.0);
            if avail_h >= 28.0 {
                let desired_body_h = if state.gel_cut_list_collapsed {
                    0.0
                } else {
                    (gel_rows.len() as f32 * 18.0 + 4.0).min((avail_h - 32.0).max(24.0))
                };
                let card_h = if state.gel_cut_list_collapsed {
                    26.0
                } else {
                    (desired_body_h + 30.0).min(avail_h)
                };
                let top_left =
                    egui::pos2(summary_rect.left(), (summary_rect.top() - card_h - 6.0).max(rect.top() + 8.0));
                egui::Area::new(ui.make_persistent_id("plan_gel_cut_list_overlay"))
                    .order(egui::Order::Background)
                    .fixed_pos(top_left)
                    .show(ui.ctx(), |ui| {
                        egui::Frame::NONE
                            .fill(pal.badge_bg.gamma_multiply(0.94))
                            .stroke(egui::Stroke::new(1.0, pal.stage_border))
                            .corner_radius(4.0)
                            .inner_margin(egui::Margin::symmetric(8, 5))
                            .show(ui, |ui| {
                                ui.set_width((box_w - 16.0).max(140.0));
                                ui.horizontal(|ui| {
                                    let toggle_lbl = if state.gel_cut_list_collapsed {
                                        "▸"
                                    } else {
                                        "▾"
                                    };
                                    if ui
                                        .small_button(toggle_lbl)
                                        .on_hover_text("Collapse / expand Gel Cut List")
                                        .clicked()
                                    {
                                        state.gel_cut_list_collapsed =
                                            !state.gel_cut_list_collapsed;
                                    }
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Gel Cut List ({total_sheets})"
                                        ))
                                        .size(11.0)
                                        .strong()
                                        .color(pal.text_primary),
                                    );
                                    ui.with_layout(
                                        egui::Layout::right_to_left(egui::Align::Center),
                                        |ui| {
                                            if ui
                                                .small_button("↗")
                                                .on_hover_text(
                                                    "Open full Gel Cut List window (with fixture breakdown & CSV)",
                                                )
                                                .clicked()
                                            {
                                                state.gel_cut_list_open = true;
                                            }
                                        },
                                    );
                                });
                                if !state.gel_cut_list_collapsed {
                                    ui.add_space(2.0);
                                    let body_h = (card_h - 32.0).max(24.0);
                                    egui::ScrollArea::vertical()
                                        .id_salt("plan_gel_cut_list_scroll")
                                        .min_scrolled_height(body_h)
                                        .max_height(body_h)
                                        .auto_shrink([false, false])
                                        .show(ui, |ui| {
                                            for row in gel_rows {
                                                ui.horizontal(|ui| {
                                                    let (sw_rect, _) = ui.allocate_exact_size(
                                                        egui::vec2(10.0, 10.0),
                                                        egui::Sense::hover(),
                                                    );
                                                    let fill = row
                                                        .rgb
                                                        .map(|rgb| {
                                                            egui::Color32::from_rgb(
                                                                rgb[0], rgb[1], rgb[2],
                                                            )
                                                        })
                                                        .unwrap_or(pal.symbol_fill);
                                                    ui.painter().rect_filled(sw_rect, 2.0, fill);
                                                    ui.painter().rect_stroke(
                                                        sw_rect,
                                                        2.0,
                                                        egui::Stroke::new(0.8, pal.stage_border),
                                                        egui::StrokeKind::Middle,
                                                    );
                                                    let prefix = if row.is_diffusion {
                                                        "░ "
                                                    } else {
                                                        ""
                                                    };
                                                    let short_name: String = if row.name.is_empty()
                                                    {
                                                        String::new()
                                                    } else {
                                                        let clipped: String =
                                                            row.name.chars().take(16).collect();
                                                        format!(" {clipped}")
                                                    };
                                                    ui.label(
                                                        egui::RichText::new(format!(
                                                            "{prefix}{}{short_name}",
                                                            row.code
                                                        ))
                                                        .size(10.0)
                                                        .color(pal.text_primary),
                                                    );
                                                    ui.with_layout(
                                                        egui::Layout::right_to_left(
                                                            egui::Align::Center,
                                                        ),
                                                        |ui| {
                                                            ui.label(
                                                                egui::RichText::new(format!(
                                                                    "×{}",
                                                                    row.count
                                                                ))
                                                                .monospace()
                                                                .size(10.0)
                                                                .color(pal.text_muted),
                                                            );
                                                        },
                                                    );
                                                });
                                            }
                                        });
                                }
                            });
                    });
            }
        }
    }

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
            &painter,
            sp + egui::vec2(14.0, -14.0),
            format!("({:.2}, {:.2}, {:.2}) m{suffix}", p[0], p[1], p[2]),
            pal.guide,
            &pal,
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
            &painter,
            sp + egui::vec2(12.0, -14.0),
            format!("Pipe L={len:.2}m · {ang:.0}° · Z={:.2}m", p[2]),
            egui::Color32::from_rgb(50, 145, 165),
            &pal,
        );
    } else if let Some((_, t)) = state.focus_preview.last() {
        let sp = camera.world_to_screen(proj.project(*t), rect);
        let count_tag = if state.focus_preview.len() > 1 {
            format!(" {}×", state.focus_preview.len())
        } else {
            String::new()
        };
        draw_cursor_hud(
            &painter,
            sp + egui::vec2(10.0, -10.0),
            format!("Focus{count_tag} ({:.2}, {:.2}, {:.2}) m", t[0], t[1], t[2]),
            pal.focus_line,
            &pal,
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
                        let model = fixture_models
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
                    state.footprint_cache.get(&cache_key).and_then(|opt| opt.as_ref())
                })
        } else {
            None
        };
        let default_angle = preview_fix
            .as_ref()
            .map(|pf| fixture_plan_angle(pf, proj))
            .unwrap_or(std::f32::consts::PI);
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
                    &painter,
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
                    &painter,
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
                        &painter,
                        preview_fix,
                        preview_gdtf_fp,
                        anchor_sp,
                        aim_angle,
                        camera.pixels_per_meter,
                        sym_size,
                        proj,
                    );
                    draw_dashed_line(
                        &painter,
                        anchor_sp,
                        sp,
                        egui::Stroke::new(1.4, cyan),
                        6.0,
                        4.0,
                    );
                    painter.circle_filled(sp, 3.5, cyan);
                    draw_cursor_hud(
                        &painter,
                        sp + egui::vec2(10.0, -10.0),
                        format!(
                            "Aim {:.0}° · ({:.2}, {:.2}) m  [Esc]",
                            aim_angle.to_degrees(),
                            world_pos[0],
                            world_pos[1]
                        ),
                        cyan,
                        &pal,
                    );
                }
                (InsertMode::Line, Some(anchor)) => {
                    let count = state.insert_line_count.clamp(2, 32);
                    let positions = distribute_line_positions(anchor, world_pos, count);
                    let anchor_sp = camera.world_to_screen(proj.project(anchor), rect);
                    draw_dashed_line(
                        &painter,
                        anchor_sp,
                        sp,
                        egui::Stroke::new(1.4, cyan),
                        6.0,
                        4.0,
                    );
                    for p in &positions {
                        let p_sp = camera.world_to_screen(proj.project(*p), rect);
                        draw_ghost_fixture(
                            &painter,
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
                        &painter,
                        sp + egui::vec2(12.0, -12.0),
                        format!(
                            "{count}× · L={total_len:.2}m (Δ={spacing:.2}m){pipe_tag}  [Esc]"
                        ),
                        cyan,
                        &pal,
                    );
                }
                _ => {
                    draw_ghost_fixture(
                        &painter,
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
                        &painter,
                        sp + egui::vec2(12.0, -12.0),
                        format!(
                            "+ ({:.2}, {:.2}, {:.2}) m{pipe_tag}{mode_hint}",
                            world_pos[0], world_pos[1], world_pos[2]
                        ),
                        cyan,
                        &pal,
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
                        &painter,
                        p0 - perp * 2.0,
                        p1 - perp * 2.0,
                        bar_stroke,
                        8.0,
                        4.0,
                    );
                    draw_dashed_line(
                        &painter,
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
                let len = ((p1[0] - p0[0]).powi(2)
                    + (p1[1] - p0[1]).powi(2)
                    + (p1[2] - p0[2]).powi(2))
                .sqrt();
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe L={len:.2}m · {:.0}° · Z={:.2}m",
                        state.pipe_insert_angle_deg, p0[2]
                    ),
                    cyan,
                    &pal,
                );
            } else if let Some(anchor) = state.pipe_insert_anchor {
                let (p0, p1) = compute_pipe_span(
                    anchor,
                    world_pos,
                    shift_held && proj == PlanProjection::Top,
                );
                draw_ghost_pipe(p0, p1);
                let dx = p1[0] - p0[0];
                let dy = p1[1] - p0[1];
                let dz = p1[2] - p0[2];
                let len = (dx * dx + dy * dy + dz * dz).sqrt();
                let ang = dy.atan2(dx).to_degrees();
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe L={len:.2}m · {ang:.0}° · Z={:.2}m  [Shift: 45° · Esc]",
                        p0[2]
                    ),
                    cyan,
                    &pal,
                );
            } else {
                let cap = egui::Stroke::new(2.0, cyan);
                painter.line_segment(
                    [sp + egui::vec2(0.0, -7.0), sp + egui::vec2(0.0, 7.0)],
                    cap,
                );
                painter.line_segment(
                    [sp + egui::vec2(-7.0, 0.0), sp + egui::vec2(7.0, 0.0)],
                    cap,
                );
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ Pipe (click 1/2: start · X={:.2}, Y={:.2}, Z={:.2}m)",
                        world_pos[0], world_pos[1], world_pos[2]
                    ),
                    cyan,
                    &pal,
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
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "+ {} {:.1}×{:.1}m{}",
                        state.drapery_insert_kind.label(),
                        state.drapery_insert_length,
                        state.drapery_insert_height,
                        if mirror { " (pair)" } else { "" }
                    ),
                    plum,
                    &pal,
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
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "{} span L={len:.2}m (2nd click · R-click cancel)",
                        state.drapery_insert_kind.label()
                    ),
                    plum,
                    &pal,
                );
            } else {
                painter.circle_stroke(sp, 5.5, egui::Stroke::new(1.5, plum));
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -14.0),
                    format!(
                        "{} start ({:.2}, {:.2})",
                        state.drapery_insert_kind.label(),
                        snapped[0],
                        snapped[1]
                    ),
                    plum,
                    &pal,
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
                (state.deck_grid_nx.clamp(1, 8), state.deck_grid_ny.clamp(1, 8))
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
                        camera.world_to_screen(
                            [cx + lx * c - ly * s, cy + lx * s + ly * c],
                            rect,
                        )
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
                &painter,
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
                &pal,
            );
        }
    } else if settings.tool == PlanTool::InsertScenery && proj == PlanProjection::Top {
        if let Some(hp) = hover_pos {
            let pt = resolve_point(camera, hp);
            let kind = state.scenery_kind;
            let ghost_col = egui::Color32::from_rgb(245, 175, 65);
            let ghost_stroke = egui::Stroke::new(1.5, ghost_col.gamma_multiply(0.9));
            let ghost_fill = ghost_col.gamma_multiply(0.12);

            let (center, w, d, h, yaw_deg) = if state.scenery_mode == SceneryInsertMode::TwoPoint
                && kind.supports_two_point()
            {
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
            draw_cursor_hud(&painter, sp + egui::vec2(12.0, -14.0), lbl, ghost_col, &pal);
        }
    } else if settings.tool == PlanTool::InsertAV && proj == PlanProjection::Top {
        if let Some(hp) = hover_pos {
            let pt = resolve_point(camera, hp);
            let kind = state.av_kind;
            let ghost_col = egui::Color32::from_rgb(120, 215, 195);
            let ghost_stroke = egui::Stroke::new(1.5, ghost_col.gamma_multiply(0.9));
            let ghost_fill = ghost_col.gamma_multiply(0.14);

            let (center, w, d, h, yaw_deg) = if state.av_mode == SceneryInsertMode::TwoPoint
                && kind.supports_two_point()
            {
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
                    (pt, state.av_size[0], state.av_size[1], state.av_size[2], state.av_yaw_deg)
                }
            } else {
                (pt, state.av_size[0], state.av_size[1], state.av_size[2], state.av_yaw_deg)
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
                painter.add(egui::Shape::convex_polygon(corners, ghost_fill, ghost_stroke));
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
            draw_cursor_hud(&painter, sp + egui::vec2(12.0, -14.0), lbl, ghost_col, &pal);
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
                draw_dashed_line(&painter, anchor_sp, sp, f_stroke, 6.0, 4.0);
                painter.circle_filled(anchor_sp, 3.5, pal.focus_line);
                painter.circle_filled(sp, 3.5, pal.focus_line);
                let len = ((end[0] - anchor[0]).powi(2) + (end[1] - anchor[1]).powi(2)).sqrt();
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(12.0, -12.0),
                    format!(
                        "Spread {}× · L={len:.2}m (Z={:.1}m)  [Esc]",
                        selected_fixtures.len(),
                        state.focus_height_z
                    ),
                    pal.focus_line,
                    &pal,
                );
            } else {
                painter.circle_stroke(sp, 5.0, egui::Stroke::new(1.2, pal.focus_line));
                draw_cursor_hud(
                    &painter,
                    sp + egui::vec2(10.0, -10.0),
                    format!(
                        "Spread {}× (click 1/2: start)",
                        selected_fixtures.len()
                    ),
                    pal.focus_line,
                    &pal,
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
                &painter,
                sp + egui::vec2(12.0, -12.0),
                format!(
                    "Click new User Origin (0,0) · world ({:.2}, {:.2}) m  [Esc]",
                    cur_w[0], cur_w[1]
                ),
                accent,
                &pal,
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
                    draw_dashed_line(&painter, s1, hp, egui::Stroke::new(1.8, accent), 6.0, 4.0);
                    painter.circle_filled(s1, 4.0, accent);
                    let d = (cur_w[0] - p1[0]).hypot(cur_w[1] - p1[1]);
                    format!("Calibrate 2/2: {d:.2} m measured  [Esc]")
                }
                UnderlayCalibMode::AlignHorizontal { p1: None } => {
                    "Align Horiz 1/2: click 1st point on horizontal line  [Esc]".to_string()
                }
                UnderlayCalibMode::AlignHorizontal { p1: Some(p1) } => {
                    let s1 = camera.world_to_screen(p1, rect);
                    draw_dashed_line(&painter, s1, hp, egui::Stroke::new(1.8, accent), 6.0, 4.0);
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
                    draw_dashed_line(&painter, tl, tr, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, tr, br, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, br, bl, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, bl, tl, c_stroke, 6.0, 4.0);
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
                    draw_dashed_line(&painter, tl, tr, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, tr, br, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, br, bl, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, bl, tl, c_stroke, 6.0, 4.0);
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
                    draw_dashed_line(&painter, tl, tr, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, tr, br, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, br, bl, c_stroke, 6.0, 4.0);
                    draw_dashed_line(&painter, bl, tl, c_stroke, 6.0, 4.0);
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
                            &painter,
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
                            &painter,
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
                            .map(|u| u.origin)
                            .unwrap_or(start_origin);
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
            draw_cursor_hud(&painter, hp + egui::vec2(14.0, -14.0), hud_text, accent, &pal);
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
                crate::dwg_detect::ZSource::ExistingPipe
                | crate::dwg_detect::ZSource::DefaultZ => egui::Color32::from_rgb(80, 215, 235),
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
                    draw_dashed_line(&painter, s0, s1, egui::Stroke::new(2.0, p_col), 6.0, 4.0);
                }
                PlanProjection::Front => {
                    let s0 = camera.world_to_screen([dp.x_min, dp.z], rect);
                    let s1 = camera.world_to_screen([dp.x_max, dp.z], rect);
                    draw_dashed_line(&painter, s0, s1, egui::Stroke::new(2.0, p_col), 6.0, 4.0);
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
            draw_dashed_line(&painter, s0, s1, egui::Stroke::new(2.2, d_col), 5.0, 3.0);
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
                        &painter,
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
                .map(|h| camera.world_to_screen(h.world, rect))
                .unwrap_or(hp);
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
            crate::osnap::draw_osnap_marker(&painter, sp, hit.kind, settings.paper_theme);
        }
    }

    // 8. CAD Rulers (top + left with live cursor tracking)
    draw_plan_rulers(
        &ui.painter_at(outer_rect),
        &super::chrome::RulerView {
            outer_rect,
            canvas_rect: rect,
            camera,
            proj,
            user_origin: patch.stage.user_origin,
            hover_world: state.hover_world,
        },
        &pal,
    );

}

#[inline]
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
    get_layer_state: &impl Fn(&str) -> viz_core::EffectiveLayerState,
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
            painter.add(egui::Shape::convex_polygon(c_scr.clone(), prim_fill, stroke));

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
                        let center = camera.world_to_screen(
                            [obj.position[0], obj.position[1]],
                            rect,
                        );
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
                        let a = camera.world_to_screen(deck_world_xy(obj.position, yaw, -hx, ly), rect);
                        let b = camera.world_to_screen(deck_world_xy(obj.position, yaw, hx, ly), rect);
                        painter.line_segment([a, b], tread_stroke);
                    }
                    // Upward arrow from -hy to +hy
                    let p_lo = camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy * 0.65), rect);
                    let p_hi = camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, hy * 0.65), rect);
                    let p_al = camera.world_to_screen(deck_world_xy(obj.position, yaw, -hx * 0.22, hy * 0.38), rect);
                    let p_ar = camera.world_to_screen(deck_world_xy(obj.position, yaw, hx * 0.22, hy * 0.38), rect);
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
                        let center = camera.world_to_screen([obj.position[0], obj.position[1]], rect);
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
                    let p_lo = camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy * 0.65), rect);
                    let p_hi = camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, hy * 0.65), rect);
                    let p_al = camera.world_to_screen(deck_world_xy(obj.position, yaw, -hx * 0.22, hy * 0.38), rect);
                    let p_ar = camera.world_to_screen(deck_world_xy(obj.position, yaw, hx * 0.22, hy * 0.38), rect);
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
                        let center = camera.world_to_screen([obj.position[0], obj.position[1]], rect);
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
                    let p_f0 = camera.world_to_screen(deck_world_xy(obj.position, yaw, -hx * 0.15, -hy), rect);
                    let p_f1 = camera.world_to_screen(deck_world_xy(obj.position, yaw, hx * 0.15, -hy), rect);
                    let p_tip = camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy - 0.25), rect);
                    painter.line_segment([p_f0, p_tip], stroke);
                    painter.line_segment([p_f1, p_tip], stroke);
                    if camera.pixels_per_meter >= 14.0 {
                        let center = camera.world_to_screen([obj.position[0], obj.position[1]], rect);
                        let tag = if obj.primitive == "led_wall" { "LED" } else { "SCR" };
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
                    let p_mid = camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy), rect);
                    let p_tip = camera.world_to_screen(deck_world_xy(obj.position, yaw, 0.0, -hy - 0.45), rect);
                    painter.line_segment([p_mid, p_tip], stroke);
                    if obj.primitive == "line_array" && camera.pixels_per_meter >= 14.0 {
                        let boxes = if obj.step_count > 0 {
                            obj.step_count
                        } else {
                            ((h / 0.35).round() as u32).clamp(3, 12)
                        };
                        let center = camera.world_to_screen([obj.position[0], obj.position[1]], rect);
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
                        [egui::pos2(elev_rect.left(), deck_bot.y), egui::pos2(elev_rect.right(), deck_bot.y)],
                        stroke,
                    );
                } else if obj.primitive == "led_wall" {
                    let cols = (w / 0.5).round().clamp(1.0, 24.0) as usize;
                    let rows = (h / 0.5).round().clamp(1.0, 16.0) as usize;
                    let grid_s = egui::Stroke::new(0.6, base_col.gamma_multiply(0.45));
                    for c_i in 1..cols {
                        let x = elev_rect.left() + elev_rect.width() * (c_i as f32 / cols as f32);
                        painter.line_segment([egui::pos2(x, elev_rect.top()), egui::pos2(x, elev_rect.bottom())], grid_s);
                    }
                    for r_i in 1..rows {
                        let y = elev_rect.top() + elev_rect.height() * (r_i as f32 / rows as f32);
                        painter.line_segment([egui::pos2(elev_rect.left(), y), egui::pos2(elev_rect.right(), y)], grid_s);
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
                        painter.line_segment([egui::pos2(elev_rect.left(), y), egui::pos2(elev_rect.right(), y)], box_s);
                    }
                }
            }
        }
    }
}
