//! Interactive 2D lighting plan input handling, snapping, and tool state machine.

use super::*;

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
        match settings.tool {
            PlanTool::SelectMove => {
                if response.drag_started_by(egui::PointerButton::Primary) {
                    if let Some(pos) = response.interact_pointer_pos() {
                        if let Some((fid, orig_pos)) = pick_fixture_at_preferring(
                            pos,
                            camera,
                            rect,
                            &interactive_fixtures,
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
                            &interactive_focus_points,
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
                            pick_explicit_pipe_at(pos, camera, rect, &interactive_pipes, proj)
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
                            pick_drapery_at(pos, camera, rect, &interactive_draperies, proj)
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
                            &interactive_annotations,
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
                            &interactive_scene_objects,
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
                                    &snappable_fixtures,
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
                            pick_fixtures_in_rect(mrect, camera, rect, &interactive_fixtures, proj);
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
                            snap_to_detected_pipe(raw, &detected_pipes, 0.30)
                        {
                            let pipe = &detected_pipes[pidx];
                            if !multi_mod {
                                selected_fixtures.clear();
                            }
                            for f in &interactive_fixtures {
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
                            &interactive_fixtures,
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
                                        &interactive_focus_points,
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
                                            &interactive_pipes,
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
                                                &interactive_draperies,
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
                                                &interactive_annotations,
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
                                                &interactive_scene_objects,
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
            }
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
                                snap_to_explicit_pipe(aligned, &snappable_pipes, 0.25)
                            {
                                aligned = snapped_xy;
                                insert_z = pz;
                            } else if let Some((_, py, pz)) =
                                snap_to_detected_pipe(aligned, &detected_pipes, 0.22)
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
                                        let yaw_deg = (dy.atan2(dx)
                                            - std::f32::consts::FRAC_PI_2)
                                            .to_degrees();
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
                                    let positions =
                                        distribute_line_positions(anchor, world_pos, count);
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
                            pick_fixture_at(pos, camera, rect, &interactive_fixtures, proj, 22.0)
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
                            (state.deck_grid_nx.clamp(1, 8), state.deck_grid_ny.clamp(1, 8))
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
                                            [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1]), state.scenery_z],
                                            [0.0, 0.0, yaw],
                                            [len, state.scenery_size[1].max(0.05), state.scenery_size[2].max(0.2)],
                                        )
                                    }
                                    SceneryInsertKind::Box | SceneryInsertKind::Plane => (
                                        [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1]), state.scenery_z],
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
                        if state.av_mode == SceneryInsertMode::TwoPoint
                            && kind.supports_two_point()
                        {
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
                                    position: [0.5 * (p0[0] + p1[0]), 0.5 * (p0[1] + p1[1]), state.av_z],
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
                            snap_to_detected_pipe(raw, &detected_pipes, 0.30)
                        {
                            let pipe = &detected_pipes[pidx];
                            if !multi_mod {
                                selected_fixtures.clear();
                            }
                            for f in &interactive_fixtures {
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
                                            &interactive_fixtures,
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
                                    &interactive_fixtures,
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
                                &interactive_focus_points,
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
                                &interactive_fixtures,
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
                                &interactive_fixtures,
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
                            pick_fixture_at(pos, camera, rect, &snappable_fixtures, proj, 16.0)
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
