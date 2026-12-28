//! Fixture symbols, label legends, annotations, hover tooltip, and summary.

use super::super::*;
use super::PlanRenderCtx;

pub(super) fn draw_fixtures_and_annotations<'a>(
    ctx: &PlanRenderCtx<'a>,
    ui: &mut egui::Ui,
    response: egui::Response,
    state: &mut PlanInteractionState,
) -> Option<&'a Fixture> {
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
    // 3. Fixtures: focus lines, 2D symbols, and Vectorworks Label Legend
    let mut hovered_fixture: Option<&Fixture> = None;

    // Live Spread-focus preview while moving mouse between click 1 and click 2
    let spread_live_preview: Vec<(String, [f32; 3])> =
        if settings.tool == PlanTool::Focus && state.focus_mode == FocusMode::Spread {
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
                .map_or(
                    [f.focus_point.x, f.focus_point.y, f.focus_point.z],
                    |(_, t)| *t,
                );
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
                        let center = screen_pts
                            .iter()
                            .fold(egui::Vec2::ZERO, |acc, p| acc + egui::vec2(p.x, p.y))
                            * inv_n;
                        let hole_pts: Vec<egui::Pos2> = screen_pts
                            .iter()
                            .map(|p| {
                                egui::pos2(
                                    center.x + (p.x - center.x) * hole_r,
                                    center.y + (p.y - center.y) * hole_r,
                                )
                            })
                            .collect();
                        let hole_fill_a =
                            (hole_d * (if is_sel { 0.34 } else { 0.22 }) * fix_st.alpha * 255.0)
                                as u8;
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
                                painter,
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
            .map_or(
                [f.focus_point.x, f.focus_point.y, f.focus_point.z],
                |(_, t)| *t,
            );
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
                state
                    .footprint_cache
                    .get(&cache_key)
                    .and_then(|opt| opt.as_ref())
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
                painter,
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
                painter.add(egui::Shape::convex_polygon(
                    vec![l, tip, r],
                    stroke.color,
                    stroke,
                ));
            }
        } else {
            let pscale = f.physical_scale();
            clearance = sym_size * pscale.0.max(1.0);
            draw_fixture_symbol(
                painter,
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
                        painter,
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
                            painter,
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
                            painter,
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
                            painter,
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
                            painter,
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
                eff.points.clone_from(&da.cur_points);
            }
            let is_sel = selected_annotation == Some(ann.uid.as_str());
            draw_annotation_2d(painter, camera, rect, &eff, proj, is_sel, pal, a_st.alpha);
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
            draw_annotation_2d(painter, camera, rect, &ghost, proj, false, pal, 0.85);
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
                draw_cursor_hud(painter, sp + egui::vec2(10.0, 12.0), badge, snap_col, pal);
            }
        }
    }

    // 4. Hover tooltip with full fixture details
    if let Some(f) = hovered_fixture {
        response.on_hover_ui_at_pointer(|ui| {
            let ch_str = f.channel.map(|c| format!("#{c} ")).unwrap_or_default();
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
                patch
                    .fixtures
                    .iter()
                    .map(|f| (f.name.trim(), f.gel.as_str())),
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
                    painter,
                    fp,
                    icon_c,
                    0.0,
                    mini_ppm,
                    pal.symbol_fill,
                    icon_stroke,
                );
            } else {
                draw_fixture_symbol(
                    painter,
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
                let top_left = egui::pos2(
                    summary_rect.left(),
                    (summary_rect.top() - card_h - 6.0).max(rect.top() + 8.0),
                );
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
                                                        .map_or(pal.symbol_fill, |rgb| {
                                                            egui::Color32::from_rgb(
                                                                rgb[0], rgb[1], rgb[2],
                                                            )
                                                        });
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
    hovered_fixture
}
