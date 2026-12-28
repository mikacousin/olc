//! 2D CAD plan viewport wrapper and action dispatch.

use crate::plan_view::PlanUnderlayDrawItem;
use crate::*;

impl VizApp {
    pub(crate) fn plan_2d(&mut self, ui: &mut egui::Ui) {
        self.plan_2d_with_projection(ui, self.plan_settings.projection, false);
    }

    pub(crate) fn plan_2d_with_projection(
        &mut self,
        ui: &mut egui::Ui,
        proj: PlanProjection,
        compact_hud: bool,
    ) {
        let cam_idx = Self::projection_idx(proj);
        self.poll_scene_model_picker();
        self.plan_settings.page_paper = self.export.paper;
        self.plan_settings.page_scale_denom = match self.export.scale {
            ExportScale::Auto => None,
            ExportScale::Fixed(d) => Some(d),
        };
        let patch = self.source.patch();
        // Poll async file picker for underlay import
        if let Some(rx) = &self.underlay.pick_rx {
            if let Ok(picked) = rx.try_recv() {
                self.underlay.pick_rx = None;
                if let Some(path) = picked {
                    if let Some(parent) = path.parent() {
                        self.export.last_dir = Some(parent.to_path_buf());
                    }
                    let path_str = path.to_string_lossy().into_owned();
                    let is_vec = is_cad_vector_path(&path_str);
                    let uid = format!(
                        "ul_{}",
                        std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map_or(1, |d| d.as_millis() % 10_000_000)
                    );
                    let name = path
                        .file_stem()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Plan")
                        .to_string();
                    let plane = match proj {
                        PlanProjection::Top => viz_core::UnderlayPlane::Top,
                        PlanProjection::Front => viz_core::UnderlayPlane::Front,
                        PlanProjection::Side => viz_core::UnderlayPlane::Side,
                    };
                    let ul = viz_core::PlanUnderlay {
                        uid: uid.clone(),
                        name,
                        path: path_str,
                        page: 1,
                        dpi: 200,
                        plane,
                        elevation: 0.0,
                        origin: [0.0, 0.0],
                        scale_x: if is_vec { 1.0 } else { 0.01 },
                        scale_y: if is_vec { 1.0 } else { 0.01 },
                        rotation_deg: 0.0,
                        flip_x: false,
                        crop: None,
                        exclude_crops: Vec::new(),
                        invert: !is_vec && !self.plan_settings.paper_theme,
                        grayscale: !is_vec,
                        hidden_dxf_layers: Vec::new(),
                        visible: true,
                        visible_in_3d: true,
                        opacity_3d: 0.55,
                    };
                    self.underlay.selected_uid = Some(uid.clone());
                    self.underlay.auto_fit_uid = Some(uid);
                    self.upsert_underlay(ul);
                }
            }
        }
        // Sync underlay texture / vector cache with current patch config
        let loaded_infos = self.underlay.rt.sync(ui.ctx(), &patch.underlays);
        if let Some(fit_uid) = self.underlay.auto_fit_uid.clone() {
            if let Some(mut ul) = patch.underlays.iter().find(|u| u.uid == fit_uid).cloned() {
                for info in &loaded_infos {
                    let matched = match info {
                        UnderlayLoadInfo::Raster { path, .. } => path == &ul.path,
                        UnderlayLoadInfo::Vector { path, .. } => path == &ul.path,
                    };
                    if matched {
                        let s = match info {
                            UnderlayLoadInfo::Raster { width, .. } => {
                                initial_scale_for_stage(*width, patch.stage.width)
                            }
                            UnderlayLoadInfo::Vector {
                                meters_per_unit,
                                default_hidden_layers,
                                path: _,
                            } => {
                                ul.hidden_dxf_layers.clone_from(default_hidden_layers);
                                *meters_per_unit
                            }
                        };
                        ul.scale_x = s;
                        ul.scale_y = s;
                        self.upsert_underlay(ul);
                        self.underlay.auto_fit_uid = None;
                        break;
                    }
                }
            }
        }
        let patch = self.source.patch();
        let underlay_draws: Vec<PlanUnderlayDrawItem> = patch
            .underlays
            .iter()
            .map(|ul| {
                let base_ink = if ul.invert {
                    if self.plan_settings.paper_theme {
                        egui::Color32::from_rgb(195, 200, 210)
                    } else {
                        egui::Color32::from_rgb(45, 50, 58)
                    }
                } else if self.plan_settings.paper_theme {
                    egui::Color32::from_rgb(70, 74, 82)
                } else {
                    egui::Color32::from_rgb(150, 158, 175)
                };
                let dxf_gpu = if is_cad_vector_path(&ul.path) {
                    self.underlay.rt.sync_dxf_display_list(
                        ul,
                        self.plan_settings.paper_theme,
                        base_ink,
                    )
                } else {
                    None
                };
                let raster = if is_cad_vector_path(&ul.path) {
                    None
                } else {
                    self.underlay.rt.texture_for(&ul.uid)
                };
                PlanUnderlayDrawItem {
                    uid: ul.uid.clone(),
                    raster,
                    dxf_gpu,
                }
            })
            .collect();
        let raw_scenery = self.source.scenery();
        let scene_assets = self.source.scene_assets();
        let scenery = if patch.scene_objects.is_empty() {
            raw_scenery
        } else {
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let mut h = DefaultHasher::new();
            (Arc::as_ptr(&raw_scenery) as usize).hash(&mut h);
            raw_scenery.len().hash(&mut h);
            self.source.scene_assets_hash().hash(&mut h);
            patch.scene_objects.len().hash(&mut h);
            for obj in &patch.scene_objects {
                obj.uid.hash(&mut h);
                obj.visible.hash(&mut h);
                obj.primitive.hash(&mut h);
                obj.asset_id.hash(&mut h);
                for f in obj
                    .position
                    .iter()
                    .chain(obj.rotation.iter())
                    .chain(obj.scale.iter())
                    .chain(obj.size.iter())
                    .chain(obj.color.iter())
                {
                    f.to_bits().hash(&mut h);
                }
            }
            let key = h.finish().max(1);
            match &self.render3d.scenery_2d_cache {
                Some((k, cached)) if *k == key => Arc::clone(cached),
                _ => {
                    let mut combined = (*raw_scenery).clone();
                    for obj in &patch.scene_objects {
                        if obj.visible
                            && !matches!(obj.primitive.as_str(), "stage_deck" | "stairs" | "ramp")
                        {
                            if let Some(mesh) =
                                obj.materialize_world_mesh(scene_assets.get(&obj.asset_id))
                            {
                                combined.push(mesh);
                            }
                        }
                    }
                    let arc = Arc::new(combined);
                    self.render3d.scenery_2d_cache = Some((key, Arc::clone(&arc)));
                    arc
                }
            }
        };
        let fixture_models = self.source.fixture_models();
        let resolved = if self.plan_settings.show_live_fill {
            evaluate_fixtures(&patch, self.start_time.elapsed().as_secs_f32(), |u| {
                self.source.universe(u)
            })
        } else {
            Vec::new()
        };
        let insert_entry = patch
            .catalog
            .get(self.insert_catalog_idx)
            .or_else(|| patch.catalog.first());
        let dwg_preview: Vec<crate::dwg_detect::DetectedFixture3D> = self
            .underlay
            .dwg_discovery_dialog
            .as_ref()
            .filter(|dlg| {
                matches!(
                    dlg.step,
                    crate::dwg_detect::DwgWizardStep::ReviewFixtures
                        | crate::dwg_detect::DwgWizardStep::ConfirmImport
                )
            })
            .map(|dlg| {
                dlg.groups
                    .iter()
                    .enumerate()
                    .filter(|(i, g)| {
                        g.enabled && dlg.inspected_group_idx.is_none_or(|idx| idx == *i)
                    })
                    .flat_map(|(_, g)| g.fixtures.iter().cloned())
                    .collect()
            })
            .unwrap_or_default();
        let dwg_pipes_preview: Vec<crate::dwg_detect::DetectedPipe3D> = self
            .underlay
            .dwg_discovery_dialog
            .as_ref()
            .filter(|dlg| {
                dlg.create_pipes
                    && matches!(
                        dlg.step,
                        crate::dwg_detect::DwgWizardStep::ReviewFixtures
                            | crate::dwg_detect::DwgWizardStep::ConfirmImport
                    )
            })
            .map(|dlg| dlg.pipes.clone())
            .unwrap_or_default();
        let dwg_draperies_preview: Vec<crate::dwg_detect::DetectedDrapery3D> = self
            .underlay
            .dwg_discovery_dialog
            .as_ref()
            .filter(|dlg| {
                dlg.create_draperies
                    && matches!(
                        dlg.step,
                        crate::dwg_detect::DwgWizardStep::ReviewFixtures
                            | crate::dwg_detect::DwgWizardStep::ConfirmImport
                    )
            })
            .map(|dlg| dlg.draperies.clone())
            .unwrap_or_default();
        let dwg_section_overlay = self
            .underlay
            .dwg_discovery_dialog
            .as_ref()
            .filter(|dlg| {
                dlg.use_section_view && dlg.step == crate::dwg_detect::DwgWizardStep::SectionHeight
            })
            .and_then(|dlg| dlg.section_alignment.as_ref());
        let mut settings_for_view = self.plan_settings.clone();
        settings_for_view.projection = proj;
        let plan_action = show_plan_2d(
            ui,
            &mut self.plan_cameras[cam_idx],
            &settings_for_view,
            &mut self.plan_state,
            &crate::plan_view::PlanViewInput {
                patch: &patch,
                resolved: &resolved,
                scenery: &scenery,
                scene_assets: &scene_assets,
                fixture_models: &fixture_models,
                model_quality: self.render3d.model_quality,
                insert_entry,
                selected_pipe: self.selection.pipe_uid.as_deref(),
                selected_drapery: self.selection.drapery_uid.as_deref(),
                selected_focus_point: self.selection.focus_point_uid.as_deref(),
                selected_annotation: self.selection.annotation_uid.as_deref(),
                selected_scene_object: self.selection.scene_object_uid.as_deref(),
                selected_underlay_uid: self.underlay.selected_uid.as_deref(),
                underlay_rt: &self.underlay.rt,
                underlay_draws: &underlay_draws,
                dwg_preview: &dwg_preview,
                dwg_pipes_preview: &dwg_pipes_preview,
                dwg_draperies_preview: &dwg_draperies_preview,
                dwg_section_overlay,
            },
            &mut self.selection.fixtures,
            &mut self.plan_fit_requested[cam_idx],
        );
        if !self.selection.fixtures.is_empty() {
            self.clear_object_selection();
        }
        if let Some(action) = plan_action {
            match action {
                PlanAction::SetPositions { updates, commit } => {
                    self.source.apply_fixture_positions_local(&updates);
                    if self.batch_throttle_ok(commit) {
                        let cmds: Vec<VizCommand> =
                            updates
                                .into_iter()
                                .filter_map(|(fixture_id, position)| {
                                    patch.fixtures.iter().find(|f| f.id == fixture_id).and_then(
                                        |f| {
                                            self.build_fixture_update_cmd(
                                                f,
                                                Some(position),
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                                commit,
                                            )
                                        },
                                    )
                                })
                                .collect();
                        self.send_batch("Move Fixtures", cmds);
                    }
                }
                PlanAction::SetFocus { updates, commit } => {
                    self.source.apply_fixture_focus_local(&updates);
                    self.send_focus_batch(&patch, &updates, commit);
                }
                PlanAction::InsertFixture {
                    position,
                    focus_point,
                    orientation,
                } => {
                    let entry = patch
                        .catalog
                        .get(self.insert_catalog_idx)
                        .or_else(|| patch.catalog.first());
                    let (mfr, model, mode, beam_angle, beam_ratio) = match entry {
                        Some(c) => (
                            c.manufacturer.clone(),
                            c.model.clone(),
                            (!c.mode.is_empty()).then(|| c.mode.clone()),
                            Some(c.beam_angle),
                            Some(c.beam_ratio),
                        ),
                        None => (
                            "Generic".to_string(),
                            "PAR 64 CP62 (MFL)".to_string(),
                            Some("8-bit".to_string()),
                            Some(11.0),
                            Some(2.18),
                        ),
                    };
                    self.source.send_command(VizCommand::PlotAdd {
                        manufacturer: mfr,
                        model,
                        mode,
                        label: None,
                        position,
                        focus_point,
                        focus_point_uid: None,
                        orientation,
                        beam_angle,
                        beam_ratio,
                        beam_rotation: None,
                        gel: None,
                        layer: self.active_layer_for_new_fixture(),
                        channel: None,
                    });
                }
                PlanAction::InsertFixturesBatch { positions } => {
                    if !positions.is_empty() {
                        let entry = patch
                            .catalog
                            .get(self.insert_catalog_idx)
                            .or_else(|| patch.catalog.first());
                        let (mfr, model, mode, beam_angle, beam_ratio) = match entry {
                            Some(c) => (
                                c.manufacturer.clone(),
                                c.model.clone(),
                                (!c.mode.is_empty()).then(|| c.mode.clone()),
                                Some(c.beam_angle),
                                Some(c.beam_ratio),
                            ),
                            None => (
                                "Generic".to_string(),
                                "PAR 64 CP62 (MFL)".to_string(),
                                Some("8-bit".to_string()),
                                Some(11.0),
                                Some(2.18),
                            ),
                        };
                        self.source.send_command(VizCommand::PlotAddBatch {
                            manufacturer: mfr,
                            model,
                            mode,
                            positions,
                            beam_angle,
                            beam_ratio,
                            gel: None,
                            layer: self.active_layer_for_new_fixture(),
                        });
                    }
                }
                PlanAction::InsertPipe {
                    p0,
                    p1,
                    kind,
                    truss_width,
                    arc_radius,
                    arc_start_deg,
                    arc_sweep_deg,
                    ladder_height,
                    rung_count,
                    color,
                } => {
                    let idx = patch.pipes.len() + 1;
                    self.source.send_command(VizCommand::PipeAdd {
                        name: Some(format!("{} {idx}", kind.short_badge())),
                        x_min: p0[0],
                        x_max: p1[0],
                        y: p0[1],
                        z: p0[2],
                        y2: ((p1[1] - p0[1]).abs() > 1e-4).then_some(p1[1]),
                        z2: ((p1[2] - p0[2]).abs() > 1e-4).then_some(p1[2]),
                        layer: Some(self.active_layer_or_default(viz_core::LAYER_RIGGING, &patch)),
                        kind: Some(kind),
                        truss_width: Some(truss_width),
                        truss_height: Some(truss_width),
                        bay_length: None,
                        arc_radius: Some(arc_radius),
                        arc_start_deg: Some(arc_start_deg),
                        arc_sweep_deg: Some(arc_sweep_deg),
                        rung_count: Some(rung_count),
                        ladder_height: Some(ladder_height),
                        color: (!color.is_empty()).then_some(color),
                    });
                    self.plan_settings.show_pipes = true;
                }
                PlanAction::InsertDrapery {
                    x1,
                    y1,
                    x2,
                    y2,
                    kind,
                    z_top,
                    height,
                    pleated,
                    color,
                    opacity,
                    mirror_pair,
                } => {
                    let idx = patch.draperies.len() + 1;
                    let layer = if self.plan_settings.active_layer == viz_core::LAYER_DRAPERY {
                        None
                    } else {
                        patch
                            .effective_layers()
                            .iter()
                            .find(|l| {
                                l.id == self.plan_settings.active_layer && !l.locked && !l.builtin
                            })
                            .map(|l| l.id.clone())
                    };
                    let base_name = if mirror_pair {
                        format!("{} SL {idx}", kind.label())
                    } else {
                        format!("{} {idx}", kind.label())
                    };
                    let mut cmds = vec![VizCommand::DraperyAdd {
                        name: Some(base_name),
                        kind: Some(kind),
                        x1,
                        y1,
                        x2,
                        y2,
                        z_top: Some(z_top),
                        height: Some(height),
                        pleated: Some(pleated),
                        pleat_depth: None,
                        opening: None,
                        color: Some(color.clone()),
                        opacity: Some(opacity),
                        layer: layer.clone(),
                    }];
                    if mirror_pair {
                        cmds.push(VizCommand::DraperyAdd {
                            name: Some(format!("{} SR {idx}", kind.label())),
                            kind: Some(kind),
                            x1: -x2,
                            y1: y2,
                            x2: -x1,
                            y2: y1,
                            z_top: Some(z_top),
                            height: Some(height),
                            pleated: Some(pleated),
                            pleat_depth: None,
                            opening: None,
                            color: Some(color),
                            opacity: Some(opacity),
                            layer,
                        });
                    }
                    self.send_batch("Insert Drapery", cmds);
                    self.plan_settings.show_drapery = true;
                }
                PlanAction::SelectDrapery { uid } => {
                    self.clear_object_selection();
                    self.selection.drapery_uid = uid;
                }
                PlanAction::MoveDrapery {
                    uid,
                    x1,
                    y1,
                    x2,
                    y2,
                    commit,
                } => {
                    self.selection.drapery_uid = Some(uid.clone());
                    self.selection.pipe_uid = None;
                    if let Some(mut cur) = patch.draperies.iter().find(|d| d.uid == uid).cloned() {
                        cur.x1 = x1;
                        cur.y1 = y1;
                        cur.x2 = x2;
                        cur.y2 = y2;
                        self.source.apply_drapery_local(cur);
                    }
                    self.send_throttled(
                        VizCommand::DraperyUpdate {
                            uid,
                            name: None,
                            kind: None,
                            x1: Some(x1),
                            y1: Some(y1),
                            x2: Some(x2),
                            y2: Some(y2),
                            z_top: None,
                            height: None,
                            pleated: None,
                            pleat_depth: None,
                            opening: None,
                            color: None,
                            opacity: None,
                            layer: None,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::DeleteDrapery { uid } => {
                    self.source.apply_drapery_delete_local(&uid);
                    self.source.send_command(VizCommand::DraperyDelete { uid });
                    self.selection.drapery_uid = None;
                    self.oip.drapery_synced_uid = None;
                }
                PlanAction::InsertFocusPoint { pos } => {
                    let next_name = format!("FP {}", patch.focus_points.len() + 1);
                    self.source.send_command(VizCommand::FocusPointAdd {
                        name: Some(next_name),
                        x: pos[0],
                        y: pos[1],
                        z: pos[2].max(0.0),
                        radius: None,
                        color: None,
                        layer: Some(viz_core::LAYER_LIGHTING.to_string()),
                    });
                }
                PlanAction::SelectFocusPoint { uid } => {
                    self.clear_object_selection();
                    self.selection.focus_point_uid = uid;
                }
                PlanAction::MoveFocusPoint { uid, pos, commit } => {
                    self.selection.focus_point_uid = Some(uid.clone());
                    self.selection.pipe_uid = None;
                    self.selection.drapery_uid = None;
                    if let Some(mut cur) =
                        patch.focus_points.iter().find(|fp| fp.uid == uid).cloned()
                    {
                        cur.x = pos[0];
                        cur.y = pos[1];
                        cur.z = pos[2].max(0.0);
                        self.source.apply_focus_point_local(cur);
                    }
                    self.send_throttled(
                        VizCommand::FocusPointUpdate {
                            uid,
                            name: None,
                            x: Some(pos[0]),
                            y: Some(pos[1]),
                            z: Some(pos[2].max(0.0)),
                            radius: None,
                            color: None,
                            layer: None,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::DeleteFocusPoint { uid } => {
                    self.source.apply_focus_point_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::FocusPointDelete { uid });
                    self.selection.focus_point_uid = None;
                    self.oip.fp_synced_uid = None;
                }
                PlanAction::SelectSceneObject { uid } => {
                    self.clear_object_selection();
                    self.selection.scene_object_uid = uid;
                }
                PlanAction::MoveSceneObject {
                    uid,
                    position,
                    commit,
                } => {
                    self.selection.scene_object_uid = Some(uid.clone());
                    if let Some(mut obj) =
                        patch.scene_objects.iter().find(|o| o.uid == uid).cloned()
                    {
                        obj.position = position;
                        self.source.apply_scene_object_local(obj);
                    }
                    self.send_throttled(
                        VizCommand::UpdateSceneObject {
                            uid,
                            name: None,
                            kind: None,
                            position: Some(position),
                            rotation: None,
                            scale: None,
                            size: None,
                            color: None,
                            material: None,
                            layer: None,
                            visible: None,
                            locked: None,
                            skirt: None,
                            railings: None,
                            step_count: None,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::DeleteSceneObject { uid } => {
                    self.source.apply_scene_object_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::DeleteSceneObject { uid });
                    self.selection.scene_object_uid = None;
                    self.oip.scene_obj_synced_uid = None;
                }
                PlanAction::InsertStageDeck {
                    kind,
                    position,
                    size,
                    rotation_z,
                    skirt,
                    grid_nx,
                    grid_ny,
                } => {
                    let (s, c) = rotation_z.to_radians().sin_cos();
                    let w = size[0];
                    let d = size[1];
                    let mut cmds = Vec::new();
                    for ix in 0..grid_nx.max(1) {
                        for iy in 0..grid_ny.max(1) {
                            let ox = (ix as f32) * w;
                            let oy = (iy as f32) * d;
                            let px = position[0] + ox * c - oy * s;
                            let py = position[1] + ox * s + oy * c;
                            cmds.push(VizCommand::CreateSceneObject {
                                name: format!("Stage {}", kind.label()),
                                kind: kind.kind().to_string(),
                                primitive: kind.primitive().to_string(),
                                asset_id: String::new(),
                                position: [px, py, position[2]],
                                rotation: [0.0, 0.0, rotation_z],
                                scale: [1.0, 1.0, 1.0],
                                size,
                                color: [0.45, 0.45, 0.48],
                                layer: viz_core::LAYER_DECKS.to_string(),
                                skirt: kind == StageDeckInsertKind::Deck && skirt,
                                railings: String::new(),
                                step_count: 0,
                            });
                        }
                    }
                    self.send_batch("Insert Stage Decks", cmds);
                }
                PlanAction::InsertScenery {
                    name,
                    kind,
                    primitive,
                    position,
                    rotation,
                    size,
                    color,
                    layer,
                } => {
                    self.source.send_command(VizCommand::CreateSceneObject {
                        name,
                        kind,
                        primitive,
                        asset_id: String::new(),
                        position,
                        rotation,
                        scale: [1.0, 1.0, 1.0],
                        size,
                        color,
                        layer: self.active_layer_or_default(&layer, &patch),
                        skirt: false,
                        railings: String::new(),
                        step_count: 0,
                    });
                }
                PlanAction::InsertAV {
                    name,
                    kind,
                    primitive,
                    position,
                    rotation,
                    size,
                    color,
                    step_count,
                    mirror_pair,
                } => {
                    let layer = self.active_layer_or_default(viz_core::LAYER_AV, &patch);
                    let do_mirror = mirror_pair && position[0].abs() > 0.2;
                    let first_name = if do_mirror {
                        format!("{name} {}", if position[0] < 0.0 { "SR" } else { "SL" })
                    } else {
                        name.clone()
                    };
                    let mut cmds = vec![VizCommand::CreateSceneObject {
                        name: first_name,
                        kind: kind.clone(),
                        primitive: primitive.clone(),
                        asset_id: String::new(),
                        position,
                        rotation,
                        scale: [1.0, 1.0, 1.0],
                        size,
                        color,
                        layer: layer.clone(),
                        skirt: false,
                        railings: String::new(),
                        step_count,
                    }];
                    if do_mirror {
                        let mirror_name =
                            format!("{name} {}", if position[0] < 0.0 { "SL" } else { "SR" });
                        cmds.push(VizCommand::CreateSceneObject {
                            name: mirror_name,
                            kind,
                            primitive,
                            asset_id: String::new(),
                            position: [-position[0], position[1], position[2]],
                            rotation: [rotation[0], rotation[1], -rotation[2]],
                            scale: [1.0, 1.0, 1.0],
                            size,
                            color,
                            layer,
                            skirt: false,
                            railings: String::new(),
                            step_count,
                        });
                    }
                    self.send_batch("Insert A/V", cmds);
                }
                PlanAction::LinkFixturesToFocusPoint {
                    fixture_ids,
                    focus_point_uid,
                    focus_pos,
                } => {
                    let cmds: Vec<VizCommand> = fixture_ids
                        .iter()
                        .filter_map(|fid| {
                            patch.fixtures.iter().find(|f| &f.id == fid).and_then(|f| {
                                self.build_fixture_focus_link_cmd(
                                    f,
                                    focus_point_uid.clone(),
                                    Some(focus_pos),
                                )
                            })
                        })
                        .collect();
                    self.send_batch("Link Focus Point", cmds);
                }
                PlanAction::InsertAnnotation {
                    kind,
                    points,
                    offset,
                    diameter,
                    elevation_z,
                    text,
                    projection,
                } => {
                    self.source.send_command(VizCommand::AnnotationAdd {
                        kind,
                        points,
                        offset: Some(offset),
                        diameter: Some(diameter),
                        elevation_z,
                        text: (!text.is_empty()).then_some(text),
                        projection,
                        color: None,
                        layer: Some(viz_core::LAYER_ANNOTATIONS.to_string()),
                    });
                }
                PlanAction::SelectAnnotation { uid } => {
                    self.clear_object_selection();
                    self.selection.annotation_uid = uid;
                }
                PlanAction::MoveAnnotation {
                    uid,
                    points,
                    commit,
                } => {
                    self.selection.annotation_uid = Some(uid.clone());
                    self.selection.pipe_uid = None;
                    self.selection.drapery_uid = None;
                    self.selection.focus_point_uid = None;
                    if let Some(mut cur) = patch.annotations.iter().find(|a| a.uid == uid).cloned()
                    {
                        cur.points.clone_from(&points);
                        self.source.apply_annotation_local(cur);
                    }
                    self.send_throttled(
                        VizCommand::AnnotationUpdate {
                            uid,
                            points: Some(points),
                            offset: None,
                            diameter: None,
                            elevation_z: None,
                            text: None,
                            color: None,
                            layer: None,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::DeleteAnnotation { uid } => {
                    self.source.apply_annotation_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::AnnotationDelete { uid });
                    self.selection.annotation_uid = None;
                    self.oip.ann_synced_uid = None;
                }
                PlanAction::ClearSelection => {
                    self.selection.fixtures.clear();
                    self.clear_object_selection();
                    self.oip.synced_id = None;
                }
                PlanAction::NumberFixture { fixture_id } => {
                    if let Some(uid) = fixture_id.strip_prefix("plot:") {
                        let ch = self.plan_state.number_next.max(1);
                        let step = self.plan_state.number_step.max(1);
                        self.source.send_command(VizCommand::PlotAssignBatch {
                            uids: vec![uid.to_string()],
                            start: ch,
                            step,
                            skip_occupied: self.plan_state.number_skip_occupied,
                        });
                        self.plan_state.number_next = ch.saturating_add(step);
                    }
                }
                PlanAction::DuplicateSelected { fixture_ids } => {
                    for fid in fixture_ids {
                        if let Some(f) = patch.fixtures.iter().find(|f| f.id == fid).cloned() {
                            self.duplicate_fixture_as_plot(&f);
                        }
                    }
                }
                PlanAction::DeleteSelected { fixture_ids } => {
                    let mut cmds: Vec<VizCommand> = Vec::new();
                    let mut patched_channels: Vec<u32> = Vec::new();
                    for fid in &fixture_ids {
                        if let Some(uid) = fid.strip_prefix("plot:") {
                            cmds.push(VizCommand::PlotDelete {
                                uid: uid.to_string(),
                            });
                        } else if let Some(ch) = patch
                            .fixtures
                            .iter()
                            .find(|f| f.id == *fid)
                            .and_then(|f| f.channel)
                        {
                            if ch > 0 && !patched_channels.contains(&ch) {
                                patched_channels.push(ch);
                            }
                        }
                    }
                    if !patched_channels.is_empty() {
                        cmds.push(VizCommand::DeviceDelete {
                            channels: patched_channels,
                        });
                    }
                    self.send_batch("Delete Fixtures", cmds);
                    self.selection
                        .fixtures
                        .retain(|id| !fixture_ids.iter().any(|del| del == id));
                }
                PlanAction::SelectPipe { uid } => {
                    self.clear_object_selection();
                    self.selection.pipe_uid = uid;
                }
                PlanAction::MovePipe {
                    uid,
                    p0,
                    p1,
                    commit,
                } => {
                    self.selection.pipe_uid = Some(uid.clone());
                    self.source
                        .apply_pipe_local(&uid, p0, p1, self.oip.pipe_move_fixtures);
                    self.send_throttled(
                        VizCommand::PipeUpdate {
                            uid,
                            name: None,
                            x_min: Some(p0[0]),
                            x_max: Some(p1[0]),
                            y: Some(p0[1]),
                            z: Some(p0[2]),
                            y2: Some(p1[1]),
                            z2: Some(p1[2]),
                            layer: None,
                            kind: None,
                            truss_width: None,
                            truss_height: None,
                            bay_length: None,
                            arc_radius: None,
                            arc_start_deg: None,
                            arc_sweep_deg: None,
                            rung_count: None,
                            ladder_height: None,
                            color: None,
                            move_fixtures: self.oip.pipe_move_fixtures,
                            commit,
                        },
                        commit,
                    );
                }
                PlanAction::UnderlayCalibratePoints { p1, p2 } => {
                    let target_uid = self
                        .underlay
                        .selected_uid
                        .clone()
                        .or_else(|| patch.underlays.first().map(|u| u.uid.clone()));
                    if let Some(uid) = target_uid {
                        let measured = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
                        self.underlay.calib_dist_m = (measured * 100.0).round() / 100.0;
                        if self.underlay.calib_dist_m < 0.05 {
                            self.underlay.calib_dist_m = 10.0;
                        }
                        self.underlay.calib_dialog = Some((uid, p1, p2));
                    }
                }
                PlanAction::UnderlayAlignHorizontal { p1, p2 } => {
                    let target = self
                        .underlay
                        .selected_uid
                        .as_deref()
                        .and_then(|id| patch.underlays.iter().find(|u| u.uid == id))
                        .or_else(|| patch.underlays.first())
                        .cloned();
                    if let Some(mut ul) = target {
                        ul.rotation_deg = align_horizontal_from_two_points(&ul, p1, p2);
                        self.upsert_underlay(ul);
                    }
                }
                PlanAction::UnderlaySetOrigin { point } => {
                    let target = self
                        .underlay
                        .selected_uid
                        .as_deref()
                        .and_then(|id| patch.underlays.iter().find(|u| u.uid == id))
                        .or_else(|| patch.underlays.first())
                        .cloned();
                    if let Some(mut ul) = target {
                        ul.origin = shift_origin_to_world_zero(&ul, point);
                        self.upsert_underlay(ul);
                    }
                }
                PlanAction::UnderlayMove { origin, commit } => {
                    let target = self
                        .underlay
                        .selected_uid
                        .as_deref()
                        .and_then(|id| patch.underlays.iter().find(|u| u.uid == id))
                        .or_else(|| patch.underlays.first())
                        .cloned();
                    if let Some(mut ul) = target {
                        ul.origin = origin;
                        if commit {
                            self.upsert_underlay(ul);
                        } else {
                            self.source.apply_underlay_upsert_local(ul);
                        }
                    }
                }
                PlanAction::UnderlayExtractCrop { p1, p2 } => {
                    let source_uid = self
                        .underlay
                        .selected_uid
                        .clone()
                        .or_else(|| patch.underlays.first().map(|u| u.uid.clone()));
                    if let Some(src_uid) = source_uid {
                        let mid = [0.5 * (p1[0] + p2[0]), 0.5 * (p1[1] + p2[1])];
                        let ref_orig = patch
                            .underlays
                            .iter()
                            .find(|u| u.uid == src_uid)
                            .map_or([0.0, 0.0], |u| u.origin);
                        let dx = mid[0] - ref_orig[0];
                        let dy = mid[1] - ref_orig[1];
                        let (target_plane, rotation_deg, flip_x) = if dy.abs() > dx.abs() {
                            (viz_core::UnderlayPlane::Front, 0.0, false)
                        } else if dx >= 0.0 {
                            (viz_core::UnderlayPlane::Side, 90.0, true)
                        } else {
                            (viz_core::UnderlayPlane::Side, -90.0, false)
                        };
                        self.underlay.section_extract_dialog = Some(SectionExtractDialogState {
                            source_uid: src_uid,
                            p1,
                            p2,
                            name: "Coupe".to_string(),
                            target_plane,
                            rotation_deg,
                            flip_x,
                            elevation: 0.0,
                            hide_from_source: true,
                        });
                    }
                }
                PlanAction::UnderlayExcludeArea { p1, p2 } => {
                    let target = self
                        .underlay
                        .selected_uid
                        .as_deref()
                        .and_then(|id| patch.underlays.iter().find(|u| u.uid == id))
                        .or_else(|| patch.underlays.first())
                        .cloned();
                    if let Some(mut ul) = target {
                        let ex = if is_cad_vector_path(&ul.path) {
                            let c1 = crate::dxf_loader::world_to_dxf_point(p1, &ul);
                            let c2 = crate::dxf_loader::world_to_dxf_point(p2, &ul);
                            Some([
                                c1[0].min(c2[0]),
                                c1[1].min(c2[1]),
                                c1[0].max(c2[0]),
                                c1[1].max(c2[1]),
                            ])
                        } else if let Some((pw, ph)) = self.underlay.rt.image_size_for(&ul) {
                            let c1 = crate::dxf_loader::world_to_dxf_point(p1, &ul);
                            let c2 = crate::dxf_loader::world_to_dxf_point(p2, &ul);
                            let w = pw.max(1) as f32;
                            let h = ph.max(1) as f32;
                            let u1 = (c1[0] / w + 0.5).clamp(0.0, 1.0);
                            let u2 = (c2[0] / w + 0.5).clamp(0.0, 1.0);
                            let v1 = (0.5 - c1[1] / h).clamp(0.0, 1.0);
                            let v2 = (0.5 - c2[1] / h).clamp(0.0, 1.0);
                            Some([u1.min(u2), v1.min(v2), u1.max(u2), v1.max(v2)])
                        } else {
                            None
                        };
                        if let Some(ex_rect) = ex {
                            ul.exclude_crops.push(ex_rect);
                            self.upsert_underlay(ul);
                        }
                    }
                }
                PlanAction::UnderlayDetectShapeExample { p1, p2 } => {
                    let top_ul = self
                        .underlay
                        .selected_uid
                        .as_deref()
                        .and_then(|id| patch.underlays.iter().find(|u| u.uid == id))
                        .or_else(|| {
                            patch
                                .underlays
                                .iter()
                                .find(|u| u.visible && u.plane == viz_core::UnderlayPlane::Top)
                        })
                        .cloned();
                    if let Some(ul) = top_ul {
                        if let Some(dxf) = self.underlay.rt.dxf_plan_for(&ul.path) {
                            let cands =
                                crate::dwg_detect::detect_by_shape_example(&ul, dxf, p1, p2);
                            let tol_m = 0.25;
                            let default_z = 6.5;
                            let groups = crate::dwg_detect::reconstruct_3d_fixtures(
                                cands,
                                &patch,
                                &self.underlay.rt,
                                tol_m,
                                default_z,
                            );
                            let count: usize = groups.iter().map(|g| g.fixtures.len()).sum();
                            self.underlay.dwg_discovery_dialog =
                                Some(crate::dwg_detect::DwgDiscoveryState {
                                    step: crate::dwg_detect::DwgWizardStep::ReviewFixtures,
                                    show_advanced: false,
                                    use_section_view: false,
                                    scanned: true,
                                    views_summary: format!("Shape match on {}", ul.name),
                                    tol_m,
                                    default_z,
                                    include_all_layers: false,
                                    import_gel: true,
                                    import_circuit: true,
                                    create_pipes: false,
                                    create_draperies: false,
                                    patch_from_circuit: true,
                                    remember_mappings: true,
                                    target_layer: viz_core::LAYER_LIGHTING.to_string(),
                                    groups,
                                    pipes: Vec::new(),
                                    draperies: Vec::new(),
                                    status_msg: format!("Shape match found {count} candidate(s)"),
                                    inspected_group_idx: None,
                                    inspector_zoom: 1.0,
                                    inspector_pan: [0.0, 0.0],
                                    section_alignment: None,
                                    section_alignment_key: None,
                                });
                        }
                    }
                }
                PlanAction::SetUserOrigin { origin } => {
                    self.set_user_origin(origin, true);
                }
            }
        }
        let plan_rect = ui.max_rect();
        if compact_hud
            && ui
                .input(|i| i.pointer.hover_pos())
                .is_some_and(|p| plan_rect.contains(p))
        {
            self.plan_settings.projection = proj;
        }
        if !compact_hud {
            self.show_unplaced_banner(ui, plan_rect, &patch);
        }

        // Translucent 2D Viewport HUD pill (top-left corner, CADCraft-style)
        let hud_id = format!("plan2d_hud_pill_{proj:?}");
        if compact_hud && plan_rect.width() > 110.0 {
            egui::Area::new(ui.make_persistent_id(hud_id))
                .order(egui::Order::Foreground)
                .fixed_pos(plan_rect.left_top() + egui::vec2(8.0, 8.0))
                .show(ui.ctx(), |ui| {
                    ui_widgets::hud_pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            ui.label(
                                egui::RichText::new(proj.label())
                                    .size(11.0)
                                    .strong()
                                    .color(theme::DARK.accent),
                            );
                            if ui
                                .small_button("Fit")
                                .on_hover_text(crate::tr("Frame stage and fixtures in this view"))
                                .clicked()
                            {
                                self.plan_fit_requested[cam_idx] = true;
                            }
                        });
                    });
                });
        } else if !compact_hud && plan_rect.width() > 240.0 {
            egui::Area::new(ui.make_persistent_id(hud_id))
                .order(egui::Order::Foreground)
                .fixed_pos(plan_rect.left_top() + egui::vec2(10.0, 10.0))
                .show(ui.ctx(), |ui| {
                    ui_widgets::hud_pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            let prev_proj = self.plan_settings.projection;
                            for p in [
                                PlanProjection::Top,
                                PlanProjection::Front,
                                PlanProjection::Side,
                            ] {
                                ui_widgets::segmented_value(
                                    ui,
                                    &mut self.plan_settings.projection,
                                    p,
                                    p.label(),
                                );
                            }
                            if self.plan_settings.projection != prev_proj {
                                self.request_plan_fit_active();
                                self.plan_state.ruler = None;
                                self.plan_state.underlay_calib = None;
                                let target_plane = match self.plan_settings.projection {
                                    PlanProjection::Top => viz_core::UnderlayPlane::Top,
                                    PlanProjection::Front => viz_core::UnderlayPlane::Front,
                                    PlanProjection::Side => viz_core::UnderlayPlane::Side,
                                };
                                let cur_matches = self
                                    .underlay
                                    .selected_uid
                                    .as_deref()
                                    .and_then(|id| patch.underlays.iter().find(|u| u.uid == id))
                                    .is_some_and(|u| u.plane == target_plane);
                                if !cur_matches {
                                    if let Some(u) = patch
                                        .underlays
                                        .iter()
                                        .find(|u| u.plane == target_plane && u.visible)
                                        .or_else(|| {
                                            patch.underlays.iter().find(|u| u.plane == target_plane)
                                        })
                                    {
                                        self.underlay.selected_uid = Some(u.uid.clone());
                                    }
                                }
                            }
                            ui.separator();
                            if ui
                                .small_button("Fit")
                                .on_hover_text(crate::tr("Frame stage and all fixtures in view"))
                                .clicked()
                            {
                                self.request_plan_fit_active();
                            }
                            ui.separator();
                            let theme_lbl = if self.plan_settings.paper_theme {
                                "Paper"
                            } else {
                                "Dark"
                            };
                            if ui
                                .small_button(theme_lbl)
                                .on_hover_text(crate::tr("Toggle Paper / Dark drafting theme"))
                                .clicked()
                            {
                                self.plan_settings.paper_theme = !self.plan_settings.paper_theme;
                            }
                        });
                    });
                });
        }

        // Floating contextual action capsule on 2D selection (VectorCraft-style)
        if (!compact_hud || proj == PlanProjection::Top)
            && !self.selection.fixtures.is_empty()
            && self.plan_settings.tool == PlanTool::SelectMove
            && plan_rect.width() > 300.0
        {
            let sel_count = self.selection.fixtures.len();
            egui::Area::new(ui.make_persistent_id("plan2d_sel_capsule"))
                .order(egui::Order::Foreground)
                .pivot(egui::Align2::CENTER_BOTTOM)
                .fixed_pos(egui::pos2(plan_rect.center().x, plan_rect.bottom() - 12.0))
                .show(ui.ctx(), |ui| {
                    ui_widgets::hud_pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(
                                egui::RichText::new(format!("{sel_count} fix"))
                                    .monospace()
                                    .size(11.0)
                                    .strong()
                                    .color(theme::DARK.accent),
                            );
                            ui.separator();
                            if ui
                                .small_button("Focus (F)")
                                .on_hover_text(crate::tr(
                                    "Switch to Focus tool for selected fixtures",
                                ))
                                .clicked()
                            {
                                self.select_plan_tool(PlanTool::Focus);
                            }
                            if ui
                                .small_button("Gel…")
                                .on_hover_text(crate::tr("Open Gel Swatchbook for selection"))
                                .clicked()
                            {
                                self.gel_picker.open = true;
                            }
                            if ui
                                .small_button("Clear")
                                .on_hover_text(crate::tr("Clear selection (Esc)"))
                                .clicked()
                            {
                                self.selection.fixtures.clear();
                                self.oip.synced_id = None;
                            }
                        });
                    });
                });
        }
    }
}
