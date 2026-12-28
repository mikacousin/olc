//! Main 3D Stage, 2D Plan, and DMX Grid views.

use super::*;
use crate::plan_view::PlanUnderlayDrawItem;

impl VizApp {
    pub(crate) fn split_2d_3d(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        if avail.width() < 60.0 || avail.height() < 60.0 {
            return;
        }
        let divider_w = 5.0;
        let min_pane = 200.0_f32.min(avail.width() * 0.35);
        let max_left = (avail.width() - divider_w - min_pane).max(min_pane);
        let left_w = (avail.width() * ui_widgets::clamp_split_ratio(self.split_ratio))
            .clamp(min_pane, max_left);

        let left_rect =
            egui::Rect::from_min_max(avail.min, egui::pos2(avail.left() + left_w, avail.bottom()));
        let div_rect = egui::Rect::from_min_max(
            egui::pos2(left_rect.right(), avail.top()),
            egui::pos2(left_rect.right() + divider_w, avail.bottom()),
        );
        let right_rect =
            egui::Rect::from_min_max(egui::pos2(div_rect.right(), avail.top()), avail.max);

        ui.scope_builder(egui::UiBuilder::new().max_rect(left_rect), |ui| {
            ui.set_clip_rect(left_rect);
            self.plan_2d(ui);
        });

        let div_resp = ui.interact(
            div_rect,
            ui.scope_id().with("split_2d_3d_divider"),
            egui::Sense::click_and_drag(),
        );
        if div_resp.hovered() || div_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if div_resp.dragged() {
            let delta = div_resp.drag_delta().x;
            let usable = (avail.width() - divider_w).max(1.0);
            self.split_ratio = ui_widgets::clamp_split_ratio(self.split_ratio + delta / usable);
        }
        if div_resp.double_clicked() {
            self.split_ratio = 0.5;
        }

        let sep_color = if div_resp.hovered() || div_resp.dragged() {
            theme::DARK.accent
        } else {
            theme::DARK.border_subtle
        };
        let sep_x = div_rect.center().x;
        ui.painter().line_segment(
            [
                egui::pos2(sep_x, div_rect.top()),
                egui::pos2(sep_x, div_rect.bottom()),
            ],
            egui::Stroke::new(
                if div_resp.hovered() || div_resp.dragged() {
                    2.0
                } else {
                    1.0
                },
                sep_color,
            ),
        );

        ui.scope_builder(egui::UiBuilder::new().max_rect(right_rect), |ui| {
            ui.set_clip_rect(right_rect);
            self.stage_3d(ui);
        });
    }

    pub(crate) fn quad_2d_3d(&mut self, ui: &mut egui::Ui) {
        let avail = ui.available_rect_before_wrap();
        if avail.width() < 80.0 || avail.height() < 80.0 {
            return;
        }
        let div = 5.0;
        let min_x = 180.0_f32.min(avail.width() * 0.35);
        let max_x = (avail.width() - div - min_x).max(min_x);
        let left_w =
            (avail.width() * ui_widgets::clamp_split_ratio(self.split_ratio)).clamp(min_x, max_x);

        let min_y = 140.0_f32.min(avail.height() * 0.35);
        let max_y = (avail.height() - div - min_y).max(min_y);
        let top_h =
            (avail.height() * ui_widgets::clamp_split_ratio(self.quad_split_y)).clamp(min_y, max_y);

        let x_div = avail.left() + left_w;
        let y_div = avail.top() + top_h;

        let top_left = egui::Rect::from_min_max(avail.min, egui::pos2(x_div, y_div));
        let top_right = egui::Rect::from_min_max(
            egui::pos2(x_div + div, avail.top()),
            egui::pos2(avail.right(), y_div),
        );
        let bot_left = egui::Rect::from_min_max(
            egui::pos2(avail.left(), y_div + div),
            egui::pos2(x_div, avail.bottom()),
        );
        let bot_right = egui::Rect::from_min_max(egui::pos2(x_div + div, y_div + div), avail.max);

        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_top")
                .max_rect(top_left),
            |ui| {
                ui.set_clip_rect(top_left);
                self.plan_2d_with_projection(ui, PlanProjection::Top, true);
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_3d")
                .max_rect(top_right),
            |ui| {
                ui.set_clip_rect(top_right);
                self.stage_3d(ui);
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_front")
                .max_rect(bot_left),
            |ui| {
                ui.set_clip_rect(bot_left);
                self.plan_2d_with_projection(ui, PlanProjection::Front, true);
            },
        );
        ui.scope_builder(
            egui::UiBuilder::new()
                .id_salt("quad_side")
                .max_rect(bot_right),
            |ui| {
                ui.set_clip_rect(bot_right);
                self.plan_2d_with_projection(ui, PlanProjection::Side, true);
            },
        );

        let v_div_rect = egui::Rect::from_min_max(
            egui::pos2(x_div, avail.top()),
            egui::pos2(x_div + div, avail.bottom()),
        );
        let v_resp = ui.interact(
            v_div_rect,
            ui.scope_id().with("quad_v_divider"),
            egui::Sense::click_and_drag(),
        );
        if v_resp.hovered() || v_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeHorizontal);
        }
        if v_resp.dragged() {
            let usable = (avail.width() - div).max(1.0);
            self.split_ratio =
                ui_widgets::clamp_split_ratio(self.split_ratio + v_resp.drag_delta().x / usable);
        }
        if v_resp.double_clicked() {
            self.split_ratio = 0.5;
        }
        ui.painter().line_segment(
            [
                egui::pos2(v_div_rect.center().x, avail.top()),
                egui::pos2(v_div_rect.center().x, avail.bottom()),
            ],
            egui::Stroke::new(
                if v_resp.hovered() || v_resp.dragged() {
                    2.0
                } else {
                    1.0
                },
                if v_resp.hovered() || v_resp.dragged() {
                    theme::DARK.accent
                } else {
                    theme::DARK.border_subtle
                },
            ),
        );

