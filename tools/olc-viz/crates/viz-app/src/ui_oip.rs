//! Right Object Info Palette (OIP) inspector and optical widgets.

use super::*;

impl VizApp {
    pub(crate) fn oip_sidebar(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();
        ui.set_max_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.strong(crate::tr("Object Info"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text(crate::tr("Hide Object Info Palette"))
                    .clicked()
                {
                    self.show_oip_panel = false;
                }
            });
        });
        ui.separator();

        let selected_list: Vec<viz_core::Fixture> = self
            .selection.fixtures
            .iter()
            .filter_map(|sel| patch.fixtures.iter().find(|f| f.id == *sel).cloned())
            .collect();
        let oip_active = self.view_mode.is_2d() || self.view_mode.is_3d();

        if selected_list.is_empty()
            && self.selection.pipe_uid.is_none()
            && self.selection.drapery_uid.is_none()
            && self.selection.focus_point_uid.is_none()
            && self.selection.annotation_uid.is_none()
            && self.selection.scene_object_uid.is_none()
        {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(crate::tr("No selection"))
                    .italics()
                    .weak(),
            );
            ui.label(
                egui::RichText::new(format!(
                    "{} fixtures · {} pipes · {} focus pts",
                    patch.fixtures.len(),
                    patch.pipes.len(),
                    patch.focus_points.len()
                ))
                .small()
                .weak(),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(crate::tr("Click a fixture, pipe, drapery or focus point to inspect."))
                    .small()
                    .weak(),
            );
            return;
        }

        // Annotation OIP (when a persistent dimension / axis / callout / note is selected)
        if oip_active && selected_list.is_empty() {
            if let Some(sel_ann_uid) = self.selection.annotation_uid.clone() {
                if let Some(ann) = patch
                    .annotations
                    .iter()
                    .find(|item| item.uid == sel_ann_uid)
                    .cloned()
                {
                    if self.oip.ann_synced_uid.as_deref() != Some(ann.uid.as_str()) {
                        self.oip.ann_text_buf = ann.text.clone();
                        self.oip.ann_color_buf = ann.color.clone();
                        self.oip.ann_synced_uid = Some(ann.uid.clone());
                    }
                    ui_widgets::oip_header_card(
                        ui,
                        ann.kind.full_label(),
                        Some("Annotation"),
                        None,
                    );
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
                        && ui.checkbox(&mut diameter, crate::tr("Ø Diameter")).changed()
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
                        .map(|l| l.name.as_str())
                        .unwrap_or(cur_layer);
                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Layer:"));
                        egui::ComboBox::from_id_salt("oip_ann_layer")
                            .selected_text(cur_layer_name)
                            .width(145.0)
                            .show_ui(ui, |ui| {
                                for l in &layers {
                                    if ui
                                        .selectable_label(cur_layer == l.id, &l.name)
                                        .clicked()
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
                        updated.text = new_text.clone();
                        updated.offset = offset;
                        updated.diameter = diameter;
                        if ann.kind == viz_core::AnnotationKind::DimElevation {
                            updated.elevation_z = Some(elev_z);
                        }
                        updated.color = new_color.clone();
                        if let Some(ref lid) = next_layer {
                            updated.layer = lid.clone();
                        }
                        self.source.apply_annotation_local(updated);
                        self.send_throttled(
                            VizCommand::AnnotationUpdate {
                                uid: ann.uid.clone(),
                                points: None,
                                offset: Some(offset),
                                diameter: Some(diameter),
                                elevation_z: (ann.kind
                                    == viz_core::AnnotationKind::DimElevation)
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
                    return;
                }
            }
        }

        // Focus Point OIP (when a named Focus Point is selected)
        if oip_active && selected_list.is_empty() {
            if let Some(sel_fp_uid) = self.selection.focus_point_uid.clone() {
                if let Some(fp) = patch
                    .focus_points
                    .iter()
                    .find(|item| item.uid == sel_fp_uid)
                    .cloned()
                {
                    if self.oip.fp_synced_uid.as_deref() != Some(fp.uid.as_str()) {
                        self.oip.fp_name_buf = fp.name.clone();
                        self.oip.fp_color_buf = fp.color.clone();
                        self.oip.fp_synced_uid = Some(fp.uid.clone());
                    }
                    ui_widgets::oip_header_card(
                        ui,
                        &fp.name,
                        Some("Focus Point"),
                        None,
                    );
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
                        if rx.drag_stopped() || ry.drag_stopped() || rx.lost_focus() || ry.lost_focus() {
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
                        .map(|l| l.name.as_str())
                        .unwrap_or(cur_layer);
                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Layer:"));
                        egui::ComboBox::from_id_salt("oip_fp_layer")
                            .selected_text(cur_layer_name)
                            .width(145.0)
                            .show_ui(ui, |ui| {
                                for l in &layers {
                                    if ui
                                        .selectable_label(cur_layer == l.id, &l.name)
                                        .clicked()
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
                            updated.name = new_name.clone();
                        }
                        updated.x = x;
                        updated.y = y;
                        updated.z = z.max(0.0);
                        updated.radius = radius.clamp(0.15, 3.0);
                        if !new_color.is_empty() {
                            updated.color = new_color.clone();
                        }
                        if let Some(ref lid) = next_layer {
                            updated.layer = lid.clone();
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
                    return;
                }
            }
        }

        // Object Info Palette (OIP) in Plan 2D and 3D modes
        if oip_active && selected_list.is_empty() && !patch.pipes.is_empty() {
            if let Some(sel_uid) = self.selection.pipe_uid.clone() {
                if let Some(pipe) = patch.pipes.iter().find(|p| p.uid == sel_uid).cloned() {
                    if self.oip.pipe_synced_uid.as_deref() != Some(pipe.uid.as_str()) {
                        self.oip.pipe_name_buf = pipe.name.clone();
                        self.oip.pipe_synced_uid = Some(pipe.uid.clone());
                    }
                    ui_widgets::oip_header_card(
                        ui,
                        &pipe.name,
                        Some(pipe.kind.label()),
                        None,
                    );
                    let mut p0 = pipe.p0();
                    let mut p1 = pipe.p1();
                    let orig_center = pipe.center();
                    let mut cx = orig_center[0];
                    let mut cy = orig_center[1];
                    let mut len_2d = pipe.length_2d().max(0.1);
                    let mut ang_deg = pipe.angle_deg();
                    let mut z1 = p0[2];
                    let mut z2 = p1[2];
                    let z_was_flat = (z2 - z1).abs() <= 1e-3;
                    let mut geom_changed = false;
                    let mut changed = false;
                    let mut commit = false;
                    ui_widgets::inspector_section(
                        ui,
                        "oip_pipe_props",
                        crate::tr("Geometry & Transform"),
                        true,
                        |ui| {
                            egui::Grid::new("pipe_oip_grid")
                        .num_columns(2)
                        .spacing([6.0, 4.0])
                        .show(ui, |ui| {
                            ui.label(crate::tr("Name:"));
                            let nr = ui.add(
                                egui::TextEdit::singleline(&mut self.oip.pipe_name_buf)
                                    .desired_width(120.0),
                            );
                            if nr.lost_focus() && self.oip.pipe_name_buf.trim() != pipe.name {
                                commit = true;
                                changed = true;
                            }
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
                                if rx.drag_stopped()
                                    || rx.lost_focus()
                                    || ry.drag_stopped()
                                    || ry.lost_focus()
                                {
                                    commit = true;
                                }
                            });
                            ui.end_row();

                            ui.label(crate::tr("Length:"));
                            let lr = ui.add(
                                egui::DragValue::new(&mut len_2d)
                                    .speed(0.1)
                                    .range(0.3..=60.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if lr.changed() {
                                geom_changed = true;
                                changed = true;
                            }
                            if lr.drag_stopped() || lr.lost_focus() {
                                commit = true;
                            }
                            ui.end_row();

                            ui.label(crate::tr("Angle:"));
                            ui.horizontal(|ui| {
                                let ar = ui.add(
                                    egui::DragValue::new(&mut ang_deg)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(1)
                                        .suffix("°"),
                                );
                                if ar.changed() {
                                    geom_changed = true;
                                    changed = true;
                                }
                                if ar.drag_stopped() || ar.lost_focus() {
                                    commit = true;
                                }
                                for (lbl, preset) in [("0°", 0.0_f32), ("90°", 90.0), ("45°", 45.0)]
                                {
                                    if ui.small_button(lbl).clicked() {
                                        ang_deg = preset;
                                        geom_changed = true;
                                        changed = true;
                                        commit = true;
                                    }
                                }
                            });
                            ui.end_row();

                            ui.label(crate::tr("Z / Z2:"));
                            ui.horizontal(|ui| {
                                let zr1 = ui.add(
                                    egui::DragValue::new(&mut z1)
                                        .speed(0.05)
                                        .range(0.0..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if zr1.changed() {
                                    if z_was_flat {
                                        z2 = z1;
                                    }
                                    changed = true;
                                }
                                let zr2 = ui.add(
                                    egui::DragValue::new(&mut z2)
                                        .speed(0.05)
                                        .range(0.0..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                if zr2.changed() {
                                    changed = true;
                                }
                                if zr1.drag_stopped()
                                    || zr1.lost_focus()
                                    || zr2.drag_stopped()
                                    || zr2.lost_focus()
                                {
                                    commit = true;
                                }
                            });
                            ui.end_row();

                            let eff_layers = patch.effective_layers();
                            let cur_pipe_layer = pipe.effective_layer();
                            let cur_layer_name = eff_layers
                                .iter()
                                .find(|l| l.id == cur_pipe_layer)
                                .map(|l| l.name.as_str())
                                .unwrap_or(cur_pipe_layer);
                            ui.label(crate::tr("Layer:"));
                            let mut new_pipe_layer: Option<String> = None;
                            egui::ComboBox::from_id_salt("pipe_oip_layer")
                                .selected_text(cur_layer_name)
                                .width(120.0)
                                .show_ui(ui, |ui| {
                                    for l in &eff_layers {
                                        if (l.id == viz_core::LAYER_RIGGING || !l.builtin)
                                            && ui
                                                .selectable_label(l.id == cur_pipe_layer, &l.name)
                                                .clicked()
                                            && l.id != cur_pipe_layer
                                        {
                                            new_pipe_layer = Some(l.id.clone());
                                        }
                                    }
                                });
                            if let Some(nl) = new_pipe_layer {
                                let stored = if nl == viz_core::LAYER_RIGGING {
                                    String::new()
                                } else {
                                    nl
                                };
                                self.source.apply_pipe_layer_local(&pipe.uid, &stored);
                                self.source.send_command(VizCommand::PipeUpdate {
                                    uid: pipe.uid.clone(),
                                    name: None,
                                    x_min: None,
                                    x_max: None,
                                    y: None,
                                    z: None,
                                    y2: None,
                                    z2: None,
                                    layer: Some(stored),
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
                                    move_fixtures: false,
                                    commit: true,
                                });
                            }
                            ui.end_row();

                            ui.label(crate::tr("Kind:"));
                            let mut next_kind = pipe.kind;
                            egui::ComboBox::from_id_salt("pipe_oip_kind")
                                .selected_text(pipe.kind.label())
                                .width(120.0)
                                .show_ui(ui, |ui| {
                                    for k in viz_core::PipeKind::ALL {
                                        if ui.selectable_label(pipe.kind == k, k.label()).clicked() {
                                            next_kind = k;
                                        }
                                    }
                                });
                            if next_kind != pipe.kind {
                                self.source.send_command(VizCommand::PipeUpdate {
                                    uid: pipe.uid.clone(),
                                    name: None,
                                    x_min: None,
                                    x_max: None,
                                    y: None,
                                    z: None,
                                    y2: None,
                                    z2: None,
                                    layer: None,
                                    kind: Some(next_kind),
                                    truss_width: None,
                                    truss_height: None,
                                    bay_length: None,
                                    arc_radius: None,
                                    arc_start_deg: None,
                                    arc_sweep_deg: None,
                                    rung_count: None,
                                    ladder_height: None,
                                    color: None,
                                    move_fixtures: false,
                                    commit: true,
                                });
                            }
                            ui.end_row();

                            if pipe.is_truss() {
                                ui.label(crate::tr("Section:"));
                                ui.horizontal(|ui| {
                                    for (lbl, w) in [("290", 0.29f32), ("300", 0.30), ("400", 0.40)] {
                                        if ui
                                            .selectable_label(
                                                (pipe.truss_width - w).abs() < 0.01,
                                                lbl,
                                            )
                                            .clicked()
                                        {
                                            self.source.send_command(VizCommand::PipeUpdate {
                                                uid: pipe.uid.clone(),
                                                name: None,
                                                x_min: None,
                                                x_max: None,
                                                y: None,
                                                z: None,
                                                y2: None,
                                                z2: None,
                                                layer: None,
                                                kind: None,
                                                truss_width: Some(w),
                                                truss_height: Some(w),
                                                bay_length: None,
                                                arc_radius: None,
                                                arc_start_deg: None,
                                                arc_sweep_deg: None,
                                                rung_count: None,
                                                ladder_height: None,
                                                color: None,
                                                move_fixtures: false,
                                                commit: true,
                                            });
                                        }
                                    }
                                });
                                ui.end_row();
                            }

                            if pipe.is_curved() {
                                let mut r_val = pipe.arc_radius;
                                let mut a0_val = pipe.arc_start_deg;
                                let mut sw_val = pipe.arc_sweep_deg;
                                ui.label(crate::tr("Radius:"));
                                let rr = ui.add(
                                    egui::DragValue::new(&mut r_val)
                                        .speed(0.05)
                                        .range(0.3..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                                ui.end_row();
                                ui.label(crate::tr("Arc (°):"));
                                let mut arc_ch = false;
                                let mut arc_cm = false;
                                ui.horizontal(|ui| {
                                    let r0 = ui.add(
                                        egui::DragValue::new(&mut a0_val)
                                            .speed(1.0)
                                            .range(-180.0..=180.0)
                                            .fixed_decimals(0)
                                            .prefix("Start "),
                                    );
                                    let r1 = ui.add(
                                        egui::DragValue::new(&mut sw_val)
                                            .speed(1.0)
                                            .range(-360.0..=360.0)
                                            .fixed_decimals(0)
                                            .prefix("Swp "),
                                    );
                                    if r0.changed() || r1.changed() {
                                        arc_ch = true;
                                    }
                                    if r0.drag_stopped() || r0.lost_focus() || r1.drag_stopped() || r1.lost_focus() {
                                        arc_cm = true;
                                    }
                                });
                                if rr.changed() || arc_ch || rr.drag_stopped() || rr.lost_focus() || arc_cm {
                                    let cm = rr.drag_stopped() || rr.lost_focus() || arc_cm;
                                    self.send_throttled(
                                        VizCommand::PipeUpdate {
                                            uid: pipe.uid.clone(),
                                            name: None,
                                            x_min: None,
                                            x_max: None,
                                            y: None,
                                            z: None,
                                            y2: None,
                                            z2: None,
                                            layer: None,
                                            kind: None,
                                            truss_width: None,
                                            truss_height: None,
                                            bay_length: None,
                                            arc_radius: Some(r_val),
                                            arc_start_deg: Some(a0_val),
                                            arc_sweep_deg: Some(sw_val),
                                            rung_count: None,
                                            ladder_height: None,
                                            color: None,
                                            move_fixtures: false,
                                            commit: cm,
                                        },
                                        cm,
                                    );
                                }
                                ui.end_row();
                            }

                            if pipe.is_vertical_rig() {
                                let mut lh = pipe.ladder_height;
                                let mut rc = pipe.rung_count;
                                ui.label(crate::tr("Height/Rungs:"));
                                ui.horizontal(|ui| {
                                    let r_h = ui.add(
                                        egui::DragValue::new(&mut lh)
                                            .speed(0.1)
                                            .range(0.5..=10.0)
                                            .fixed_decimals(1)
                                            .suffix(" m"),
                                    );
                                    let r_n = ui.add(
                                        egui::DragValue::new(&mut rc)
                                            .speed(0.1)
                                            .range(1..=16)
                                            .suffix(" r"),
                                    );
                                    if r_h.changed() || r_n.changed() || r_h.drag_stopped() || r_n.drag_stopped() {
                                        let cm = r_h.drag_stopped() || r_n.drag_stopped();
                                        self.send_throttled(
                                            VizCommand::PipeUpdate {
                                                uid: pipe.uid.clone(),
                                                name: None,
                                                x_min: None,
                                                x_max: None,
                                                y: None,
                                                z: None,
                                                y2: None,
                                                z2: None,
                                                layer: None,
                                                kind: None,
                                                truss_width: None,
                                                truss_height: None,
                                                bay_length: None,
                                                arc_radius: None,
                                                arc_start_deg: None,
                                                arc_sweep_deg: None,
                                                rung_count: Some(rc),
                                                ladder_height: Some(lh),
                                                color: None,
                                                move_fixtures: false,
                                                commit: cm,
                                            },
                                            cm,
                                        );
                                    }
                                });
                                ui.end_row();
                            }

                            ui.label(crate::tr("Finish:"));
                            ui.horizontal(|ui| {
                                let is_blk = pipe.color == "#1c1d22";
                                let mut set_col: Option<&str> = None;
                                if ui.selectable_label(!is_blk, crate::tr("Alu")).clicked() && is_blk {
                                    set_col = Some("");
                                }
                                if ui.selectable_label(is_blk, crate::tr("Black")).clicked() && !is_blk {
                                    set_col = Some("#1c1d22");
                                }
                                if let Some(col_s) = set_col {
                                    self.source.send_command(VizCommand::PipeUpdate {
                                        uid: pipe.uid.clone(),
                                        name: None,
                                        x_min: None,
                                        x_max: None,
                                        y: None,
                                        z: None,
                                        y2: None,
                                        z2: None,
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
                                        color: Some(col_s.to_string()),
                                        move_fixtures: false,
                                        commit: true,
                                    });
                                }
                            });
                            ui.end_row();
                        });
                        },
                    );
                    ui.checkbox(&mut self.oip.pipe_move_fixtures, crate::tr("Move rigged fixtures"));
                    ui.horizontal(|ui| {
                        if ui.small_button(crate::tr("Select fixtures")).clicked() {
                            self.selection.fixtures = patch
                                .fixtures
                                .iter()
                                .filter(|f| {
                                    let (_, cz, dist_xy, _) =
                                        pipe.project_point_2d([f.position.x, f.position.y]);
                                    dist_xy <= 0.40 && (f.position.z - cz).abs() <= 0.45
                                })
                                .map(|f| f.id.clone())
                                .collect();
                        }
                        if ui.small_button(crate::tr("Delete")).clicked() {
                            self.source
                                .send_command(VizCommand::PipeDelete { uid: pipe.uid.clone() });
                            self.selection.pipe_uid = None;
                            self.oip.pipe_synced_uid = None;
                        }
                    });
                    if geom_changed {
                        let rad = ang_deg.to_radians();
                        let half = len_2d * 0.5;
                        let dx = half * rad.cos();
                        let dy = half * rad.sin();
                        p0 = [cx - dx, cy - dy, z1];
                        p1 = [cx + dx, cy + dy, z2];
                    } else {
                        p0[2] = z1;
                        p1[2] = z2;
                    }
                    if changed || commit {
                        self.source
                            .apply_pipe_local(&pipe.uid, p0, p1, self.oip.pipe_move_fixtures);
                        self.send_throttled(
                            VizCommand::PipeUpdate {
                                uid: pipe.uid,
                                name: Some(self.oip.pipe_name_buf.clone()),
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
                }
            }
        }
        if oip_active && selected_list.is_empty() && self.selection.pipe_uid.is_none() {
            if let Some(sel_uid) = self.selection.drapery_uid.clone() {
                if let Some(drap) = patch
                    .draperies
                    .iter()
                    .find(|d| d.uid == sel_uid)
                    .cloned()
                {
                    if self.oip.drapery_synced_uid.as_deref() != Some(drap.uid.as_str()) {
                        self.oip.drapery_name_buf = drap.name.clone();
                        self.oip.drapery_color_buf = drap.color.clone();
                        self.oip.drapery_synced_uid = Some(drap.uid.clone());
                    }
                    ui_widgets::oip_header_card(
                        ui,
                        &drap.name,
                        Some(drap.kind.label()),
                        None,
                    );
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
                            if nr.lost_focus() && self.oip.drapery_name_buf.trim() != drap.name {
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
                                if ui.checkbox(&mut updated.pleated, crate::tr("Pleated")).changed() {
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
                            if rc.lost_focus() && self.oip.drapery_color_buf.trim() != drap.color {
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
                                .map(|l| l.name.clone())
                                .unwrap_or_else(|| cur_layer.clone());
                            egui::ComboBox::from_id_salt("drapery_oip_layer")
                                .selected_text(cur_name)
                                .show_ui(ui, |ui| {
                                    for ly in &layers {
                                        if ui
                                            .selectable_label(cur_layer == ly.id, &ly.name)
                                            .clicked()
                                        {
                                            updated.layer = if ly.id == viz_core::LAYER_DRAPERY {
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
        if oip_active
            && selected_list.is_empty()
            && self.selection.pipe_uid.is_none()
            && self.selection.drapery_uid.is_none()
        {
            if let Some(sel_uid) = self.selection.scene_object_uid.clone() {
                if let Some(obj) = patch
                    .scene_objects
                    .iter()
                    .find(|o| o.uid == sel_uid)
                    .cloned()
                {
                    if self.oip.scene_obj_synced_uid.as_deref() != Some(obj.uid.as_str()) {
                        self.oip.scene_obj_name_buf = obj.name.clone();
                        self.oip.scene_obj_color_rgb = obj.color;
                        self.oip.scene_obj_synced_uid = Some(obj.uid.clone());
                    }
                    let kind_badge = format!("{:?}", obj.kind);
                    ui_widgets::oip_header_card(
                        ui,
                        &obj.name,
                        Some(kind_badge.as_str()),
                        None,
                    );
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
                            if nr.lost_focus() && self.oip.scene_obj_name_buf.trim() != obj.name {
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
                                        if ui
                                            .selectable_label(updated.kind == k, k)
                                            .clicked()
                                        {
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
                                .map(|l| l.name.clone())
                                .unwrap_or_else(|| cur_lid.clone());
                            egui::ComboBox::from_id_salt("so_layer_combo")
                                .selected_text(&cur_lname)
                                .show_ui(ui, |ui| {
                                    for l in &patch.layers {
                                        if ui
                                            .selectable_label(cur_lid == l.id, &l.name)
                                            .clicked()
                                        {
                                            updated.layer = l.id.clone();
                                            changed = true;
                                            commit = true;
                                        }
                                    }
                                });
                            ui.end_row();

                            ui.label(crate::tr("Flags:"));
                            ui.horizontal(|ui| {
                                if ui.checkbox(&mut updated.visible, crate::tr("Visible")).changed() {
                                    changed = true;
                                    commit = true;
                                }
                                if ui.checkbox(&mut updated.locked, crate::tr("Locked")).changed() {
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
                                    if ui.checkbox(&mut updated.skirt, crate::tr("Skirt")).changed() {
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
                                ui.label(egui::RichText::new(format!("Slope: {pct:.1}%")).small());
                            }
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Railings:"));
                                let sides: &[char] = if updated.primitive == "stage_deck" {
                                    &['N', 'S', 'E', 'W']
                                } else {
                                    &['L', 'R']
                                };
                                for &ch in sides {
                                    let has = updated.railings.to_ascii_uppercase().contains(ch);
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
        if oip_active && selected_list.len() >= 2 {
            let is_elliptical = |f: &viz_core::Fixture| {
                let s = f.shape();
                matches!(
                    s,
                    FixtureShape::Par64 | FixtureShape::LedBar | FixtureShape::Blinder4
                ) || f.beam_ratio > 1.01
            };
            let is_conventional = |f: &viz_core::Fixture| {
                f.shape() != FixtureShape::MovingHead && !f.is_atmospheric()
            };

            if self.selection.fixtures != self.oip.batch_synced_key {
                let conv = self.plan_settings.tilt_convention;
                let avg_z = selected_list.iter().map(|f| f.position.z).sum::<f32>()
                    / selected_list.len() as f32;
                self.oip.batch_z = (avg_z * 100.0).round() / 100.0;

                // Prefill Gel only if every selected fixture shares the same value
                let first_gel = selected_list[0].gel.as_str();
                if selected_list.iter().all(|f| f.gel == first_gel) {
                    self.oip.batch_gel_buf = first_gel.to_string();
                } else {
                    self.oip.batch_gel_buf.clear();
                }

                // Mean Zoom across zoomable fixtures
                let mut z_sum = 0.0f32;
                let mut z_cnt = 0usize;
                for f in &selected_list {
                    if !beam_angle_bounds(f).2 {
                        z_sum += f.beam_angle;
                        z_cnt += 1;
                    }
                }
                if z_cnt > 0 {
                    self.oip.batch_zoom = (z_sum / z_cnt as f32 * 10.0).round() / 10.0;
                }

                // Mean Ratio & Rot across PAR / elliptical fixtures
                let mut r_sum = 0.0f32;
                let mut rot_sum = 0.0f32;
                let mut e_cnt = 0usize;
                for f in &selected_list {
                    if is_elliptical(f) {
                        r_sum += f.beam_ratio;
                        rot_sum += f.beam_rotation;
                        e_cnt += 1;
                    }
                }
                if e_cnt > 0 {
                    self.oip.batch_ratio = (r_sum / e_cnt as f32 * 100.0).round() / 100.0;
                    self.oip.batch_rot = (rot_sum / e_cnt as f32).round();
                }

                // Mean Tilt across conventional fixtures
                let mut t_sum = 0.0f32;
                let mut t_cnt = 0usize;
                for f in &selected_list {
                    if is_conventional(f) {
                        t_sum += f.rigging_angles().display_tilt(conv);
                        t_cnt += 1;
                    }
                }
                if t_cnt > 0 {
                    self.oip.batch_tilt = (t_sum / t_cnt as f32).round();
                }

                // Mean Yaw across moving heads
                let mut y_sum = 0.0f32;
                let mut y_cnt = 0usize;
                for f in &selected_list {
                    if f.shape() == FixtureShape::MovingHead {
                        y_sum += f.orientation.yaw;
                        y_cnt += 1;
                    }
                }
                if y_cnt > 0 {
                    self.oip.batch_yaw = (y_sum / y_cnt as f32).round();
                }

                // Shutters from first Profile fixture in selection
                if let Some(pf) = selected_list
                    .iter()
                    .find(|f| f.shape() == FixtureShape::Profile)
                {
                    self.oip.batch_shutters = pf.shutters;
                } else {
                    self.oip.batch_shutters = Shutters::default();
                }

                self.oip.batch_synced_key = self.selection.fixtures.clone();
            }
            let plot_items: Vec<(String, [f32; 3])> = selected_list
                .iter()
                .filter_map(|f| {
                    f.plot_uid()
                        .map(|u| (u.to_string(), [f.position.x, f.position.y, f.position.z]))
                })
                .collect();
            let all_items: Vec<(String, [f32; 3])> = selected_list
                .iter()
                .map(|f| (f.id.clone(), [f.position.x, f.position.y, f.position.z]))
                .collect();

            let batch_badge = if plot_items.is_empty() {
                "Patched".to_string()
            } else {
                format!("{} plot", plot_items.len())
            };
            ui_widgets::oip_header_card(
                ui,
                &format!("{} Fixtures Selected", selected_list.len()),
                Some(batch_badge.as_str()),
                None,
            );

            egui::ScrollArea::vertical()
                .id_salt("batch_oip_scroll")
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    // Named Focus Point batch link
                    if !patch.focus_points.is_empty() {
                        let common_uid = selected_list
                            .first()
                            .map(|f| f.focus_point_uid.as_str())
                            .filter(|u| {
                                !u.is_empty()
                                    && selected_list.iter().all(|f| f.focus_point_uid == *u)
                            });
                        let cur_lbl = common_uid
                            .and_then(|u| patch.focus_points.iter().find(|fp| fp.uid == u))
                            .map(|fp| fp.name.as_str())
                            .unwrap_or("None (Free)");
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Focus Pt:"));
                            egui::ComboBox::from_id_salt("batch_oip_focus_pt")
                                .selected_text(cur_lbl)
                                .width(150.0)
                                .show_ui(ui, |ui| {
                                    if ui
                                        .selectable_label(common_uid.is_none(), "None (Free)")
                                        .clicked()
                                    {
                                        let cmds: Vec<VizCommand> = selected_list
                                            .iter()
                                            .filter_map(|f| {
                                                self.build_fixture_focus_link_cmd(
                                                    f,
                                                    String::new(),
                                                    None,
                                                )
                                            })
                                            .collect();
                                        self.send_batch("Unlink Focus Point", cmds);
                                    }
                                    for fp in &patch.focus_points {
                                        if ui
                                            .selectable_label(
                                                common_uid == Some(fp.uid.as_str()),
                                                format!("{} (Z={:.1}m)", fp.name, fp.z),
                                            )
                                            .clicked()
                                        {
                                            let cmds: Vec<VizCommand> = selected_list
                                                .iter()
                                                .filter_map(|f| {
                                                    self.build_fixture_focus_link_cmd(
                                                        f,
                                                        fp.uid.clone(),
                                                        Some(fp.pos()),
                                                    )
                                                })
                                                .collect();
                                            self.send_batch("Link Focus Point", cmds);
                                        }
                                    }
                                });
                        });
                    }
                    // CAD Align & Distribute
                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Align:"));
                        for (lbl, axis) in
                            [("X", AlignAxis::X), ("Y", AlignAxis::Y), ("Z", AlignAxis::Z)]
                        {
                            if ui.button(lbl).clicked() {
                                let cmds: Vec<VizCommand> = align_positions(&all_items, axis)
                                    .into_iter()
                                    .filter_map(|(fid, pos)| {
                                        selected_list.iter().find(|f| f.id == fid).and_then(|f| {
                                            self.build_fixture_update_cmd(
                                                f,
                                                Some(pos),
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                                None,
                                                true,
                                            )
                                        })
                                    })
                                    .collect();
                                self.send_batch("Align Fixtures", cmds);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Dist:"));
                        let can_dist = selected_list.len() >= 3;
                        ui.add_enabled_ui(can_dist, |ui| {
                            for (lbl, axis) in [("X", DistributeAxis::X), ("Y", DistributeAxis::Y)]
                            {
                                if ui.button(lbl).clicked() {
                                    let cmds: Vec<VizCommand> = distribute_positions(&all_items, axis)
                                        .into_iter()
                                        .filter_map(|(fid, pos)| {
                                            selected_list.iter().find(|f| f.id == fid).and_then(
                                                |f| {
                                                    self.build_fixture_update_cmd(
                                                        f,
                                                        Some(pos),
                                                        None,
                                                        None,
                                                        None,
                                                        None,
                                                        None,
                                                        None,
                                                        true,
                                                    )
                                                },
                                            )
                                        })
                                        .collect();
                                    self.send_batch("Distribute Fixtures", cmds);
                                }
                            }
                        });
                        if ui
                            .button("Mirror X=0")
                            .on_hover_text(
                                "Duplicate selection mirrored across center axis X=0 (plot-only)",
                            )
                            .clicked()
                        {
                            for f in &selected_list {
                                self.mirror_fixture_x_as_plot(f);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        if ui.button(crate::tr("Dup all")).clicked() {
                            for f in &selected_list {
                                self.duplicate_fixture_as_plot(f);
                            }
                        }
                        let mut patched_channels: Vec<u32> = Vec::new();
                        for f in &selected_list {
                            if f.plot_uid().is_none() {
                                if let Some(ch) = f.channel {
                                    if ch > 0 && !patched_channels.contains(&ch) {
                                        patched_channels.push(ch);
                                    }
                                }
                            }
                        }
                        if (!plot_items.is_empty() || !patched_channels.is_empty())
                            && ui
                                .button("Del all")
                                .on_hover_text(
                                    "Delete selected fixtures (unpatches OLC channels — Ctrl+Z to undo)",
                                )
                                .clicked()
                        {
                            let mut del_cmds: Vec<VizCommand> = plot_items
                                .iter()
                                .map(|(uid, _)| VizCommand::PlotDelete { uid: uid.clone() })
                                .collect();
                            if !patched_channels.is_empty() {
                                del_cmds.push(VizCommand::DeviceDelete {
                                    channels: patched_channels,
                                });
                            }
                            self.send_batch("Delete Fixtures", del_cmds);
                            self.selection.fixtures.clear();
                        }
                    });

                    // Common group properties (Z, Gel)
                    ui.separator();
                    egui::Grid::new("plan_batch_grid")
                        .num_columns(3)
                        .spacing([4.0, 3.0])
                        .show(ui, |ui| {
                            ui.label("Z:");
                            let z_resp = ui.add(
                                egui::DragValue::new(&mut self.oip.batch_z)
                                    .speed(0.05)
                                    .range(0.0..=15.0)
                                    .fixed_decimals(2)
                                    .suffix(" m"),
                            );
                            if z_resp.changed() {
                                self.send_z_batch(&selected_list, self.oip.batch_z, false);
                            }
                            if z_resp.drag_stopped()
                                || z_resp.lost_focus()
                                || ui.button(crate::tr("Set")).clicked()
                            {
                                self.send_z_batch(&selected_list, self.oip.batch_z, true);
                            }
                            ui.end_row();

                            ui.label(crate::tr("Gel:"));
                            let gel_r = ui.add(
                                egui::TextEdit::singleline(&mut self.oip.batch_gel_buf)
                                    .hint_text(crate::tr("L201 + R119"))
                                    .desired_width(86.0),
                            );
                            ui.horizontal(|ui| {
                                let gel_enter = gel_r.has_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter));
                                if ui.button(crate::tr("Set")).clicked() || gel_enter {
                                    let cmds: Vec<VizCommand> = selected_list
                                        .iter()
                                        .filter_map(|f| {
                                            self.build_fixture_gel_cmd(
                                                f,
                                                self.oip.batch_gel_buf.clone(),
                                            )
                                        })
                                        .collect();
                                    self.send_batch("Set Gel", cmds);
                                }
                                if !self.oip.batch_gel_buf.trim().is_empty()
                                    && ui
                                        .small_button("+")
                                        .on_hover_text(
                                            "Append gel(s) to existing holder on all selected",
                                        )
                                        .clicked()
                                {
                                    let cmds: Vec<VizCommand> = selected_list
                                        .iter()
                                        .filter_map(|f| {
                                            let next = viz_core::gels::append_gel_code(
                                                &f.gel,
                                                &self.oip.batch_gel_buf,
                                            );
                                            self.build_fixture_gel_cmd(f, next)
                                        })
                                        .collect();
                                    self.send_batch("Append Gel", cmds);
                                }
                                if ui
                                    .small_button("Pick")
                                    .on_hover_text(crate::tr("Open Gel Swatchbook (1,301 filters)"))
                                    .clicked()
                                {
                                    self.gel_picker.open = true;
                                }
                                if ui
                                    .small_button("×")
                                    .on_hover_text(crate::tr("Clear gel on all selected (Open white)"))
                                    .clicked()
                                {
                                    self.oip.batch_gel_buf.clear();
                                    let cmds: Vec<VizCommand> = selected_list
                                        .iter()
                                        .filter_map(|f| {
                                            self.build_fixture_gel_cmd(f, String::new())
                                        })
                                        .collect();
                                    self.send_batch("Clear Gel", cmds);
                                }
                            });
                            ui.end_row();

                            // Batch Layer assignment
                            let eff_layers = patch.effective_layers();
                            let first_l = selected_list[0].effective_layer();
                            let common_l = selected_list
                                .iter()
                                .all(|f| f.effective_layer() == first_l)
                                .then_some(first_l);
                            let cur_lbl = match common_l {
                                Some(id) => eff_layers
                                    .iter()
                                    .find(|l| l.id == id)
                                    .map(|l| l.name.as_str())
                                    .unwrap_or(id),
                                None => "Mixed",
                            };
                            ui.label(crate::tr("Layer:"));
                            let mut chosen_batch_layer: Option<String> = None;
                            egui::ComboBox::from_id_salt("batch_oip_layer")
                                .selected_text(cur_lbl)
                                .width(110.0)
                                .show_ui(ui, |ui| {
                                    for l in &eff_layers {
                                        if (l.id == viz_core::LAYER_LIGHTING || !l.builtin)
                                            && ui
                                                .selectable_label(
                                                    common_l == Some(l.id.as_str()),
                                                    &l.name,
                                                )
                                                .clicked()
                                        {
                                            chosen_batch_layer = Some(l.id.clone());
                                        }
                                    }
                                });
                            ui.label("");
                            if let Some(nl) = chosen_batch_layer {
                                let stored = if nl == viz_core::LAYER_LIGHTING {
                                    String::new()
                                } else {
                                    nl
                                };
                                let cmds: Vec<VizCommand> = selected_list
                                    .iter()
                                    .filter_map(|f| self.build_fixture_layer_cmd(f, stored.clone()))
                                    .collect();
                                self.send_batch("Set Layer", cmds);
                            }
                            ui.end_row();
                        });

                    // Contextual: Zoom / Beam Angle for zoomable fixtures (PC, Fresnel, Profile, etc.)
                    let mut zoom_count = 0usize;
                    let mut zoom_lo = f32::INFINITY;
                    let mut zoom_hi = f32::NEG_INFINITY;
                    for f in &selected_list {
                        let (lo, hi, fixed) = beam_angle_bounds(f);
                        if !fixed {
                            zoom_count += 1;
                            zoom_lo = zoom_lo.min(lo);
                            zoom_hi = zoom_hi.max(hi);
                        }
                    }
                    if zoom_count > 0 {
                        ui.add_space(3.0);
                        let lbl = if zoom_count == selected_list.len() {
                            "Zoom:".to_string()
                        } else {
                            format!("Zoom ({zoom_count}):")
                        };
                        let mut zoom_changed = false;
                        let mut zoom_commit = false;
                        ui.horizontal(|ui| {
                            ui.label(lbl);
                            let r = ui.add(
                                egui::Slider::new(&mut self.oip.batch_zoom, zoom_lo..=zoom_hi)
                                    .fixed_decimals(1)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                zoom_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                zoom_commit = true;
                            }
                        });
                        if (zoom_changed || zoom_commit) && self.batch_throttle_ok(zoom_commit) {
                            let cmds: Vec<VizCommand> = selected_list
                                .iter()
                                .filter_map(|f| {
                                    let (lo, hi, fixed) = beam_angle_bounds(f);
                                    if !fixed {
                                        let clamped = self.oip.batch_zoom.clamp(lo, hi);
                                        self.build_fixture_update_cmd(
                                            f,
                                            None,
                                            None,
                                            None,
                                            Some(clamped),
                                            None,
                                            None,
                                            None,
                                            zoom_commit,
                                        )
                                    } else {
                                        None
                                    }
                                })
                                .collect();
                            self.send_batch("Set Zoom", cmds);
                        }
                    }

                    // Contextual: PAR 64 Lamp / Elliptical beam orientation & ratio
                    let par_count = selected_list
                        .iter()
                        .filter(|f| f.shape() == FixtureShape::Par64)
                        .count();
                    let elliptical_count =
                        selected_list.iter().filter(|f| is_elliptical(f)).count();
                    if elliptical_count > 0 {
                        ui.separator();
                        let mut rot_changed = false;
                        let mut rot_commit = false;
                        let mut ratio_changed = false;
                        let mut ratio_commit = false;
                        if par_count > 0 {
                            let hdr = if par_count == selected_list.len() {
                                "PAR 64 Lamp".to_string()
                            } else {
                                format!("PAR 64 Lamp ({par_count})")
                            };
                            ui.strong(hdr);
                            // CP60/61/62/95 lamp swap for plot-only PAR 64s in selection
                            let plot_pars: Vec<&str> = selected_list
                                .iter()
                                .filter(|f| f.shape() == FixtureShape::Par64)
                                .filter_map(|f| f.plot_uid())
                                .collect();
                            if !plot_pars.is_empty() {
                                ui.horizontal(|ui| {
                                    for code in ["CP60", "CP61", "CP62", "CP95"] {
                                        let all_active = selected_list
                                            .iter()
                                            .filter(|f| {
                                                f.shape() == FixtureShape::Par64
                                                    && f.plot_uid().is_some()
                                            })
                                            .all(|f| f.model.contains(code));
                                        if ui.selectable_label(all_active, code).clicked()
                                            && !all_active
                                        {
                                            if let Some(entry) = patch
                                                .catalog
                                                .iter()
                                                .find(|c| c.model.contains(code))
                                            {
                                                for uid in &plot_pars {
                                                    self.source.send_command(
                                                        VizCommand::PlotUpdate {
                                                            uid: (*uid).to_string(),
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
                                                            manufacturer: Some(
                                                                entry.manufacturer.clone(),
                                                            ),
                                                            model: Some(entry.model.clone()),
                                                            mode: (!entry.mode.is_empty())
                                                                .then(|| entry.mode.clone()),
                                                            layer: None,
                                                            notes: None,
                                                            static_gobo: None,
                                                            static_gobo_rotation: None,
                                                            static_iris: None,
                                                            beam_softness: None,
                                                            accessories: None,
                                                            commit: true,
                                                        },
                                                    );
                                                }
                                            }
                                        }
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                let (dc, dcom) = show_par_rotation_dial(
                                    ui,
                                    &mut self.oip.batch_rot,
                                    self.oip.batch_ratio,
                                );
                                if dc {
                                    rot_changed = true;
                                }
                                if dcom {
                                    rot_commit = true;
                                }
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("0°", 0.0f32), ("90°", 90.0)] {
                                            if ui.button(lbl).clicked() {
                                                self.oip.batch_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("-45°", -45.0f32), ("+45°", 45.0)] {
                                            if ui.button(lbl).clicked() {
                                                self.oip.batch_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    let resp = ui.add(
                                        egui::DragValue::new(&mut self.oip.batch_rot)
                                            .speed(1.0)
                                            .range(-180.0..=180.0)
                                            .fixed_decimals(0)
                                            .suffix("°"),
                                    );
                                    if resp.changed() {
                                        rot_changed = true;
                                    }
                                    if resp.drag_stopped() || resp.lost_focus() {
                                        rot_commit = true;
                                    }
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Ratio:"));
                                let r = ui.add(
                                    egui::DragValue::new(&mut self.oip.batch_ratio)
                                        .speed(0.02)
                                        .range(1.0..=4.0)
                                        .fixed_decimals(2)
                                        .suffix("×"),
                                );
                                if r.changed() {
                                    ratio_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    ratio_commit = true;
                                }
                            });
                        } else {
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Ratio:"));
                                let r1 = ui.add(
                                    egui::DragValue::new(&mut self.oip.batch_ratio)
                                        .speed(0.02)
                                        .range(1.0..=4.0)
                                        .fixed_decimals(2)
                                        .suffix("×"),
                                );
                                if r1.changed() {
                                    ratio_changed = true;
                                }
                                if r1.drag_stopped() || r1.lost_focus() {
                                    ratio_commit = true;
                                }
                                ui.label(crate::tr("Rot:"));
                                let r2 = ui.add(
                                    egui::DragValue::new(&mut self.oip.batch_rot)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r2.changed() {
                                    rot_changed = true;
                                }
                                if r2.drag_stopped() || r2.lost_focus() {
                                    rot_commit = true;
                                }
                            });
                        }
                        if (rot_changed || rot_commit) && self.batch_throttle_ok(rot_commit) {
                            for f in &selected_list {
                                if is_elliptical(f) {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        Some(self.oip.batch_rot),
                                        None,
                                        rot_commit,
                                    );
                                }
                            }
                        }
                        if (ratio_changed || ratio_commit) && self.batch_throttle_ok(ratio_commit) {
                            for f in &selected_list {
                                if is_elliptical(f) {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        None,
                                        None,
                                        Some(self.oip.batch_ratio),
                                        None,
                                        None,
                                        ratio_commit,
                                    );
                                }
                            }
                        }
                    }

                    // Contextual: Framing Shutters for Profile / Découpe fixtures
                    let profile_count = selected_list
                        .iter()
                        .filter(|f| f.shape() == FixtureShape::Profile)
                        .count();
                    if profile_count > 0 {
                        ui.separator();
                        let mut sh_changed = false;
                        let mut sh_commit = false;
                        ui.horizontal(|ui| {
                            let hdr = if profile_count == selected_list.len() {
                                "Shutters".to_string()
                            } else {
                                format!("Shutters ({profile_count})")
                            };
                            ui.strong(hdr);
                            if ui.small_button(crate::tr("Reset")).clicked() {
                                self.oip.batch_shutters = Shutters::default();
                                sh_changed = true;
                                sh_commit = true;
                            }
                            ui.selectable_value(&mut self.oip.shutter_physical_handles, false, crate::tr("Beam"))
                                .on_hover_text(crate::tr("Edit projected beam edges directly (WYSIWYG)"));
                            ui.selectable_value(
                                &mut self.oip.shutter_physical_handles,
                                true,
                                "Handles",
                            )
                            .on_hover_text(
                                "Edit physical shutter handles (inverted 180° by lens)",
                            );
                        });
                        let (sc, scom) = show_shutter_pad(
                            ui,
                            &mut self.oip.batch_shutters,
                            self.oip.shutter_blade,
                            self.oip.shutter_physical_handles,
                        );
                        if sc {
                            sh_changed = true;
                        }
                        if scom {
                            sh_commit = true;
                        }
                        ui.horizontal(|ui| {
                            for (i, lbl) in [(0, "T"), (1, "R"), (2, "B"), (3, "L")] {
                                ui.selectable_value(&mut self.oip.shutter_blade, i, lbl);
                            }
                        });
                        let bi_raw = self.oip.shutter_blade.min(3);
                        let bi = if self.oip.shutter_physical_handles {
                            (bi_raw + 2) % 4
                        } else {
                            bi_raw
                        };
                        let mut ins_pct = self.oip.batch_shutters.blades[bi][0] * 100.0;
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("In:"));
                            let r = ui.add(
                                egui::Slider::new(&mut ins_pct, 0.0..=100.0)
                                    .fixed_decimals(0)
                                    .suffix("%"),
                            );
                            if r.changed() {
                                self.oip.batch_shutters.blades[bi][0] = ins_pct / 100.0;
                                sh_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                sh_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Ang:"));
                            let r = ui.add(
                                egui::Slider::new(
                                    &mut self.oip.batch_shutters.blades[bi][1],
                                    -45.0..=45.0,
                                )
                                .fixed_decimals(0)
                                .suffix("°"),
                            );
                            if r.changed() {
                                sh_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                sh_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Gate:"));
                            let r = ui.add(
                                egui::Slider::new(&mut self.oip.batch_shutters.rotation, -90.0..=90.0)
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                sh_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                sh_commit = true;
                            }
                        });
                        if (sh_changed || sh_commit) && self.batch_throttle_ok(sh_commit) {
                            let sh = self.oip.batch_shutters;
                            for f in &selected_list {
                                if f.shape() == FixtureShape::Profile {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        None,
                                        Some(sh),
                                        sh_commit,
                                    );
                                }
                            }
                        }
                    }

                    // Contextual: Conventional vertical tilt (continuous + presets, preserves each fixture's Pan)
                    let conv_count = selected_list.iter().filter(|f| is_conventional(f)).count();
                    if conv_count > 0 {
                        ui.separator();
                        let prev_conv = self.plan_settings.tilt_convention;
                        ui.horizontal(|ui| {
                            let hdr = if conv_count == selected_list.len() {
                                "Aim / Perche".to_string()
                            } else {
                                format!("Aim / Perche ({conv_count})")
                            };
                            ui.strong(hdr);
                            egui::ComboBox::from_id_salt("batch_tilt_conv")
                                .selected_text(match self.plan_settings.tilt_convention {
                                    TiltConvention::FromHorizontal => "Plongée",
                                    TiltConvention::FromVertical => "Verticale",
                                })
                                .width(78.0)
                                .show_ui(ui, |ui| {
                                    for c in [
                                        TiltConvention::FromHorizontal,
                                        TiltConvention::FromVertical,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.plan_settings.tilt_convention,
                                            c,
                                            c.short_label(),
                                        );
                                    }
                                });
                        });
                        let conv = self.plan_settings.tilt_convention;
                        if conv != prev_conv {
                            let sum: f32 = selected_list
                                .iter()
                                .filter(|f| is_conventional(f))
                                .map(|f| f.rigging_angles().display_tilt(conv))
                                .sum();
                            self.oip.batch_tilt = (sum / conv_count as f32).round();
                        }
                        let target_z = if self.view_mode.is_2d() {
                            self.plan_state.focus_height_z
                        } else {
                            self.render3d.focus_height_z
                        };
                        let mut tilt_changed = false;
                        let mut tilt_commit = false;
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Tilt:"));
                            let r = ui.add(
                                egui::DragValue::new(&mut self.oip.batch_tilt)
                                    .speed(0.5)
                                    .range(conv.slider_range())
                                    .fixed_decimals(0)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                tilt_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                tilt_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            for &(deg, lbl) in conv.presets() {
                                if ui.small_button(lbl).clicked() {
                                    self.oip.batch_tilt = deg;
                                    tilt_changed = true;
                                    tilt_commit = true;
                                }
                            }
                        });
                        if (tilt_changed || tilt_commit) && self.batch_throttle_ok(tilt_commit) {
                            for f in &selected_list {
                                if !is_conventional(f) {
                                    continue;
                                }
                                let a = f.rigging_angles();
                                let fp = focus_point_from_rigging_angles(
                                    [f.position.x, f.position.y, f.position.z],
                                    a.pan_deg,
                                    self.oip.batch_tilt,
                                    conv,
                                    target_z,
                                    a.throw_m.max(4.0),
                                );
                                self.send_fixture_update_raw(
                                    f,
                                    None,
                                    Some(fp),
                                    None,
                                    None,
                                    None,
                                    None,
                                    None,
                                    tilt_commit,
                                );
                            }
                        }
                    }

                    // Contextual: Moving Head mount (Hung/Floor) & Yaw
                    let mh_count = selected_list
                        .iter()
                        .filter(|f| f.shape() == FixtureShape::MovingHead)
                        .count();
                    if mh_count > 0 {
                        ui.separator();
                        let hdr = if mh_count == selected_list.len() {
                            "Moving Head".to_string()
                        } else {
                            format!("Moving Head ({mh_count})")
                        };
                        ui.strong(hdr);
                        let all_floor = selected_list
                            .iter()
                            .filter(|f| f.shape() == FixtureShape::MovingHead)
                            .all(|f| f.orientation.roll.abs() > 90.0);
                        let all_hung = selected_list
                            .iter()
                            .filter(|f| f.shape() == FixtureShape::MovingHead)
                            .all(|f| f.orientation.roll.abs() <= 90.0);
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Mount:"));
                            if ui.selectable_label(all_hung, crate::tr("Hung")).clicked() && !all_hung {
                                for f in &selected_list {
                                    if f.shape() == FixtureShape::MovingHead {
                                        self.send_fixture_update_raw(
                                            f,
                                            None,
                                            None,
                                            Some([f.orientation.yaw, f.orientation.pitch, 0.0]),
                                            None,
                                            None,
                                            None,
                                            None,
                                            true,
                                        );
                                    }
                                }
                            }
                            if ui.selectable_label(all_floor, crate::tr("Floor")).clicked() && !all_floor {
                                for f in &selected_list {
                                    if f.shape() == FixtureShape::MovingHead {
                                        self.send_fixture_update_raw(
                                            f,
                                            None,
                                            None,
                                            Some([f.orientation.yaw, f.orientation.pitch, 180.0]),
                                            None,
                                            None,
                                            None,
                                            None,
                                            true,
                                        );
                                    }
                                }
                            }
                        });
                        let mut yaw_changed = false;
                        let mut yaw_commit = false;
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Yaw:"));
                            let r = ui.add(
                                egui::DragValue::new(&mut self.oip.batch_yaw)
                                    .speed(1.0)
                                    .range(-180.0..=180.0)
                                    .fixed_decimals(1)
                                    .suffix("°"),
                            );
                            if r.changed() {
                                yaw_changed = true;
                            }
                            if r.drag_stopped() || r.lost_focus() {
                                yaw_commit = true;
                            }
                        });
                        ui.horizontal(|ui| {
                            for (lbl, deg) in [
                                ("0°", 0.0f32),
                                ("90°", 90.0),
                                ("180°", 180.0),
                                ("-90°", -90.0),
                            ] {
                                if ui.small_button(lbl).clicked() {
                                    self.oip.batch_yaw = deg;
                                    yaw_changed = true;
                                    yaw_commit = true;
                                }
                            }
                        });
                        if (yaw_changed || yaw_commit) && self.batch_throttle_ok(yaw_commit) {
                            for f in &selected_list {
                                if f.shape() == FixtureShape::MovingHead {
                                    self.send_fixture_update_raw(
                                        f,
                                        None,
                                        None,
                                        Some([
                                            self.oip.batch_yaw,
                                            f.orientation.pitch,
                                            f.orientation.roll,
                                        ]),
                                        None,
                                        None,
                                        None,
                                        None,
                                        yaw_commit,
                                    );
                                }
                            }
                        }
                    }

                    // Spotlight Auto-Numbering batch
                    if !plot_items.is_empty() {
                        ui.separator();
                        ui.strong(crate::tr("Auto-Number → OLC"));
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Order:"));
                            egui::ComboBox::from_id_salt("batch_num_order")
                                .selected_text(self.plan_state.number_order.label())
                                .width(105.0)
                                .show_ui(ui, |ui| {
                                    for ord in [
                                        AutoNumberOrder::LeftToRight,
                                        AutoNumberOrder::RightToLeft,
                                        AutoNumberOrder::FrontToBack,
                                        AutoNumberOrder::SelectionOrder,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.plan_state.number_order,
                                            ord,
                                            ord.label(),
                                        );
                                    }
                                });
                        });
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Start:"));
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.number_next)
                                    .speed(1)
                                    .range(1..=9999),
                            );
                            ui.label(crate::tr("Step:"));
                            ui.add(
                                egui::DragValue::new(&mut self.plan_state.number_step)
                                    .speed(1)
                                    .range(1..=100),
                            );
                        });
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.plan_state.number_skip_occupied, crate::tr("Skip used"));
                            if ui.button(crate::tr("Number → OLC")).clicked() {
                                let sorted_uids = sort_for_numbering(
                                    &plot_items,
                                    self.plan_state.number_order,
                                );
                                let count = sorted_uids.len() as u32;
                                let start = self.plan_state.number_next;
                                let step = self.plan_state.number_step.max(1);
                                self.source.send_command(VizCommand::PlotAssignBatch {
                                    uids: sorted_uids,
                                    start,
                                    step,
                                    skip_occupied: self.plan_state.number_skip_occupied,
                                });
                                self.plan_state.number_next =
                                    start.saturating_add(count * step);
                            }
                        });
                        if let Some(err) = self.source.last_command_error() {
                            ui.colored_label(egui::Color32::from_rgb(230, 95, 95), err);
                        }
                    }
                });
        } else if oip_active {
            if let Some(f) = selected_list.into_iter().next() {
                if self.oip.synced_id.as_deref() != Some(f.id.as_str()) {
                    self.oip.synced_id = Some(f.id.clone());
                    self.oip.label_buf = f.name.clone();
                    self.oip.gel_buf = f.gel.clone();
                    self.oip.notes_buf = f.notes.clone();
                    self.oip.channel_buf.clear();
                    self.source.set_command_error(None);
                }
                let shape = f.shape();
                let title = match (f.channel, f.patch_part()) {
                    (Some(ch), Some(p)) => format!("Ch #{ch} · Part {p}"),
                    (Some(ch), None) => format!("Ch #{ch}"),
                    (None, _) => "Plot Fixture".to_string(),
                };
                let dmx_badge = f.address.map_or_else(
                    || "Unpatched".to_string(),
                    |addr| format!("U{}.{:03}", addr.universe, addr.channel),
                );
                let subtitle = if !f.model.is_empty() {
                    f.model.clone()
                } else {
                    format!("{:?}", f.fixture_type)
                };
                ui_widgets::oip_header_card(
                    ui,
                    &title,
                    Some(dmx_badge.as_str()),
                    Some(subtitle.as_str()),
                );
                if f.channel.is_some() {
                    if !f.placed {
                        ui.horizontal(|ui| {
                            ui.colored_label(
                                egui::Color32::from_rgb(245, 190, 80),
                                "Not placed in 3D",
                            );
                            if ui.small_button(crate::tr("Place in Scene")).clicked() {
                                self.send_fixture_placed(&f, true, Some([0.0, 0.0, 5.0]));
                            }
                        });
                    } else if ui
                        .small_button("Remove from 3D")
                        .on_hover_text(crate::tr("Hide from 3D/2D scene without unpatching"))
                        .clicked()
                    {
                        self.send_fixture_placed(&f, false, None);
                    }
                }
                let mut pos = [f.position.x, f.position.y, f.position.z];
                let mut yaw = f.orientation.yaw;
                let mut beam_angle = f.beam_angle;
                let mut beam_ratio = f.beam_ratio;
                let mut beam_rot = f.beam_rotation;
                let mut shutters = f.shutters;
                let mut focus_update: Option<([f32; 3], bool)> = None;
                let mut pos_changed = false;
                let mut pos_commit = false;
                let mut yaw_changed = false;
                let mut yaw_commit = false;
                let mut beam_changed = false;
                let mut beam_commit = false;
                let mut ratio_changed = false;
                let mut ratio_commit = false;
                let mut rot_changed = false;
                let mut rot_commit = false;
                let mut shutters_changed = false;
                let mut shutters_commit = false;
                let mut label_commit = false;
                let mut gel_commit = false;

                egui::ScrollArea::vertical()
                    .id_salt("oip_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        ui_widgets::inspector_section(
                            ui,
                            "oip_fix_props",
                            crate::tr("Identity, Transform & Color"),
                            true,
                            |ui| {
                                egui::Grid::new("plan_oip_grid")
                            .num_columns(2)
                            .spacing([8.0, 4.0])
                            .show(ui, |ui| {
                                if f.channel.is_none() {
                                    if let Some(uid) = f.plot_uid() {
                                        if !patch.catalog.is_empty() {
                                            ui.label(crate::tr("Model:"));
                                            let cur_model = if f.model.is_empty() {
                                                "Dimmer"
                                            } else {
                                                f.model.as_str()
                                            };
                                            let mut chosen_cat: Option<usize> = None;
                                            egui::ComboBox::from_id_salt("oip_model_combo")
                                                .selected_text(cur_model)
                                                .width(125.0)
                                                .show_ui(ui, |ui| {
                                                    for (i, entry) in
                                                        patch.catalog.iter().enumerate()
                                                    {
                                                        let selected = entry.model == f.model;
                                                        if ui
                                                            .selectable_label(
                                                                selected,
                                                                entry.display_name(),
                                                            )
                                                            .clicked()
                                                        {
                                                            chosen_cat = Some(i);
                                                        }
                                                    }
                                                });
                                            if let Some(ci) = chosen_cat {
                                                let entry = &patch.catalog[ci];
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
                                                    manufacturer: Some(entry.manufacturer.clone()),
                                                    model: Some(entry.model.clone()),
                                                    mode: (!entry.mode.is_empty())
                                                        .then(|| entry.mode.clone()),
                                                    layer: None,
                                                    notes: None,
                                                    static_gobo: None,
                                                    static_gobo_rotation: None,
                                                    static_iris: None,
                                                    beam_softness: None,
                                                    accessories: None,
                                                    commit: true,
                                                });
                                                self.oip.synced_id = None;
                                            }
                                            ui.end_row();
                                        }
                                    }
                                    ui.label(crate::tr("Label:"));
                                    let r = ui.add(
                                        egui::TextEdit::singleline(&mut self.oip.label_buf)
                                            .desired_width(125.0),
                                    );
                                    if r.lost_focus() && self.oip.label_buf != f.name {
                                        label_commit = true;
                                    }
                                    ui.end_row();
                                }

                                // Solo fixture Layer selector
                                {
                                    let eff_layers = patch.effective_layers();
                                    let cur_id = f.effective_layer();
                                    let cur_name = eff_layers
                                        .iter()
                                        .find(|l| l.id == cur_id)
                                        .map(|l| l.name.as_str())
                                        .unwrap_or(cur_id);
                                    ui.label(crate::tr("Layer:"));
                                    let mut chosen_l: Option<String> = None;
                                    egui::ComboBox::from_id_salt("solo_oip_layer")
                                        .selected_text(cur_name)
                                        .width(125.0)
                                        .show_ui(ui, |ui| {
                                            for l in &eff_layers {
                                                if (l.id == viz_core::LAYER_LIGHTING || !l.builtin)
                                                    && ui
                                                        .selectable_label(l.id == cur_id, &l.name)
                                                        .clicked()
                                                    && l.id != cur_id
                                                {
                                                    chosen_l = Some(l.id.clone());
                                                }
                                            }
                                        });
                                    if let Some(nl) = chosen_l {
                                        let stored = if nl == viz_core::LAYER_LIGHTING {
                                            String::new()
                                        } else {
                                            nl
                                        };
                                        self.send_fixture_layer(&f, stored);
                                    }
                                    ui.end_row();
                                }

                                ui.label(crate::tr("Gel:"));
                                ui.horizontal(|ui| {
                                    let stack_preview =
                                        viz_core::gels::resolve_gel_stack(&self.oip.gel_buf);
                                    let swatch_col = stack_preview
                                        .color_rgb
                                        .map(|rgb| egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .or_else(|| {
                                            lookup_gel(&self.oip.gel_buf).map(|g| {
                                                egui::Color32::from_rgb(
                                                    g.rgb[0], g.rgb[1], g.rgb[2],
                                                )
                                            })
                                        })
                                        .or_else(|| {
                                            (!f.gel_color.is_empty()).then(|| {
                                                let rgb =
                                                    viz_render::math::parse_hex_color(&f.gel_color);
                                                egui::Color32::from_rgb(
                                                    (rgb[0] * 255.0) as u8,
                                                    (rgb[1] * 255.0) as u8,
                                                    (rgb[2] * 255.0) as u8,
                                                )
                                            })
                                        });
                                    let (rect, resp) = ui.allocate_exact_size(
                                        egui::vec2(16.0, 16.0),
                                        egui::Sense::click(),
                                    );
                                    let fill = swatch_col
                                        .unwrap_or(egui::Color32::from_rgb(40, 42, 48));
                                    ui.painter().rect_filled(rect, 2.0, fill);
                                    ui.painter().rect_stroke(
                                        rect,
                                        2.0,
                                        egui::Stroke::new(1.0, egui::Color32::from_gray(120)),
                                        egui::StrokeKind::Middle,
                                    );
                                    let opt_tip = format_gel_optical_summary(&self.oip.gel_buf);
                                    let swatch_tip = if opt_tip.is_empty() {
                                        "Click to open Gel Swatchbook".to_string()
                                    } else {
                                        format!("{opt_tip}\nClick to open Gel Swatchbook")
                                    };
                                    if resp.on_hover_text(swatch_tip).clicked() {
                                        self.gel_picker.open = true;
                                    }

                                    let r = ui.add(
                                        egui::TextEdit::singleline(&mut self.oip.gel_buf)
                                            .hint_text(crate::tr("L201 + R119…"))
                                            .desired_width(96.0),
                                    );
                                    if (r.lost_focus()
                                        || (r.has_focus()
                                            && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                                        && self.oip.gel_buf != f.gel
                                    {
                                        gel_commit = true;
                                    }
                                    if ui
                                        .small_button("Pick")
                                        .on_hover_text(crate::tr("Open Gel Swatchbook (1,301 filters)"))
                                        .clicked()
                                    {
                                        self.gel_picker.open = true;
                                    }
                                    if !self.oip.gel_buf.is_empty()
                                        && ui
                                            .small_button("×")
                                            .on_hover_text(crate::tr("Clear gel (Open white)"))
                                            .clicked()
                                    {
                                        self.oip.gel_buf.clear();
                                        gel_commit = true;
                                    }
                                });
                                ui.end_row();
                                if !f.gel.is_empty() {
                                    ui.label("");
                                    if let Some(rm_idx) = draw_gel_stack_chips(ui, &f.gel) {
                                        self.oip.gel_buf =
                                            viz_core::gels::remove_gel_at(&f.gel, rm_idx);
                                        gel_commit = true;
                                    }
                                    ui.end_row();
                                }

                                let [ox, oy] = patch.stage.user_origin;
                                for (label, idx, off) in
                                    [("X:", 0usize, ox), ("Y:", 1, oy), ("Z:", 2, 0.0)]
                                {
                                    ui.label(label);
                                    let mut disp = pos[idx] - off;
                                    let resp = ui.add(
                                        egui::DragValue::new(&mut disp)
                                            .speed(0.05)
                                            .fixed_decimals(2)
                                            .suffix(" m"),
                                    );
                                    if resp.changed() {
                                        pos[idx] = disp + off;
                                        pos_changed = true;
                                    }
                                    if resp.drag_stopped() || resp.lost_focus() {
                                        pos_commit = true;
                                    }
                                    ui.end_row();
                                }
                                ui.label(crate::tr("Yaw:"));
                                let resp = ui.add(
                                    egui::DragValue::new(&mut yaw)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(1)
                                        .suffix("°"),
                                );
                                if resp.changed() {
                                    yaw_changed = true;
                                }
                                if resp.drag_stopped() || resp.lost_focus() {
                                    yaw_commit = true;
                                }
                                ui.end_row();
                            });
                            },
                        );

                        // Moving Head mounting orientation shortcuts (Hung/Floor + 0°/90°/180°/-90°)
                        if shape == FixtureShape::MovingHead {
                            ui.add_space(3.0);
                            let is_floor = f.orientation.roll.abs() > 90.0;
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Mount:"));
                                if ui.selectable_label(!is_floor, crate::tr("Hung")).clicked() && is_floor {
                                    self.send_fixture_transform(
                                        &f,
                                        None,
                                        None,
                                        Some([f.orientation.yaw, f.orientation.pitch, 0.0]),
                                        None,
                                        None,
                                        None,
                                        true,
                                    );
                                }
                                if ui.selectable_label(is_floor, crate::tr("Floor")).clicked() && !is_floor {
                                    self.send_fixture_transform(
                                        &f,
                                        None,
                                        None,
                                        Some([f.orientation.yaw, f.orientation.pitch, 180.0]),
                                        None,
                                        None,
                                        None,
                                        true,
                                    );
                                }
                            });
                            ui.horizontal(|ui| {
                                for (lbl, deg) in [
                                    ("0°", 0.0f32),
                                    ("90°", 90.0),
                                    ("180°", 180.0),
                                    ("-90°", -90.0),
                                ] {
                                    if ui.small_button(lbl).clicked() {
                                        yaw = deg;
                                        yaw_changed = true;
                                        yaw_commit = true;
                                    }
                                }
                            });
                        } else if !f.is_atmospheric() {
                            // Conventional fixture: physical rigging aim angles (Tilt / Pan / Throw)
                            let angles = f.rigging_angles();
                            let conv = self.plan_settings.tilt_convention;
                            let target_z = if self.view_mode.is_2d() {
                                self.plan_state.focus_height_z
                            } else {
                                self.render3d.focus_height_z
                            };
                            let mut tilt_val = angles.display_tilt(conv);
                            let mut pan_val = angles.pan_deg;
                            let mut aim_changed = false;
                            let mut aim_commit = false;

                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.strong(crate::tr("Aim / Perche"));
                                egui::ComboBox::from_id_salt("oip_tilt_conv")
                                    .selected_text(match conv {
                                        TiltConvention::FromHorizontal => "Plongée",
                                        TiltConvention::FromVertical => "Verticale",
                                    })
                                    .width(78.0)
                                    .show_ui(ui, |ui| {
                                        for c in [
                                            TiltConvention::FromHorizontal,
                                            TiltConvention::FromVertical,
                                        ] {
                                            ui.selectable_value(
                                                &mut self.plan_settings.tilt_convention,
                                                c,
                                                c.short_label(),
                                            );
                                        }
                                    });
                            });
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Tilt:"));
                                let r = ui.add(
                                    egui::DragValue::new(&mut tilt_val)
                                        .speed(0.5)
                                        .range(conv.slider_range())
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r.changed() {
                                    aim_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    aim_commit = true;
                                }
                                ui.label(crate::tr("Pan:"));
                                let rp = ui.add(
                                    egui::DragValue::new(&mut pan_val)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if rp.changed() {
                                    aim_changed = true;
                                }
                                if rp.drag_stopped() || rp.lost_focus() {
                                    aim_commit = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                for &(deg, lbl) in conv.presets() {
                                    if ui.small_button(lbl).clicked() {
                                        tilt_val = deg;
                                        aim_changed = true;
                                        aim_commit = true;
                                    }
                                }
                            });
                            ui.horizontal(|ui| {
                                if ui.small_button(crate::tr("Loin 0°")).clicked() {
                                    pan_val = 0.0;
                                    aim_changed = true;
                                    aim_commit = true;
                                }
                                if ui.small_button(crate::tr("Face 180°")).clicked() {
                                    pan_val = 180.0;
                                    aim_changed = true;
                                    aim_commit = true;
                                }
                            });
                            ui.label(
                                egui::RichText::new(angles.format_detail(conv))
                                    .small()
                                    .weak(),
                            );
                            if !patch.focus_points.is_empty() {
                                let cur_fp_lbl = patch
                                    .focus_points
                                    .iter()
                                    .find(|fp| fp.uid == f.focus_point_uid)
                                    .map(|fp| fp.name.as_str())
                                    .unwrap_or("None (Free)");
                                ui.horizontal(|ui| {
                                    ui.label(crate::tr("Focus Pt:"));
                                    egui::ComboBox::from_id_salt("single_oip_focus_pt")
                                        .selected_text(cur_fp_lbl)
                                        .width(145.0)
                                        .show_ui(ui, |ui| {
                                            if ui
                                                .selectable_label(
                                                    f.focus_point_uid.is_empty(),
                                                    "None (Free)",
                                                )
                                                .clicked()
                                            {
                                                self.send_fixture_focus_link(
                                                    &f,
                                                    String::new(),
                                                    None,
                                                );
                                            }
                                            for fp in &patch.focus_points {
                                                if ui
                                                    .selectable_label(
                                                        f.focus_point_uid == fp.uid,
                                                        format!("{} (Z={:.1}m)", fp.name, fp.z),
                                                    )
                                                    .clicked()
                                                {
                                                    self.send_fixture_focus_link(
                                                        &f,
                                                        fp.uid.clone(),
                                                        Some(fp.pos()),
                                                    );
                                                }
                                            }
                                        });
                                });
                            }
                            if aim_changed || aim_commit {
                                let fp = focus_point_from_rigging_angles(
                                    pos,
                                    pan_val,
                                    tilt_val,
                                    conv,
                                    target_z,
                                    angles.throw_m.max(4.0),
                                );
                                focus_update = Some((fp, aim_commit));
                            }
                        }

                        // --- Fixture-specific optics ---
                        let (b_min, b_max, is_fixed_beam) = beam_angle_bounds(&f);
                        if !is_fixed_beam {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Zoom:"));
                                let resp = ui.add(
                                    egui::Slider::new(&mut beam_angle, b_min..=b_max)
                                        .fixed_decimals(1)
                                        .suffix("°"),
                                );
                                if resp.changed() {
                                    beam_changed = true;
                                }
                                if resp.drag_stopped() || resp.lost_focus() {
                                    beam_commit = true;
                                }
                            });
                        }
                        if shape == FixtureShape::Profile {
                            if is_fixed_beam {
                                ui.add_space(4.0);
                            }
                            let mut edge_pct = f.beam_softness * 100.0;
                            ui.horizontal(|ui| {
                                ui.spacing_mut().slider_width = 85.0;
                                ui.label(crate::tr("Edge:"));
                                let r = ui.add(
                                    egui::Slider::new(&mut edge_pct, 0.0..=100.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                );
                                if r.changed() || r.drag_stopped() || r.lost_focus() {
                                    self.send_fixture_beam_softness(
                                        &f,
                                        edge_pct / 100.0,
                                        r.drag_stopped() || r.lost_focus(),
                                    );
                                }
                                if ui.small_button(crate::tr("Sharp")).clicked() {
                                    self.send_fixture_beam_softness(&f, 0.0, true);
                                }
                                if ui.small_button(crate::tr("Soft")).clicked() {
                                    self.send_fixture_beam_softness(&f, 0.7, true);
                                }
                            });
                        }
                        if !is_fixed_beam {
                            let dx = f.focus_point.x - f.position.x;
                            let dy = f.focus_point.y - f.position.y;
                            let dz = f.focus_point.z - f.position.z;
                            let dist = (dx * dx + dy * dy + dz * dz).sqrt().max(0.5);
                            let gel_stack = viz_core::gels::resolve_gel_stack(&f.gel);
                            let eff_beam = gel_stack
                                .diffusion
                                .map(|d| (beam_angle + d.spread_deg).clamp(2.0, 120.0))
                                .unwrap_or(beam_angle);
                            let diam = 2.0 * dist * (eff_beam * 0.5).to_radians().tan();
                            let flux_lm = f.effective_luminous_flux();
                            let gel_t = gel_stack.combined_transmission_y();
                            let lux = viz_core::estimate_lux(flux_lm, eff_beam, dist, gel_t);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Ø {diam:.1} m @ {dist:.1} m · ~{lux:.0} lx ({:.1}k lm)",
                                    flux_lm / 1000.0
                                ))
                                .small()
                                .weak(),
                            );
                        }

                        // PAR 64: interactive lamp rotation dial + quick presets + CP60/61/62/95 buttons
                        if shape == FixtureShape::Par64 {
                            ui.separator();
                            ui.strong(crate::tr("PAR 64 Lamp"));
                            if let Some(uid) = f.plot_uid() {
                                ui.horizontal(|ui| {
                                    for code in ["CP60", "CP61", "CP62", "CP95"] {
                                        let active = f.model.contains(code);
                                        if ui.selectable_label(active, code).clicked() && !active {
                                            if let Some(entry) = patch
                                                .catalog
                                                .iter()
                                                .find(|c| c.model.contains(code))
                                            {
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
                                                    manufacturer: Some(entry.manufacturer.clone()),
                                                    model: Some(entry.model.clone()),
                                                    mode: (!entry.mode.is_empty())
                                                        .then(|| entry.mode.clone()),
                                                    layer: None,
                                                    notes: None,
                                                    static_gobo: None,
                                                    static_gobo_rotation: None,
                                                    static_iris: None,
                                                    beam_softness: None,
                                                    accessories: None,
                                                    commit: true,
                                                });
                                                self.oip.synced_id = None;
                                            }
                                        }
                                    }
                                });
                            }
                            ui.horizontal(|ui| {
                                let (dc, dcom) =
                                    show_par_rotation_dial(ui, &mut beam_rot, beam_ratio);
                                if dc {
                                    rot_changed = true;
                                }
                                if dcom {
                                    rot_commit = true;
                                }
                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("0°", 0.0f32), ("90°", 90.0)] {
                                            if ui.button(lbl).clicked() {
                                                beam_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        for (lbl, deg) in [("-45°", -45.0f32), ("+45°", 45.0)] {
                                            if ui.button(lbl).clicked() {
                                                beam_rot = deg;
                                                rot_changed = true;
                                                rot_commit = true;
                                            }
                                        }
                                    });
                                    let resp = ui.add(
                                        egui::DragValue::new(&mut beam_rot)
                                            .speed(1.0)
                                            .range(-180.0..=180.0)
                                            .fixed_decimals(0)
                                            .suffix("°"),
                                    );
                                    if resp.changed() {
                                        rot_changed = true;
                                    }
                                    if resp.drag_stopped() || resp.lost_focus() {
                                        rot_commit = true;
                                    }
                                });
                            });
                        } else if matches!(shape, FixtureShape::LedBar | FixtureShape::Blinder4)
                            || f.beam_ratio > 1.01
                        {
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Ratio:"));
                                let r1 = ui.add(
                                    egui::DragValue::new(&mut beam_ratio)
                                        .speed(0.02)
                                        .range(1.0..=4.0)
                                        .fixed_decimals(2)
                                        .suffix("×"),
                                );
                                if r1.changed() {
                                    ratio_changed = true;
                                }
                                if r1.drag_stopped() || r1.lost_focus() {
                                    ratio_commit = true;
                                }
                                ui.label(crate::tr("Rot:"));
                                let r2 = ui.add(
                                    egui::DragValue::new(&mut beam_rot)
                                        .speed(1.0)
                                        .range(-180.0..=180.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r2.changed() {
                                    rot_changed = true;
                                }
                                if r2.drag_stopped() || r2.lost_focus() {
                                    rot_commit = true;
                                }
                            });
                        }

                        // Conventional Optics & Accessories
                        let compat_accs = shape.compatible_accessories();
                        if !compat_accs.is_empty() || !f.accessories.is_empty() {
                            ui.separator();
                            ui.strong(crate::tr("Optics & Accessories"));
                            const ACC_ITEMS: [(&str, &str); 7] = [
                                ("barndoor", "Barndoor"),
                                ("iris", "Iris"),
                                ("gobo_holder", "Gobo Holder"),
                                ("top_hat", "Top Hat"),
                                ("half_hat", "Half Hat"),
                                ("eggcrate", "Eggcrate"),
                                ("color_frame", "Color Frame"),
                            ];
                            let mut acc_list = f.accessories.clone();
                            let mut acc_changed = false;
                            ui.horizontal_wrapped(|ui| {
                                for &(key, lbl) in &ACC_ITEMS {
                                    let mut has =
                                        acc_list.iter().any(|a| a.eq_ignore_ascii_case(key));
                                    if !compat_accs.contains(&key) && !has {
                                        continue;
                                    }
                                    if ui.checkbox(&mut has, lbl).changed() {
                                        if has {
                                            if !acc_list.iter().any(|a| a.eq_ignore_ascii_case(key)) {
                                                acc_list.push(key.to_string());
                                            }
                                        } else {
                                            acc_list.retain(|a| !a.eq_ignore_ascii_case(key));
                                        }
                                        acc_changed = true;
                                    }
                                }
                            });
                            if acc_changed {
                                let has_iris =
                                    acc_list.iter().any(|a| a.eq_ignore_ascii_case("iris"));
                                let has_gh = acc_list
                                    .iter()
                                    .any(|a| a.eq_ignore_ascii_case("gobo_holder"));
                                let reset_iris = if !has_iris && f.static_iris < 99.9 {
                                    Some(100.0)
                                } else {
                                    None
                                };
                                let reset_gobo = if !has_gh && !f.static_gobo.is_empty() {
                                    Some(String::new())
                                } else {
                                    None
                                };
                                let reset_grot =
                                    if !has_gh && f.static_gobo_rotation.abs() > 1e-3 {
                                        Some(0.0)
                                    } else {
                                        None
                                    };
                                self.send_fixture_optics_accessories(
                                    &f,
                                    reset_gobo,
                                    reset_grot,
                                    reset_iris,
                                    Some(acc_list.clone()),
                                    true,
                                );
                            }

                            if shape != FixtureShape::Profile
                                && acc_list.iter().any(|a| a.eq_ignore_ascii_case("barndoor"))
                            {
                                ui.add_space(2.0);
                                ui.horizontal(|ui| {
                                    ui.strong(crate::tr("Barndoors"));
                                    if ui.small_button(crate::tr("Reset")).clicked() {
                                        shutters = Shutters::default();
                                        shutters_changed = true;
                                        shutters_commit = true;
                                    }
                                });
                                let (sc, scom) =
                                    show_shutter_pad(ui, &mut shutters, self.oip.shutter_blade, false);
                                if sc {
                                    shutters_changed = true;
                                }
                                if scom {
                                    shutters_commit = true;
                                }
                                ui.horizontal(|ui| {
                                    for (i, lbl) in [(0, "T"), (1, "R"), (2, "B"), (3, "L")] {
                                        ui.selectable_value(&mut self.oip.shutter_blade, i, lbl);
                                    }
                                });
                                let bi = self.oip.shutter_blade.min(3);
                                let mut ins_pct = shutters.blades[bi][0] * 100.0;
                                ui.horizontal(|ui| {
                                    ui.label(crate::tr("In:"));
                                    let r = ui.add(
                                        egui::Slider::new(&mut ins_pct, 0.0..=100.0)
                                            .fixed_decimals(0)
                                            .suffix("%"),
                                    );
                                    if r.changed() {
                                        shutters.blades[bi][0] = ins_pct / 100.0;
                                        shutters_changed = true;
                                    }
                                    if r.drag_stopped() || r.lost_focus() {
                                        shutters_commit = true;
                                    }
                                });
                                ui.horizontal(|ui| {
                                    ui.label(crate::tr("Rot:"));
                                    let r = ui.add(
                                        egui::Slider::new(&mut shutters.rotation, -90.0..=90.0)
                                            .fixed_decimals(0)
                                            .suffix("°"),
                                    );
                                    if r.changed() {
                                        shutters_changed = true;
                                    }
                                    if r.drag_stopped() || r.lost_focus() {
                                        shutters_commit = true;
                                    }
                                });
                            }

                            if acc_list.iter().any(|a| a.eq_ignore_ascii_case("iris")) {
                                let mut iris_val = f.static_iris;
                                ui.horizontal(|ui| {
                                    ui.label(crate::tr("Iris:"));
                                    let r = ui.add(
                                        egui::Slider::new(&mut iris_val, 5.0..=100.0)
                                            .fixed_decimals(0)
                                            .suffix("%"),
                                    );
                                    if r.changed() || r.drag_stopped() || r.lost_focus() {
                                        self.send_fixture_optics_accessories(
                                            &f,
                                            None,
                                            None,
                                            Some(iris_val),
                                            None,
                                            r.drag_stopped() || r.lost_focus(),
                                        );
                                    }
                                });
                            }

                            if acc_list
                                .iter()
                                .any(|a| a.eq_ignore_ascii_case("gobo_holder"))
                            {
                                const GOBOS: [(&str, &str); 11] = [
                                    ("", "Open"),
                                    ("builtin:stars", "Dots"),
                                    ("builtin:star", "Star"),
                                    ("builtin:breakup", "Breakup"),
                                    ("builtin:bars", "Bars"),
                                    ("builtin:radial", "Radial"),
                                    ("builtin:ring", "Ring"),
                                    ("builtin:grid", "Grid"),
                                    ("builtin:triangle", "Triangle"),
                                    ("builtin:cross", "Cross"),
                                    ("builtin:spiral", "Spiral"),
                                ];
                                let cur_lbl = GOBOS
                                    .iter()
                                    .find(|(id, _)| *id == f.static_gobo)
                                    .map(|(_, l)| *l)
                                    .unwrap_or_else(|| {
                                        if f.static_gobo.is_empty() {
                                            "Open"
                                        } else {
                                            f.static_gobo.as_str()
                                        }
                                    });
                                let mut next_gobo: Option<String> = None;
                                ui.horizontal(|ui| {
                                    ui.label(crate::tr("Gobo:"));
                                    egui::ComboBox::from_id_salt("oip_static_gobo_combo")
                                        .selected_text(cur_lbl)
                                        .width(110.0)
                                        .show_ui(ui, |ui| {
                                            for &(gid, glbl) in &GOBOS {
                                                if ui
                                                    .selectable_label(f.static_gobo == gid, glbl)
                                                    .clicked()
                                                {
                                                    next_gobo = Some(gid.to_string());
                                                }
                                            }
                                        });
                                });
                                if let Some(ng) = next_gobo {
                                    self.send_fixture_optics_accessories(
                                        &f,
                                        Some(ng),
                                        None,
                                        None,
                                        None,
                                        true,
                                    );
                                }
                                if !f.static_gobo.is_empty() {
                                    let mut grot = f.static_gobo_rotation;
                                    ui.horizontal(|ui| {
                                        ui.label(crate::tr("Gobo Rot:"));
                                        let r = ui.add(
                                            egui::Slider::new(&mut grot, -180.0..=180.0)
                                                .fixed_decimals(0)
                                                .suffix("°"),
                                        );
                                        if r.changed() || r.drag_stopped() || r.lost_focus() {
                                            self.send_fixture_optics_accessories(
                                                &f,
                                                None,
                                                Some(grot),
                                                None,
                                                None,
                                                r.drag_stopped() || r.lost_focus(),
                                            );
                                        }
                                    });
                                }
                            }
                        }

                        // Profile / Découpe: interactive 4-blade framing shutters
                        if shape == FixtureShape::Profile {
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.strong(crate::tr("Shutters"));
                                if ui.small_button(crate::tr("Reset")).clicked() {
                                    shutters = Shutters::default();
                                    shutters_changed = true;
                                    shutters_commit = true;
                                }
                                ui.selectable_value(
                                    &mut self.oip.shutter_physical_handles,
                                    false,
                                    "Beam",
                                )
                                .on_hover_text(crate::tr("Edit projected beam edges directly (WYSIWYG)"));
                                ui.selectable_value(
                                    &mut self.oip.shutter_physical_handles,
                                    true,
                                    "Handles",
                                )
                                .on_hover_text(
                                    "Edit physical shutter handles (inverted 180° by lens)",
                                );
                            });
                            let (sc, scom) = show_shutter_pad(
                                ui,
                                &mut shutters,
                                self.oip.shutter_blade,
                                self.oip.shutter_physical_handles,
                            );
                            if sc {
                                shutters_changed = true;
                            }
                            if scom {
                                shutters_commit = true;
                            }
                            ui.horizontal(|ui| {
                                for (i, lbl) in [(0, "T"), (1, "R"), (2, "B"), (3, "L")] {
                                    ui.selectable_value(&mut self.oip.shutter_blade, i, lbl);
                                }
                            });
                            let bi_raw = self.oip.shutter_blade.min(3);
                            let bi = if self.oip.shutter_physical_handles {
                                (bi_raw + 2) % 4
                            } else {
                                bi_raw
                            };
                            let mut ins_pct = shutters.blades[bi][0] * 100.0;
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("In:"));
                                let r = ui.add(
                                    egui::Slider::new(&mut ins_pct, 0.0..=100.0)
                                        .fixed_decimals(0)
                                        .suffix("%"),
                                );
                                if r.changed() {
                                    shutters.blades[bi][0] = ins_pct / 100.0;
                                    shutters_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    shutters_commit = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Ang:"));
                                let r = ui.add(
                                    egui::Slider::new(&mut shutters.blades[bi][1], -45.0..=45.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r.changed() {
                                    shutters_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    shutters_commit = true;
                                }
                            });
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Gate:"));
                                let r = ui.add(
                                    egui::Slider::new(&mut shutters.rotation, -90.0..=90.0)
                                        .fixed_decimals(0)
                                        .suffix("°"),
                                );
                                if r.changed() {
                                    shutters_changed = true;
                                }
                                if r.drag_stopped() || r.lost_focus() {
                                    shutters_commit = true;
                                }
                            });
                        }

                        ui.add_space(4.0);
                        ui.label(crate::tr("Focus Notes:"));
                        let notes_resp = ui.add(
                            egui::TextEdit::multiline(&mut self.oip.notes_buf)
                                .desired_rows(2)
                                .desired_width(f32::INFINITY)
                                .hint_text(crate::tr("Sharp / soft, shutters, iris...")),
                        );
                        if notes_resp.lost_focus() && self.oip.notes_buf != f.notes {
                            self.send_fixture_notes(&f, self.oip.notes_buf.clone());
                        }

                        if let Some(uid) = f.plot_uid() {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .button("Dup")
                                    .on_hover_text(crate::tr("Duplicate as plot-only fixture (Ctrl+D)"))
                                    .clicked()
                                {
                                    self.duplicate_fixture_as_plot(&f);
                                }
                                if ui
                                    .button("Mirror")
                                    .on_hover_text(crate::tr("Duplicate mirrored across X=0 (plot-only)"))
                                    .clicked()
                                {
                                    self.mirror_fixture_x_as_plot(&f);
                                }
                                if ui
                                    .button("Del")
                                    .on_hover_text(crate::tr("Remove plot-only fixture (Del)"))
                                    .clicked()
                                {
                                    self.source.send_command(VizCommand::PlotDelete {
                                        uid: uid.to_string(),
                                    });
                                    self.selection.fixtures.clear();
                                }
                            });
                            ui.separator();
                            ui.horizontal(|ui| {
                                ui.label(crate::tr("Ch:"));
                                let r = ui.add(
                                    egui::TextEdit::singleline(&mut self.oip.channel_buf)
                                        .hint_text("12")
                                        .desired_width(48.0),
                                );
                                let submit = (r.lost_focus()
                                    && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                                    || ui
                                        .button("→ OLC")
                                        .on_hover_text(
                                            "Assign console channel and add to OLC patch",
                                        )
                                        .clicked();
                                if submit {
                                    if let Ok(ch) = self.oip.channel_buf.trim().parse::<u32>() {
                                        if ch > 0 {
                                            self.source.send_command(
                                                VizCommand::PlotAssignChannel {
                                                    uid: uid.to_string(),
                                                    channel: ch,
                                                },
                                            );
                                            self.oip.channel_buf.clear();
                                        }
                                    }
                                }
                            });
                            if let Some(err) = self.source.last_command_error() {
                                ui.colored_label(egui::Color32::from_rgb(230, 95, 95), err);
                            }
                        } else if let Some(ch) = f.channel {
                            ui.add_space(4.0);
                            ui.horizontal(|ui| {
                                if ui
                                    .button("Dup")
                                    .on_hover_text(crate::tr("Duplicate as plot-only fixture (Ctrl+D)"))
                                    .clicked()
                                {
                                    self.duplicate_fixture_as_plot(&f);
                                }
                                if ui
                                    .button("Mirror")
                                    .on_hover_text(crate::tr("Duplicate mirrored across X=0 (plot-only)"))
                                    .clicked()
                                {
                                    self.mirror_fixture_x_as_plot(&f);
                                }
                                if ui
                                    .button("Del")
                                    .on_hover_text(
                                        "Unpatch and remove fixture from show (Del — Ctrl+Z to undo)",
                                    )
                                    .clicked()
                                {
                                    self.source.send_command(VizCommand::DeviceDelete {
                                        channels: vec![ch],
                                    });
                                    self.selection.fixtures.clear();
                                }
                            });
                        }
                    });

                if pos_changed
                    || (pos_commit && (pos != [f.position.x, f.position.y, f.position.z]))
                {
                    self.send_fixture_transform(
                        &f,
                        Some(pos),
                        None,
                        None,
                        None,
                        None,
                        None,
                        pos_commit,
                    );
                }
                if let Some((fp, commit)) = focus_update {
                    self.send_fixture_transform(
                        &f,
                        None,
                        Some(fp),
                        None,
                        None,
                        None,
                        None,
                        commit,
                    );
                }
                if yaw_changed || (yaw_commit && (yaw - f.orientation.yaw).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        Some([yaw, f.orientation.pitch, f.orientation.roll]),
                        None,
                        None,
                        None,
                        yaw_commit,
                    );
                }
                if beam_changed || (beam_commit && (beam_angle - f.beam_angle).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        None,
                        Some(beam_angle),
                        None,
                        None,
                        beam_commit,
                    );
                }
                if ratio_changed || (ratio_commit && (beam_ratio - f.beam_ratio).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        None,
                        None,
                        Some(beam_ratio),
                        None,
                        ratio_commit,
                    );
                }
                if rot_changed || (rot_commit && (beam_rot - f.beam_rotation).abs() > 1e-3) {
                    self.send_fixture_transform(
                        &f,
                        None,
                        None,
                        None,
                        None,
                        None,
                        Some(beam_rot),
                        rot_commit,
                    );
                }
                if shutters_changed || shutters_commit {
                    self.send_fixture_shutters(&f, shutters, shutters_commit);
                }
                if gel_commit {
                    self.send_fixture_gel(&f, self.oip.gel_buf.clone());
                }
                if let Some(uid) = f.plot_uid() {
                    if label_commit {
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
                            label: Some(self.oip.label_buf.clone()),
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
                        });
                    }
                }
            }
        }
    }
}

