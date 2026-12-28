//! Interactive 2D lighting plan input handling, snapping, and tool state machine.

mod focus_measure;
mod insert;
mod select_move;

use super::*;

pub(super) type SnapPlanObjectFn<'a> =
    &'a dyn Fn(&PlanCamera, egui::Pos2) -> ([f32; 2], Option<f32>, Option<&'static str>);

pub(super) struct ToolDispatchCtx<'a> {
    pub(super) ui: &'a egui::Ui,
    pub(super) response: &'a egui::Response,
    pub(super) rect: egui::Rect,
    pub(super) camera: &'a mut PlanCamera,
    pub(super) settings: &'a PlanSettings,
    pub(super) state: &'a mut PlanInteractionState,
    pub(super) patch: &'a Patch,
    pub(super) scene_assets: &'a HashMap<String, viz_core::SceneAsset>,
    pub(super) insert_entry: Option<&'a CatalogEntry>,
    pub(super) preview_fix: Option<&'a Fixture>,
    pub(super) selected_fixtures: &'a mut Vec<String>,
    pub(super) proj: PlanProjection,
    pub(super) proj_str: &'a str,
    pub(super) alt_held: bool,
    pub(super) shift_held: bool,
    pub(super) multi_mod: bool,
    pub(super) rigging_st: viz_core::EffectiveLayerState,
    pub(super) ann_st: viz_core::EffectiveLayerState,
    pub(super) scenery_st: viz_core::EffectiveLayerState,
    pub(super) interactive_fixtures: &'a [Fixture],
    pub(super) snappable_fixtures: &'a [Fixture],
    pub(super) interactive_pipes: &'a [viz_core::LightingPipe],
    pub(super) snappable_pipes: &'a [viz_core::LightingPipe],
    pub(super) interactive_draperies: &'a [viz_core::Drapery],
    pub(super) interactive_focus_points: &'a [viz_core::FocusPoint],
    pub(super) interactive_annotations: &'a [viz_core::PlanAnnotation],
    pub(super) interactive_scene_objects: &'a [&'a viz_core::SceneObject],
    pub(super) detected_pipes: &'a [DetectedPipe],
    pub(super) get_layer_state: &'a dyn Fn(&str) -> viz_core::EffectiveLayerState,
    pub(super) resolve_point: &'a dyn Fn(&PlanCamera, egui::Pos2) -> [f32; 2],
    pub(super) snap_plan_object: SnapPlanObjectFn<'a>,
}
/// Render the interactive 2D lighting plan view into `ui`.
/// Returns an optional `PlanAction` when the user moves or focuses a fixture.
#[allow(clippy::too_many_arguments)]
pub fn show_plan_2d(
    ui: &mut egui::Ui,
    camera: &mut PlanCamera,
    settings: &PlanSettings,
    state: &mut PlanInteractionState,
    patch: &Patch,
    resolved: &[ResolvedFixture],
    scenery: &Arc<Vec<SceneryMesh>>,
    scene_assets: &HashMap<String, viz_core::SceneAsset>,
    fixture_models: &HashMap<(String, FixtureModelQuality), Arc<FixtureModel3D>>,
    model_quality: FixtureModelQuality,
    insert_entry: Option<&CatalogEntry>,
    selected_pipe: Option<&str>,
    selected_drapery: Option<&str>,
    selected_focus_point: Option<&str>,
    selected_annotation: Option<&str>,
    selected_scene_object: Option<&str>,
    selected_underlay_uid: Option<&str>,
    underlay_rt: &crate::underlay::UnderlayRuntime,
    underlay_draws: &[PlanUnderlayDrawItem],
    dwg_preview: &[crate::dwg_detect::DetectedFixture3D],
    dwg_pipes_preview: &[crate::dwg_detect::DetectedPipe3D],
    dwg_draperies_preview: &[crate::dwg_detect::DetectedDrapery3D],
    dwg_section_overlay: Option<&crate::dwg_detect::SectionAlignmentReport>,
    selected_fixtures: &mut Vec<String>,
    fit_requested: &mut bool,
) -> Option<PlanAction> {
    let proj = settings.projection;
    let avail = ui.available_size();
    let (outer_rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
    let rect = egui::Rect::from_min_max(
        egui::pos2(
            (outer_rect.left() + RULER_LEFT_W).min(outer_rect.right()),
            (outer_rect.top() + RULER_TOP_H).min(outer_rect.bottom()),
        ),
        outer_rect.max,
    );
    state.hover_world = response
        .hover_pos()
        .filter(|p| rect.contains(*p))
        .map(|p| camera.screen_to_world(p, rect));
    if *fit_requested {
        camera.fit_scene(&patch.stage, &patch.fixtures, proj, rect);
        *fit_requested = false;
    }

    if settings.tool != PlanTool::Insert {
        state.insert_anchor = None;
    }
    if settings.tool != PlanTool::InsertPipe {
        state.pipe_insert_anchor = None;
    }
    if settings.tool != PlanTool::InsertDrapery {
        state.drapery_insert_anchor = None;
    }
    if settings.tool != PlanTool::InsertScenery {
        state.scenery_anchor = None;
    }
    if settings.tool != PlanTool::InsertAV {
        state.av_anchor = None;
    }
    if settings.tool != PlanTool::Focus {
        state.focus_spread_anchor = None;
    }

    let (alt_held, shift_held, cmd_held, space_held) = ui.input(|i| {
        (
            i.modifiers.alt,
            i.modifiers.shift,
            i.modifiers.command,
            i.key_down(egui::Key::Space),
        )
    });
    let multi_mod = shift_held || cmd_held;
    let mut action: Option<PlanAction> = None;

    // Resolve DXF/DWG vector object snap across all visible underlays in current projection (bypassed while Alt is held)
    let query_osnap = |cam: &PlanCamera, screen_pos: egui::Pos2| -> Option<crate::osnap::OsnapHit> {
        if alt_held {
            return None;
        }
        let mut best_hit: Option<(f32, crate::osnap::OsnapHit)> = None;
        let mut consider = |hit: crate::osnap::OsnapHit| {
            let d2 = (cam.world_to_screen(hit.world, rect) - screen_pos).length_sq();
            if best_hit.as_ref().is_none_or(|(bd2, _)| d2 < *bd2) {
                best_hit = Some((d2, hit));
            }
        };
        for ul in &patch.underlays {
            if !ul.visible || !plane_matches_proj(ul.plane, proj) {
                continue;
            }
            let Some(dxf) = underlay_rt.dxf_plan_for(&ul.path) else {
                continue;
            };
            if let Some(hit) = crate::osnap::find_dxf_osnap(
                screen_pos,
                dxf,
                ul,
                cam,
                rect,
                settings.osnap,
                crate::osnap::DEFAULT_OSNAP_RADIUS_PX,
            ) {
                consider(hit);
            }
        }
        best_hit.map(|(_, hit)| hit)
    };
    let grid_origin = proj_user_origin(proj, patch.stage.user_origin);
    let resolve_point = |cam: &PlanCamera, screen_pos: egui::Pos2| -> [f32; 2] {
        if let Some(hit) = query_osnap(cam, screen_pos) {
            hit.world
        } else {
            snap_world_point_with_origin(
                cam.screen_to_world(screen_pos, rect),
                grid_origin,
                settings.snap,
                alt_held,
            )
        }
    };
    let canvas_hovered = response.hovered();
    let canvas_hover_pos = response.hover_pos();
    let active_pointer_in_rect = response
        .interact_pointer_pos()
        .or(canvas_hover_pos)
        .filter(|p| rect.contains(*p));
    state.last_osnap = active_pointer_in_rect.and_then(|p| query_osnap(camera, p));
    if let Some(hit) = state.last_osnap {
        state.hover_world = Some(hit.world);
    }

    // Resolve all design layers once per frame (stacking order, visibility, gray/opacity, lock, snap)
    let eff_layers = patch.effective_layers();
    let layer_states: HashMap<String, viz_core::EffectiveLayerState> = eff_layers
        .iter()
        .map(|l| {
            (
                l.id.clone(),
                l.resolve(&settings.active_layer, settings.layer_options),
            )
        })
        .collect();
    let layer_order: HashMap<String, i32> = eff_layers
        .iter()
        .map(|l| (l.id.clone(), l.order))
        .collect();
    let default_layer_st = viz_core::EffectiveLayerState {
        visible: true,
        gray: false,
        interactive: true,
        snappable: true,
        alpha: 1.0,
    };
    let get_layer_state = |id: &str| -> viz_core::EffectiveLayerState {
        layer_states
            .get(id)
            .copied()
            .or_else(|| layer_states.get(viz_core::LAYER_LIGHTING).copied())
            .unwrap_or(default_layer_st)
    };
    let underlay_st = get_layer_state(viz_core::LAYER_UNDERLAY);
    let stage_st = get_layer_state(viz_core::LAYER_STAGE);
    let scenery_st = get_layer_state(viz_core::LAYER_SCENERY);
    let rigging_st = get_layer_state(viz_core::LAYER_RIGGING);
    let ann_st = get_layer_state(viz_core::LAYER_ANNOTATIONS);

    let interactive_fixtures: Vec<Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| f.placed && get_layer_state(f.effective_layer()).interactive)
        .cloned()
        .collect();
    let snappable_fixtures: Vec<Fixture> = patch
        .fixtures
        .iter()
        .filter(|f| f.placed && get_layer_state(f.effective_layer()).snappable)
        .cloned()
        .collect();
    let interactive_pipes: Vec<viz_core::LightingPipe> = patch
        .pipes
        .iter()
        .filter(|p| get_layer_state(p.effective_layer()).interactive)
        .cloned()
        .collect();
    let snappable_pipes: Vec<viz_core::LightingPipe> = patch
        .pipes
        .iter()
        .filter(|p| get_layer_state(p.effective_layer()).snappable)
        .cloned()
        .collect();
    let interactive_draperies: Vec<viz_core::Drapery> = patch
        .draperies
        .iter()
        .filter(|d| get_layer_state(d.effective_layer()).interactive)
        .cloned()
        .collect();
    let interactive_focus_points: Vec<viz_core::FocusPoint> = patch
        .focus_points
        .iter()
        .filter(|fp| get_layer_state(fp.effective_layer()).interactive)
        .cloned()
        .collect();
    let proj_str = match proj {
        PlanProjection::Top => "top",
        PlanProjection::Front => "front",
        PlanProjection::Side => "side",
    };
    let interactive_annotations: Vec<viz_core::PlanAnnotation> = patch
        .annotations
        .iter()
        .filter(|a| {
            a.matches_projection(proj_str) && get_layer_state(a.effective_layer()).interactive
        })
        .cloned()
        .collect();
    let interactive_scene_objects: Vec<&viz_core::SceneObject> = patch
        .scene_objects
        .iter()
        .filter(|o| {
            o.visible
                && !o.locked
                && get_layer_state(o.effective_layer()).interactive
        })
        .collect();

    let detected_pipes = if (!patch.fixtures.is_empty() || !patch.pipes.is_empty())
        && (settings.show_pipes
            || matches!(
                settings.tool,
                PlanTool::Insert | PlanTool::SelectMove | PlanTool::Focus | PlanTool::Annotate
            ))
    {
        let mut combined: Vec<DetectedPipe> = patch
            .pipes
            .iter()
            .filter(|p| get_layer_state(p.effective_layer()).snappable)
            .map(|p| DetectedPipe {
                y: p.y,
                z: p.z,
                x_min: p.x_min.min(p.x_max),
                x_max: p.x_min.max(p.x_max),
                count: 0,
            })
            .collect();
        if rigging_st.snappable {
            let mut sh = DefaultHasher::new();
            patch.version.hash(&mut sh);
            settings.active_layer.hash(&mut sh);
            (settings.layer_options as u8).hash(&mut sh);
            let snap_key = sh.finish();
            if state.snappable_pipes_cache_key != Some(snap_key) {
                let free_fixtures: Vec<viz_core::Fixture> = snappable_fixtures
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
                state.cached_snappable_auto_pipes = detect_lighting_pipes(&free_fixtures);
                state.snappable_pipes_cache_key = Some(snap_key);
            }
            combined.extend(state.cached_snappable_auto_pipes.iter().cloned());
        }
        combined
    } else {
        Vec::new()
    };
    let preview_fix = if settings.tool == PlanTool::Insert {
        insert_entry.map(CatalogEntry::preview_fixture)
    } else {
        None
    };

    let snap_plan_object =
        |cam: &PlanCamera, screen_pos: egui::Pos2| -> ([f32; 2], Option<f32>, Option<&'static str>) {
            if !alt_held {
                // 1. Fixtures (exact center + real Z)
                if let Some((_, pos3)) =
                    pick_fixture_at(screen_pos, cam, rect, &snappable_fixtures, proj, 16.0)
                {
                    return (proj.project(pos3), Some(pos3[2]), Some("Fixture"));
                }
                // 2. Named Focus Points (exact center + Z)
                if let Some(fp_idx) = pick_focus_point_at(
                    screen_pos,
                    cam,
                    rect,
                    &interactive_focus_points,
                    proj,
                    14.0,
                ) {
                    let fp = &interactive_focus_points[fp_idx];
                    return (proj.project(fp.pos()), Some(fp.z), Some("Focus Pt"));
                }
                // 3. Explicit lighting pipes (endpoints, midpoint, or closest point + interpolated Z)
                let mut best_pipe: Option<([f32; 2], f32, f32)> = None;
                for p in &snappable_pipes {
                    let p0 = p.p0();
                    let p1 = p.p1();
                    let s0 = cam.world_to_screen(proj.project(p0), rect);
                    let s1 = cam.world_to_screen(proj.project(p1), rect);
                    let ab = s1 - s0;
                    let len_sq = ab.length_sq();
                    let t = if len_sq < 1e-4 {
                        0.0
                    } else {
                        ((screen_pos - s0).dot(ab) / len_sq).clamp(0.0, 1.0)
                    };
                    // Snap cleanly to endpoints or midpoint when close
                    let t_snap = if t < 0.08 {
                        0.0
                    } else if t > 0.92 {
                        1.0
                    } else if (t - 0.5).abs() < 0.06 {
                        0.5
                    } else {
                        t
                    };
                    let w3 = [
                        p0[0] + (p1[0] - p0[0]) * t_snap,
                        p0[1] + (p1[1] - p0[1]) * t_snap,
                        p0[2] + (p1[2] - p0[2]) * t_snap,
                    ];
                    let sp = cam.world_to_screen(proj.project(w3), rect);
                    let d = (sp - screen_pos).length();
                    if d <= 14.0 && best_pipe.is_none_or(|(_, _, bd)| d < bd) {
                        best_pipe = Some((proj.project(w3), w3[2], d));
                    }
                }
                if let Some((uv, z, _)) = best_pipe {
                    return (uv, Some(z), Some("Pipe"));
                }
                // 4. Auto-detected horizontal pipes (Top view)
                if proj == PlanProjection::Top {
                    let raw = cam.screen_to_world(screen_pos, rect);
                    if let Some((_, py, pz)) = snap_to_detected_pipe(raw, &detected_pipes, 0.25) {
                        return ([raw[0], py], Some(pz), Some("Pipe"));
                    }
                }
                // 5. Parametric draperies (endpoints or segment + trim Z)
                if proj == PlanProjection::Top {
                    let mut best_drap: Option<([f32; 2], f32, f32)> = None;
                    for d in &interactive_draperies {
                        let p0 = [d.x1, d.y1];
                        let p1 = [d.x2, d.y2];
                        let s0 = cam.world_to_screen(p0, rect);
                        let s1 = cam.world_to_screen(p1, rect);
                        let ab = s1 - s0;
                        let len_sq = ab.length_sq();
                        let t = if len_sq < 1e-4 {
                            0.0
                        } else {
                            ((screen_pos - s0).dot(ab) / len_sq).clamp(0.0, 1.0)
                        };
                        let t_snap = if t < 0.08 {
                            0.0
                        } else if t > 0.92 {
                            1.0
                        } else {
                            t
                        };
                        let uv = [
                            p0[0] + (p1[0] - p0[0]) * t_snap,
                            p0[1] + (p1[1] - p0[1]) * t_snap,
                        ];
                        let sp = cam.world_to_screen(uv, rect);
                        let dist = (sp - screen_pos).length();
                        if dist <= 13.0 && best_drap.is_none_or(|(_, _, bd)| dist < bd) {
                            best_drap = Some((uv, d.z_top, dist));
                        }
                    }
                    if let Some((uv, z, _)) = best_drap {
                        return (uv, Some(z), Some("Drapery"));
                    }
                }
                // 6. Stage corners, center (0, 0), and User Origin in Top view
                if proj == PlanProjection::Top && patch.stage.enabled {
                    let hw = patch.stage.width * 0.5;
                    let hd = patch.stage.depth * 0.5;
                    for corner in [
                        [-hw, -hd],
                        [hw, -hd],
                        [hw, hd],
                        [-hw, hd],
                        [0.0, -hd],
                        [0.0, hd],
                        [0.0, 0.0],
                        patch.stage.user_origin,
                    ] {
                        let sp = cam.world_to_screen(corner, rect);
                        if (sp - screen_pos).length() <= 12.0 {
                            return (corner, Some(0.0), Some("Stage"));
                        }
                    }
                }
            }
            (resolve_point(cam, screen_pos), None, None)
        };

    // Keyboard shortcuts when not editing a text input (Esc clear, Ctrl+A select all, Ctrl+D duplicate, Del remove plot-only)
    if !ui.ctx().egui_wants_keyboard_input() {
        let (esc_pressed, select_all, dup_pressed, del_pressed) = ui.input(|i| {
            (
                i.key_pressed(egui::Key::Escape),
                i.modifiers.command && i.key_pressed(egui::Key::A),
                i.modifiers.command && i.key_pressed(egui::Key::D),
                i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace),
            )
        });
        if esc_pressed {
            state.setting_user_origin = false;
            if state.underlay_calib.is_some() {
                state.underlay_calib = None;
            } else if state.insert_anchor.is_some() {
                state.insert_anchor = None;
            } else if state.pipe_insert_anchor.is_some() {
                state.pipe_insert_anchor = None;
            } else if state.drapery_insert_anchor.is_some() {
                state.drapery_insert_anchor = None;
            } else if state.scenery_anchor.is_some() {
                state.scenery_anchor = None;
            } else if state.av_anchor.is_some() {
                state.av_anchor = None;
            } else if state.focus_spread_anchor.is_some() {
                state.focus_spread_anchor = None;
                state.focus_preview.clear();
            } else if state.focus_create_mode {
                state.focus_create_mode = false;
            } else if !state.annotate_points.is_empty() {
                state.annotate_points.clear();
            } else {
                selected_fixtures.clear();
                state.marquee = None;
                state.focus_preview.clear();
                action = Some(PlanAction::ClearSelection);
            }
        } else if select_all {
            *selected_fixtures = interactive_fixtures.iter().map(|f| f.id.clone()).collect();
            state.focus_spread_anchor = None;
        } else if !selected_fixtures.is_empty() {
            if dup_pressed {
                action = Some(PlanAction::DuplicateSelected {
                    fixture_ids: selected_fixtures.clone(),
                });
            } else if del_pressed {
                action = Some(PlanAction::DeleteSelected {
                    fixture_ids: selected_fixtures.clone(),
                });
            }
        } else if del_pressed {
            if let Some(duid) = selected_drapery {
                action = Some(PlanAction::DeleteDrapery {
                    uid: duid.to_string(),
                });
            } else if let Some(fp_uid) = selected_focus_point {
                action = Some(PlanAction::DeleteFocusPoint {
                    uid: fp_uid.to_string(),
                });
            } else if let Some(ann_uid) = selected_annotation {
                action = Some(PlanAction::DeleteAnnotation {
                    uid: ann_uid.to_string(),
                });
            } else if let Some(so_uid) = selected_scene_object {
                if patch.scene_objects.iter().any(|o| o.uid == so_uid && !o.locked) {
                    action = Some(PlanAction::DeleteSceneObject {
                        uid: so_uid.to_string(),
                    });
                }
            }
        }
    }

    // Middle/secondary drag or Space+primary drag always pans
    if response.dragged_by(egui::PointerButton::Middle)
        || response.dragged_by(egui::PointerButton::Secondary)
        || (space_held && response.dragged_by(egui::PointerButton::Primary))
    {
        camera.pan_px(response.drag_delta());
    } else if state.setting_user_origin {
        if response.clicked_by(egui::PointerButton::Secondary) {
            state.setting_user_origin = false;
        } else if response.clicked_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let pt = resolve_point(camera, pos);
                state.setting_user_origin = false;
                action = Some(PlanAction::SetUserOrigin { origin: pt });
            }
        }
    } else if let Some(calib) = state.underlay_calib {
        let active_ul = selected_underlay_uid
            .and_then(|uid| patch.underlays.iter().find(|u| u.uid == uid))
            .or_else(|| {
                patch
                    .underlays
                    .iter()
                    .find(|u| u.visible && plane_matches_proj(u.plane, proj))
            })
            .or_else(|| patch.underlays.first());
        if response.clicked_by(egui::PointerButton::Secondary) {
            state.underlay_calib = None;
        } else if let UnderlayCalibMode::Move {
            grab_world,
            start_origin,
            ..
        } = calib
        {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let grab = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    let orig = active_ul.map(|u| u.origin).unwrap_or([0.0, 0.0]);
                    state.underlay_calib = Some(UnderlayCalibMode::Move {
                        grab_world: Some(grab),
                        start_origin: orig,
                        snap_x: None,
                        snap_y: None,
                    });
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let (Some(grab), Some(pos)) = (grab_world, response.interact_pointer_pos()) {
                    let mut cur = camera.screen_to_world(pos, rect);
                    if shift_held {
                        if (cur[0] - grab[0]).abs() >= (cur[1] - grab[1]).abs() {
                            cur[1] = grab[1];
                        } else {
                            cur[0] = grab[0];
                        }
                    }
                    let (snapped, gx, gy) = snap_underlay_anchor(
                        cur,
                        &patch.stage,
                        settings.snap,
                        camera.pixels_per_meter,
                        alt_held,
                    );
                    let next_origin = [
                        start_origin[0] + (snapped[0] - grab[0]),
                        start_origin[1] + (snapped[1] - grab[1]),
                    ];
                    state.underlay_calib = Some(UnderlayCalibMode::Move {
                        grab_world: Some(grab),
                        start_origin,
                        snap_x: gx,
                        snap_y: gy,
                    });
                    action = Some(PlanAction::UnderlayMove {
                        origin: next_origin,
                        commit: false,
                    });
                }
            } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                if let Some(ul) = active_ul {
                    action = Some(PlanAction::UnderlayMove {
                        origin: ul.origin,
                        commit: true,
                    });
                }
                state.underlay_calib = Some(UnderlayCalibMode::Move {
                    grab_world: None,
                    start_origin: [0.0, 0.0],
                    snap_x: None,
                    snap_y: None,
                });
            }
        } else if let UnderlayCalibMode::ExtractSectionCrop { p1 } = calib {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    state.underlay_calib =
                        Some(UnderlayCalibMode::ExtractSectionCrop { p1: Some(pt) });
                }
            } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                if let (Some(a), Some(pos)) = (p1, response.interact_pointer_pos()) {
                    let b = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    state.underlay_calib = None;
                    if (b[0] - a[0]).abs() > 0.05 && (b[1] - a[1]).abs() > 0.05 {
                        action = Some(PlanAction::UnderlayExtractCrop { p1: a, p2: b });
                    }
                }
            } else if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    match p1 {
                        None => {
                            state.underlay_calib =
                                Some(UnderlayCalibMode::ExtractSectionCrop { p1: Some(pt) });
                        }
                        Some(a) => {
                            state.underlay_calib = None;
                            if (pt[0] - a[0]).abs() > 0.05 && (pt[1] - a[1]).abs() > 0.05 {
                                action = Some(PlanAction::UnderlayExtractCrop { p1: a, p2: pt });
                            }
                        }
                    }
                }
            }
        } else if let UnderlayCalibMode::ExcludeArea { p1 } = calib {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    state.underlay_calib = Some(UnderlayCalibMode::ExcludeArea { p1: Some(pt) });
                }
            } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                if let (Some(a), Some(pos)) = (p1, response.interact_pointer_pos()) {
                    let b = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    state.underlay_calib = None;
                    if (b[0] - a[0]).abs() > 0.05 && (b[1] - a[1]).abs() > 0.05 {
                        action = Some(PlanAction::UnderlayExcludeArea { p1: a, p2: b });
                    }
                }
            } else if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    match p1 {
                        None => {
                            state.underlay_calib =
                                Some(UnderlayCalibMode::ExcludeArea { p1: Some(pt) });
                        }
                        Some(a) => {
                            state.underlay_calib = None;
                            if (pt[0] - a[0]).abs() > 0.05 && (pt[1] - a[1]).abs() > 0.05 {
                                action = Some(PlanAction::UnderlayExcludeArea { p1: a, p2: pt });
                            }
                        }
                    }
                }
            }
        } else if let UnderlayCalibMode::SelectFixtureExample { p1 } = calib {
            if response.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    state.underlay_calib =
                        Some(UnderlayCalibMode::SelectFixtureExample { p1: Some(pt) });
                }
            } else if response.drag_stopped_by(egui::PointerButton::Primary) {
                if let (Some(a), Some(pos)) = (p1, response.interact_pointer_pos()) {
                    let b = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    state.underlay_calib = None;
                    if (b[0] - a[0]).abs() > 0.05 && (b[1] - a[1]).abs() > 0.05 {
                        action = Some(PlanAction::UnderlayDetectShapeExample { p1: a, p2: b });
                    }
                }
            } else if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let pt = query_osnap(camera, pos)
                        .map(|h| h.world)
                        .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                    match p1 {
                        None => {
                            state.underlay_calib =
                                Some(UnderlayCalibMode::SelectFixtureExample { p1: Some(pt) });
                        }
                        Some(a) => {
                            state.underlay_calib = None;
                            if (pt[0] - a[0]).abs() > 0.05 && (pt[1] - a[1]).abs() > 0.05 {
                                action =
                                    Some(PlanAction::UnderlayDetectShapeExample { p1: a, p2: pt });
                            }
                        }
                    }
                }
            }
        } else if response.clicked_by(egui::PointerButton::Primary) {
            if let Some(pos) = response.interact_pointer_pos() {
                let pt = query_osnap(camera, pos)
                    .map(|h| h.world)
                    .unwrap_or_else(|| camera.screen_to_world(pos, rect));
                match calib {
                    UnderlayCalibMode::SetOrigin => {
                        state.underlay_calib = None;
                        action = Some(PlanAction::UnderlaySetOrigin { point: pt });
                    }
                    UnderlayCalibMode::CalibrateScale { p1: None } => {
                        state.underlay_calib =
                            Some(UnderlayCalibMode::CalibrateScale { p1: Some(pt) });
                    }
                    UnderlayCalibMode::CalibrateScale { p1: Some(p1) } => {
                        state.underlay_calib = None;
                        action = Some(PlanAction::UnderlayCalibratePoints { p1, p2: pt });
                    }
                    UnderlayCalibMode::AlignHorizontal { p1: None } => {
                        state.underlay_calib =
                            Some(UnderlayCalibMode::AlignHorizontal { p1: Some(pt) });
                    }
                    UnderlayCalibMode::AlignHorizontal { p1: Some(p1) } => {
                        state.underlay_calib = None;
                        action = Some(PlanAction::UnderlayAlignHorizontal { p1, p2: pt });
                    }
                    UnderlayCalibMode::Move { .. }
                    | UnderlayCalibMode::ExtractSectionCrop { .. }
                    | UnderlayCalibMode::ExcludeArea { .. }
                    | UnderlayCalibMode::SelectFixtureExample { .. } => {}
                }
            }
        }
    } else {
        {
            let ctx = ToolDispatchCtx {
                ui,
                response: &response,
                rect,
                camera,
                settings,
                state,
                patch,
                scene_assets,
                insert_entry,
                preview_fix: preview_fix.as_ref(),
                selected_fixtures,
                proj,
                proj_str,
                alt_held,
                shift_held,
                multi_mod,
                rigging_st,
                ann_st,
                scenery_st,
                interactive_fixtures: &interactive_fixtures,
                snappable_fixtures: &snappable_fixtures,
                interactive_pipes: &interactive_pipes,
                snappable_pipes: &snappable_pipes,
                interactive_draperies: &interactive_draperies,
                interactive_focus_points: &interactive_focus_points,
                interactive_annotations: &interactive_annotations,
                interactive_scene_objects: &interactive_scene_objects,
                detected_pipes: &detected_pipes,
                get_layer_state: &get_layer_state,
                resolve_point: &resolve_point,
                snap_plan_object: &snap_plan_object,
            };
            action = match settings.tool {
                PlanTool::SelectMove => select_move::handle_select_move(ctx),
                PlanTool::Insert
                | PlanTool::InsertPipe
                | PlanTool::InsertDrapery
                | PlanTool::Number
                | PlanTool::InsertStageDeck
                | PlanTool::InsertScenery
                | PlanTool::InsertAV => insert::handle_insert_tools(ctx),
                PlanTool::Focus | PlanTool::Ruler | PlanTool::Annotate => {
                    focus_measure::handle_focus_measure_tools(ctx)
                }
            };
        }
    }

    // Zoom (wheel + touchpad pinch)
    if response.hovered() {
        let (scroll, zoom_delta, modifiers, pointer) = ui.input(|i| {
            (
                i.smooth_scroll_delta,
                i.zoom_delta(),
                i.modifiers,
                i.pointer.hover_pos(),
            )
        });
        let anchor = pointer.unwrap_or_else(|| rect.center());
        if (zoom_delta - 1.0).abs() > 1e-4 {
            camera.zoom_at(zoom_delta, anchor, rect);
        } else if scroll.length_sq() > 1e-4 {
            if modifiers.shift {
                camera.pan_px(scroll);
            } else if scroll.y.abs() > 0.01 {
                let factor = (scroll.y * 0.0025).exp();
                camera.zoom_at(factor, anchor, rect);
            }
        }
    }

    render::draw_plan_canvas(
        ui,
        outer_rect,
        rect,
        response,
        camera,
        settings,
        state,
        patch,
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
        proj,
        proj_str,
        alt_held,
        shift_held,
        canvas_hovered,
        canvas_hover_pos,
        &layer_order,
        underlay_st,
        stage_st,
        scenery_st,
        rigging_st,
        ann_st,
        &snappable_pipes,
        &detected_pipes,
        preview_fix.as_ref(),
        &get_layer_state,
        &resolve_point,
        &snap_plan_object,
    );

    action
}

