//! Navigation sidebar tab: scene.

use crate::*;

impl VizApp {
    pub(super) fn nav_scene(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        ui.horizontal_wrapped(|ui| {
            if ui
                .small_button("+ Volume (B)")
                .on_hover_text(crate::tr("Activate 3D Volumes, Walls & Props tool (B)"))
                .clicked()
            {
                self.view_mode = ViewMode::Plan2D;
                self.activate_insert_scenery_tool();
            }
            if ui
                .small_button("+ Deck (K)")
                .on_hover_text(crate::tr("Activate Stage Deck / Stairs / Ramp tool (K)"))
                .clicked()
            {
                self.view_mode = ViewMode::Plan2D;
                self.activate_insert_stage_deck_tool();
            }
            if ui
                .small_button("+ A/V (A)")
                .on_hover_text(crate::tr("Activate Audio / Video tool (A)"))
                .clicked()
            {
                self.view_mode = ViewMode::Plan2D;
                self.activate_insert_av_tool();
            }
            if ui
                .small_button("Import 3D…")
                .on_hover_text(crate::tr("Import 3D model (.glb / .obj / .3ds)"))
                .clicked()
            {
                self.open_scene_model_picker();
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            for (key, lbl) in [
                ("", "All"),
                ("decks", "Decks"),
                ("volumes", "Volumes"),
                ("av", "A/V"),
                ("props", "Props"),
                ("meshes", "Meshes"),
            ] {
                let active = self.nav.scene_filter == key;
                if ui.selectable_label(active, lbl).clicked() {
                    self.nav.scene_filter = key.to_string();
                }
            }
        });
        ui.separator();
        let matches_filter = |obj: &viz_core::SceneObject, filter: &str| -> bool {
            match filter {
                "decks" => {
                    matches!(obj.primitive.as_str(), "stage_deck" | "stairs" | "ramp")
                        || obj.kind == "riser"
                }
                "volumes" => matches!(
                    obj.primitive.as_str(),
                    "box" | "wall" | "cylinder" | "cone" | "sphere" | "plane"
                ),
                "av" => {
                    matches!(obj.kind.as_str(), "video" | "audio")
                        || matches!(
                            obj.primitive.as_str(),
                            "led_wall" | "video_screen" | "line_array" | "speaker" | "monitor"
                        )
                }
                "props" => {
                    matches!(obj.kind.as_str(), "person" | "prop")
                        || matches!(
                            obj.primitive.as_str(),
                            "person_standing" | "person_seated" | "chair" | "table"
                        )
                }
                "meshes" => obj.primitive.is_empty() || obj.kind == "mesh",
                _ => true,
            }
        };
        if patch.scene_objects.is_empty() {
            ui.label(
                egui::RichText::new(crate::tr(
                    "No scene objects. Use Stage tools (B / K) or Import 3D.",
                ))
                .small()
                .weak(),
            );
        } else {
            let filtered: Vec<&viz_core::SceneObject> = patch
                .scene_objects
                .iter()
                .filter(|o| matches_filter(o, &self.nav.scene_filter))
                .collect();
            if filtered.is_empty() {
                ui.label(
                    egui::RichText::new(crate::tr("No scene objects match this filter."))
                        .small()
                        .weak(),
                );
            } else {
                let mut toggle_vis: Option<viz_core::SceneObject> = None;
                let mut toggle_lock: Option<viz_core::SceneObject> = None;
                let mut sel_so: Option<String> = None;
                let mut del_uid: Option<String> = None;
                egui::ScrollArea::vertical()
                    .id_salt("nav_scene_objects_scroll")
                    .show(ui, |ui| {
                        for obj in filtered {
                            let is_sel = self.selection.scene_object_uid.as_deref()
                                == Some(obj.uid.as_str());
                            ui.horizontal(|ui| {
                                let vis_lbl = if obj.visible { "👁" } else { "·" };
                                if ui
                                    .small_button(vis_lbl)
                                    .on_hover_text(crate::tr("Toggle visibility"))
                                    .clicked()
                                {
                                    let mut u = obj.clone();
                                    u.visible = !u.visible;
                                    toggle_vis = Some(u);
                                }
                                let lock_lbl = if obj.locked { "🔒" } else { "🔓" };
                                if ui
                                    .small_button(lock_lbl)
                                    .on_hover_text(crate::tr("Toggle lock"))
                                    .clicked()
                                {
                                    let mut u = obj.clone();
                                    u.locked = !u.locked;
                                    toggle_lock = Some(u);
                                }
                                let tag_src = if obj.primitive.is_empty() {
                                    obj.kind.as_str()
                                } else {
                                    obj.primitive.as_str()
                                };
                                let badge = format!("[{}]", &tag_src[..tag_src.len().min(4)]);
                                let label = format!("{} {}", badge, obj.name);
                                if ui.selectable_label(is_sel, label).clicked() {
                                    sel_so = Some(obj.uid.clone());
                                }
                                if ui
                                    .small_button("×")
                                    .on_hover_text(crate::tr("Delete scene object"))
                                    .clicked()
                                {
                                    del_uid = Some(obj.uid.clone());
                                }
                            });
                        }
                    });
                if let Some(suid) = sel_so {
                    self.selection.fixtures.clear();
                    self.clear_object_selection();
                    self.selection.scene_object_uid = Some(suid);
                }
                for updated in toggle_vis.into_iter().chain(toggle_lock) {
                    self.source.apply_scene_object_local(updated.clone());
                    self.source.send_command(VizCommand::UpdateSceneObject {
                        uid: updated.uid,
                        name: None,
                        kind: None,
                        position: None,
                        rotation: None,
                        scale: None,
                        size: None,
                        color: None,
                        material: None,
                        layer: None,
                        visible: Some(updated.visible),
                        locked: Some(updated.locked),
                        skirt: None,
                        railings: None,
                        step_count: None,
                        commit: true,
                    });
                }
                if let Some(uid) = del_uid {
                    self.source.apply_scene_object_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::DeleteSceneObject { uid: uid.clone() });
                    if self.selection.scene_object_uid.as_deref() == Some(uid.as_str()) {
                        self.selection.scene_object_uid = None;
                        self.oip.scene_obj_synced_uid = None;
                    }
                }
            }
        }
    }
}