/// Return `(min_deg, max_deg, is_fixed)` for a fixture's beam zoom range.
pub(crate) fn beam_angle_bounds(f: &viz_core::Fixture) -> (f32, f32, bool) {
    if let (Some(mn), Some(mx)) = (f.beam_angle_min, f.beam_angle_max) {
        let lo = mn.min(mx).clamp(1.0, 170.0);
        let hi = mn.max(mx).clamp(1.0, 170.0);
        return (lo, hi, (hi - lo) < 0.25);
    }
    match f.shape() {
        FixtureShape::Par64
        | FixtureShape::Pinspot
        | FixtureShape::Cyc
        | FixtureShape::Blinder4
        | FixtureShape::Fogger
        | FixtureShape::Hazer => (f.beam_angle, f.beam_angle, true),
        FixtureShape::Pc => (10.0, 55.0, false),
        FixtureShape::Beamlight => (6.0, 26.0, false),
        FixtureShape::Fresnel => (12.0, 60.0, false),
        FixtureShape::Profile => (16.0, 35.0, false),
        _ => (5.0, 90.0, false),
    }
}

/// Interactive circular dial for rotating a PAR 64 elliptical lamp beam.
/// Returns `(changed, commit)`.
pub(crate) fn show_par_rotation_dial(
    ui: &mut egui::Ui,
    rot_deg: &mut f32,
    beam_ratio: f32,
) -> (bool, bool) {
    let size = 62.0f32;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let center = rect.center();
    let r = size * 0.46;

    let mut changed = false;
    let mut commit = false;
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let p = resp.interact_pointer_pos().unwrap();
        let d = p - center;
        if d.length_sq() > 9.0 {
            // Top (-Y screen) = 0°, rotating clockwise = +deg
            let deg = d.x.atan2(-d.y).to_degrees();
            *rot_deg = deg.round().clamp(-180.0, 180.0);
            changed = true;
            if resp.clicked() {
                commit = true;
            }
        }
    }
    if resp.drag_stopped() {
        commit = true;
    }

    let painter = ui.painter_at(rect);
    painter.circle_filled(center, r, egui::Color32::from_rgb(24, 26, 32));
    painter.circle_stroke(center, r, egui::Stroke::new(1.0, egui::Color32::from_gray(90)));

    // Draw rotated beam ellipse inside the dial
    let ratio = beam_ratio.clamp(1.15, 3.0);
    let ry = r * 0.78;
    let rx = (ry / ratio).max(r * 0.22);
    let (s, c) = rot_deg.to_radians().sin_cos();
    let steps = 24usize;
    let mut pts = Vec::with_capacity(steps);
    for i in 0..steps {
        let a = i as f32 * std::f32::consts::TAU / steps as f32;
        let lx = a.cos() * rx;
        let ly = a.sin() * ry;
        let px = center.x + lx * c + ly * s;
        let py = center.y + lx * s - ly * c;
        pts.push(egui::pos2(px, py));
    }
    painter.add(egui::Shape::convex_polygon(
        pts,
        egui::Color32::from_rgba_unmultiplied(255, 220, 130, 110),
        egui::Stroke::new(1.2, egui::Color32::from_rgb(255, 210, 95)),
    ));
    // Major-axis handle dot
    let handle = egui::pos2(center.x + ry * s, center.y - ry * c);
    painter.line_segment(
        [
            egui::pos2(center.x - ry * s, center.y + ry * c),
            handle,
        ],
        egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 225, 135)),
    );
    painter.circle_filled(handle, 3.2, egui::Color32::from_rgb(255, 195, 60));
    (changed, commit)
}

