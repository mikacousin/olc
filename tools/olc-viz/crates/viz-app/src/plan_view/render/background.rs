//! Stage background, metric grid, underlays, and export page boundary.

use super::super::*;
use super::PlanRenderCtx;

pub(super) fn draw_stage_and_underlays(ctx: &PlanRenderCtx<'_>, state: &mut PlanInteractionState) {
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
                    [
                        orig_sp + egui::vec2(-10.0, 0.0),
                        orig_sp + egui::vec2(10.0, 0.0),
                    ],
                    st,
                );
                painter.line_segment(
                    [
                        orig_sp + egui::vec2(0.0, -10.0),
                        orig_sp + egui::vec2(0.0, 10.0),
                    ],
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
                            slot: viz_render::SLOT_DXF_UNDERLAY_BASE
                                + idx as u32
                                + proj_slot_offset,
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
}

pub(super) fn draw_page_boundary(ctx: &PlanRenderCtx<'_>) {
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
        draw_dashed_line(
            painter,
            sheet_rect.left_top(),
            sheet_rect.right_top(),
            f_stroke,
            8.0,
            5.0,
        );
        draw_dashed_line(
            painter,
            sheet_rect.right_top(),
            sheet_rect.right_bottom(),
            f_stroke,
            8.0,
            5.0,
        );
        draw_dashed_line(
            painter,
            sheet_rect.right_bottom(),
            sheet_rect.left_bottom(),
            f_stroke,
            8.0,
            5.0,
        );
        draw_dashed_line(
            painter,
            sheet_rect.left_bottom(),
            sheet_rect.left_top(),
            f_stroke,
            8.0,
            5.0,
        );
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
}
