//! Throttled OLC ZMQ command helpers and fixture actions.

use super::*;

impl VizApp {
    pub(crate) fn clear_object_selection(&mut self) {
        self.selected_pipe_uid = None;
        self.pipe_synced_uid = None;
        self.selected_drapery_uid = None;
        self.drapery_synced_uid = None;
        self.selected_focus_point_uid = None;
        self.fp_synced_uid = None;
        self.selected_annotation_uid = None;
        self.ann_synced_uid = None;
        self.selected_scene_object_uid = None;
        self.scene_obj_synced_uid = None;
    }

    pub(crate) fn open_scene_model_picker(&mut self) {
        if self.scene_import_pick_rx.is_some() {
            return;
        }
        let (tx, rx) = std::sync::mpsc::channel();
        self.scene_import_pick_rx = Some(rx);
        std::thread::spawn(move || {
            let picked = rfd::FileDialog::new()
                .add_filter("3D Models", &["glb", "obj", "3ds", "GLB", "OBJ", "3DS"])
                .pick_file();
            let _ = tx.send(picked);
        });
    }

    pub(crate) fn poll_scene_model_picker(&mut self) {
        if let Some(rx) = &self.scene_import_pick_rx {
            if let Ok(opt) = rx.try_recv() {
                self.scene_import_pick_rx = None;
                if let Some(path) = opt {
                    self.source.send_command(VizCommand::ImportSceneModel {
                        path: path.to_string_lossy().to_string(),
                        position: [0.0, 0.0, 0.0],
                    });
                }
            }
        }
    }

    pub(crate) fn send_scene_object_create(
        &mut self,
        name: &str,
        kind: &str,
        primitive: &str,
        size: [f32; 3],
        color: [f32; 3],
    ) {
        let layer = if matches!(primitive, "stage_deck" | "stairs" | "ramp") {
            "decks".to_string()
        } else {
            String::new()
        };
        self.source.send_command(VizCommand::CreateSceneObject {
            name: name.to_string(),
            kind: kind.to_string(),
            primitive: primitive.to_string(),
            asset_id: String::new(),
            position: [0.0, 0.0, 0.0],
            rotation: [0.0, 0.0, 0.0],
            scale: [1.0, 1.0, 1.0],
            size,
            color,
            layer,
            skirt: false,
            railings: String::new(),
            step_count: 0,
        });
    }

    pub(crate) fn send_batch(&self, label: &str, mut cmds: Vec<VizCommand>) {
        if cmds.is_empty() {
            return;
        }
        if cmds.len() == 1 {
            self.source.send_command(cmds.remove(0));
        } else {
            self.source.send_command(VizCommand::Batch {
                label: label.to_string(),
                commands: cmds,
            });
        }
    }

