//! 3D viewport rendering, camera orbit/pan/zoom, and 3D picking/focus.

use super::{
    point_to_segment_2d, ray_aabb_hit, ray_triangle_hit, ray_vertical_panel_hit,
    scene_object_world_bbox_corners,
};
use crate::*;

impl VizApp {
    pub(crate) fn stage_3d(&mut self, ui: &mut egui::Ui) {
        self.poll_scene_model_picker();
        let patch = self.source.patch();
        let scene_assets = self.source.scene_assets();
        let mut stage = patch.stage.clone();
        stage.fog_density = self.render3d.local_fog;
        stage.enabled = self.render3d.local_stage_enabled;
        let mut resolved_vec = evaluate_fixtures_with_state(
            &patch,
            self.start_time.elapsed().as_secs_f32(),
            Some(&mut self.render3d.gobo_phase),
            |u| self.source.universe(u),
        );
        // Atmospheric DMX machines (Fogger / Hazer) dynamically contribute to 3D stage haze
        let dmx_fog = resolved_vec
            .iter()
            .map(|rf| rf.fog_output)
            .fold(0.0f32, f32::max);
        stage.fog_density = (self.render3d.local_fog + dmx_fog * 0.75).clamp(0.0, 1.0);

        // Step smooth ViewCube camera transition if active
        if let Some(tr) = self.camera_transition {
            let dt = ui.input(|i| i.stable_dt);
            if tr.step(&mut self.camera, dt) {
                self.camera_transition = None;
            }
        }

        let avail = ui.available_size();
        let (rect, response) = ui.allocate_exact_size(avail, egui::Sense::click_and_drag());
        let aspect = (rect.width() / rect.height().max(1.0)).max(0.1);
        let vp = self.camera.view_proj(aspect);

        let hud_3d_bounds = egui::Rect::from_min_size(
            rect.left_top() + egui::vec2(8.0, 8.0),
            egui::vec2(250.0, 32.0),
        );
        let on_viewcube = ui
            .input(|i| i.pointer.hover_pos().or(i.pointer.interact_pos()))
            .is_some_and(|p| {
                viewcube::viewcube_bounds(rect).contains(p) || hud_3d_bounds.contains(p)
            });

        // Cancel smooth camera transition if user manually drags/orbits the viewport
        if !on_viewcube && response.dragged() {
            self.camera_transition = None;
        }

        // Keyboard shortcuts in 3D view (Ctrl+A select all, Esc clear)
        if !ui.ctx().egui_wants_keyboard_input() {
            let (esc_pressed, select_all) = ui.input(|i| {
                (
                    i.key_pressed(egui::Key::Escape),
                    i.modifiers.command && i.key_pressed(egui::Key::A),
                )
            });
            if esc_pressed {
                self.selection.fixtures.clear();
                self.clear_object_selection();
                self.render3d.focus_preview.clear();
            } else if select_all {
                self.clear_object_selection();
                self.selection.fixtures = patch.fixtures.iter().map(|f| f.id.clone()).collect();
            }
        }
        let multi_mod = ui.input(|i| i.modifiers.shift || i.modifiers.command);

        // 3D interactions: Focus 3D when active with selected fixture(s), otherwise camera / selection
        let focus_selected: Vec<(String, [f32; 3])> = if self.render3d.focus_mode {
            self.selection
                .fixtures
                .iter()
                .filter_map(|sel| {
                    patch
                        .fixtures
                        .iter()
                        .find(|f| f.id == *sel)
                        .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                })
                .collect()
        } else {
            Vec::new()
        };

        let pick_3d_fixture = |pos: egui::Pos2| -> Option<String> {
            let mut best: Option<(String, f32)> = None;
            for f in &resolved_vec {
                if let Some(sp) = project_world_to_screen(vp, f.position, rect) {
                    let d = sp.distance(pos);
                    if d < 24.0 && best.as_ref().is_none_or(|(_, bd)| d < *bd) {
                        best = Some((f.id.clone(), d));
                    }
                }
            }
            best.map(|(id, _)| id)
        };

        let pick_3d_pipe = |pos: egui::Pos2| -> Option<String> {
            let mut best: Option<(String, f32)> = None;
            for p in &patch.pipes {
                let ls = patch.resolve_layer(
                    p.effective_layer(),
                    &self.plan_settings.active_layer,
                    self.plan_settings.layer_options,
                );
                if !ls.visible || !ls.interactive {
                    continue;
                }
                if p.is_curved() {
                    let pts = p.sample_arc_points(24, 0.0);
                    let mut prev = project_world_to_screen(vp, pts[0], rect);
                    for &w in &pts[1..] {
                        let cur = project_world_to_screen(vp, w, rect);
                        if let (Some(a), Some(b)) = (prev, cur) {
                            let d = point_to_segment_2d(pos, a, b);
                            if d < 14.0 && best.as_ref().is_none_or(|(_, bd)| d < *bd) {
                                best = Some((p.uid.clone(), d));
                            }
                        }
                        prev = cur;
                    }
                    continue;
                }
                if p.is_vertical_rig() {
                    let (z0, z1) = if p.kind == viz_core::PipeKind::Boom {
                        (0.0, p.ladder_height)
                    } else {
                        ((p.z - p.ladder_height).max(0.0), p.z)
                    };
                    let cx = if p.kind == viz_core::PipeKind::Boom {
                        p.x_min
                    } else {
                        0.5 * (p.x_min + p.x_max)
                    };
                    if let (Some(a), Some(b)) = (
                        project_world_to_screen(vp, [cx, p.y, z0], rect),
                        project_world_to_screen(vp, [cx, p.y, z1], rect),
                    ) {
                        let d = point_to_segment_2d(pos, a, b);
                        if d < 14.0 && best.as_ref().is_none_or(|(_, bd)| d < *bd) {
                            best = Some((p.uid.clone(), d));
                        }
                    }
                    continue;
                }
                let p0 = [p.x_min, p.y, p.z];
                let p1 = [p.x_max, p.y2.unwrap_or(p.y), p.z2.unwrap_or(p.z)];
                // Sample sub-segments so partially off-screen pipes remain pickable
                let steps = 8usize;
                let mut prev = project_world_to_screen(vp, p0, rect);
                for i in 1..=steps {
                    let t = i as f32 / steps as f32;
                    let w = [
                        p0[0] + (p1[0] - p0[0]) * t,
                        p0[1] + (p1[1] - p0[1]) * t,
                        p0[2] + (p1[2] - p0[2]) * t,
                    ];
                    let cur = project_world_to_screen(vp, w, rect);
                    if let (Some(a), Some(b)) = (prev, cur) {
                        let d = point_to_segment_2d(pos, a, b);
                        if d < 12.0 && best.as_ref().is_none_or(|(_, bd)| d < *bd) {
                            best = Some((p.uid.clone(), d));
                        }
                    }
                    prev = cur;
                }
            }
            best.map(|(uid, _)| uid)
        };

        let pick_3d_drapery = |pos: egui::Pos2| -> Option<String> {
            let (orig, dir) = self.camera.screen_ray(pos, rect)?;
            let mut best: Option<(String, f32)> = None;
            for d in &patch.draperies {
                let ls = patch.resolve_layer(
                    d.effective_layer(),
                    &self.plan_settings.active_layer,
                    self.plan_settings.layer_options,
                );
                if !ls.visible || !ls.interactive {
                    continue;
                }
                let z_bot = d.z_bottom();
                let z_top = d.z_top;
                for (a, b) in d.panel_segments_2d() {
                    if let Some(t) = ray_vertical_panel_hit(orig, dir, a, b, z_bot, z_top) {
                        if best.as_ref().is_none_or(|(_, bt)| t < *bt) {
                            best = Some((d.uid.clone(), t));
                        }
                    }
                }
            }
            best.map(|(uid, _)| uid)
        };

        let pick_3d_scene_object = |pos: egui::Pos2| -> Option<String> {
            let (orig, dir) = self.camera.screen_ray(pos, rect)?;
            let mut best: Option<(String, f32)> = None;
            for obj in &patch.scene_objects {
                if !obj.visible || obj.locked {
                    continue;
                }
                let ls = patch.resolve_layer(
                    obj.effective_layer(),
                    &self.plan_settings.active_layer,
                    self.plan_settings.layer_options,
                );
                if !ls.visible || !ls.interactive {
                    continue;
                }
                let Some(mesh) = obj.materialize_world_mesh(scene_assets.get(&obj.asset_id)) else {
                    continue;
                };
                if mesh.vertices.is_empty() {
                    continue;
                }
                let mut bmin = [f32::INFINITY; 3];
                let mut bmax = [f32::NEG_INFINITY; 3];
                for v in &mesh.vertices {
                    for k in 0..3 {
                        bmin[k] = bmin[k].min(v[k]);
                        bmax[k] = bmax[k].max(v[k]);
                    }
                }
                let Some(t_aabb) = ray_aabb_hit(orig, dir, bmin, bmax) else {
                    continue;
                };
                if best.as_ref().is_some_and(|(_, bt)| t_aabb >= *bt) {
                    continue;
                }
                let mut hit_t = None;
                if mesh.indices.len() >= 3 && mesh.indices.len() <= 60_000 {
                    for tri in mesh.indices.chunks_exact(3) {
                        let (i0, i1, i2) = (tri[0] as usize, tri[1] as usize, tri[2] as usize);
                        if i0 < mesh.vertices.len()
                            && i1 < mesh.vertices.len()
                            && i2 < mesh.vertices.len()
                        {
                            if let Some(t) = ray_triangle_hit(
                                orig,
                                dir,
                                mesh.vertices[i0],
                                mesh.vertices[i1],
                                mesh.vertices[i2],
                            ) {
                                if hit_t.is_none_or(|bt| t < bt) {
                                    hit_t = Some(t);
                                }
                            }
                        }
                    }
                } else {
                    hit_t = Some(t_aabb);
                }
                if let Some(t) = hit_t {
                    if best.as_ref().is_none_or(|(_, bt)| t < *bt) {
                        best = Some((obj.uid.clone(), t));
                    }
                }
            }
            best.map(|(uid, _)| uid)
        };

        if !focus_selected.is_empty() {
            let mode_3d = match self.plan_state.focus_mode {
                FocusMode::Parallel => FocusMode::Parallel,
                _ => FocusMode::Point,
            };
            let pointer_pos = response.interact_pointer_pos();
            if response.clicked_by(egui::PointerButton::Primary) && multi_mod {
                if let Some(id) = pointer_pos.and_then(pick_3d_fixture) {
                    if let Some(i) = self.selection.fixtures.iter().position(|s| s == &id) {
                        self.selection.fixtures.remove(i);
                    } else {
                        self.selection.fixtures.push(id);
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                if let Some(pos) = pointer_pos {
                    if let Some((orig, dir)) = self.camera.screen_ray(pos, rect) {
                        if let Some(hit) = ray_plane_z(orig, dir, self.render3d.focus_height_z) {
                            let updates =
                                compute_multi_focus_targets(&focus_selected, mode_3d, hit, None);
                            self.render3d.focus_preview.clone_from(&updates);
                            self.send_focus_batch(&patch, &updates, false);
                        }
                    }
                }
            } else if response.drag_stopped_by(egui::PointerButton::Primary)
                || response.clicked_by(egui::PointerButton::Primary)
            {
                if let Some(pos) = pointer_pos {
                    if let Some((orig, dir)) = self.camera.screen_ray(pos, rect) {
                        if let Some(hit) = ray_plane_z(orig, dir, self.render3d.focus_height_z) {
                            let updates =
                                compute_multi_focus_targets(&focus_selected, mode_3d, hit, None);
                            self.render3d.focus_preview.clone_from(&updates);
                            self.send_focus_batch(&patch, &updates, true);
                        }
                    }
                }
            }

            if response.dragged_by(egui::PointerButton::Secondary) {
                let d = response.drag_delta();
                if ui.input(|i| i.modifiers.shift) {
                    self.camera.pan([d.x, d.y]);
                } else {
                    self.camera.orbit([d.x, d.y]);
                }
            } else if response.dragged_by(egui::PointerButton::Middle) {
                let d = response.drag_delta();
                self.camera.pan([d.x, d.y]);
            }
        } else if !on_viewcube {
            if response.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = response.interact_pointer_pos() {
                    let picked = pick_3d_fixture(pos);
                    if multi_mod {
                        if let Some(id) = picked {
                            self.clear_object_selection();
                            if let Some(i) = self.selection.fixtures.iter().position(|s| s == &id) {
                                self.selection.fixtures.remove(i);
                            } else {
                                self.selection.fixtures.push(id);
                            }
                        }
                    } else {
                        let picked_pipe = if picked.is_none() {
                            pick_3d_pipe(pos)
                        } else {
                            None
                        };
                        let picked_drap = if picked.is_none() && picked_pipe.is_none() {
                            pick_3d_drapery(pos)
                        } else {
                            None
                        };
                        let picked_scene =
                            if picked.is_none() && picked_pipe.is_none() && picked_drap.is_none() {
                                pick_3d_scene_object(pos)
                            } else {
                                None
                            };
                        self.selection.fixtures.clear();
                        self.clear_object_selection();
                        if let Some(id) = picked {
                            self.selection.fixtures.push(id);
                        } else if let Some(puid) = picked_pipe {
                            self.selection.pipe_uid = Some(puid);
                        } else if let Some(duid) = picked_drap {
                            self.selection.drapery_uid = Some(duid);
                        } else if let Some(suid) = picked_scene {
                            self.selection.scene_object_uid = Some(suid);
                        }
                    }
                }
            }
            if !ui.ctx().egui_wants_keyboard_input()
                && ui.input(|i| {
                    i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)
                })
            {
                if let Some(suid) = self.selection.scene_object_uid.clone() {
                    if patch
                        .scene_objects
                        .iter()
                        .any(|o| o.uid == suid && !o.locked)
                    {
                        self.source.apply_scene_object_delete_local(&suid);
                        self.source
                            .send_command(VizCommand::DeleteSceneObject { uid: suid });
                        self.selection.scene_object_uid = None;
                        self.oip.scene_obj_synced_uid = None;
                    }
                }
            }
            let alt_held = ui.input(|i| i.modifiers.alt);
            if alt_held && response.dragged_by(egui::PointerButton::Primary) {
                if let (Some(suid), Some(pos)) = (
                    self.selection.scene_object_uid.clone(),
                    response.interact_pointer_pos(),
                ) {
                    if let Some(mut obj) = patch
                        .scene_objects
                        .iter()
                        .find(|o| o.uid == suid && !o.locked)
                        .cloned()
                    {
                        if let Some((orig, dir)) = self.camera.screen_ray(pos, rect) {
                            if let Some(hit) = ray_plane_z(orig, dir, obj.position[2]) {
                                obj.position[0] = hit[0];
                                obj.position[1] = hit[1];
                                self.source.apply_scene_object_local(obj.clone());
                                self.send_throttled(
                                    VizCommand::UpdateSceneObject {
                                        uid: obj.uid,
                                        name: None,
                                        kind: None,
                                        position: Some(obj.position),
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
                                        commit: false,
                                    },
                                    false,
                                );
                            }
                        }
                    }
                }
            } else if alt_held && response.drag_stopped_by(egui::PointerButton::Primary) {
                if let Some(suid) = self.selection.scene_object_uid.clone() {
                    if let Some(obj) = patch
                        .scene_objects
                        .iter()
                        .find(|o| o.uid == suid && !o.locked)
                    {
                        self.send_throttled(
                            VizCommand::UpdateSceneObject {
                                uid: obj.uid.clone(),
                                name: None,
                                kind: None,
                                position: Some(obj.position),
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
                                commit: true,
                            },
                            true,
                        );
                    }
                }
            } else if response.dragged_by(egui::PointerButton::Primary) {
                let d = response.drag_delta();
                if ui.input(|i| i.modifiers.shift) {
                    self.camera.pan([d.x, d.y]);
                } else {
                    self.camera.orbit([d.x, d.y]);
                }
            } else if response.dragged_by(egui::PointerButton::Middle)
                || response.dragged_by(egui::PointerButton::Secondary)
            {
                let d = response.drag_delta();
                self.camera.pan([d.x, d.y]);
            }
        }

        if response.hovered() {
            let (scroll, zoom_delta, modifiers) =
                ui.input(|i| (i.smooth_scroll_delta, i.zoom_delta(), i.modifiers));
            if (zoom_delta - 1.0).abs() > 1e-4 {
                self.camera.zoom_scale(zoom_delta);
            } else if scroll.length_sq() > 1e-4 {
                if modifiers.shift {
                    self.camera.pan([scroll.x, scroll.y]);
                } else if modifiers.ctrl || modifiers.command {
                    self.camera.zoom(scroll.y);
                } else if self.nav_mode == NavMode::Touchpad {
                    self.camera.orbit([scroll.x, scroll.y]);
                } else if scroll.y.abs() > 0.01 {
                    self.camera.zoom(scroll.y);
                }
            }
        }

        // Apply live Focus 3D preview & worklight beams so the user can aim any selected
        // fixture (patched or plot-only) even when DMX dimmer/shutter/RGB is at zero.
        for rf in &mut resolved_vec {
            if let Some((_, target)) = self
                .render3d
                .focus_preview
                .iter()
                .find(|(id, _)| id == &rf.id)
            {
                rf.focus_point = *target;
                let dx = target[0] - rf.position[0];
                let dy = target[1] - rf.position[1];
                let dz = target[2] - rf.position[2];
                let len = (dx * dx + dy * dy + dz * dz).sqrt();
                if len > 1e-4 {
                    rf.direction = [dx / len, dy / len, dz / len];
                }
            }
            if !matches!(rf.shape, FixtureShape::Fogger | FixtureShape::Hazer)
                && self.selection.fixtures.iter().any(|s| s == &rf.id)
            {
                if self.render3d.focus_mode {
                    rf.intensity = rf.intensity.max(0.65);
                    if rf.color[0].max(rf.color[1]).max(rf.color[2]) < 0.05 {
                        rf.color = [1.0, 0.96, 0.88];
                    }
                } else if rf.channel_id.is_none() {
                    rf.intensity = rf.intensity.max(0.35);
                }
            }
        }
        if self.render3d.focus_mode && !self.selection.fixtures.is_empty() {
            stage.fog_density = stage.fog_density.max(0.25);
        }
        let resolved = Arc::new(resolved_vec);

        let selected_channel = self
            .selection
            .fixtures
            .last()
            .and_then(|sel| patch.fixtures.iter().find(|f| f.id == *sel))
            .and_then(|f| f.channel);
        let raw_scenery = self.source.scenery();
        let scenery_master_st = patch.resolve_layer(
            viz_core::LAYER_SCENERY,
            &self.plan_settings.active_layer,
            self.plan_settings.layer_options,
        );
        let include_mvr = self.render3d.show_scenery && scenery_master_st.visible;
        let visible_draperies: Vec<&viz_core::Drapery> = if self.plan_settings.show_drapery {
            patch
                .draperies
                .iter()
                .filter(|d| {
                    patch
                        .resolve_layer(
                            d.effective_layer(),
                            &self.plan_settings.active_layer,
                            self.plan_settings.layer_options,
                        )
                        .visible
                })
                .collect()
        } else {
            Vec::new()
        };
        let visible_scene_objects: Vec<&viz_core::SceneObject> = if include_mvr {
            patch
                .scene_objects
                .iter()
                .filter(|obj| {
                    obj.visible
                        && patch
                            .resolve_layer(
                                obj.effective_layer(),
                                &self.plan_settings.active_layer,
                                self.plan_settings.layer_options,
                            )
                            .visible
                })
                .collect()
        } else {
            Vec::new()
        };
        let filtered_scenery = if !include_mvr
            && visible_draperies.is_empty()
            && visible_scene_objects.is_empty()
        {
            let empty_key = 0u64;
            match &self.render3d.scenery_3d_cache {
                Some((k, cached)) if *k == empty_key => Arc::clone(cached),
                _ => {
                    let empty = Arc::new(Vec::new());
                    self.render3d.scenery_3d_cache = Some((empty_key, Arc::clone(&empty)));
                    empty
                }
            }
        } else {
            use std::collections::hash_map::DefaultHasher;
            use std::hash::{Hash, Hasher};
            let mut h = DefaultHasher::new();
            include_mvr.hash(&mut h);
            (Arc::as_ptr(&raw_scenery) as usize).hash(&mut h);
            raw_scenery.len().hash(&mut h);
            let mut all_mvr_visible = include_mvr;
            if include_mvr {
                for m in raw_scenery.iter() {
                    let lid = m.effective_layer();
                    let vis = if lid == viz_core::LAYER_SCENERY {
                        true
                    } else {
                        patch
                            .resolve_layer(
                                lid,
                                &self.plan_settings.active_layer,
                                self.plan_settings.layer_options,
                            )
                            .visible
                    };
                    vis.hash(&mut h);
                    if !vis {
                        all_mvr_visible = false;
                    }
                }
            }
            visible_draperies.len().hash(&mut h);
            for d in &visible_draperies {
                d.uid.hash(&mut h);
                d.kind.hash(&mut h);
                d.x1.to_bits().hash(&mut h);
                d.y1.to_bits().hash(&mut h);
                d.x2.to_bits().hash(&mut h);
                d.y2.to_bits().hash(&mut h);
                d.z_top.to_bits().hash(&mut h);
                d.height.to_bits().hash(&mut h);
                d.pleated.hash(&mut h);
                d.pleat_depth.to_bits().hash(&mut h);
                d.opening.to_bits().hash(&mut h);
                d.color.hash(&mut h);
                d.opacity.to_bits().hash(&mut h);
            }
            self.source.scene_assets_hash().hash(&mut h);
            visible_scene_objects.len().hash(&mut h);
            for obj in &visible_scene_objects {
                obj.uid.hash(&mut h);
                obj.primitive.hash(&mut h);
                obj.asset_id.hash(&mut h);
                obj.skirt.hash(&mut h);
                obj.railings.hash(&mut h);
                obj.step_count.hash(&mut h);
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
                if let Some(ref mat) = obj.material {
                    mat.opacity.to_bits().hash(&mut h);
                    mat.roughness.to_bits().hash(&mut h);
                    mat.metallic.to_bits().hash(&mut h);
                }
            }
            if all_mvr_visible && visible_draperies.is_empty() && visible_scene_objects.is_empty() {
                self.render3d.scenery_3d_cache = None;
                raw_scenery
            } else {
                let key = h.finish().max(1);
                match &self.render3d.scenery_3d_cache {
                    Some((k, cached)) if *k == key => Arc::clone(cached),
                    _ => {
                        let mut kept: Vec<viz_core::SceneryMesh> = if include_mvr {
                            raw_scenery
                                .iter()
                                .filter(|m| {
                                    let lid = m.effective_layer();
                                    lid == viz_core::LAYER_SCENERY
                                        || patch
                                            .resolve_layer(
                                                lid,
                                                &self.plan_settings.active_layer,
                                                self.plan_settings.layer_options,
                                            )
                                            .visible
                                })
                                .cloned()
                                .collect()
                        } else {
                            Vec::new()
                        };
                        for d in &visible_draperies {
                            kept.push(viz_render::mesh::build_drapery_mesh(d));
                        }
                        for obj in &visible_scene_objects {
                            if let Some(mesh) =
                                obj.materialize_world_mesh(scene_assets.get(&obj.asset_id))
                            {
                                kept.push(mesh);
                            }
                        }
                        let arc = Arc::new(kept);
                        self.render3d.scenery_3d_cache = Some((key, Arc::clone(&arc)));
                        arc
                    }
                }
            }
        };
        let has_3d_scenery = !filtered_scenery.is_empty();
        // Sync 2D/3D underlay caches and build 3D planar vector & raster draw lists
        let _ = self.underlay.rt.sync(ui.ctx(), &patch.underlays);
        let underlay_layer_st = patch.resolve_layer(
            viz_core::LAYER_UNDERLAY,
            &self.plan_settings.active_layer,
            self.plan_settings.layer_options,
        );
        let mut planar_lines = Vec::new();
        let mut planar_quads = Vec::new();
        if self.underlay.show_3d && underlay_layer_st.visible && !patch.underlays.is_empty() {
            for (idx, ul) in patch.underlays.iter().enumerate() {
                if !ul.visible || !ul.visible_in_3d {
                    continue;
                }
                let (model, normal) = viz_render::math::underlay_model_matrix(ul);
                let fade_grazing = ul.plane != viz_core::UnderlayPlane::Top;
                let alpha = (ul.opacity_3d * underlay_layer_st.alpha).clamp(0.02, 1.0);
                if is_cad_vector_path(&ul.path) {
                    let base_ink = if ul.invert {
                        egui::Color32::from_rgb(55, 60, 70)
                    } else {
                        egui::Color32::from_rgb(155, 165, 185)
                    };
                    if let Some((cache_key, vertices)) =
                        self.underlay.rt.sync_dxf_display_list(ul, false, base_ink)
                    {
                        if !vertices.is_empty() {
                            planar_lines.push(viz_render::PlanarLines3D {
                                slot_id: (idx as u64) + 1,
                                cache_key,
                                vertices,
                                model,
                                normal,
                                alpha,
                                fade_grazing,
                            });
                        }
                    }
                } else if let Some(img) = self.underlay.rt.raster_for(ul).cloned() {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    ul.uid.hash(&mut h);
                    img.path.hash(&mut h);
                    img.page.hash(&mut h);
                    img.dpi.hash(&mut h);
                    ul.invert.hash(&mut h);
                    ul.grayscale.hash(&mut h);
                    for c in &ul.exclude_crops {
                        for v in c {
                            v.to_bits().hash(&mut h);
                        }
                    }
                    let tex_key = h.finish();
                    let (quad_local, quad_uv) =
                        crate::underlay::underlay_quad_local_and_uv(ul, img.width, img.height);
                    // Build filtered RGBA (including exclude_crops alpha mask)
                    let rgba = if ul.invert || ul.grayscale || !ul.exclude_crops.is_empty() {
                        Arc::new(crate::underlay::build_filtered_rgba_vec(
                            &img,
                            ul.invert,
                            ul.grayscale,
                            &ul.exclude_crops,
                        ))
                    } else {
                        Arc::new(img.rgba.clone())
                    };
                    planar_quads.push(viz_render::PlanarQuad3D {
                        slot_id: (idx as u64) + 1000,
                        tex_key,
                        width: img.width,
                        height: img.height,
                        rgba,
                        quad_local,
                        quad_uv,
                        model,
                        normal,
                        alpha,
                        fade_grazing,
                    });
                }
            }
        }

        let scene = RenderScene {
            camera: self.camera.clone(),
            stage,
            fixtures: resolved.clone(),
            selected_channel,
            aspect,
            gobo_images: self.source.gobo_images(),
            scenery: filtered_scenery,
            show_scenery: has_3d_scenery,
            fixture_models: self.source.fixture_models(),
            model_quality: self.render3d.model_quality,
            pipes: Arc::new(all_3d_pipes(&patch)),
            shadow_quality: self.render3d.shadow_quality,
            volumetric_quality: self.render3d.volumetric_quality,
            exposure: self.render3d.hdr_exposure,
            bloom_intensity: if self.render3d.bloom_enabled {
                0.14
            } else {
                0.0
            },
            planar_lines,
            planar_quads,
        };
        ui.painter().add(paint_callback(rect, scene));

        let painter = ui.painter_at(rect);
        // 3D selection highlight for lighting pipes and draperies
        let sel_col = egui::Color32::from_rgb(90, 185, 255);
        if let Some(ref sel_pipe_uid) = self.selection.pipe_uid {
            if let Some(p) = patch.pipes.iter().find(|p| &p.uid == sel_pipe_uid) {
                if p.is_curved() {
                    let pts = p.sample_arc_points(32, 0.0);
                    let mut prev = project_world_to_screen(vp, pts[0], rect);
                    for &w in &pts[1..] {
                        let cur = project_world_to_screen(vp, w, rect);
                        if let (Some(a), Some(b)) = (prev, cur) {
                            painter.line_segment([a, b], egui::Stroke::new(3.0, sel_col));
                        }
                        prev = cur;
                    }
                    let mid = pts[pts.len() / 2];
                    if let Some(sp) =
                        project_world_to_screen(vp, [mid[0], mid[1], mid[2] + 0.25], rect)
                    {
                        let lbl = if p.name.is_empty() {
                            p.kind.label()
                        } else {
                            p.name.as_str()
                        };
                        painter.text(
                            sp,
                            egui::Align2::CENTER_BOTTOM,
                            lbl,
                            egui::FontId::proportional(11.5),
                            sel_col,
                        );
                    }
                } else {
                    let p0 = [p.x_min, p.y, p.z];
                    let p1 = [p.x_max, p.y2.unwrap_or(p.y), p.z2.unwrap_or(p.z)];
                    let steps = 8usize;
                    let mut prev = project_world_to_screen(vp, p0, rect);
                    for i in 1..=steps {
                        let t = i as f32 / steps as f32;
                        let w = [
                            p0[0] + (p1[0] - p0[0]) * t,
                            p0[1] + (p1[1] - p0[1]) * t,
                            p0[2] + (p1[2] - p0[2]) * t,
                        ];
                        let cur = project_world_to_screen(vp, w, rect);
                        if let (Some(a), Some(b)) = (prev, cur) {
                            painter.line_segment([a, b], egui::Stroke::new(3.0, sel_col));
                        }
                        prev = cur;
                    }
                    let mid = [
                        0.5 * (p0[0] + p1[0]),
                        0.5 * (p0[1] + p1[1]),
                        0.5 * (p0[2] + p1[2]) + 0.25,
                    ];
                    if let Some(sp) = project_world_to_screen(vp, mid, rect) {
                        let lbl = if p.name.is_empty() {
                            p.kind.label()
                        } else {
                            p.name.as_str()
                        };
                        painter.text(
                            sp,
                            egui::Align2::CENTER_BOTTOM,
                            lbl,
                            egui::FontId::proportional(11.5),
                            sel_col,
                        );
                    }
                }
            }
        }
        if let Some(ref sel_drap_uid) = self.selection.drapery_uid {
            if let Some(d) = patch.draperies.iter().find(|d| &d.uid == sel_drap_uid) {
                let z_bot = d.z_bottom();
                let z_top = d.z_top;
                let outline = egui::Stroke::new(2.0, sel_col);
                let fill = egui::Color32::from_rgba_unmultiplied(90, 185, 255, 28);
                for (a, b) in d.panel_segments_2d() {
                    let corners = [
                        project_world_to_screen(vp, [a[0], a[1], z_bot], rect),
                        project_world_to_screen(vp, [b[0], b[1], z_bot], rect),
                        project_world_to_screen(vp, [b[0], b[1], z_top], rect),
                        project_world_to_screen(vp, [a[0], a[1], z_top], rect),
                    ];
                    if let [Some(c0), Some(c1), Some(c2), Some(c3)] = corners {
                        painter.add(egui::Shape::convex_polygon(
                            vec![c0, c1, c2, c3],
                            fill,
                            outline,
                        ));
                    } else {
                        for i in 0..4 {
                            if let (Some(p0), Some(p1)) = (corners[i], corners[(i + 1) % 4]) {
                                painter.line_segment([p0, p1], outline);
                            }
                        }
                    }
                }
                let mid = [0.5 * (d.x1 + d.x2), 0.5 * (d.y1 + d.y2), z_top + 0.25];
                if let Some(sp) = project_world_to_screen(vp, mid, rect) {
                    let lbl = if d.name.is_empty() {
                        d.kind.label()
                    } else {
                        d.name.as_str()
                    };
                    painter.text(
                        sp,
                        egui::Align2::CENTER_BOTTOM,
                        lbl,
                        egui::FontId::proportional(11.5),
                        sel_col,
                    );
                }
            }
        }
        if let Some(ref sel_so_uid) = self.selection.scene_object_uid {
            if let Some(obj) = patch.scene_objects.iter().find(|o| &o.uid == sel_so_uid) {
                let corners = scene_object_world_bbox_corners(obj, scene_assets.get(&obj.asset_id));
                let proj: Vec<Option<egui::Pos2>> = corners
                    .iter()
                    .map(|&c| project_world_to_screen(vp, c, rect))
                    .collect();
                const EDGES: [(usize, usize); 12] = [
                    (0, 1),
                    (1, 2),
                    (2, 3),
                    (3, 0),
                    (4, 5),
                    (5, 6),
                    (6, 7),
                    (7, 4),
                    (0, 4),
                    (1, 5),
                    (2, 6),
                    (3, 7),
                ];
                let stroke = egui::Stroke::new(2.0, sel_col);
                for (a, b) in EDGES {
                    if let (Some(pa), Some(pb)) = (proj[a], proj[b]) {
                        painter.line_segment([pa, pb], stroke);
                    }
                }
                let top_mid = [
                    0.25 * (corners[4][0] + corners[5][0] + corners[6][0] + corners[7][0]),
                    0.25 * (corners[4][1] + corners[5][1] + corners[6][1] + corners[7][1]),
                    corners[4..=7]
                        .iter()
                        .map(|c| c[2])
                        .fold(f32::NEG_INFINITY, f32::max)
                        + 0.15,
                ];
                if let Some(sp) = project_world_to_screen(vp, top_mid, rect) {
                    let lbl = if obj.name.is_empty() {
                        obj.kind.as_str()
                    } else {
                        obj.name.as_str()
                    };
                    painter.text(
                        sp,
                        egui::Align2::CENTER_BOTTOM,
                        lbl,
                        egui::FontId::proportional(11.5),
                        sel_col,
                    );
                }
            }
        }
        if self.render3d.show_labels {
            for f in resolved.iter() {
                let pos = [f.position[0], f.position[1], f.position[2] + 0.35];
                if let Some(sp) = project_world_to_screen(vp, pos, rect) {
                    let is_sel = self.selection.fixtures.iter().any(|s| s == &f.id);
                    let color = if is_sel {
                        egui::Color32::from_rgb(130, 195, 255)
                    } else if f.channel_id.is_none() {
                        egui::Color32::from_rgb(120, 200, 215)
                    } else {
                        egui::Color32::from_gray(220)
                    };
                    let lbl = match f.channel_id {
                        Some(ch) => format!("#{ch}"),
                        None => f.name.clone(),
                    };
                    painter.text(
                        sp,
                        egui::Align2::CENTER_BOTTOM,
                        lbl,
                        egui::FontId::monospace(11.0),
                        color,
                    );
                }
            }
            for fp in &patch.focus_points {
                if let Some(sp) = project_world_to_screen(vp, fp.pos(), rect) {
                    let rgb = viz_render::math::parse_hex_color(&fp.color);
                    let col = egui::Color32::from_rgb(
                        (rgb[0] * 255.0) as u8,
                        (rgb[1] * 255.0) as u8,
                        (rgb[2] * 255.0) as u8,
                    );
                    let st = egui::Stroke::new(1.4, col);
                    painter.circle_stroke(sp, 6.0, st);
                    painter
                        .line_segment([sp + egui::vec2(-8.0, 0.0), sp + egui::vec2(8.0, 0.0)], st);
                    painter
                        .line_segment([sp + egui::vec2(0.0, -8.0), sp + egui::vec2(0.0, 8.0)], st);
                    painter.text(
                        sp + egui::vec2(0.0, -9.0),
                        egui::Align2::CENTER_BOTTOM,
                        &fp.name,
                        egui::FontId::proportional(10.5),
                        col,
                    );
                }
            }
        }

        // DWG fixture discovery 3D preview markers & drop-lines
        if let Some(ref dlg) = self.underlay.dwg_discovery_dialog {
            let side_elev = patch
                .underlays
                .iter()
                .find(|u| u.visible && u.plane == viz_core::UnderlayPlane::Side)
                .map(|u| u.elevation);
            for (g_idx, grp) in dlg.groups.iter().enumerate() {
                if !grp.enabled {
                    continue;
                }
                if dlg.inspected_group_idx.is_some_and(|i| i != g_idx) {
                    continue;
                }
                for fx in &grp.fixtures {
                    let z = fx.effective_z();
                    let w3 = [fx.pos[0], fx.pos[1], z];
                    let col = match fx.z_source {
                        crate::dwg_detect::ZSource::SectionExact => {
                            egui::Color32::from_rgb(70, 220, 125)
                        }
                        crate::dwg_detect::ZSource::SectionPipe => {
                            egui::Color32::from_rgb(55, 210, 195)
                        }
                        crate::dwg_detect::ZSource::SectionAmbiguous => {
                            egui::Color32::from_rgb(245, 200, 65)
                        }
                        crate::dwg_detect::ZSource::Floor => egui::Color32::from_rgb(80, 165, 250),
                        crate::dwg_detect::ZSource::ExistingPipe
                        | crate::dwg_detect::ZSource::DefaultZ => {
                            egui::Color32::from_rgb(80, 215, 235)
                        }
                    };
                    if let Some(sp) = project_world_to_screen(vp, w3, rect) {
                        painter.circle_stroke(sp, 6.0, egui::Stroke::new(2.0, col));
                        painter.circle_filled(sp, 2.5, col);
                        if z > 0.05 {
                            if let Some(sp_fl) =
                                project_world_to_screen(vp, [fx.pos[0], fx.pos[1], 0.0], rect)
                            {
                                painter.line_segment(
                                    [sp, sp_fl],
                                    egui::Stroke::new(1.0, col.gamma_multiply(0.45)),
                                );
                            }
                        }
                        if let Some(sx) = side_elev {
                            if let Some(sp_sec) =
                                project_world_to_screen(vp, [sx, fx.pos[1], z], rect)
                            {
                                painter.line_segment(
                                    [sp, sp_sec],
                                    egui::Stroke::new(1.0, col.gamma_multiply(0.35)),
                                );
                            }
                        }
                    }
                }
            }
            if dlg.create_pipes {
                let p_col = egui::Color32::from_rgb(55, 210, 195);
                for dp in &dlg.pipes {
                    if !dp.enabled {
                        continue;
                    }
                    if let (Some(s0), Some(s1)) = (
                        project_world_to_screen(vp, [dp.x_min, dp.y, dp.z], rect),
                        project_world_to_screen(vp, [dp.x_max, dp.y, dp.z], rect),
                    ) {
                        painter.line_segment([s0, s1], egui::Stroke::new(2.0, p_col));
                    }
                }
            }
        }

        // Visual markers for all selected fixtures' focus targets
        let multi_sel = self.selection.fixtures.len() > 1;
        for sel_id in &self.selection.fixtures {
            if let Some(f) = resolved.iter().find(|f| f.id == *sel_id) {
                let target = self
                    .render3d
                    .focus_preview
                    .iter()
                    .find(|(id, _)| id == sel_id)
                    .map_or(f.focus_point, |(_, p)| *p);
                if let (Some(p_src), Some(p_tgt)) = (
                    project_world_to_screen(vp, f.position, rect),
                    project_world_to_screen(vp, target, rect),
                ) {
                    let accent = egui::Color32::from_rgb(255, 200, 80);
                    painter.line_segment([p_src, p_tgt], egui::Stroke::new(1.5, accent));
                    painter.circle_stroke(p_tgt, 6.0, egui::Stroke::new(1.8, accent));
                    if !multi_sel || self.selection.fixtures.last() == Some(sel_id) {
                        painter.text(
                            p_tgt + egui::vec2(10.0, -8.0),
                            egui::Align2::LEFT_BOTTOM,
                            format!("({:.2}, {:.2}, {:.2})", target[0], target[1], target[2]),
                            egui::FontId::monospace(10.5),
                            accent,
                        );
                    }
                }
            }
        }
        // Floating banner when all fixtures are unplaced in 3D
        self.show_unplaced_banner(ui, rect, &patch);
        // Interactive 3D ViewCube overlay (top-right corner)
        viewcube::show_viewcube(ui, rect, &mut self.camera, &mut self.camera_transition);

        // Translucent 3D Viewport HUD pill (top-left corner)
        if rect.width() > 260.0 {
            egui::Area::new(ui.make_persistent_id("stage3d_hud_pill"))
                .order(egui::Order::Foreground)
                .fixed_pos(rect.left_top() + egui::vec2(10.0, 10.0))
                .show(ui.ctx(), |ui| {
                    ui_widgets::hud_pill_frame().show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 4.0;
                            if ui.small_button(crate::tr("Iso")).clicked() {
                                self.camera_transition = None;
                                self.camera = OrbitCamera::iso();
                            }
                            if ui.small_button(crate::tr("Front")).clicked() {
                                self.camera_transition = None;
                                self.camera = OrbitCamera::front();
                            }
                            if ui.small_button(crate::tr("Top")).clicked() {
                                self.camera_transition = None;
                                self.camera = OrbitCamera::top();
                            }
                            if ui.small_button(crate::tr("Side")).clicked() {
                                self.camera_transition = None;
                                self.camera = OrbitCamera::side();
                            }
                            ui.separator();
                            ui.toggle_value(&mut self.render3d.focus_mode, crate::tr("Focus 3D"))
                                .on_hover_text(crate::tr(
                                    "Click/drag on stage to aim selected fixture(s)",
                                ));
                            if self.render3d.focus_mode {
                                let cur_3d = match self.plan_state.focus_mode {
                                    FocusMode::Parallel => FocusMode::Parallel,
                                    _ => FocusMode::Point,
                                };
                                for mode in [FocusMode::Point, FocusMode::Parallel] {
                                    if ui.selectable_label(cur_3d == mode, mode.label()).clicked() {
                                        self.plan_state.focus_mode = mode;
                                    }
                                }
                                ui.label("Z:");
                                ui.add(
                                    egui::DragValue::new(&mut self.render3d.focus_height_z)
                                        .speed(0.05)
                                        .range(0.0..=4.0)
                                        .suffix(" m"),
                                );
                                if ui.small_button(crate::tr("Floor")).clicked() {
                                    self.render3d.focus_height_z = 0.0;
                                }
                                if ui.small_button(crate::tr("Face")).clicked() {
                                    self.render3d.focus_height_z = 1.6;
                                }
                            }
                        });
                    });
                });
        }
    }
}