/// Interactive 4-blade framing shutter gate visualizer for Profile / Découpe fixtures.
/// Dragging inside the gate adjusts insertion of `active_blade` in real time.
pub(crate) fn show_shutter_pad(
    ui: &mut egui::Ui,
    shutters: &mut Shutters,
    active_blade: usize,
    physical_handles: bool,
) -> (bool, bool) {
    let size = 128.0f32;
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(size, size), egui::Sense::click_and_drag());
    let center = rect.center();
    let r = size * 0.44;
    let bi_raw = active_blade.min(3);
    let bi = if physical_handles {
        (bi_raw + 2) % 4
    } else {
        bi_raw
    };

    let sign = if physical_handles { -1.0_f32 } else { 1.0_f32 };

    let mut changed = false;
    let mut commit = false;
    if (resp.dragged() || resp.clicked()) && resp.interact_pointer_pos().is_some() {
        let p = resp.interact_pointer_pos().unwrap();
        let u = sign * (p.x - center.x) / r;
        let v = -sign * (p.y - center.y) / r; // +v = up (flipped 180° in Handles mode)
        let plane = shutters.half_planes()[bi];
        let proj = u * plane[0] + v * plane[1];
        // d = 1 - 2 * ins => ins = (1 - proj) / 2
        let new_ins = ((1.0 - proj) * 0.5).clamp(0.0, 1.0);
        if (new_ins - shutters.blades[bi][0]).abs() > 1e-3 {
            shutters.blades[bi][0] = new_ins;
            changed = true;
        }
        if resp.clicked() {
            commit = true;
        }
    }
    if resp.drag_stopped() {
        commit = true;
    }

    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 4.0, egui::Color32::from_rgb(20, 22, 28));
    painter.rect_stroke(
        rect,
        4.0,
        egui::Stroke::new(1.0, egui::Color32::from_gray(70)),
        egui::StrokeKind::Middle,
    );
    // Dark unlit beam disk outline
    painter.circle_filled(center, r, egui::Color32::from_rgb(36, 38, 46));
    painter.circle_stroke(center, r, egui::Stroke::new(1.0, egui::Color32::from_gray(100)));

    // Clip unit disk by all 4 shutter half-planes to draw the lit aperture
    let steps = 28usize;
    let mut poly: Vec<[f32; 2]> = (0..steps)
        .map(|i| {
            let a = i as f32 * std::f32::consts::TAU / steps as f32;
            [a.cos(), a.sin()]
        })
        .collect();
    let planes = shutters.half_planes();
    for pl in planes {
        poly = clip_polygon_half_plane(&poly, pl);
        if poly.len() < 3 {
            break;
        }
    }
    if poly.len() >= 3 {
        let screen_pts: Vec<egui::Pos2> = poly
            .iter()
            .map(|&[u, v]| egui::pos2(center.x + sign * u * r, center.y - sign * v * r))
            .collect();
        painter.add(egui::Shape::convex_polygon(
            screen_pts,
            egui::Color32::from_rgba_unmultiplied(255, 230, 150, 195),
            egui::Stroke::new(1.0, egui::Color32::from_rgb(255, 225, 130)),
        ));
    }

    // Highlight the active blade's cut line across the gate
    let [nx, ny, d, _] = planes[bi];
    let tx = -ny;
    let ty = nx;
    let a = egui::pos2(
        center.x + sign * (nx * d - tx * 1.05) * r,
        center.y - sign * (ny * d - ty * 1.05) * r,
    );
    let b = egui::pos2(
        center.x + sign * (nx * d + tx * 1.05) * r,
        center.y - sign * (ny * d + ty * 1.05) * r,
    );
    painter.line_segment([a, b], egui::Stroke::new(1.8, egui::Color32::from_rgb(90, 185, 255)));

    (changed, commit)
}

