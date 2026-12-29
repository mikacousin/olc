//! Insert and Numbering tool handlers (fixtures, pipes, drapery, decks, scenery, AV).

use super::super::*;
use super::{ToolDispatchCtx, snap_deck_edge_2d};

pub(super) fn handle_insert_tools(ctx: ToolDispatchCtx<'_>) -> Option<PlanAction> {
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
        preview_fix,
        selected_fixtures: _,
        proj,
        proj_str,
        alt_held,
        shift_held,
        multi_mod: _,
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
        ui,
        response,
        rect,
        settings,
        patch,
        insert_entry,
        preview_fix,
        proj,
        proj_str,
        alt_held,
        shift_held,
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
    );
    match settings.tool {
        PlanTool::Insert => {
            if response.clicked_by(egui::PointerButton::Secondary) {
                state.insert_anchor = None;
            } else if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let snapped = resolve_point(camera, pos);
                    let (mut aligned, _, _) = if alt_held {
                        (snapped, None, None)
                    } else {
                        find_alignment_guides("", snapped, &patch.fixtures, proj, 0.12)
                    };
                    let mut insert_z = state.insert_height_z;
                    if !alt_held && proj == PlanProjection::Top {
                        if let Some((_, snapped_xy, pz)) =
                            snap_to_explicit_pipe(aligned, snappable_pipes, 0.25)
                        {
                            aligned = snapped_xy;
                            insert_z = pz;
                        } else if let Some((_, py, pz)) =
                            snap_to_detected_pipe(aligned, detected_pipes, 0.22)
                        {
                            aligned[1] = py;
                            insert_z = pz;
                        }
                    }
                    let world_pos = proj.unproject(aligned, [0.0, 0.0, insert_z]);
                    match state.insert_mode {
                        InsertMode::Single => {
                            action = Some(PlanAction::InsertFixture {
                                position: world_pos,
                                focus_point: None,
                                orientation: None,
                            });
                        }
                        InsertMode::Orient => {
                            if let Some(anchor) = state.insert_anchor.take() {
                                let dx = world_pos[0] - anchor[0];
                                let dy = world_pos[1] - anchor[1];
                                let (focus_point, orientation) = if dx.hypot(dy) < 0.05 {
                                    (None, None)
                                } else if preview_fix.as_ref().is_some_and(|f| {
                                    f.fixture_type == viz_core::FixtureType::MovingHead
                                        || f.is_atmospheric()
                                }) {
                                    let yaw_deg =
                                        (dy.atan2(dx) - std::f32::consts::FRAC_PI_2).to_degrees();
                                    (None, Some([yaw_deg, 0.0, 0.0]))
                                } else {
                                    (
                                        Some([world_pos[0], world_pos[1], state.focus_height_z]),
                                        None,
                                    )
                                };
                                action = Some(PlanAction::InsertFixture {
                                    position: anchor,
                                    focus_point,
                                    orientation,
                                });
                            } else {
                                state.insert_anchor = Some(world_pos);
                            }
                        }
                        InsertMode::Line => {
                            if let Some(anchor) = state.insert_anchor.take() {
                                let count = state.insert_line_count.clamp(2, 32);
                                let positions = distribute_line_positions(anchor, world_pos, count);
                                action = Some(PlanAction::InsertFixturesBatch { positions });
                            } else {
                                state.insert_anchor = Some(world_pos);
                            }
                        }
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.pan_px(response.drag_delta());
            }
        }
        PlanTool::InsertPipe => {
            if response.clicked_by(egui::PointerButton::Secondary) {
                state.pipe_insert_anchor = None;
            } else if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let snapped = resolve_point(camera, pos);
                    let world_pos = proj.unproject(snapped, [0.0, 0.0, state.insert_height_z]);
                    let k = state.pipe_insert_kind;
                    let is_single_click = matches!(
                        k,
                        viz_core::PipeKind::CurvedPipe
                            | viz_core::PipeKind::CurvedTruss
                            | viz_core::PipeKind::Ladder
                            | viz_core::PipeKind::Boom
                    ) || state.pipe_insert_mode == PipeInsertMode::Fixed;
                    if is_single_click {
                        let (p0, p1) = match k {
                            viz_core::PipeKind::CurvedPipe
                            | viz_core::PipeKind::CurvedTruss
                            | viz_core::PipeKind::Boom => (world_pos, world_pos),
                            viz_core::PipeKind::Ladder => {
                                let hw = state.pipe_truss_width.max(0.4) * 0.5;
                                (
                                    [world_pos[0] - hw, world_pos[1], world_pos[2]],
                                    [world_pos[0] + hw, world_pos[1], world_pos[2]],
                                )
                            }
                            _ => compute_pipe_fixed(
                                world_pos,
                                state.pipe_insert_length,
                                state.pipe_insert_angle_deg,
                            ),
                        };
                        action = Some(PlanAction::InsertPipe {
                            p0,
                            p1,
                            kind: k,
                            truss_width: state.pipe_truss_width,
                            arc_radius: state.pipe_arc_radius,
                            arc_start_deg: state.pipe_arc_start_deg,
                            arc_sweep_deg: state.pipe_arc_sweep_deg,
                            ladder_height: state.pipe_ladder_height,
                            rung_count: state.pipe_rung_count,
                            color: state.pipe_color.clone(),
                        });
                    } else if let Some(anchor) = state.pipe_insert_anchor.take() {
                        let (p0, p1) = compute_pipe_span(
                            anchor,
                            world_pos,
                            shift_held && proj == PlanProjection::Top,
                        );
                        action = Some(PlanAction::InsertPipe {
                            p0,
                            p1,
                            kind: k,
                            truss_width: state.pipe_truss_width,
                            arc_radius: state.pipe_arc_radius,
                            arc_start_deg: state.pipe_arc_start_deg,
                            arc_sweep_deg: state.pipe_arc_sweep_deg,
                            ladder_height: state.pipe_ladder_height,
                            rung_count: state.pipe_rung_count,
                            color: state.pipe_color.clone(),
                        });
                    } else {
                        state.pipe_insert_anchor = Some(world_pos);
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.pan_px(response.drag_delta());
            }
        }
        PlanTool::InsertDrapery => {
            if response.clicked_by(egui::PointerButton::Secondary) {
                state.drapery_insert_anchor = None;
            } else if response.clicked_by(egui::PointerButton::Primary)
                && proj == PlanProjection::Top
            {
                if let Some(pos) = response.interact_pointer_pos() {
                    let snapped = resolve_point(camera, pos);
                    let (def_color, def_opacity) = match state.drapery_insert_kind {
                        viz_core::DraperyKind::Cyc => ("#e8e8ec".to_string(), 1.0),
                        viz_core::DraperyKind::Scrim => ("#8a92a4".to_string(), 0.45),
                        _ => ("#141418".to_string(), 1.0),
                    };
                    let use_fixed = state.drapery_insert_mode == PipeInsertMode::Fixed;
                    if use_fixed {
                        let (p0, p1) = compute_pipe_fixed(
                            [snapped[0], snapped[1], state.drapery_insert_z_top],
                            state.drapery_insert_length,
                            state.drapery_insert_angle_deg,
                        );
                        action = Some(PlanAction::InsertDrapery {
                            x1: p0[0],
                            y1: p0[1],
                            x2: p1[0],
                            y2: p1[1],
                            kind: state.drapery_insert_kind,
                            z_top: state.drapery_insert_z_top,
                            height: state.drapery_insert_height,
                            pleated: state.drapery_insert_pleated,
                            color: def_color,
                            opacity: def_opacity,
                            mirror_pair: state.drapery_insert_mirror_pair
                                && state.drapery_insert_kind == viz_core::DraperyKind::Leg,
                        });
                    } else if let Some(anchor) = state.drapery_insert_anchor.take() {
                        let (p0, p1) = compute_pipe_span(
                            [anchor[0], anchor[1], state.drapery_insert_z_top],
                            [snapped[0], snapped[1], state.drapery_insert_z_top],
                            shift_held,
                        );
                        action = Some(PlanAction::InsertDrapery {
                            x1: p0[0],
                            y1: p0[1],
                            x2: p1[0],
                            y2: p1[1],
                            kind: state.drapery_insert_kind,
                            z_top: state.drapery_insert_z_top,
                            height: state.drapery_insert_height,
                            pleated: state.drapery_insert_pleated,
                            color: def_color,
                            opacity: def_opacity,
                            mirror_pair: state.drapery_insert_mirror_pair
                                && state.drapery_insert_kind == viz_core::DraperyKind::Leg,
                        });
                    } else {
                        state.drapery_insert_anchor = Some(snapped);
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.pan_px(response.drag_delta());
            }
        }
        PlanTool::Number => {
            if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    if let Some((fid, _)) =
                        pick_fixture_at(pos, camera, rect, interactive_fixtures, proj, 22.0)
                    {
                        if fid.starts_with("plot:") {
                            action = Some(PlanAction::NumberFixture { fixture_id: fid });
                        }
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.pan_px(response.drag_delta());
            }
        }
        PlanTool::InsertStageDeck => {
            if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let mut pt = resolve_point(camera, pos);
                    if !alt_held && proj == PlanProjection::Top {
                        pt = snap_deck_edge_2d(
                            pt,
                            state.deck_size,
                            state.deck_angle_deg,
                            &patch.scene_objects,
                        );
                    }
                    let world_pos = proj.unproject(pt, [0.0, 0.0, 0.0]);
                    let (nx, ny) = if state.deck_kind == StageDeckInsertKind::Deck {
                        (
                            state.deck_grid_nx.clamp(1, 8),
                            state.deck_grid_ny.clamp(1, 8),
                        )
                    } else {
                        (1, 1)
                    };
                    action = Some(PlanAction::InsertStageDeck {
                        kind: state.deck_kind,
                        position: [world_pos[0], world_pos[1], 0.0],
                        size: state.deck_size,
                        rotation_z: state.deck_angle_deg,
                        skirt: state.deck_skirt,
                        grid_nx: nx,
                        grid_ny: ny,
                    });
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.pan_px(response.drag_delta());
            }
        }
        PlanTool::InsertScenery => {
            if response.clicked_by(egui::PointerButton::Secondary) {
                state.scenery_anchor = None;
            } else if response.clicked_by(egui::PointerButton::Primary)
                && proj == PlanProjection::Top
            {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = resolve_point(camera, pos);
                    let kind = state.scenery_kind;
                    if state.scenery_mode == SceneryInsertMode::TwoPoint
                        && kind.supports_two_point()
                    {
                        if let Some(p0) = state.scenery_anchor.take() {
                            let mut p1 = pt;
                            let shift_held = ui.input(|i| i.modifiers.shift);
                            if shift_held && kind == SceneryInsertKind::Wall {
                                let dx = p1[0] - p0[0];
                                let dy = p1[1] - p0[1];
                                let len = dx.hypot(dy);
                                if len > 1e-4 {
                                    let ang = dy.atan2(dx).to_degrees();
                                    let snapped = (ang / 15.0).round() * 15.0;
                                    let r = snapped.to_radians();
                                    p1 = [p0[0] + len * r.cos(), p0[1] + len * r.sin()];
                                }
                            }
                            let dx = p1[0] - p0[0];
                            let dy = p1[1] - p0[1];
                            let (position, rotation, size) = match kind {
                                SceneryInsertKind::Wall => {
                                    let len = dx.hypot(dy).max(0.2);
                                    let yaw = dy.atan2(dx).to_degrees();
                                    (
                                        [
                                            0.5 * (p0[0] + p1[0]),
                                            0.5 * (p0[1] + p1[1]),
                                            state.scenery_z,
                                        ],
                                        [0.0, 0.0, yaw],
                                        [
                                            len,
                                            state.scenery_size[1].max(0.05),
                                            state.scenery_size[2].max(0.2),
                                        ],
                                    )
                                }
                                SceneryInsertKind::Box | SceneryInsertKind::Plane => (
                                    [
                                        0.5 * (p0[0] + p1[0]),
                                        0.5 * (p0[1] + p1[1]),
                                        state.scenery_z,
                                    ],
                                    [0.0, 0.0, 0.0],
                                    [
                                        dx.abs().max(0.1),
                                        dy.abs().max(0.1),
                                        state.scenery_size[2].max(0.02),
                                    ],
                                ),
                                SceneryInsertKind::Cylinder
                                | SceneryInsertKind::Cone
                                | SceneryInsertKind::Sphere => {
                                    let diam = (2.0 * dx.hypot(dy)).max(0.2);
                                    let h = if kind == SceneryInsertKind::Sphere {
                                        diam
                                    } else {
                                        state.scenery_size[2].max(0.1)
                                    };
                                    (
                                        [p0[0], p0[1], state.scenery_z],
                                        [0.0, 0.0, 0.0],
                                        [diam, diam, h],
                                    )
                                }
                                _ => unreachable!(),
                            };
                            action = Some(PlanAction::InsertScenery {
                                name: kind.label().to_string(),
                                kind: kind.kind_str().to_string(),
                                primitive: kind.primitive_str().to_string(),
                                position,
                                rotation,
                                size,
                                color: state.scenery_color,
                                layer: viz_core::LAYER_SCENERY.to_string(),
                            });
                        } else {
                            state.scenery_anchor = Some(pt);
                        }
                    } else {
                        action = Some(PlanAction::InsertScenery {
                            name: kind.label().to_string(),
                            kind: kind.kind_str().to_string(),
                            primitive: kind.primitive_str().to_string(),
                            position: [pt[0], pt[1], state.scenery_z],
                            rotation: [0.0, 0.0, state.scenery_yaw_deg],
                            size: state.scenery_size,
                            color: state.scenery_color,
                            layer: viz_core::LAYER_SCENERY.to_string(),
                        });
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                camera.pan_px(response.drag_delta());
            }
        }
        PlanTool::InsertAV => {
            if response.clicked_by(egui::PointerButton::Secondary) {
                state.av_anchor = None;
            } else if response.clicked_by(egui::PointerButton::Primary)
                && proj == PlanProjection::Top
            {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = resolve_point(camera, pos);
                    let kind = state.av_kind;
                    if state.av_mode == SceneryInsertMode::TwoPoint && kind.supports_two_point() {
                        if let Some(p0) = state.av_anchor.take() {
                            let mut p1 = pt;
                            let shift_held = ui.input(|i| i.modifiers.shift);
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
                            let len = dx.hypot(dy).max(0.5);
                            let yaw = dy.atan2(dx).to_degrees();
                            action = Some(PlanAction::InsertAV {
                                name: kind.label().to_string(),
                                kind: kind.kind_str().to_string(),
                                primitive: kind.primitive_str().to_string(),
                                position: [
                                    0.5 * (p0[0] + p1[0]),
                                    0.5 * (p0[1] + p1[1]),
                                    state.av_z,
                                ],
                                rotation: [0.0, 0.0, yaw],
                                size: [len, state.av_size[1].max(0.06), state.av_size[2].max(0.5)],
                                color: kind.default_color(),
                                step_count: 0,
                                mirror_pair: false,
                            });
                        } else {
                            state.av_anchor = Some(pt);
                        }
                    } else {
                        let step_count = if kind == AvInsertKind::LineArray {
                            state.av_boxes.clamp(2, 24)
                        } else {
                            0
                        };
                        action = Some(PlanAction::InsertAV {
                            name: kind.label().to_string(),
                            kind: kind.kind_str().to_string(),
                            primitive: kind.primitive_str().to_string(),
                            position: [pt[0], pt[1], state.av_z],
                            rotation: [0.0, 0.0, state.av_yaw_deg],
                            size: state.av_size,
                            color: kind.default_color(),
                            step_count,
                            mirror_pair: state.av_mirror_pair && kind.supports_mirror(),
                        });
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