        let h_div_rect = egui::Rect::from_min_max(
            egui::pos2(avail.left(), y_div),
            egui::pos2(avail.right(), y_div + div),
        );
        let h_resp = ui.interact(
            h_div_rect,
            ui.scope_id().with("quad_h_divider"),
            egui::Sense::click_and_drag(),
        );
        if h_resp.hovered() || h_resp.dragged() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::ResizeVertical);
        }
        if h_resp.dragged() {
            let usable = (avail.height() - div).max(1.0);
            self.quad_split_y =
                ui_widgets::clamp_split_ratio(self.quad_split_y + h_resp.drag_delta().y / usable);
        }
        if h_resp.double_clicked() {
            self.quad_split_y = 0.5;
        }
        ui.painter().line_segment(
            [
                egui::pos2(avail.left(), h_div_rect.center().y),
                egui::pos2(avail.right(), h_div_rect.center().y),
            ],
            egui::Stroke::new(
                if h_resp.hovered() || h_resp.dragged() {
                    2.0
                } else {
                    1.0
                },
                if h_resp.hovered() || h_resp.dragged() {
                    theme::DARK.accent
                } else {
                    theme::DARK.border_subtle
                },
            ),
        );
    }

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

    pub(crate) fn show_unplaced_banner(
        &mut self,
        ui: &mut egui::Ui,
        rect: egui::Rect,
        patch: &viz_core::Patch,
    ) {
        if patch.fixtures.is_empty() || patch.fixtures.iter().any(|f| f.placed) {
            return;
        }
        let count = patch
            .fixtures
            .iter()
            .filter(|f| f.channel.is_some())
            .count();
        if count == 0 {
            return;
        }
        let pos = egui::pos2(rect.center().x - 170.0, rect.top() + 10.0);
        egui::Area::new(ui.make_persistent_id("unplaced_fixtures_banner"))
            .fixed_pos(pos)
            .order(egui::Order::Foreground)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .fill(egui::Color32::from_rgba_unmultiplied(32, 36, 44, 230))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(format!("{count} fixtures not placed in 3D"));
                            if ui.small_button(crate::tr("Auto-layout Grid")).clicked() {
                                self.auto_layout_unplaced_fixtures(patch, &[]);
                            }
                        });
                    });
            });
    }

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
            &patch,
            &resolved,
            &scenery,
            &scene_assets,
            &fixture_models,
            self.render3d.model_quality,
            insert_entry,
            self.selection.pipe_uid.as_deref(),
            self.selection.drapery_uid.as_deref(),
            self.selection.focus_point_uid.as_deref(),
            self.selection.annotation_uid.as_deref(),
            self.selection.scene_object_uid.as_deref(),
            self.underlay.selected_uid.as_deref(),
            &self.underlay.rt,
            &underlay_draws,
            &dwg_preview,
            &dwg_pipes_preview,
            &dwg_draperies_preview,
            dwg_section_overlay,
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

    pub(crate) fn set_user_origin(&mut self, origin: [f32; 2], commit: bool) {
        self.source.apply_user_origin_local(origin);
        self.send_throttled(
            VizCommand::SetStage {
                enabled: None,
                width: None,
                depth: None,
                color: None,
                grid_spacing: None,
                fog_density: None,
                user_origin: Some(origin),
                commit,
            },
            commit,
        );
    }

    pub(crate) fn levels(&self, ui: &mut egui::Ui) {
        let Some(frame) = self.source.universe(self.selected_universe) else {
            ui.label(crate::tr("Waiting for data…"));
            return;
        };
        let avail = ui.available_width();
        let cell = (avail / COLUMNS as f32).clamp(10.0, 40.0);
        let rows = DMX_CHANNELS / COLUMNS;
        let (rect, _) = ui.allocate_exact_size(
            egui::vec2(cell * COLUMNS as f32, cell * rows as f32),
            egui::Sense::hover(),
        );
        let painter = ui.painter_at(rect);
        for (i, &v) in frame.iter().enumerate() {
            let (col, row) = (i % COLUMNS, i / COLUMNS);
            let r = egui::Rect::from_min_size(
                rect.min + egui::vec2(col as f32 * cell, row as f32 * cell),
                egui::vec2(cell - 1.0, cell - 1.0),
            );
            painter.rect_filled(r, 1.0, egui::Color32::from_gray(v));
            if cell >= 24.0 {
                let text_color = if v > 127 {
                    egui::Color32::BLACK
                } else {
                    egui::Color32::WHITE
                };
                painter.text(
                    r.center(),
                    egui::Align2::CENTER_CENTER,
                    v.to_string(),
                    egui::FontId::monospace(10.0),
                    text_color,
                );
            }
        }
    }
}

