//! Drapery inspector for the Object Info Palette.

use crate::*;

impl VizApp {
    pub(super) fn oip_drapery(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        if let Some(sel_uid) = self.selection.drapery_uid.clone() {
            if let Some(drap) = patch.draperies.iter().find(|d| d.uid == sel_uid).cloned() {
                if self.oip.drapery_synced_uid.as_deref() != Some(drap.uid.as_str()) {
                    self.oip.drapery_name_buf.clone_from(&drap.name);
                    self.oip.drapery_color_buf.clone_from(&drap.color);
                    self.oip.drapery_synced_uid = Some(drap.uid.clone());
                }
                ui_widgets::oip_header_card(ui, &drap.name, Some(drap.kind.label()), None);
                let mut updated = drap.clone();
                let [mut cx, mut cy] = drap.center_2d();
                let mut len = drap.length().max(0.2);
                let mut ang = drap.angle_deg();
                let mut geom_changed = false;
                let mut changed = false;
                let mut commit = false;
                ui_widgets::inspector_section(
                    ui,
                    "oip_drapery_props",
                    crate::tr("Dimensions & Appearance"),
                    true,
                    |ui| {
                        egui::Grid::new("drapery_oip_grid")
                            .num_columns(2)
                            .spacing([6.0, 4.0])
                            .show(ui, |ui| {
                                ui.label(crate::tr("Name:"));
                                let nr = ui.add(
                                    egui::TextEdit::singleline(&mut self.oip.drapery_name_buf)
                                        .desired_width(120.0),
                                );
                                if nr.lost_focus() && self.oip.drapery_name_buf.trim() != drap.name
                                {
                                    updated.name = self.oip.drapery_name_buf.trim().to_string();
                                    changed = true;
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Type:"));
                                egui::ComboBox::from_id_salt("drapery_oip_kind")
                                    .selected_text(updated.kind.label())
                                    .show_ui(ui, |ui| {
                                        for k in [
                                            viz_core::DraperyKind::Curtain,
                                            viz_core::DraperyKind::Leg,
                                            viz_core::DraperyKind::Border,
                                            viz_core::DraperyKind::Cyc,
                                            viz_core::DraperyKind::Scrim,
                                        ] {
                                            if ui
                                                .selectable_value(&mut updated.kind, k, k.label())
                                                .clicked()
                                            {
                                                changed = true;
                                                commit = true;
                                            }
                                        }
                                    });
                                ui.end_row();

                                ui.label(crate::tr("Center:"));
                                ui.horizontal(|ui| {
                                    let [ox, oy] = patch.stage.user_origin;
                                    let mut ucx = cx - ox;
                                    let mut ucy = cy - oy;
                                    let rx = ui.add(
                                        egui::DragValue::new(&mut ucx)
                                            .speed(0.05)
                                            .range(-40.0..=40.0)
                                            .fixed_decimals(2)
                                            .prefix("X:"),
                                    );
                                    let ry = ui.add(
                                        egui::DragValue::new(&mut ucy)
                                            .speed(0.05)
                                            .range(-40.0..=40.0)
                                            .fixed_decimals(2)
                                            .prefix("Y:"),
                                    );
                                    if rx.changed() || ry.changed() {
                                        cx = ucx + ox;
                                        cy = ucy + oy;
                                        geom_changed = true;
                                        changed = true;
                                    }
                                    if rx.drag_stopped() || ry.drag_stopped() {
                                        commit = true;
                                    }
                                });
                                ui.end_row();

                                ui.label(crate::tr("Length:"));
                                let rl = ui.add(
                                    egui::DragValue::new(&mut len)
                                        .speed(0.05)
                                        .range(0.2..=40.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if rl.changed() {
                                    geom_changed = true;
                                    changed = true;
                                }
                                if rl.drag_stopped() {
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Angle:"));
                                let ra = ui.add(
                                    egui::DragValue::new(&mut ang)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if ra.changed() {
                                    geom_changed = true;
                                    changed = true;
                                }
                                if ra.drag_stopped() {
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Trim Z:"));
                                let rz = ui.add(
                                    egui::DragValue::new(&mut updated.z_top)
                                        .speed(0.05)
                                        .range(0.2..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if rz.changed() {
                                    changed = true;
                                }
                                if rz.drag_stopped() {
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Drop:"));
                                let rh = ui.add(
                                    egui::DragValue::new(&mut updated.height)
                                        .speed(0.05)
                                        .range(0.1..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if rh.changed() {
                                    changed = true;
                                }
                                if rh.drag_stopped() {
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Pleats:"));
                                ui.horizontal(|ui| {
                                    if ui
                                        .checkbox(&mut updated.pleated, crate::tr("Pleated"))
                                        .changed()
                                    {
                                        changed = true;
                                        commit = true;
                                    }
                                    if updated.pleated {
                                        let rp = ui.add(
                                            egui::DragValue::new(&mut updated.pleat_depth)
                                                .speed(0.01)
                                                .range(0.0..=0.5)
                                                .fixed_decimals(2)
                                                .suffix(" m"),
                                        );
                                        if rp.changed() {
                                            changed = true;
                                        }
                                        if rp.drag_stopped() {
                                            commit = true;
                                        }
                                    }
                                });
                                ui.end_row();

                                ui.label(crate::tr("Opening:"));
                                let mut open_pct = updated.opening * 100.0;
                                let ro = ui.add(
                                    egui::Slider::new(&mut open_pct, 0.0..=95.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                );
                                if ro.changed() {
                                    updated.opening = (open_pct / 100.0).clamp(0.0, 0.98);
                                    changed = true;
                                }
                                if ro.drag_stopped() {
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Color:"));
                                let rc = ui.add(
                                    egui::TextEdit::singleline(&mut self.oip.drapery_color_buf)
                                        .desired_width(80.0),
                                );
                                if rc.lost_focus()
                                    && self.oip.drapery_color_buf.trim() != drap.color
                                {
                                    updated.color = self.oip.drapery_color_buf.trim().to_string();
                                    changed = true;
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Opacity:"));
                                let rop = ui.add(
                                    egui::Slider::new(&mut updated.opacity, 0.1..=1.0)
                                        .fixed_decimals(2),
                                );
                                if rop.changed() {
                                    changed = true;
                                }
                                if rop.drag_stopped() {
                                    commit = true;
                                }
                                ui.end_row();

                                ui.label(crate::tr("Layer:"));
                                let cur_layer = updated.effective_layer().to_string();
                                let layers = patch.effective_layers();
                                let cur_name = layers
                                    .iter()
                                    .find(|l| l.id == cur_layer)
                                    .map_or_else(|| cur_layer.clone(), |l| l.name.clone());
                                egui::ComboBox::from_id_salt("drapery_oip_layer")
                                    .selected_text(cur_name)
                                    .show_ui(ui, |ui| {
                                        for ly in &layers {
                                            if ui
                                                .selectable_label(cur_layer == ly.id, &ly.name)
                                                .clicked()
                                            {
                                                updated.layer = if ly.id == viz_core::LAYER_DRAPERY
                                                {
                                                    String::new()
                                                } else {
                                                    ly.id.clone()
                                                };
                                                changed = true;
                                                commit = true;
                                            }
                                        }
                                    });
                                ui.end_row();
                            });
                    },
                );
                ui.add_space(4.0);
                if ui.small_button(crate::tr("Delete")).clicked() {
                    self.source.apply_drapery_delete_local(&drap.uid);
                    self.source.send_command(VizCommand::DraperyDelete {
                        uid: drap.uid.clone(),
                    });
                    self.selection.drapery_uid = None;
                    self.oip.drapery_synced_uid = None;
                } else if changed || commit {
                    if geom_changed {
                        let rad = ang.to_radians();
                        let half = len * 0.5;
                        let dx = half * rad.cos();
                        let dy = half * rad.sin();
                        updated.x1 = cx - dx;
                        updated.y1 = cy - dy;
                        updated.x2 = cx + dx;
                        updated.y2 = cy + dy;
                    }
                    self.source.apply_drapery_local(updated.clone());
                    self.send_throttled(
                        VizCommand::DraperyUpdate {
                            uid: updated.uid,
                            name: Some(updated.name),
                            kind: Some(updated.kind),
                            x1: Some(updated.x1),
                            y1: Some(updated.y1),
                            x2: Some(updated.x2),
                            y2: Some(updated.y2),
                            z_top: Some(updated.z_top),
                            height: Some(updated.height),
                            pleated: Some(updated.pleated),
                            pleat_depth: Some(updated.pleat_depth),
                            opening: Some(updated.opening),
                            color: Some(updated.color),
                            opacity: Some(updated.opacity),
                            layer: Some(updated.layer),
                            commit,
                        },
                        commit,
                    );
                }
            }
        }
    }
}
