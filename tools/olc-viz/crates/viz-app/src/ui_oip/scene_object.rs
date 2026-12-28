//! Scene Object / Stage Deck inspector for the Object Info Palette.

use crate::*;

impl VizApp {
    pub(super) fn oip_scene_object(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        if let Some(sel_uid) = self.selection.scene_object_uid.clone() {
            if let Some(obj) = patch
                .scene_objects
                .iter()
                .find(|o| o.uid == sel_uid)
                .cloned()
            {
                if self.oip.scene_obj_synced_uid.as_deref() != Some(obj.uid.as_str()) {
                    self.oip.scene_obj_name_buf.clone_from(&obj.name);
                    self.oip.scene_obj_color_rgb = obj.color;
                    self.oip.scene_obj_synced_uid = Some(obj.uid.clone());
                }
                let kind_badge = format!("{:?}", obj.kind);
                ui_widgets::oip_header_card(ui, &obj.name, Some(kind_badge.as_str()), None);
                let mut updated = obj.clone();
                let mut changed = false;
                let mut commit = false;
                let mut delete_me = false;
                let mut dup_me = false;
                let mut mat = updated.material.clone().unwrap_or_default();
                let mut mat_changed = false;

                ui_widgets::inspector_section(
                    ui,
                    "oip_scene_obj_props",
                    crate::tr("Transform & Appearance"),
                    true,
                    |ui| {
                        egui::Grid::new("scene_obj_oip_grid")
                            .num_columns(2)
                            .spacing([6.0, 4.0])
                            .show(ui, |ui| {
                                ui.label(crate::tr("Name:"));
                                let nr = ui.add(
                                    egui::TextEdit::singleline(&mut self.oip.scene_obj_name_buf)
                                        .desired_width(130.0),
                                );
                                if nr.lost_focus() && self.oip.scene_obj_name_buf.trim() != obj.name
                                {
                                    updated.name = self.oip.scene_obj_name_buf.trim().to_string();
                                    changed = true;
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Kind:"));
                                const KINDS: [&str; 7] = [
                                    "primitive",
                                    "prop",
                                    "person",
                                    "riser",
                                    "architecture",
                                    "truss",
                                    "mesh",
                                ];
                                egui::ComboBox::from_id_salt("so_kind_combo")
                                    .selected_text(&updated.kind)
                                    .show_ui(ui, |ui| {
                                        for k in KINDS {
                                            if ui.selectable_label(updated.kind == k, k).clicked() {
                                                updated.kind = k.to_string();
                                                changed = true;
                                                commit = true;
                                            }
                                        }
                                    });
                                ui.end_row();

                                ui.label(crate::tr("Layer:"));
                                let cur_lid = updated.effective_layer().to_string();
                                let cur_lname = patch
                                    .layers
                                    .iter()
                                    .find(|l| l.id == cur_lid)
                                    .map_or_else(|| cur_lid.clone(), |l| l.name.clone());
                                egui::ComboBox::from_id_salt("so_layer_combo")
                                    .selected_text(&cur_lname)
                                    .show_ui(ui, |ui| {
                                        for l in &patch.layers {
                                            if ui
                                                .selectable_label(cur_lid == l.id, &l.name)
                                                .clicked()
                                            {
                                                updated.layer.clone_from(&l.id);
                                                changed = true;
                                                commit = true;
                                            }
                                        }
                                    });
                                ui.end_row();

                                ui.label(crate::tr("Flags:"));
                                ui.horizontal(|ui| {
                                    if ui
                                        .checkbox(&mut updated.visible, crate::tr("Visible"))
                                        .changed()
                                    {
                                        changed = true;
                                        commit = true;
                                    }
                                    if ui
                                        .checkbox(&mut updated.locked, crate::tr("Locked"))
                                        .changed()
                                    {
                                        changed = true;
                                        commit = true;
                                    }
                                });
                                ui.end_row();
                            });

                        ui.add_enabled_ui(!updated.locked, |ui| {
                            egui::Grid::new("scene_obj_xform_grid")
                                .num_columns(2)
                                .spacing([6.0, 4.0])
                                .show(ui, |ui| {
                                    ui.label(crate::tr("Pos (m):"));
                                    ui.horizontal(|ui| {
                                        for (i, pfx) in ["X ", "Y ", "Z "].iter().enumerate() {
                                            let r = ui.add(
                                                egui::DragValue::new(&mut updated.position[i])
                                                    .speed(0.05)
                                                    .fixed_decimals(2)
                                                    .prefix(*pfx),
                                            );
                                            if r.changed() {
                                                changed = true;
                                            }
                                            if r.drag_stopped() || r.lost_focus() {
                                                commit = true;
                                            }
                                        }
                                    });
                                    ui.end_row();

                                    ui.label(crate::tr("Rot (°):"));
                                    ui.horizontal(|ui| {
                                        for (i, pfx) in ["X ", "Y ", "Z "].iter().enumerate() {
                                            let r = ui.add(
                                                egui::DragValue::new(&mut updated.rotation[i])
                                                    .speed(1.0)
                                                    .range(-360.0..=360.0)
                                                    .fixed_decimals(1)
                                                    .prefix(*pfx),
                                            );
                                            if r.changed() {
                                                changed = true;
                                            }
                                            if r.drag_stopped() || r.lost_focus() {
                                                commit = true;
                                            }
                                        }
                                    });
                                    ui.end_row();

                                    ui.label(crate::tr("Scale:"));
                                    ui.horizontal(|ui| {
                                        for (i, pfx) in ["X ", "Y ", "Z "].iter().enumerate() {
                                            let r = ui.add(
                                                egui::DragValue::new(&mut updated.scale[i])
                                                    .speed(0.02)
                                                    .range(0.01..=100.0)
                                                    .fixed_decimals(2)
                                                    .prefix(*pfx),
                                            );
                                            if r.changed() {
                                                changed = true;
                                            }
                                            if r.drag_stopped() || r.lost_focus() {
                                                commit = true;
                                            }
                                        }
                                    });
                                    ui.end_row();

                                    if !updated.primitive.is_empty() {
                                        ui.label(crate::tr("Size (m):"));
                                        ui.horizontal(|ui| {
                                            for (i, pfx) in ["W ", "D ", "H "].iter().enumerate() {
                                                let r = ui.add(
                                                    egui::DragValue::new(&mut updated.size[i])
                                                        .speed(0.05)
                                                        .range(0.02..=100.0)
                                                        .fixed_decimals(2)
                                                        .prefix(*pfx),
                                                );
                                                if r.changed() {
                                                    changed = true;
                                                }
                                                if r.drag_stopped() || r.lost_focus() {
                                                    commit = true;
                                                }
                                            }
                                        });
                                        ui.end_row();
                                    }

                                    ui.label(crate::tr("Color:"));
                                    if ui
                                        .color_edit_button_rgb(&mut self.oip.scene_obj_color_rgb)
                                        .changed()
                                    {
                                        updated.color = self.oip.scene_obj_color_rgb;
                                        changed = true;
                                        commit = true;
                                    }
                                    ui.end_row();

                                    ui.label(crate::tr("Opacity:"));
                                    let op_r = ui.add(
                                        egui::Slider::new(&mut mat.opacity, 0.05..=1.0)
                                            .fixed_decimals(2),
                                    );
                                    if op_r.changed() {
                                        mat_changed = true;
                                        changed = true;
                                    }
                                    if op_r.drag_stopped() || op_r.lost_focus() {
                                        mat_changed = true;
                                        commit = true;
                                    }
                                    ui.end_row();

                                    ui.label(crate::tr("Roughness:"));
                                    let rg_r = ui.add(
                                        egui::Slider::new(&mut mat.roughness, 0.05..=1.0)
                                            .fixed_decimals(2),
                                    );
                                    if rg_r.changed() {
                                        mat_changed = true;
                                        changed = true;
                                    }
                                    if rg_r.drag_stopped() || rg_r.lost_focus() {
                                        mat_changed = true;
                                        commit = true;
                                    }
                                    ui.end_row();
                                });
                        });

                        ui.add_space(4.0);
                        if matches!(updated.primitive.as_str(), "stage_deck" | "stairs" | "ramp") {
                            ui.add_enabled_ui(!updated.locked, |ui| {
                                if updated.primitive == "stage_deck" {
                                    ui.horizontal_wrapped(|ui| {
                                        ui.label(crate::tr("Deck:"));
                                        for (lbl, sz) in [
                                            ("2×1", [2.0f32, 1.0]),
                                            ("2×2", [2.0, 2.0]),
                                            ("1×1", [1.0, 1.0]),
                                        ] {
                                            if ui.small_button(lbl).clicked() {
                                                updated.size[0] = sz[0];
                                                updated.size[1] = sz[1];
                                                changed = true;
                                                commit = true;
                                            }
                                        }
                                        if ui
                                            .checkbox(&mut updated.skirt, crate::tr("Skirt"))
                                            .changed()
                                        {
                                            changed = true;
                                            commit = true;
                                        }
                                    });
                                }
                                ui.horizontal_wrapped(|ui| {
                                    ui.label("H:");
                                    for hv in [0.20f32, 0.40, 0.60, 0.80, 1.00] {
                                        if ui.small_button(format!("{hv:.1}")).clicked() {
                                            updated.size[2] = hv;
                                            changed = true;
                                            commit = true;
                                        }
                                    }
                                });
                                if updated.primitive == "stairs" {
                                    ui.horizontal(|ui| {
                                        ui.label(crate::tr("Steps (0=Auto):"));
                                        let mut sc = updated.step_count as i32;
                                        let sr = ui.add(
                                            egui::DragValue::new(&mut sc).speed(0.1).range(0..=32),
                                        );
                                        if sr.changed() {
                                            updated.step_count = sc.max(0) as u32;
                                            changed = true;
                                        }
                                        if sr.drag_stopped() || sr.lost_focus() {
                                            commit = true;
                                        }
                                    });
                                } else if updated.primitive == "ramp" {
                                    let pct = (updated.size[2] / updated.size[1].max(0.05)) * 100.0;
                                    ui.label(
                                        egui::RichText::new(format!("Slope: {pct:.1}%")).small(),
                                    );
                                }
                                ui.horizontal(|ui| {
                                    ui.label(crate::tr("Railings:"));
                                    let sides: &[char] = if updated.primitive == "stage_deck" {
                                        &['N', 'S', 'E', 'W']
                                    } else {
                                        &['L', 'R']
                                    };
                                    for &ch in sides {
                                        let has =
                                            updated.railings.to_ascii_uppercase().contains(ch);
                                        if ui.selectable_label(has, ch.to_string()).clicked() {
                                            let mut next: String = updated
                                                .railings
                                                .to_ascii_uppercase()
                                                .chars()
                                                .filter(|&c| c != ch)
                                                .collect();
                                            if !has {
                                                next.push(ch);
                                            }
                                            updated.railings = next;
                                            changed = true;
                                            commit = true;
                                        }
                                    }
                                });
                            });
                        }
                    },
                );

                ui.add_space(4.0);
                if updated.primitive == "led_wall" {
                    let cols = (updated.size[0] / 0.5).round().max(1.0) as u32;
                    let rows = (updated.size[2] / 0.5).round().max(1.0) as u32;
                    let area = updated.size[0] * updated.size[2];
                    ui.label(
                        egui::RichText::new(format!(
                            "LED Tiles (50cm): {cols} × {rows} = {} tiles ({area:.1} m²)",
                            cols * rows
                        ))
                        .small(),
                    );
                } else if updated.primitive == "line_array" {
                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Boxes (0=Auto):"));
                        let mut bc = updated.step_count as i32;
                        let br = ui.add(egui::DragValue::new(&mut bc).speed(0.1).range(0..=24));
                        if br.changed() {
                            updated.step_count = bc.max(0) as u32;
                            changed = true;
                        }
                        if br.drag_stopped() || br.lost_focus() {
                            commit = true;
                        }
                    });
                }
                let mut dup_offset: Option<[f32; 3]> = None;
                ui.horizontal_wrapped(|ui| {
                    if ui.small_button(crate::tr("Duplicate")).clicked() {
                        dup_me = true;
                    }
                    if matches!(updated.primitive.as_str(), "stage_deck" | "stairs" | "ramp") {
                        let (s, c) = updated.rotation[2].to_radians().sin_cos();
                        if ui.small_button(crate::tr("Dup +X")).clicked() {
                            dup_offset = Some([updated.size[0] * c, updated.size[0] * s, 0.0]);
                        }
                        if ui.small_button(crate::tr("Dup +Y")).clicked() {
                            dup_offset = Some([-updated.size[1] * s, updated.size[1] * c, 0.0]);
                        }
                        if ui
                            .add_enabled(!updated.locked, egui::Button::new("Rot +90°").small())
                            .clicked()
                        {
                            updated.rotation[2] = (updated.rotation[2] + 90.0).rem_euclid(360.0);
                            if updated.rotation[2] > 180.0 {
                                updated.rotation[2] -= 360.0;
                            }
                            changed = true;
                            commit = true;
                        }
                    }
                    if ui
                        .add_enabled(!updated.locked, egui::Button::new("Snap Z=0").small())
                        .clicked()
                    {
                        updated.position[2] = 0.0;
                        changed = true;
                        commit = true;
                    }
                    if ui
                        .add_enabled(!updated.locked, egui::Button::new("Reset Rot").small())
                        .clicked()
                    {
                        updated.rotation = [0.0, 0.0, 0.0];
                        changed = true;
                        commit = true;
                    }
                    if ui
                        .add_enabled(!updated.locked, egui::Button::new("Delete").small())
                        .clicked()
                    {
                        delete_me = true;
                    }
                });

                if delete_me {
                    self.source.apply_scene_object_delete_local(&obj.uid);
                    self.source
                        .send_command(VizCommand::DeleteSceneObject { uid: obj.uid });
                    self.selection.scene_object_uid = None;
                    self.oip.scene_obj_synced_uid = None;
                } else if dup_me || dup_offset.is_some() {
                    self.source.send_command(VizCommand::DuplicateSceneObject {
                        uid: obj.uid,
                        offset: dup_offset.unwrap_or([0.5, 0.5, 0.0]),
                    });
                } else if changed || commit {
                    if mat_changed {
                        updated.material = Some(mat);
                    }
                    self.source.apply_scene_object_local(updated.clone());
                    self.send_throttled(
                        VizCommand::UpdateSceneObject {
                            uid: updated.uid,
                            name: Some(updated.name),
                            kind: Some(updated.kind),
                            position: Some(updated.position),
                            rotation: Some(updated.rotation),
                            scale: Some(updated.scale),
                            size: (!updated.primitive.is_empty()).then_some(updated.size),
                            color: Some(updated.color),
                            material: updated.material,
                            layer: Some(updated.layer),
                            visible: Some(updated.visible),
                            locked: Some(updated.locked),
                            skirt: Some(updated.skirt),
                            railings: Some(updated.railings),
                            step_count: Some(updated.step_count),
                            commit,
                        },
                        commit,
                    );
                }
            }
        }
    }
}
