//! SelectMove tool interaction (fixture/pipe/drapery/deck drag, marquee).

use super::ToolDispatchCtx;
use super::super::*;

pub(super) fn handle_select_move(ctx: ToolDispatchCtx<'_>) -> Option<PlanAction> {
    let mut action: Option<PlanAction> = None;
    let ToolDispatchCtx {
        ui: _,
        response,
        rect,
        camera,
        settings,
        state,
        patch,
        scene_assets,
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
        response, rect, settings, patch, scene_assets, insert_entry, proj, proj_str, alt_held,
        shift_held, multi_mod, rigging_st, ann_st, scenery_st, interactive_fixtures,
        snappable_fixtures, interactive_pipes, snappable_pipes, interactive_draperies,
        interactive_focus_points, interactive_annotations, interactive_scene_objects,
        detected_pipes, get_layer_state, resolve_point, snap_plan_object,
    );
        if response.drag_started_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                if let Some((fid, orig_pos)) = pick_fixture_at_preferring(
                    pos,
                    camera,
                    rect,
                    interactive_fixtures,
                    proj,
                    22.0,
                    selected_fixtures,
                ) {
                    if !selected_fixtures.contains(&fid) {
                        if !multi_mod {
                            selected_fixtures.clear();
                        }
                        selected_fixtures.push(fid.clone());
                    }
                    let initial_positions: Vec<(String, [f32; 3])> = selected_fixtures
                        .iter()
                        .filter_map(|id| {
                            interactive_fixtures
                                .iter()
                                .find(|f| f.id == *id)
                                .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                        })
                        .collect();
                    state.dragging_group = Some(DragGroupState {
                        anchor_id: fid,
                        anchor_start: orig_pos,
                        initial_positions,
                        current_delta: [0.0, 0.0, 0.0],
                    });
                } else if multi_mod {
                    state.marquee = Some((pos, pos));
                } else if let Some(fp_idx) = pick_focus_point_at(
                    pos,
                    camera,
                    rect,
                    interactive_focus_points,
                    proj,
                    18.0,
                ) {
                    let fp = &interactive_focus_points[fp_idx];
                    selected_fixtures.clear();
                    state.dragging_focus_point = Some(DragFocusPointState {
                        uid: fp.uid.clone(),
                        cur_pos: fp.pos(),
                    });
                    action = Some(PlanAction::SelectFocusPoint {
                        uid: Some(fp.uid.clone()),
                    });
                } else if let Some((pidx, handle)) =
                    pick_explicit_pipe_at(pos, camera, rect, interactive_pipes, proj)
                {
                    let p = &interactive_pipes[pidx];
                    let p0 = p.p0();
                    let p1 = p.p1();
                    let grab_world = camera.screen_to_world(pos, rect);
                    selected_fixtures.clear();
                    state.dragging_pipe = Some(DragPipeState {
                        uid: p.uid.clone(),
                        handle,
                        grab_world,
                        start_p0: p0,
                        start_p1: p1,
                        cur_p0: p0,
                        cur_p1: p1,
                    });
                    action = Some(PlanAction::SelectPipe {
                        uid: Some(p.uid.clone()),
                    });
                } else if let Some((didx, handle)) =
                    pick_drapery_at(pos, camera, rect, interactive_draperies, proj)
                {
                    let d = &interactive_draperies[didx];
                    let p0 = [d.x1, d.y1];
                    let p1 = [d.x2, d.y2];
                    let grab_world = camera.screen_to_world(pos, rect);
                    selected_fixtures.clear();
                    state.dragging_drapery = Some(DragDraperyState {
                        uid: d.uid.clone(),
                        handle,
                        grab_world,
                        start_p0: p0,
                        start_p1: p1,
                        cur_p0: p0,
                        cur_p1: p1,
                    });
                    action = Some(PlanAction::SelectDrapery {
                        uid: Some(d.uid.clone()),
                    });
                } else if let Some((aidx, handle)) = pick_annotation_at(
                    pos,
                    camera,
                    rect,
                    interactive_annotations,
                    14.0,
                ) {
                    let ann = &interactive_annotations[aidx];
                    let grab_world = camera.screen_to_world(pos, rect);
                    selected_fixtures.clear();
                    state.dragging_annotation = Some(DragAnnotationState {
                        uid: ann.uid.clone(),
                        handle,
                        grab_world,
                        start_points: ann.points.clone(),
                        cur_points: ann.points.clone(),
                    });
                    action = Some(PlanAction::SelectAnnotation {
                        uid: Some(ann.uid.clone()),
                    });
                } else if let Some(suid) = pick_scene_object_at(
                    pos,
                    camera,
                    rect,
                    interactive_scene_objects,
                    scene_assets,
                    proj,
                ) {
                    if let Some(obj) = interactive_scene_objects.iter().find(|o| o.uid == suid) {
                        let grab_world = camera.screen_to_world(pos, rect);
                        selected_fixtures.clear();
                        state.dragging_scene_object = Some(DragSceneObjectState {
                            uid: obj.uid.clone(),
                            grab_world,
                            start_pos: obj.position,
                            cur_pos: obj.position,
                        });
                        action = Some(PlanAction::SelectSceneObject {
                            uid: Some(obj.uid.clone()),
                        });
                    }
                }
            }
        }
        if response.dragged_by(egui::PointerButton::Primary) {
            if let Some(mut grp) = state.dragging_group.clone() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let snapped = resolve_point(camera, pos);
                    let (aligned, gx, gy) = if alt_held {
                        (snapped, None, None)
                    } else {
                        find_alignment_guides(
                            &grp.anchor_id,
                            snapped,
                            snappable_fixtures,
                            proj,
                            0.12,
                        )
                    };
                    let next_anchor = proj.unproject(aligned, grp.anchor_start);
                    grp.current_delta = [
                        next_anchor[0] - grp.anchor_start[0],
                        next_anchor[1] - grp.anchor_start[1],
                        next_anchor[2] - grp.anchor_start[2],
                    ];
                    let updates = grp.current_positions();
                    state.dragging_group = Some(grp);
                    state.align_guides = (gx, gy);
                    action = Some(PlanAction::SetPositions {
                        updates,
                        commit: false,
                    });
                }
            } else if let Some(mut dp) = state.dragging_pipe.clone() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let raw = camera.screen_to_world(pos, rect);
                    let delta = [raw[0] - dp.grab_world[0], raw[1] - dp.grab_world[1]];
                    let eff_snap = if alt_held {
                        SnapStep::Off
                    } else {
                        settings.snap
                    };
                    match (proj, dp.handle) {
                        (PlanProjection::Top, PipeDragHandle::Body) => {
                            let nx0 = snap_coord(dp.start_p0[0] + delta[0], eff_snap);
                            let ny0 = snap_coord(dp.start_p0[1] + delta[1], eff_snap);
                            let dx = nx0 - dp.start_p0[0];
                            let dy = ny0 - dp.start_p0[1];
                            dp.cur_p0 = [dp.start_p0[0] + dx, dp.start_p0[1] + dy, dp.start_p0[2]];
                            dp.cur_p1 = [dp.start_p1[0] + dx, dp.start_p1[1] + dy, dp.start_p1[2]];
                        }
                        (PlanProjection::Front, PipeDragHandle::Body) => {
                            let nx0 = snap_coord(dp.start_p0[0] + delta[0], eff_snap);
                            let nz0 = snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0);
                            let dx = nx0 - dp.start_p0[0];
                            let dz = nz0 - dp.start_p0[2];
                            dp.cur_p0 = [dp.start_p0[0] + dx, dp.start_p0[1], (dp.start_p0[2] + dz).max(0.0)];
                            dp.cur_p1 = [dp.start_p1[0] + dx, dp.start_p1[1], (dp.start_p1[2] + dz).max(0.0)];
                        }
                        (PlanProjection::Side, PipeDragHandle::Body) => {
                            let ny0 = snap_coord(dp.start_p0[1] + delta[0], eff_snap);
                            let nz0 = snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0);
                            let dy = ny0 - dp.start_p0[1];
                            let dz = nz0 - dp.start_p0[2];
                            dp.cur_p0 = [dp.start_p0[0], dp.start_p0[1] + dy, (dp.start_p0[2] + dz).max(0.0)];
                            dp.cur_p1 = [dp.start_p1[0], dp.start_p1[1] + dy, (dp.start_p1[2] + dz).max(0.0)];
                        }
                        (_, PipeDragHandle::LeftEnd) => {
                            let mut np0 = match proj {
                                PlanProjection::Top => [
                                    snap_coord(dp.start_p0[0] + delta[0], eff_snap),
                                    snap_coord(dp.start_p0[1] + delta[1], eff_snap),
                                    dp.start_p0[2],
                                ],
                                PlanProjection::Front => [
                                    snap_coord(dp.start_p0[0] + delta[0], eff_snap),
                                    dp.start_p0[1],
                                    snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0),
                                ],
                                PlanProjection::Side => [
                                    dp.start_p0[0],
                                    snap_coord(dp.start_p0[1] + delta[0], eff_snap),
                                    snap_coord(dp.start_p0[2] + delta[1], eff_snap).max(0.0),
                                ],
                            };
                            if shift_held && proj == PlanProjection::Top {
                                let (sdx, sdy) = snap_angle_45(
                                    np0[0] - dp.start_p1[0],
                                    np0[1] - dp.start_p1[1],
                                );
                                np0[0] = dp.start_p1[0] + sdx;
                                np0[1] = dp.start_p1[1] + sdy;
                            }
                            let len3 = ((np0[0] - dp.start_p1[0]).powi(2)
                                + (np0[1] - dp.start_p1[1]).powi(2)
                                + (np0[2] - dp.start_p1[2]).powi(2))
                            .sqrt();
                            if len3 >= 0.3 {
                                dp.cur_p0 = np0;
                            }
                        }
                        (_, PipeDragHandle::RightEnd) => {
                            let mut np1 = match proj {
                                PlanProjection::Top => [
                                    snap_coord(dp.start_p1[0] + delta[0], eff_snap),
                                    snap_coord(dp.start_p1[1] + delta[1], eff_snap),
                                    dp.start_p1[2],
                                ],
                                PlanProjection::Front => [
                                    snap_coord(dp.start_p1[0] + delta[0], eff_snap),
                                    dp.start_p1[1],
                                    snap_coord(dp.start_p1[2] + delta[1], eff_snap).max(0.0),
                                ],
                                PlanProjection::Side => [
                                    dp.start_p1[0],
                                    snap_coord(dp.start_p1[1] + delta[0], eff_snap),
                                    snap_coord(dp.start_p1[2] + delta[1], eff_snap).max(0.0),
                                ],
                            };
                            if shift_held && proj == PlanProjection::Top {
                                let (sdx, sdy) = snap_angle_45(
                                    np1[0] - dp.start_p0[0],
                                    np1[1] - dp.start_p0[1],
                                );
                                np1[0] = dp.start_p0[0] + sdx;
                                np1[1] = dp.start_p0[1] + sdy;
                            }
                            let len3 = ((np1[0] - dp.start_p0[0]).powi(2)
                                + (np1[1] - dp.start_p0[1]).powi(2)
                                + (np1[2] - dp.start_p0[2]).powi(2))
                            .sqrt();
                            if len3 >= 0.3 {
                                dp.cur_p1 = np1;
                            }
                        }
                    }
                    action = Some(PlanAction::MovePipe {
                        uid: dp.uid.clone(),
                        p0: dp.cur_p0,
                        p1: dp.cur_p1,
                        commit: false,
                    });
                    state.dragging_pipe = Some(dp);
                }
            } else if let Some(mut dd) = state.dragging_drapery.clone() {
                if let Some(pos) = response.interact_pointer_pos() {
                    if proj == PlanProjection::Top {
                        let raw = camera.screen_to_world(pos, rect);
                        let delta = [raw[0] - dd.grab_world[0], raw[1] - dd.grab_world[1]];
                        let eff_snap = if alt_held {
                            SnapStep::Off
                        } else {
                            settings.snap
                        };
                        match dd.handle {
                            PipeDragHandle::Body => {
                                let nx0 = snap_coord(dd.start_p0[0] + delta[0], eff_snap);
                                let ny0 = snap_coord(dd.start_p0[1] + delta[1], eff_snap);
                                let dx = nx0 - dd.start_p0[0];
                                let dy = ny0 - dd.start_p0[1];
                                dd.cur_p0 = [nx0, ny0];
                                dd.cur_p1 = [dd.start_p1[0] + dx, dd.start_p1[1] + dy];
                            }
                            PipeDragHandle::LeftEnd => {
                                let mut np0 = [
                                    snap_coord(dd.start_p0[0] + delta[0], eff_snap),
                                    snap_coord(dd.start_p0[1] + delta[1], eff_snap),
                                ];
                                if shift_held {
                                    let (sdx, sdy) = snap_angle_45(
                                        np0[0] - dd.start_p1[0],
                                        np0[1] - dd.start_p1[1],
                                    );
                                    np0 = [dd.start_p1[0] + sdx, dd.start_p1[1] + sdy];
                                }
                                if (dd.start_p1[0] - np0[0])
                                    .hypot(dd.start_p1[1] - np0[1])
                                    >= 0.25
                                {
                                    dd.cur_p0 = np0;
                                }
                            }
                            PipeDragHandle::RightEnd => {
                                let mut np1 = [
                                    snap_coord(dd.start_p1[0] + delta[0], eff_snap),
                                    snap_coord(dd.start_p1[1] + delta[1], eff_snap),
                                ];
                                if shift_held {
                                    let (sdx, sdy) = snap_angle_45(
                                        np1[0] - dd.start_p0[0],
                                        np1[1] - dd.start_p0[1],
                                    );
                                    np1 = [dd.start_p0[0] + sdx, dd.start_p0[1] + sdy];
                                }
                                if (np1[0] - dd.start_p0[0])
                                    .hypot(np1[1] - dd.start_p0[1])
                                    >= 0.25
                                {
                                    dd.cur_p1 = np1;
                                }
                            }
                        }
                        action = Some(PlanAction::MoveDrapery {
                            uid: dd.uid.clone(),
                            x1: dd.cur_p0[0],
                            y1: dd.cur_p0[1],
                            x2: dd.cur_p1[0],
                            y2: dd.cur_p1[1],
                            commit: false,
                        });
                    }
                    state.dragging_drapery = Some(dd);
                }
            } else if let Some(mut dfp) = state.dragging_focus_point.clone() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let snapped = resolve_point(camera, pos);
                    let mut next = proj.unproject(snapped, dfp.cur_pos);
                    next[2] = next[2].max(0.0);
                    dfp.cur_pos = next;
                    action = Some(PlanAction::MoveFocusPoint {
                        uid: dfp.uid.clone(),
                        pos: next,
                        commit: false,
                    });
                    state.dragging_focus_point = Some(dfp);
                }
            } else if let Some(mut da) = state.dragging_annotation.clone() {
                if let Some(pos) = response.interact_pointer_pos() {
                    match da.handle {
                        Some(hi) if hi < da.cur_points.len() => {
                            let (snapped_pt, _, _) = snap_plan_object(camera, pos);
                            da.cur_points[hi] = snapped_pt;
                        }
                        _ => {
                            let cur = resolve_point(camera, pos);
                            let du = cur[0] - da.grab_world[0];
                            let dv = cur[1] - da.grab_world[1];
                            da.cur_points = da
                                .start_points
                                .iter()
                                .map(|&p| [p[0] + du, p[1] + dv])
                                .collect();
                        }
                    }
                    action = Some(PlanAction::MoveAnnotation {
                        uid: da.uid.clone(),
                        points: da.cur_points.clone(),
                        commit: false,
                    });
                    state.dragging_annotation = Some(da);
                }
            } else if let Some(mut dso) = state.dragging_scene_object.clone() {
                if let Some(pos) = response.interact_pointer_pos() {
                    let cur = resolve_point(camera, pos);
                    let du = cur[0] - dso.grab_world[0];
                    let dv = cur[1] - dso.grab_world[1];
                    let delta = proj.unproject([du, dv], [0.0, 0.0, 0.0]);
                    dso.cur_pos = [
                        dso.start_pos[0] + delta[0],
                        dso.start_pos[1] + delta[1],
                        dso.start_pos[2] + delta[2],
                    ];
                    action = Some(PlanAction::MoveSceneObject {
                        uid: dso.uid.clone(),
                        position: dso.cur_pos,
                        commit: false,
                    });
                    state.dragging_scene_object = Some(dso);
                }
            } else if let Some((start, _)) = state.marquee {
                if let Some(pos) = response.interact_pointer_pos() {
                    state.marquee = Some((start, pos));
                }
            } else {
                camera.pan_px(response.drag_delta());
            }
        }
        if response.drag_stopped_by(egui::PointerButton::Primary) {
            if let Some(grp) = state.dragging_group.take() {
                state.align_guides = (None, None);
                action = Some(PlanAction::SetPositions {
                    updates: grp.current_positions(),
                    commit: true,
                });
            } else if let Some(dp) = state.dragging_pipe.take() {
                action = Some(PlanAction::MovePipe {
                    uid: dp.uid,
                    p0: dp.cur_p0,
                    p1: dp.cur_p1,
                    commit: true,
                });
            } else if let Some(dd) = state.dragging_drapery.take() {
                action = Some(PlanAction::MoveDrapery {
                    uid: dd.uid,
                    x1: dd.cur_p0[0],
                    y1: dd.cur_p0[1],
                    x2: dd.cur_p1[0],
                    y2: dd.cur_p1[1],
                    commit: true,
                });
            } else if let Some(dfp) = state.dragging_focus_point.take() {
                action = Some(PlanAction::MoveFocusPoint {
                    uid: dfp.uid,
                    pos: dfp.cur_pos,
                    commit: true,
                });
            } else if let Some(da) = state.dragging_annotation.take() {
                action = Some(PlanAction::MoveAnnotation {
                    uid: da.uid,
                    points: da.cur_points,
                    commit: true,
                });
            } else if let Some(dso) = state.dragging_scene_object.take() {
                action = Some(PlanAction::MoveSceneObject {
                    uid: dso.uid,
                    position: dso.cur_pos,
                    commit: true,
                });
            } else if let Some((a, b)) = state.marquee.take() {
                let mrect = egui::Rect::from_two_pos(a, b);
                let picked =
                    pick_fixtures_in_rect(mrect, camera, rect, interactive_fixtures, proj);
                for id in picked {
                    if !selected_fixtures.contains(&id) {
                        selected_fixtures.push(id);
                    }
                }
            }
        }
        if response.double_clicked_by(egui::PointerButton::Primary)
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
                }
            }
        } else if response.clicked_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                match pick_fixture_at_preferring(
                    pos,
                    camera,
                    rect,
                    interactive_fixtures,
                    proj,
                    22.0,
                    selected_fixtures,
                ) {
                    Some((fid, _)) => {
                        if multi_mod {
                            if let Some(idx) =
                                selected_fixtures.iter().position(|id| id == &fid)
                            {
                                selected_fixtures.remove(idx);
                            } else {
                                selected_fixtures.push(fid);
                            }
                        } else {
                            selected_fixtures.clear();
                            selected_fixtures.push(fid);
                        }
                    }
                    None => {
                        if !multi_mod {
                            selected_fixtures.clear();
                            let hit_fp = pick_focus_point_at(
                                pos,
                                camera,
                                rect,
                                interactive_focus_points,
                                proj,
                                18.0,
                            )
                            .map(|i| interactive_focus_points[i].uid.clone());
                            if hit_fp.is_some() {
                                action = Some(PlanAction::SelectFocusPoint { uid: hit_fp });
                            } else {
                                let hit_explicit = pick_explicit_pipe_at(
                                    pos,
                                    camera,
                                    rect,
                                    interactive_pipes,
                                    proj,
                                )
                                .map(|(pidx, _)| interactive_pipes[pidx].uid.clone());
                                if hit_explicit.is_some() {
                                    action =
                                        Some(PlanAction::SelectPipe { uid: hit_explicit });
                                } else {
                                    let hit_drap = pick_drapery_at(
                                        pos,
                                        camera,
                                        rect,
                                        interactive_draperies,
                                        proj,
                                    )
                                    .map(|(didx, _)| interactive_draperies[didx].uid.clone());
                                    if hit_drap.is_some() {
                                        action = Some(PlanAction::SelectDrapery {
                                            uid: hit_drap,
                                        });
                                    } else if let Some((aidx, _)) = pick_annotation_at(
                                        pos,
                                        camera,
                                        rect,
                                        interactive_annotations,
                                        14.0,
                                    ) {
                                        action = Some(PlanAction::SelectAnnotation {
                                            uid: Some(
                                                interactive_annotations[aidx].uid.clone(),
                                            ),
                                        });
                                    } else if let Some(suid) = pick_scene_object_at(
                                        pos,
                                        camera,
                                        rect,
                                        interactive_scene_objects,
                                        scene_assets,
                                        proj,
                                    ) {
                                        action = Some(PlanAction::SelectSceneObject {
                                            uid: Some(suid),
                                        });
                                    } else {
                                        action = Some(PlanAction::ClearSelection);
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    action
}
