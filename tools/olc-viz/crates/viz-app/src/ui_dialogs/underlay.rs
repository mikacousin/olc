//! Underlay calibration and section extraction dialogs.

use crate::*;

impl VizApp {
    pub(crate) fn underlay_calibrate_dialog(&mut self, ctx: &egui::Context) {
        let Some((target_uid, p1, p2)) = self.underlay.calib_dialog.clone() else {
            return;
        };
        let measured = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new(crate::tr("Calibrate Underlay Scale"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("Measured on plan: {measured:.2} m"));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Real distance:"));
                    let r = ui.add(
                        egui::DragValue::new(&mut self.underlay.calib_dist_m)
                            .speed(0.05)
                            .range(0.05..=500.0)
                            .fixed_decimals(2)
                            .suffix(" m"),
                    );
                    if r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        apply = true;
                    }
                });
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Axis:"));
                    for ax in [
                        CalibrateAxis::Uniform,
                        CalibrateAxis::XOnly,
                        CalibrateAxis::YOnly,
                    ] {
                        ui.selectable_value(&mut self.underlay.calib_axis, ax, ax.label());
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(crate::tr("Apply")).clicked() {
                        apply = true;
                    }
                    if ui.button(crate::tr("Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            let patch = self.source.patch();
            if let Some(mut ul) = patch
                .underlays
                .iter()
                .find(|u| u.uid == target_uid)
                .cloned()
            {
                let (sx, sy) = calibrate_scale_from_two_points(
                    &ul,
                    p1,
                    p2,
                    self.underlay.calib_dist_m,
                    self.underlay.calib_axis,
                );
                ul.scale_x = sx;
                ul.scale_y = sy;
                self.upsert_underlay(ul);
            }
            self.underlay.calib_dialog = None;
        } else if cancel || !open {
            self.underlay.calib_dialog = None;
        }
    }

    pub(crate) fn underlay_extract_section_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.underlay.section_extract_dialog.clone() else {
            return;
        };
        let mut open = true;
        let mut create = false;
        let mut cancel = false;
        egui::Window::new(crate::tr("Extract Section / Elevation"))
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Name:"));
                    ui.text_edit_singleline(&mut dlg.name);
                });
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Target Plane:"));
                    ui.selectable_value(
                        &mut dlg.target_plane,
                        viz_core::UnderlayPlane::Side,
                        "Side (Y/Z)",
                    );
                    ui.selectable_value(
                        &mut dlg.target_plane,
                        viz_core::UnderlayPlane::Front,
                        "Front (X/Z)",
                    );
                });
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Rotation:"));
                    for deg in [0.0f32, -90.0, 90.0, 180.0] {
                        ui.selectable_value(&mut dlg.rotation_deg, deg, format!("{deg:.0}°"));
                    }
                    ui.checkbox(&mut dlg.flip_x, crate::tr("Flip X"));
                });
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Plane Offset:"));
                    ui.add(
                        egui::DragValue::new(&mut dlg.elevation)
                            .speed(0.05)
                            .fixed_decimals(2)
                            .suffix(" m"),
                    );
                });
                ui.checkbox(
                    &mut dlg.hide_from_source,
                    crate::tr("Hide extracted area from source plan"),
                );
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button(crate::tr("Create & Place Origin")).clicked() {
                        create = true;
                    }
                    if ui.button(crate::tr("Cancel")).clicked() {
                        cancel = true;
                    }
                });
            });
        if create {
            let patch = self.source.patch();
            if let Some(src) = patch
                .underlays
                .iter()
                .find(|u| u.uid == dlg.source_uid)
                .cloned()
            {
                let crop = if is_cad_vector_path(&src.path) {
                    let c1 = crate::dxf_loader::world_to_dxf_point(dlg.p1, &src);
                    let c2 = crate::dxf_loader::world_to_dxf_point(dlg.p2, &src);
                    Some([
                        c1[0].min(c2[0]),
                        c1[1].min(c2[1]),
                        c1[0].max(c2[0]),
                        c1[1].max(c2[1]),
                    ])
                } else if let Some((pw, ph)) = self.underlay.rt.image_size_for(&src) {
                    let c1 = crate::dxf_loader::world_to_dxf_point(dlg.p1, &src);
                    let c2 = crate::dxf_loader::world_to_dxf_point(dlg.p2, &src);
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
                let new_uid = format!(
                    "ul_{}",
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map_or(1, |d| d.as_millis() % 10_000_000)
                );
                let mut new_ul = viz_core::PlanUnderlay {
                    uid: new_uid.clone(),
                    name: if dlg.name.trim().is_empty() {
                        dlg.target_plane.label().to_string()
                    } else {
                        dlg.name.trim().to_string()
                    },
                    path: src.path.clone(),
                    page: src.page,
                    dpi: src.dpi,
                    plane: dlg.target_plane,
                    elevation: dlg.elevation,
                    origin: [0.0, 0.0],
                    scale_x: src.scale_x,
                    scale_y: src.scale_y,
                    rotation_deg: dlg.rotation_deg,
                    flip_x: dlg.flip_x,
                    crop,
                    exclude_crops: Vec::new(),
                    invert: src.invert,
                    grayscale: src.grayscale,
                    hidden_dxf_layers: src.hidden_dxf_layers.clone(),
                    visible: true,
                    visible_in_3d: true,
                    opacity_3d: src.opacity_3d,
                };
                // Center cropped region roughly at (0, 2) in target section view before 1-click SetOrigin
                let center_world = [0.5 * (dlg.p1[0] + dlg.p2[0]), 0.5 * (dlg.p1[1] + dlg.p2[1])];
                let center_local = crate::dxf_loader::world_to_dxf_point(center_world, &src);
                let (s, c) = new_ul.rotation_deg.to_radians().sin_cos();
                let flip = if new_ul.flip_x { -1.0 } else { 1.0 };
                let lx = center_local[0] * new_ul.scale_x.max(1e-6);
                let ly = center_local[1] * new_ul.scale_y.max(1e-6);
                new_ul.origin = [-((lx * c - ly * s) * flip), 2.0 - (lx * s + ly * c)];

                if dlg.hide_from_source {
                    if let Some(c_rect) = crop {
                        let mut updated_src = src;
                        updated_src.exclude_crops.push(c_rect);
                        self.source.apply_underlay_upsert_local(updated_src.clone());
                        self.source.apply_underlay_upsert_local(new_ul.clone());
                        self.source.send_command(VizCommand::Batch {
                            label: "Extract Section".into(),
                            commands: vec![
                                VizCommand::UnderlayUpsert {
                                    underlay: updated_src,
                                },
                                VizCommand::UnderlayUpsert { underlay: new_ul },
                            ],
                        });
                    } else {
                        self.upsert_underlay(new_ul);
                    }
                } else {
                    self.upsert_underlay(new_ul);
                }
                self.underlay.selected_uid = Some(new_uid);
                self.plan_settings.projection = match dlg.target_plane {
                    viz_core::UnderlayPlane::Top => PlanProjection::Top,
                    viz_core::UnderlayPlane::Front => PlanProjection::Front,
                    viz_core::UnderlayPlane::Side => PlanProjection::Side,
                };
                self.plan_state.underlay_calib = Some(UnderlayCalibMode::SetOrigin);
            }
            self.underlay.section_extract_dialog = None;
        } else if cancel || !open {
            self.underlay.section_extract_dialog = None;
        } else {
            self.underlay.section_extract_dialog = Some(dlg);
        }
    }
}
