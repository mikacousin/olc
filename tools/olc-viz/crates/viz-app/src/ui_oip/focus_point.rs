//! Focus Point inspector for the Object Info Palette.

use crate::*;

impl VizApp {
    pub(super) fn oip_focus_point(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) -> bool {
        if let Some(sel_fp_uid) = self.selection.focus_point_uid.clone() {
            if let Some(fp) = patch
                .focus_points
                .iter()
                .find(|item| item.uid == sel_fp_uid)
                .cloned()
            {
                if self.oip.fp_synced_uid.as_deref() != Some(fp.uid.as_str()) {
                    self.oip.fp_name_buf.clone_from(&fp.name);
                    self.oip.fp_color_buf.clone_from(&fp.color);
                    self.oip.fp_synced_uid = Some(fp.uid.clone());
                }
                ui_widgets::oip_header_card(ui, &fp.name, Some("Focus Point"), None);
                let mut x = fp.x;
                let mut y = fp.y;
                let mut z = fp.z;
                let mut radius = fp.radius;
                let mut changed = false;
                let mut commit = false;
                let mut next_layer: Option<String> = None;
                ui_widgets::inspector_section(
                    ui,
                    "oip_fp_props",
                    crate::tr("Properties"),
                    true,
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Name:"));
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut self.oip.fp_name_buf)
                                    .desired_width(140.0),
                            );
                            if r.lost_focus()
                                && (ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    || self.oip.fp_name_buf.trim() != fp.name)
                            {
                                changed = true;
                                commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            let [ox, oy] = patch.stage.user_origin;
                            let mut ux = x - ox;
                            let mut uy = y - oy;
                            ui.label("X:");
                            let rx = ui.add(
                                egui::DragValue::new(&mut ux)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            ui.label("Y:");
                            let ry = ui.add(
                                egui::DragValue::new(&mut uy)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if rx.changed() || ry.changed() {
                                x = ux + ox;
                                y = uy + oy;
                                changed = true;
                            }
                            if rx.drag_stopped()
                                || ry.drag_stopped()
                                || rx.lost_focus()
                                || ry.lost_focus()
                            {
                                commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label("Z:");
                            let rz = ui.add(
                                egui::DragValue::new(&mut z)
                                    .speed(0.05)
                                    .range(0.0..=12.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if rz.changed() {
                                changed = true;
                            }
                            if rz.drag_stopped() || rz.lost_focus() {
                                commit = true;
                            }
                            if ui.small_button(crate::tr("Floor")).clicked() {
                                z = 0.0;
                                changed = true;
                                commit = true;
                            }
                            if ui.small_button(crate::tr("Face")).clicked() {
                                z = 1.6;
                                changed = true;
                                commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Radius:"));
                            let rr = ui.add(
                                egui::DragValue::new(&mut radius)
                                    .speed(0.02)
                                    .range(0.15..=3.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if rr.changed() {
                                changed = true;
                            }
                            if rr.drag_stopped() || rr.lost_focus() {
                                commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Color:"));
                            let rc = ui.add(
                                egui::TextEdit::singleline(&mut self.oip.fp_color_buf)
                                    .desired_width(82.0),
                            );
                            if rc.lost_focus() && self.oip.fp_color_buf.trim() != fp.color {
                                changed = true;
                                commit = true;
                            }
                        });
                        let layers = patch.effective_layers();
                        let cur_layer = fp.effective_layer();
                        let cur_layer_name = layers
                            .iter()
                            .find(|l| l.id == cur_layer)
                            .map_or(cur_layer, |l| l.name.as_str());
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Layer:"));
                            egui::ComboBox::from_id_salt("oip_fp_layer")
                                .selected_text(cur_layer_name)
                                .width(145.0)
                                .show_ui(ui, |ui| {
                                    for l in &layers {
                                        if ui.selectable_label(cur_layer == l.id, &l.name).clicked()
                                        {
                                            next_layer = Some(l.id.clone());
                                        }
                                    }
                                });
                        });
                    },
                );
                if next_layer.is_some() {
                    changed = true;
                    commit = true;
                }
                if changed {
                    let new_name = self.oip.fp_name_buf.trim().to_string();
                    let new_color = self.oip.fp_color_buf.trim().to_string();
                    let mut updated = fp.clone();
                    if !new_name.is_empty() {
                        updated.name.clone_from(&new_name);
                    }
                    updated.x = x;
                    updated.y = y;
                    updated.z = z.max(0.0);
                    updated.radius = radius.clamp(0.15, 3.0);
                    if !new_color.is_empty() {
                        updated.color.clone_from(&new_color);
                    }
                    if let Some(ref lid) = next_layer {
                        updated.layer.clone_from(lid);
                    }
                    self.source.apply_focus_point_local(updated);
                    self.send_throttled(
                        VizCommand::FocusPointUpdate {
                            uid: fp.uid.clone(),
                            name: (!new_name.is_empty()).then_some(new_name),
                            x: Some(x),
                            y: Some(y),
                            z: Some(z.max(0.0)),
                            radius: Some(radius.clamp(0.15, 3.0)),
                            color: (!new_color.is_empty()).then_some(new_color),
                            layer: next_layer,
                            commit,
                        },
                        commit,
                    );
                }
                ui.separator();
                let linked_ids: Vec<String> = patch
                    .fixtures
                    .iter()
                    .filter(|f| f.focus_point_uid == fp.uid)
                    .map(|f| f.id.clone())
                    .collect();
                ui.horizontal(|ui| {
                    ui.label(format!("Linked: {} fixtures", linked_ids.len()));
                    if !linked_ids.is_empty()
                        && ui.small_button(crate::tr("Select Linked")).clicked()
                    {
                        self.selection.focus_point_uid = None;
                        self.oip.fp_synced_uid = None;
                        self.selection.fixtures = linked_ids;
                        self.oip.synced_id = None;
                    }
                });
                ui.add_space(4.0);
                if ui.button(crate::tr("Delete Focus Point")).clicked() {
                    let uid = fp.uid.clone();
                    self.source.apply_focus_point_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::FocusPointDelete { uid });
                    self.selection.focus_point_uid = None;
                    self.oip.fp_synced_uid = None;
                }
                return true;
            }
        }
        false
    }
}
