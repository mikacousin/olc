//! Annotation inspector for the Object Info Palette.

use crate::*;

impl VizApp {
    pub(super) fn oip_annotation(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) -> bool {
        if let Some(sel_ann_uid) = self.selection.annotation_uid.clone() {
            if let Some(ann) = patch
                .annotations
                .iter()
                .find(|item| item.uid == sel_ann_uid)
                .cloned()
            {
                if self.oip.ann_synced_uid.as_deref() != Some(ann.uid.as_str()) {
                    self.oip.ann_text_buf.clone_from(&ann.text);
                    self.oip.ann_color_buf.clone_from(&ann.color);
                    self.oip.ann_synced_uid = Some(ann.uid.clone());
                }
                ui_widgets::oip_header_card(ui, ann.kind.full_label(), Some("Annotation"), None);
                let mut offset = ann.offset;
                let mut diameter = ann.diameter;
                let mut elev_z = ann.elevation_z.unwrap_or(0.0);
                let mut changed = false;
                let mut commit = false;
                let mut next_layer: Option<String> = None;
                ui_widgets::inspector_section(
                    ui,
                    "oip_ann_props",
                    crate::tr("Properties"),
                    true,
                    |ui| {
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Text:"));
                            let r = ui.add(
                                egui::TextEdit::singleline(&mut self.oip.ann_text_buf)
                                    .hint_text(crate::tr("(auto)"))
                                    .desired_width(145.0),
                            );
                            if r.lost_focus()
                                && (ui.input(|i| i.key_pressed(egui::Key::Enter))
                                    || self.oip.ann_text_buf != ann.text)
                            {
                                changed = true;
                                commit = true;
                            }
                        });
                        if ann.kind.uses_offset() {
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Offset:"));
                                let ro = ui.add(
                                    egui::DragValue::new(&mut offset)
                                        .speed(0.05)
                                        .range(-10.0..=10.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if ro.changed() {
                                    changed = true;
                                }
                                if ro.drag_stopped() || ro.lost_focus() {
                                    commit = true;
                                }
                                if ui.small_button(crate::tr("Flip")).clicked() {
                                    offset = -offset;
                                    changed = true;
                                    commit = true;
                                }
                            });
                        }
                        if ann.kind == viz_core::AnnotationKind::DimRadial
                            && ui
                                .checkbox(&mut diameter, crate::tr("Ø Diameter"))
                                .changed()
                        {
                            changed = true;
                            commit = true;
                        }
                        if ann.kind == viz_core::AnnotationKind::DimElevation {
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Elev Z:"));
                                let rz = ui.add(
                                    egui::DragValue::new(&mut elev_z)
                                        .speed(0.1)
                                        .range(-10.0..=30.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if rz.changed() {
                                    changed = true;
                                }
                                if rz.drag_stopped() || rz.lost_focus() {
                                    commit = true;
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Color:"));
                            let rc = ui.add(
                                egui::TextEdit::singleline(&mut self.oip.ann_color_buf)
                                    .hint_text(crate::tr("(auto)"))
                                    .desired_width(82.0),
                            );
                            if rc.lost_focus() && self.oip.ann_color_buf.trim() != ann.color {
                                changed = true;
                                commit = true;
                            }
                        });
                        let layers = patch.effective_layers();
                        let cur_layer = ann.effective_layer();
                        let cur_layer_name = layers
                            .iter()
                            .find(|l| l.id == cur_layer)
                            .map_or(cur_layer, |l| l.name.as_str());
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Layer:"));
                            egui::ComboBox::from_id_salt("oip_ann_layer")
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
                    let new_text = self.oip.ann_text_buf.clone();
                    let new_color = self.oip.ann_color_buf.trim().to_string();
                    let mut updated = ann.clone();
                    updated.text.clone_from(&new_text);
                    updated.offset = offset;
                    updated.diameter = diameter;
                    if ann.kind == viz_core::AnnotationKind::DimElevation {
                        updated.elevation_z = Some(elev_z);
                    }
                    updated.color.clone_from(&new_color);
                    if let Some(ref lid) = next_layer {
                        updated.layer.clone_from(lid);
                    }
                    self.source.apply_annotation_local(updated);
                    self.send_throttled(
                        VizCommand::AnnotationUpdate {
                            uid: ann.uid.clone(),
                            points: None,
                            offset: Some(offset),
                            diameter: Some(diameter),
                            elevation_z: (ann.kind == viz_core::AnnotationKind::DimElevation)
                                .then_some(elev_z),
                            text: Some(new_text),
                            color: Some(new_color),
                            layer: next_layer,
                            commit,
                        },
                        commit,
                    );
                }
                ui.add_space(6.0);
                if ui.button(crate::tr("Delete Annotation")).clicked() {
                    let uid = ann.uid.clone();
                    self.source.apply_annotation_delete_local(&uid);
                    self.source
                        .send_command(VizCommand::AnnotationDelete { uid });
                    self.selection.annotation_uid = None;
                    self.oip.ann_synced_uid = None;
                }
                return true;
            }
        }
        false
    }
}