/// Format a concise optical summary (transmission Y% and diffusion spread) for a gel stack.
pub(crate) fn format_gel_optical_summary(gel_expr: &str) -> String {
    let stack = viz_core::gels::resolve_gel_stack(gel_expr);
    let mut parts: Vec<String> = Vec::new();
    if let Some(t) = stack.combined_transmission_y() {
        parts.push(format!("T={t:.0}%"));
    }
    if let Some(d) = stack.diffusion {
        let kind = if d.anisotropic >= 1.5 { "Silk" } else { "Frost" };
        parts.push(format!("+{:.0}° {kind}", d.spread_deg));
    }
    parts.join(" · ")
}

/// Draw removable chips for every filter in `gel_expr`; returns the removed chip index if clicked.
pub(crate) fn draw_gel_stack_chips(ui: &mut egui::Ui, gel_expr: &str) -> Option<usize> {
    let entries = viz_core::gels::parse_gel_stack_entries(gel_expr);
    if entries.is_empty() {
        return None;
    }
    let mut remove_idx: Option<usize> = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = egui::vec2(4.0, 3.0);
        for (idx, (code, entry_opt)) in entries.iter().enumerate() {
            let is_diff = entry_opt.and_then(|e| e.diffusion).is_some();
            let chip_label = if is_diff {
                format!("░ {code} ×")
            } else {
                format!("{code} ×")
            };
            let btn = if let Some(entry) = entry_opt {
                let rgb = entry.rgb;
                let fill = egui::Color32::from_rgba_unmultiplied(rgb[0], rgb[1], rgb[2], 46);
                let stroke = egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]);
                egui::Button::new(egui::RichText::new(chip_label).small())
                    .fill(fill)
                    .stroke(egui::Stroke::new(0.8, stroke))
            } else {
                egui::Button::new(egui::RichText::new(chip_label).small())
            };
            let tip = match entry_opt {
                Some(e) => format!(
                    "{} — {} ({:.0}%)\nClick to remove from holder",
                    e.code, e.name, e.transmission_y
                ),
                None => "Click to remove from holder".to_string(),
            };
            if ui.add(btn).on_hover_text(tip).clicked() {
                remove_idx = Some(idx);
            }
        }
    });
    remove_idx
}
