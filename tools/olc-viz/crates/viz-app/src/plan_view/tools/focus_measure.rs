//! Focus, Ruler, and Annotate tool handlers.

use super::ToolDispatchCtx;
use super::super::*;

pub(super) fn handle_focus_measure_tools(ctx: ToolDispatchCtx<'_>) -> Option<PlanAction> {
    let mut action: Option<PlanAction> = None;
    let ToolDispatchCtx {
        ui,
        response,
        rect,
        camera,
        settings,
        state,
        patch,
        scene_assets: _,
        insert_entry,
        preview_fix: _,
        selected_fixtures,
        proj,
        proj_str,
        alt_held,
        shift_held,
        multi_mod,
        rigging_st,
        ann_st,
        scenery_st,
        interactive_fixtures,
        snappable_fixtures,
        interactive_pipes,
        snappable_pipes,
        interactive_draperies,
        interactive_focus_points,
        interactive_annotations,
        interactive_scene_objects,
        detected_pipes,
        get_layer_state,
        resolve_point,
        snap_plan_object,
    } = ctx;
    let _ = (
        ui, response, rect, settings, patch, insert_entry, proj, proj_str, alt_held,
        shift_held, multi_mod, rigging_st, ann_st, scenery_st, interactive_fixtures,
        snappable_fixtures, interactive_pipes, snappable_pipes, interactive_draperies,
        interactive_focus_points, interactive_annotations, interactive_scene_objects,
        detected_pipes, get_layer_state, resolve_point, snap_plan_object,
    );
    match settings.tool {
        PlanTool::Focus => {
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
            let focus_world_at = |pt: [f32; 2]| -> [f32; 3] {
                let base = selected_items
                    .last()
                    .and_then(|(id, _)| patch.fixtures.iter().find(|f| &f.id == id))
                    .map(|f| [f.focus_point.x, f.focus_point.y, state.focus_height_z])
                    .unwrap_or([0.0, 0.0, state.focus_height_z]);
                proj.unproject(pt, base)
            };
            if response.clicked_by(egui::PointerButton::Secondary) {
                state.focus_spread_anchor = None;
                state.focus_preview.clear();
                state.focus_create_mode = false;
            } else if state.focus_create_mode {
                if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let raw = camera.screen_to_world(pos, rect);
                        let pt = snap_world_point(raw, settings.snap, alt_held);
                        let mut target = proj.unproject(pt, [0.0, 0.0, state.focus_height_z]);
                        target[2] = target[2].max(0.0);
                        action = Some(PlanAction::InsertFocusPoint { pos: target });
                    }
                }
            } else if response.double_clicked_by(egui::PointerButton::Primary)
                && proj == PlanProjection::Top
            {
                if let Some(pos) = response.interact_pointer_pos() {
                    let raw = camera.screen_to_world(pos, rect);
                    if let Some((pidx, _, _)) =
                        snap_to_detected_pipe(raw, detected_pipes, 0.30)
                    {
                        let pipe = &detected_pipes[pidx];
                        if !multi_mod {
                            selected_fixtures.clear();
                        }
                        for f in interactive_fixtures {
                            if (f.position.y - pipe.y).abs() <= 0.35
                                && (f.position.z - pipe.z).abs() <= 0.6
                                && !selected_fixtures.contains(&f.id)
                            {
                                selected_fixtures.push(f.id.clone());
                            }
                        }
                        state.focus_spread_anchor = None;
                        state.focus_preview.clear();
                    }
                }
            } else if !selected_items.is_empty() {
                if state.focus_mode == FocusMode::Spread {
                    if response.clicked_by(egui::PointerButton::Primary) {
                        if let Some(pos) = response.interact_pointer_pos() {
                            if state.focus_spread_anchor.is_none() {
                                if multi_mod {
                                    if let Some((picked, _)) = pick_fixture_at(
                                        pos,
                                        camera,
                                        rect,
                                        interactive_fixtures,
                                        proj,
                                        18.0,
                                    ) {
                                        if let Some(i) = selected_fixtures
                                            .iter()
                                            .position(|s| s == &picked)
                                        {
                                            selected_fixtures.remove(i);
                                        } else {
                                            selected_fixtures.push(picked);
                                        }
                                        state.focus_preview.clear();
                                    }
                                } else {
                                    let raw = camera.screen_to_world(pos, rect);
                                    let pt = snap_world_point(raw, settings.snap, alt_held);
                                    state.focus_spread_anchor = Some(focus_world_at(pt));
                                }
                            } else if let Some(anchor) = state.focus_spread_anchor.take() {
                                let raw = camera.screen_to_world(pos, rect);
                                let pt = snap_world_point(raw, settings.snap, alt_held);
                                let end = focus_world_at(pt);
                                let updates = compute_multi_focus_targets(
                                    &selected_items,
                                    FocusMode::Spread,
                                    anchor,
                                    Some(end),
                                );
                                state.focus_preview.clear();
                                action = Some(PlanAction::SetFocus {
                                    updates,
                                    commit: true,
                                });
                            }
                        }
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        let raw = camera.screen_to_world(pos, rect);
                        let pt = snap_world_point(raw, settings.snap, alt_held);
                        let target = focus_world_at(pt);
                        let updates = compute_multi_focus_targets(
                            &selected_items,
                            state.focus_mode,
                            target,
                            None,
                        );
                        state.focus_preview = updates.clone();
                        action = Some(PlanAction::SetFocus {
                            updates,
                            commit: false,
                        });
                    }
                } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                    if !state.focus_preview.is_empty() {
                        let updates = std::mem::take(&mut state.focus_preview);
                        action = Some(PlanAction::SetFocus {
                            updates,
                            commit: true,
                        });
                    }
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if multi_mod {
                            if let Some((picked, _)) = pick_fixture_at(
                                pos,
                                camera,
                                rect,
                                interactive_fixtures,
                                proj,
                                18.0,
                            ) {
                                if let Some(i) =
                                    selected_fixtures.iter().position(|s| s == &picked)
                                {
                                    selected_fixtures.remove(i);
                                } else {
                                    selected_fixtures.push(picked);
                                }
                                state.focus_preview.clear();
                            }
                        } else if let Some(fp_idx) = pick_focus_point_at(
                            pos,
                            camera,
                            rect,
                            interactive_focus_points,
                            proj,
                            18.0,
                        ) {
                            let fp = &interactive_focus_points[fp_idx];
                            state.focus_preview.clear();
                            action = Some(PlanAction::LinkFixturesToFocusPoint {
                                fixture_ids: selected_items
                                    .iter()
                                    .map(|(id, _)| id.clone())
                                    .collect(),
                                focus_point_uid: fp.uid.clone(),
                                focus_pos: fp.pos(),
                            });
                        } else {
                            let raw = camera.screen_to_world(pos, rect);
                            let pt = snap_world_point(raw, settings.snap, alt_held);
                            let target = focus_world_at(pt);
                            let updates = compute_multi_focus_targets(
                                &selected_items,
                                state.focus_mode,
                                target,
                                None,
                            );
                            state.focus_preview.clear();
                            action = Some(PlanAction::SetFocus {
                                updates,
                                commit: true,
                            });
                        }
                    }
                }
            } else {
                // Nothing selected yet in Focus tool: allow marquee drag or click to select
                if response.drag_started_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        state.marquee = Some((pos, pos));
                    }
                } else if response.dragged_by(egui::PointerButton::Primary) {
                    if let Some((start, _)) = state.marquee {
                        if let Some(pos) = response.interact_pointer_pos() {
                            state.marquee = Some((start, pos));
                        }
                    }
                } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                    if let Some((a, b)) = state.marquee.take() {
                        let mrect = egui::Rect::from_two_pos(a, b);
                        let picked = pick_fixtures_in_rect(
                            mrect,
                            camera,
                            rect,
                            interactive_fixtures,
                            proj,
                        );
                        for id in picked {
                            if !selected_fixtures.contains(&id) {
                                selected_fixtures.push(id);
                            }
                        }
                    }
                } else if response.clicked_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some((fid, _)) = pick_fixture_at(
                            pos,
                            camera,
                            rect,
                            interactive_fixtures,
                            proj,
                            22.0,
                        ) {
                            selected_fixtures.clear();
                            selected_fixtures.push(fid);
                        }
                    }
                }
            }
        }
        PlanTool::Ruler => {
            let sample_pt = |pos: egui::Pos2| -> [f32; 2] {
                if !alt_held {
                    if let Some((_, fp)) =
                        pick_fixture_at(pos, camera, rect, snappable_fixtures, proj, 16.0)
                    {
                        return proj.project(fp);
                    }
                }
                resolve_point(camera, pos)
            };
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let p = sample_pt(pos);
                    state.ruler = Some((p, p));
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let (Some((start, _)), Some(pos)) =
                    (state.ruler, response.interact_pointer_pos())
                {
                    state.ruler = Some((start, sample_pt(pos)));
                }
            } else if response.clicked_by(egui::PointerButton::Primary) {
                state.ruler = None;
            }
        }
        PlanTool::Annotate => {
            let kind = state.annotate_kind;
            let finish_multi = response.clicked_by(egui::PointerButton::Secondary)
                || ui.input(|i| i.key_pressed(egui::Key::Enter) || i.key_pressed(egui::Key::Escape));
            if finish_multi {
                if kind.is_multi_point() && state.annotate_points.len() >= 2 {
                    let pts = std::mem::take(&mut state.annotate_points);
                    action = Some(PlanAction::InsertAnnotation {
                        kind,
                        points: pts,
                        offset: state.annotate_offset,
                        diameter: state.annotate_diameter,
                        elevation_z: None,
                        text: state.annotate_text.clone(),
                        projection: proj_str.to_string(),
                    });
                } else {
                    state.annotate_points.clear();
                }
            } else if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let (pt, snapped_z, _) = snap_plan_object(camera, pos);
                    if kind.is_multi_point() {
                        state.annotate_points.push(pt);
                    } else {
                        state.annotate_points.push(pt);
                        if state.annotate_points.len() >= kind.required_clicks() {
                            let pts = std::mem::take(&mut state.annotate_points);
                            let elev_z = (kind == viz_core::AnnotationKind::DimElevation
                                && proj == PlanProjection::Top)
                                .then_some(snapped_z.unwrap_or(state.annotate_elevation_z));
                            action = Some(PlanAction::InsertAnnotation {
                                kind,
                                points: pts,
                                offset: state.annotate_offset,
                                diameter: state.annotate_diameter,
                                elevation_z: elev_z,
                                text: state.annotate_text.clone(),
                                projection: proj_str.to_string(),
                            });
                        }
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.pan_px(response.drag_delta());
            }
        }
        _ => {}
    }
    action
}