/// Shortest 2D screen-space distance from point `p` to segment `[a, b]`.
fn point_to_segment_2d(p: egui::Pos2, a: egui::Pos2, b: egui::Pos2) -> f32 {
    let ab = b - a;
    let len_sq = ab.length_sq();
    if len_sq < 1e-6 {
        return p.distance(a);
    }
    let t = ((p - a).dot(ab) / len_sq).clamp(0.0, 1.0);
    p.distance(a + ab * t)
}

/// Ray intersection against a vertical rectangular drapery panel `[p0, p1] × [z_bot, z_top]`.
/// Returns `Some(t)` with ray distance `t > 0.05` if hit, `None` otherwise.
fn ray_vertical_panel_hit(
    orig: [f32; 3],
    dir: [f32; 3],
    p0: [f32; 2],
    p1: [f32; 2],
    z_bot: f32,
    z_top: f32,
) -> Option<f32> {
    let ex = p1[0] - p0[0];
    let ey = p1[1] - p0[1];
    let len_sq = ex * ex + ey * ey;
    if len_sq < 1e-6 {
        return None;
    }
    let nx = -ey;
    let ny = ex;
    let denom = dir[0] * nx + dir[1] * ny;
    if denom.abs() < 1e-5 {
        return None;
    }
    let t = ((p0[0] - orig[0]) * nx + (p0[1] - orig[1]) * ny) / denom;
    if t <= 0.05 {
        return None;
    }
    let hx = orig[0] + t * dir[0];
    let hy = orig[1] + t * dir[1];
    let hz = orig[2] + t * dir[2];
    if hz < z_bot - 0.05 || hz > z_top + 0.05 {
        return None;
    }
    let u = ((hx - p0[0]) * ex + (hy - p0[1]) * ey) / len_sq;
    if (-0.02..=1.02).contains(&u) {
        Some(t)
    } else {
        None
    }
}

pub(crate) fn scene_object_world_bbox_corners(
    obj: &viz_core::SceneObject,
    asset: Option<&viz_core::SceneAsset>,
) -> [[f32; 3]; 8] {
    let (min_l, max_l) = if !obj.primitive.is_empty() {
        let sx = obj.size[0].max(0.05) * 0.5;
        let sy = obj.size[1].max(0.05) * 0.5;
        let sz = obj.size[2].max(0.05);
        ([-sx, -sy, 0.0], [sx, sy, sz])
    } else if let Some(a) = asset.filter(|a| !a.vertices.is_empty()) {
        let mut mn = [f32::INFINITY; 3];
        let mut mx = [f32::NEG_INFINITY; 3];
        for v in &a.vertices {
            for k in 0..3 {
                mn[k] = mn[k].min(v[k]);
                mx[k] = mx[k].max(v[k]);
            }
        }
        (mn, mx)
    } else {
        ([-0.5, -0.5, 0.0], [0.5, 0.5, 1.0])
    };
    let mat = obj.world_matrix();
    let local = [
        [min_l[0], min_l[1], min_l[2]],
        [max_l[0], min_l[1], min_l[2]],
        [max_l[0], max_l[1], min_l[2]],
        [min_l[0], max_l[1], min_l[2]],
        [min_l[0], min_l[1], max_l[2]],
        [max_l[0], min_l[1], max_l[2]],
        [max_l[0], max_l[1], max_l[2]],
        [min_l[0], max_l[1], max_l[2]],
    ];
    let mut out = [[0.0; 3]; 8];
    for (i, p) in local.iter().enumerate() {
        out[i] = viz_core::SceneObject::transform_point_mat(&mat, *p);
    }
    out
}