    pub(crate) fn build_fixture_focus_link_cmd(
        &self,
        f: &viz_core::Fixture,
        focus_point_uid: String,
        focus_pos: Option<[f32; 3]>,
    ) -> Option<VizCommand> {
        self.source
            .apply_fixture_focus_link_local(&f.id, &focus_point_uid, focus_pos);
        if let Some(ch) = f.channel {
            Some(VizCommand::Set3D {
                device_id: ch,
                part: f.patch_part(),
                position: None,
                focus_point: focus_pos,
                focus_point_uid: Some(focus_point_uid),
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: None,
                commit: true,
            })
        } else if let Some(uid) = f.plot_uid() {
            Some(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position: None,
                focus_point: focus_pos,
                focus_point_uid: Some(focus_point_uid),
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                label: None,
                gel: None,
                manufacturer: None,
                model: None,
                mode: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                commit: true,
            })
        } else {
            None
        }
    }

    pub(crate) fn send_fixture_focus_link(
        &mut self,
        f: &viz_core::Fixture,
        focus_point_uid: String,
        focus_pos: Option<[f32; 3]>,
    ) {
        if let Some(cmd) = self.build_fixture_focus_link_cmd(f, focus_point_uid, focus_pos) {
            self.source.send_command(cmd);
        }
    }

    pub(crate) fn batch_throttle_ok(&mut self, commit: bool) -> bool {
        let now = Instant::now();
        if !commit && now.duration_since(self.last_cmd_sent) < Duration::from_millis(33) {
            return false;
        }
        self.last_cmd_sent = now;
        true
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn build_fixture_update_cmd(
        &self,
        f: &viz_core::Fixture,
        position: Option<[f32; 3]>,
        focus_point: Option<[f32; 3]>,
        orientation: Option<[f32; 3]>,
        beam_angle: Option<f32>,
        beam_ratio: Option<f32>,
        beam_rotation: Option<f32>,
        shutters: Option<Shutters>,
        commit: bool,
    ) -> Option<VizCommand> {
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                position,
                focus_point,
                clear_focus_link: focus_point.is_some(),
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
                shutters,
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            Some(VizCommand::Set3D {
                device_id: ch,
                part: f.patch_part(),
                position,
                focus_point,
                focus_point_uid: None,
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
                shutters,
                gel: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: None,
                commit,
            })
        } else if let Some(uid) = f.plot_uid() {
            Some(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position,
                focus_point,
                focus_point_uid: None,
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
                shutters,
                label: None,
                gel: None,
                manufacturer: None,
                model: None,
                mode: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                commit,
            })
        } else {
            None
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn send_fixture_update_raw(
        &self,
        f: &viz_core::Fixture,
        position: Option<[f32; 3]>,
        focus_point: Option<[f32; 3]>,
        orientation: Option<[f32; 3]>,
        beam_angle: Option<f32>,
        beam_ratio: Option<f32>,
        beam_rotation: Option<f32>,
        shutters: Option<Shutters>,
        commit: bool,
    ) {
        if let Some(cmd) = self.build_fixture_update_cmd(
            f,
            position,
            focus_point,
            orientation,
            beam_angle,
            beam_ratio,
            beam_rotation,
            shutters,
            commit,
        ) {
            self.source.send_command(cmd);
        }
    }

    pub(crate) fn send_z_batch(&mut self, fixtures: &[viz_core::Fixture], z: f32, commit: bool) {
        if fixtures.is_empty() {
            return;
        }
        let updates: Vec<(String, [f32; 3])> = fixtures
            .iter()
            .map(|f| (f.id.clone(), [f.position.x, f.position.y, z]))
            .collect();
        self.source.apply_fixture_positions_local(&updates);
        if !self.batch_throttle_ok(commit) {
            return;
        }
        let cmds: Vec<VizCommand> = fixtures
            .iter()
            .filter_map(|f| {
                let pos = [f.position.x, f.position.y, z];
                self.build_fixture_update_cmd(
                    f,
                    Some(pos),
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    commit,
                )
            })
            .collect();
        self.send_batch("Set Z Height", cmds);
    }

    pub(crate) fn send_focus_batch(
        &mut self,
        patch: &viz_core::Patch,
        updates: &[(String, [f32; 3])],
        commit: bool,
    ) {
        if updates.is_empty() {
            return;
        }
        self.source.apply_fixture_focus_local(updates);
        let now = Instant::now();
        if !commit && now.duration_since(self.last_cmd_sent) < Duration::from_millis(33) {
            return;
        }
        self.last_cmd_sent = now;
        let mut cmds: Vec<VizCommand> = Vec::with_capacity(updates.len());
        for (fixture_id, target) in updates {
            if let Some(f) = patch.fixtures.iter().find(|f| &f.id == fixture_id) {
                if let Some(ch) = f.channel {
                    cmds.push(VizCommand::SetFocus {
                        device_id: ch,
                        part: f.patch_part(),
                        target: *target,
                        commit,
                    });
                } else if let Some(uid) = f.plot_uid() {
                    cmds.push(VizCommand::PlotUpdate {
                        uid: uid.to_string(),
                        position: None,
                        focus_point: Some(*target),
                        focus_point_uid: None,
                        orientation: None,
                        beam_angle: None,
                        beam_ratio: None,
                        beam_rotation: None,
                        shutters: None,
                        label: None,
                        gel: None,
                        manufacturer: None,
                        model: None,
                        mode: None,
                        layer: None,
                        notes: None,
                        static_gobo: None,
                        static_gobo_rotation: None,
                        static_iris: None,
                        beam_softness: None,
                        accessories: None,
                        commit,
                    });
                }
            }
        }
        self.send_batch("Set Focus", cmds);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn send_fixture_transform(
        &mut self,
        f: &viz_core::Fixture,
        position: Option<[f32; 3]>,
        focus_point: Option<[f32; 3]>,
        orientation: Option<[f32; 3]>,
        beam_angle: Option<f32>,
        beam_ratio: Option<f32>,
        beam_rotation: Option<f32>,
        commit: bool,
    ) {
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                position,
                focus_point,
                clear_focus_link: focus_point.is_some(),
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            if let (None, Some(target), None, None, None, None) = (
                position,
                focus_point,
                orientation,
                beam_angle,
                beam_ratio,
                beam_rotation,
            ) {
                self.send_throttled(
                    VizCommand::SetFocus {
                        device_id: ch,
                        part: f.patch_part(),
                        target,
                        commit,
                    },
                    commit,
                );
            } else {
                self.send_throttled(
                    VizCommand::Set3D {
                        device_id: ch,
                        part: f.patch_part(),
                        position,
                        focus_point,
                        focus_point_uid: None,
                        orientation,
                        beam_angle,
                        beam_ratio,
                        beam_rotation,
                        shutters: None,
                        gel: None,
                        layer: None,

                        notes: None,
                        static_gobo: None,
                        static_gobo_rotation: None,
                        static_iris: None,
                        beam_softness: None,
                        accessories: None,
                        placed: None,
                        commit,
                    },
                    commit,
                );
            }
        } else if let Some(uid) = f.plot_uid() {
            self.send_throttled(
                VizCommand::PlotUpdate {
                    uid: uid.to_string(),
                    position,
                    focus_point,
                    focus_point_uid: None,
                    orientation,
                    beam_angle,
                    beam_ratio,
                    beam_rotation,
                    shutters: None,
                    label: None,
                    gel: None,
                    manufacturer: None,
                    model: None,
                    mode: None,
                    layer: None,

                    notes: None,
                    static_gobo: None,
                    static_gobo_rotation: None,
                    static_iris: None,
                    beam_softness: None,
                    accessories: None,
                    commit,
                },
                commit,
            );
        }
    }

    pub(crate) fn send_fixture_shutters(
        &mut self,
        f: &viz_core::Fixture,
        shutters: Shutters,
        commit: bool,
    ) {
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                shutters: Some(shutters),
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            self.send_throttled(
                VizCommand::Set3D {
                    device_id: ch,
                    part: f.patch_part(),
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: Some(shutters),
                    gel: None,
                    layer: None,

                    notes: None,
                    static_gobo: None,
                    static_gobo_rotation: None,
                    static_iris: None,
                    beam_softness: None,
                    accessories: None,
                    placed: None,
                    commit,
                },
                commit,
            );
        } else if let Some(uid) = f.plot_uid() {
            self.send_throttled(
                VizCommand::PlotUpdate {
                    uid: uid.to_string(),
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: Some(shutters),
                    label: None,
                    gel: None,
                    manufacturer: None,
                    model: None,
                    mode: None,
                    layer: None,

                    notes: None,
                    static_gobo: None,
                    static_gobo_rotation: None,
                    static_iris: None,
                    beam_softness: None,
                    accessories: None,
                    commit,
                },
                commit,
            );
        }
    }

    pub(crate) fn build_fixture_gel_cmd(
        &self,
        f: &viz_core::Fixture,
        gel: String,
    ) -> Option<VizCommand> {
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                gel: Some(gel.clone()),
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            Some(VizCommand::Set3D {
                device_id: ch,
                part: f.patch_part(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: Some(gel),
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: None,
                commit: true,
            })
        } else if let Some(uid) = f.plot_uid() {
            Some(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                label: None,
                gel: Some(gel),
                manufacturer: None,
                model: None,
                mode: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                commit: true,
            })
        } else {
            None
        }
    }

    pub(crate) fn send_fixture_gel(&self, f: &viz_core::Fixture, gel: String) {
        if let Some(cmd) = self.build_fixture_gel_cmd(f, gel) {
            self.source.send_command(cmd);
        }
    }

    pub(crate) fn build_fixture_layer_cmd(
        &self,
        f: &viz_core::Fixture,
        layer: String,
    ) -> Option<VizCommand> {
        self.source.apply_fixture_layer_local(&f.id, &layer);
        if let Some(ch) = f.channel {
            Some(VizCommand::Set3D {
                device_id: ch,
                part: f.patch_part(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: None,
                layer: Some(layer),
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: None,
                commit: true,
            })
        } else if let Some(uid) = f.plot_uid() {
            Some(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                label: None,
                gel: None,
                manufacturer: None,
                model: None,
                mode: None,
                layer: Some(layer),
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                commit: true,
            })
        } else {
            None
        }
    }

    pub(crate) fn send_fixture_layer(&self, f: &viz_core::Fixture, layer: String) {
        if let Some(cmd) = self.build_fixture_layer_cmd(f, layer) {
            self.source.send_command(cmd);
        }
    }

    pub(crate) fn send_fixture_notes(&self, f: &viz_core::Fixture, notes: String) {
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                notes: Some(notes.clone()),
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            self.source.send_command(VizCommand::Set3D {
                device_id: ch,
                part: f.patch_part(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: None,
                layer: None,
                notes: Some(notes),
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: None,
                commit: true,
            });
        } else if let Some(uid) = f.plot_uid() {
            self.source.send_command(VizCommand::PlotUpdate {
                uid: uid.to_string(),
                position: None,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                label: None,
                gel: None,
                manufacturer: None,
                model: None,
                mode: None,
                layer: None,
                notes: Some(notes),
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                commit: true,
            });
        }
    }

    pub(crate) fn upsert_layer(&self, layer: viz_core::PlanLayer) {
        self.source.apply_layer_local(layer.clone());
        self.source.send_command(VizCommand::LayerUpsert { layer });
    }

    pub(crate) fn delete_layer(&mut self, id: &str) {
        self.source.apply_layer_delete_local(id);
        self.source
            .send_command(VizCommand::LayerDelete { id: id.to_string() });
        if self.plan_settings.active_layer == id {
            self.plan_settings.active_layer = viz_core::LAYER_LIGHTING.to_string();
        }
        if self.selected_layer_id == id {
            self.selected_layer_id = viz_core::LAYER_LIGHTING.to_string();
            self.layer_synced_id = None;
        }
    }

    pub(crate) fn upsert_underlay(&self, underlay: viz_core::PlanUnderlay) {
        self.source.apply_underlay_upsert_local(underlay.clone());
        self.source.send_command(VizCommand::UnderlayUpsert { underlay });
    }

    pub(crate) fn delete_underlay(&self, uid: &str) {
        self.source.apply_underlay_delete_local(uid);
        self.source.send_command(VizCommand::UnderlayDelete {
            uid: uid.to_string(),
        });
    }

    pub(crate) fn open_underlay_file_picker(&mut self) {
        if self.underlay_pick_rx.is_some() {
            return;
        }
        let initial_dir = self.export_last_dir.clone();
        let (tx, rx) = mpsc::channel();
        self.underlay_pick_rx = Some(rx);
        std::thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Import Floorplan Underlay (PDF / DXF / DWG / PNG / JPG)")
                .add_filter("Floorplans", &["pdf", "dxf", "dwg", "png", "jpg", "jpeg"]);
            if let Some(dir) = initial_dir {
                dialog = dialog.set_directory(dir);
            }
            let _ = tx.send(dialog.pick_file());
        });
    }

    pub(crate) fn active_layer_or_default(
        &self,
        default_layer: &str,
        patch: &viz_core::Patch,
    ) -> String {
        if let Some(l) = patch
            .effective_layers()
            .iter()
            .find(|l| l.id == self.plan_settings.active_layer && !l.builtin && !l.locked)
        {
            l.id.clone()
        } else {
            default_layer.to_string()
        }
    }

    pub(crate) fn active_layer_for_new_fixture(&self) -> Option<String> {
        let id = self.plan_settings.active_layer.as_str();
        if matches!(
            id,
            "" | viz_core::LAYER_LIGHTING
                | viz_core::LAYER_UNDERLAY
                | viz_core::LAYER_STAGE
                | viz_core::LAYER_SCENERY
                | viz_core::LAYER_RIGGING
                | viz_core::LAYER_ANNOTATIONS
        ) {
            None
        } else {
            Some(id.to_string())
        }
    }

    pub(crate) fn send_fixture_optics_accessories(
        &mut self,
        f: &viz_core::Fixture,
        static_gobo: Option<String>,
        static_gobo_rotation: Option<f32>,
        static_iris: Option<f32>,
        accessories: Option<Vec<String>>,
        commit: bool,
    ) {
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                static_gobo: static_gobo.clone(),
                static_gobo_rotation,
                static_iris,
                accessories: accessories.clone(),
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            self.send_throttled(
                VizCommand::Set3D {
                    device_id: ch,
                    part: f.patch_part(),
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: None,
                    gel: None,
                    layer: None,
                    notes: None,
                    static_gobo,
                    static_gobo_rotation,
                    static_iris,
                    beam_softness: None,
                    accessories,
                    placed: None,
                    commit,
                },
                commit,
            );
        } else if let Some(uid) = f.plot_uid() {
            self.send_throttled(
                VizCommand::PlotUpdate {
                    uid: uid.to_string(),
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: None,
                    label: None,
                    gel: None,
                    manufacturer: None,
                    model: None,
                    mode: None,
                    layer: None,
                    notes: None,
                    static_gobo,
                    static_gobo_rotation,
                    static_iris,
                    beam_softness: None,
                    accessories,
                    commit,
                },
                commit,
            );
        }
    }

    pub(crate) fn send_fixture_beam_softness(
        &mut self,
        f: &viz_core::Fixture,
        beam_softness: f32,
        commit: bool,
    ) {
        let soft = beam_softness.clamp(0.0, 1.0);
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                beam_softness: Some(soft),
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            self.send_throttled(
                VizCommand::Set3D {
                    device_id: ch,
                    part: f.patch_part(),
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: None,
                    gel: None,
                    layer: None,
                    notes: None,
                    static_gobo: None,
                    static_gobo_rotation: None,
                    static_iris: None,
                    beam_softness: Some(soft),
                    accessories: None,
                    placed: None,
                    commit,
                },
                commit,
            );
        } else if let Some(uid) = f.plot_uid() {
            self.send_throttled(
                VizCommand::PlotUpdate {
                    uid: uid.to_string(),
                    position: None,
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: None,
                    label: None,
                    gel: None,
                    manufacturer: None,
                    model: None,
                    mode: None,
                    layer: None,
                    notes: None,
                    static_gobo: None,
                    static_gobo_rotation: None,
                    static_iris: None,
                    beam_softness: Some(soft),
                    accessories: None,
                    commit,
                },
                commit,
            );
        }
    }

    pub(crate) fn send_fixture_placed(
        &mut self,
        f: &viz_core::Fixture,
        placed: bool,
        position: Option<[f32; 3]>,
    ) {
        self.source.apply_fixture_edit_local(
            &f.id,
            viz_source::FixtureLocalEdit {
                position,
                placed: Some(placed),
                ..Default::default()
            },
        );
        if let Some(ch) = f.channel {
            self.source.send_command(VizCommand::Set3D {
                device_id: ch,
                part: f.patch_part(),
                position,
                focus_point: None,
                focus_point_uid: None,
                orientation: None,
                beam_angle: None,
                beam_ratio: None,
                beam_rotation: None,
                shutters: None,
                gel: None,
                layer: None,
                notes: None,
                static_gobo: None,
                static_gobo_rotation: None,
                static_iris: None,
                beam_softness: None,
                accessories: None,
                placed: Some(placed),
                commit: true,
            });
        }
    }

    pub(crate) fn auto_layout_unplaced_fixtures(
        &mut self,
        patch: &viz_core::Patch,
        target_ids: &[String],
    ) {
        let mut targets: Vec<&viz_core::Fixture> = if !target_ids.is_empty() {
            patch
                .fixtures
                .iter()
                .filter(|f| !f.placed && f.channel.is_some() && target_ids.contains(&f.id))
                .collect()
        } else {
            Vec::new()
        };
        if targets.is_empty() {
            targets = patch
                .fixtures
                .iter()
                .filter(|f| !f.placed && f.channel.is_some())
                .collect();
        }
        if targets.is_empty() {
            return;
        }

        let sel_pipe = self
            .selected_pipe_uid
            .as_deref()
            .and_then(|uid| patch.pipes.iter().find(|p| p.uid == uid));
        let count = targets.len();
        let mut cmds: Vec<VizCommand> = Vec::with_capacity(count);
        let mut local_updates: Vec<(String, [f32; 3])> = Vec::with_capacity(count);

        for (i, f) in targets.iter().enumerate() {
            let pos = if let Some(pipe) = sel_pipe {
                let t = if count <= 1 {
                    0.5
                } else {
                    i as f32 / (count - 1) as f32
                };
                let y1 = pipe.y;
                let y2 = pipe.y2.unwrap_or(pipe.y);
                let z1 = pipe.z;
                let z2 = pipe.z2.unwrap_or(pipe.z);
                [
                    pipe.x_min + (pipe.x_max - pipe.x_min) * t,
                    y1 + (y2 - y1) * t,
                    z1 + (z2 - z1) * t,
                ]
            } else {
                let cols = count.min(10);
                let rows = count.div_ceil(10);
                let col = i % 10;
                let row = i / 10;
                let spacing = 0.6_f32;
                let x = (col as f32 - (cols as f32 - 1.0) * 0.5) * spacing;
                let y = ((rows as f32 - 1.0) * 0.5 - row as f32) * spacing;
                [x, y, 5.0]
            };
            local_updates.push((f.id.clone(), pos));
            if let Some(ch) = f.channel {
                cmds.push(VizCommand::Set3D {
                    device_id: ch,
                    part: f.patch_part(),
                    position: Some(pos),
                    focus_point: None,
                    focus_point_uid: None,
                    orientation: None,
                    beam_angle: None,
                    beam_ratio: None,
                    beam_rotation: None,
                    shutters: None,
                    gel: None,
                    layer: None,
                    notes: None,
                    static_gobo: None,
                    static_gobo_rotation: None,
                    static_iris: None,
                    beam_softness: None,
                    accessories: None,
                    placed: Some(true),
                    commit: true,
                });
            }
        }
        self.source.apply_fixture_positions_local(&local_updates);
        self.send_batch("Auto-layout fixtures", cmds);
    }

    pub(crate) fn duplicate_fixture_as_plot(&mut self, f: &viz_core::Fixture) {
        let mfr = if f.model.is_empty() {
            "Generic".to_string()
        } else {
            self.source
                .patch()
                .catalog
                .iter()
                .find(|c| c.model == f.model)
                .map(|c| c.manufacturer.clone())
                .unwrap_or_else(|| "Generic".to_string())
        };
        let model = if f.model.is_empty() {
            "Dimmer".to_string()
        } else {
            f.model.clone()
        };
        self.source.send_command(VizCommand::PlotAdd {
            manufacturer: mfr,
            model,
            mode: f.mode.clone(),
            label: Some(f.name.clone()),
            position: [f.position.x + 0.5, f.position.y, f.position.z],
            focus_point: Some([f.focus_point.x + 0.5, f.focus_point.y, f.focus_point.z]),
            focus_point_uid: None,
            orientation: Some([f.orientation.yaw, f.orientation.pitch, f.orientation.roll]),
            beam_angle: Some(f.beam_angle),
            beam_ratio: Some(f.beam_ratio),
            beam_rotation: Some(f.beam_rotation),
            gel: (!f.gel.is_empty()).then(|| f.gel.clone()),
            layer: (!f.layer.is_empty()).then(|| f.layer.clone()),
            channel: None,
        });
    }

    pub(crate) fn mirror_fixture_x_as_plot(&mut self, f: &viz_core::Fixture) {
        let mfr = if f.model.is_empty() {
            "Generic".to_string()
        } else {
            self.source
                .patch()
                .catalog
                .iter()
                .find(|c| c.model == f.model)
                .map(|c| c.manufacturer.clone())
                .unwrap_or_else(|| "Generic".to_string())
        };
        let model = if f.model.is_empty() {
            "Dimmer".to_string()
        } else {
            f.model.clone()
        };
        let (m_pos, m_focus, m_ori, m_rot) = mirror_x_transform(
            [f.position.x, f.position.y, f.position.z],
            [f.focus_point.x, f.focus_point.y, f.focus_point.z],
            [f.orientation.yaw, f.orientation.pitch, f.orientation.roll],
            f.beam_rotation,
        );
        self.source.send_command(VizCommand::PlotAdd {
            manufacturer: mfr,
            model,
            mode: f.mode.clone(),
            label: Some(f.name.clone()),
            position: m_pos,
            focus_point: Some(m_focus),
            focus_point_uid: None,
            orientation: Some(m_ori),
            beam_angle: Some(f.beam_angle),
            beam_ratio: Some(f.beam_ratio),
            beam_rotation: Some(m_rot),
            gel: (!f.gel.is_empty()).then(|| f.gel.clone()),
            layer: (!f.layer.is_empty()).then(|| f.layer.clone()),
            channel: None,
        });
    }
}