pub(super) fn snap_deck_edge_2d(
    pt: [f32; 2],
    size: [f32; 3],
    angle_deg: f32,
    objects: &[viz_core::SceneObject],
) -> [f32; 2] {
    let (s, c) = angle_deg.to_radians().sin_cos();
    let new_w = (size[0] * c.abs() + size[1] * s.abs()).max(0.1);
    let new_d = (size[0] * s.abs() + size[1] * c.abs()).max(0.1);
    let mut best_x = pt[0];
    let mut best_dx = 0.25_f32;
    let mut best_y = pt[1];
    let mut best_dy = 0.25_f32;
    for obj in objects {
        if !obj.visible || obj.primitive != "stage_deck" {
            continue;
        }
        let (os, oc) = obj.rotation[2].to_radians().sin_cos();
        let ow = (obj.size[0] * oc.abs() + obj.size[1] * os.abs()).max(0.1);
        let od = (obj.size[0] * os.abs() + obj.size[1] * oc.abs()).max(0.1);
        let y_overlap = (pt[1] - obj.position[1]).abs() <= 0.5 * (new_d + od) + 0.15;
        let x_overlap = (pt[0] - obj.position[0]).abs() <= 0.5 * (new_w + ow) + 0.15;
        if y_overlap {
            for sign in [-1.0_f32, 1.0] {
                let target_x = obj.position[0] + sign * 0.5 * (ow + new_w);
                let dist = (pt[0] - target_x).abs();
                if dist < best_dx {
                    best_dx = dist;
                    best_x = target_x;
                }
            }
            let dist_ax = (pt[0] - obj.position[0]).abs();
            if dist_ax < best_dx {
                best_dx = dist_ax;
                best_x = obj.position[0];
            }
        }
        if x_overlap {
            for sign in [-1.0_f32, 1.0] {
                let target_y = obj.position[1] + sign * 0.5 * (od + new_d);
                let dist = (pt[1] - target_y).abs();
                if dist < best_dy {
                    best_dy = dist;
                    best_y = target_y;
                }
            }
            let dist_ay = (pt[1] - obj.position[1]).abs();
            if dist_ay < best_dy {
                best_dy = dist_ay;
                best_y = obj.position[1];
            }
        }
    }
    [best_x, best_y]
}