fn ray_aabb_hit(orig: [f32; 3], dir: [f32; 3], bmin: [f32; 3], bmax: [f32; 3]) -> Option<f32> {
    let mut tmin = 0.05f32;
    let mut tmax = f32::INFINITY;
    for k in 0..3 {
        if dir[k].abs() < 1e-6 {
            if orig[k] < bmin[k] || orig[k] > bmax[k] {
                return None;
            }
        } else {
            let inv = 1.0 / dir[k];
            let mut t1 = (bmin[k] - orig[k]) * inv;
            let mut t2 = (bmax[k] - orig[k]) * inv;
            if t1 > t2 {
                std::mem::swap(&mut t1, &mut t2);
            }
            tmin = tmin.max(t1);
            tmax = tmax.min(t2);
            if tmin > tmax {
                return None;
            }
        }
    }
    Some(tmin)
}

fn ray_triangle_hit(
    orig: [f32; 3],
    dir: [f32; 3],
    v0: [f32; 3],
    v1: [f32; 3],
    v2: [f32; 3],
) -> Option<f32> {
    let e1 = [v1[0] - v0[0], v1[1] - v0[1], v1[2] - v0[2]];
    let e2 = [v2[0] - v0[0], v2[1] - v0[1], v2[2] - v0[2]];
    let h = [
        dir[1] * e2[2] - dir[2] * e2[1],
        dir[2] * e2[0] - dir[0] * e2[2],
        dir[0] * e2[1] - dir[1] * e2[0],
    ];
    let a = e1[0] * h[0] + e1[1] * h[1] + e1[2] * h[2];
    if a.abs() < 1e-6 {
        return None;
    }
    let f = 1.0 / a;
    let s = [orig[0] - v0[0], orig[1] - v0[1], orig[2] - v0[2]];
    let u = f * (s[0] * h[0] + s[1] * h[1] + s[2] * h[2]);
    if !(0.0..=1.0).contains(&u) {
        return None;
    }
    let q = [
        s[1] * e1[2] - s[2] * e1[1],
        s[2] * e1[0] - s[0] * e1[2],
        s[0] * e1[1] - s[1] * e1[0],
    ];
    let v = f * (dir[0] * q[0] + dir[1] * q[1] + dir[2] * q[2]);
    if v < 0.0 || u + v > 1.0 {
        return None;
    }
    let t = f * (e2[0] * q[0] + e2[1] * q[1] + e2[2] * q[2]);
    (t > 0.05).then_some(t)
}

#[cfg(test)]
mod picking_3d_tests {
    use super::*;

    #[test]
    fn point_to_segment_2d_clamps_to_endpoints_and_midpoint() {
        let a = egui::pos2(0.0, 0.0);
        let b = egui::pos2(10.0, 0.0);
        assert!((point_to_segment_2d(egui::pos2(5.0, 3.0), a, b) - 3.0).abs() < 1e-4);
        assert!((point_to_segment_2d(egui::pos2(-4.0, 3.0), a, b) - 5.0).abs() < 1e-4);
        assert!((point_to_segment_2d(egui::pos2(14.0, 3.0), a, b) - 5.0).abs() < 1e-4);
    }

    #[test]
    fn ray_vertical_panel_hit_detects_drapery_and_rejects_misses() {
        // Curtain spanning X=-2..2 at Y=4, Z=0..6
        let hit = ray_vertical_panel_hit(
            [0.0, -6.0, 3.0],
            [0.0, 1.0, 0.0],
            [-2.0, 4.0],
            [2.0, 4.0],
            0.0,
            6.0,
        );
        assert!((hit.expect("should hit center") - 10.0).abs() < 1e-4);

        // Above curtain top -> miss
        assert!(
            ray_vertical_panel_hit(
                [0.0, -6.0, 7.0],
                [0.0, 1.0, 0.0],
                [-2.0, 4.0],
                [2.0, 4.0],
                0.0,
                6.0,
            )
            .is_none()
        );

        // Outside horizontal span -> miss
        assert!(
            ray_vertical_panel_hit(
                [5.0, -6.0, 3.0],
                [0.0, 1.0, 0.0],
                [-2.0, 4.0],
                [2.0, 4.0],
                0.0,
                6.0,
            )
            .is_none()
        );
    }
}
