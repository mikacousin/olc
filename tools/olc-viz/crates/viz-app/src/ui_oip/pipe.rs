//! Lighting Pipe / Truss inspector for the Object Info Palette.

use crate::*;

impl VizApp {
    pub(super) fn oip_pipe(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        if let Some(sel_uid) = self.selection.pipe_uid.clone() {
            if let Some(pipe) = patch.pipes.iter().find(|p| p.uid == sel_uid).cloned() {
                if self.oip.pipe_synced_uid.as_deref() != Some(pipe.uid.as_str()) {
                    self.oip.pipe_name_buf.clone_from(&pipe.name);
                    self.oip.pipe_synced_uid = Some(pipe.uid.clone());
                }
                ui_widgets::oip_header_card(ui, &pipe.name, Some(pipe.kind.label()), None);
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
                                    for (lbl, preset) in
                                        [("0°", 0.0_f32), ("90°", 90.0), ("45°", 45.0)]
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
                                    .map_or(cur_pipe_layer, |l| l.name.as_str());
                                ui.label(crate::tr("Layer:"));
                                let mut new_pipe_layer: Option<String> = None;
                                egui::ComboBox::from_id_salt("pipe_oip_layer")
                                    .selected_text(cur_layer_name)
                                    .width(120.0)
                                    .show_ui(ui, |ui| {
                                        for l in &eff_layers {
                                            if (l.id == viz_core::LAYER_RIGGING || !l.builtin)
                                                && ui
                                                    .selectable_label(
                                                        l.id == cur_pipe_layer,
                                                        &l.name,
                                                    )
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
                                            if ui
                                                .selectable_label(pipe.kind == k, k.label())
                                                .clicked()
                                            {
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
                                        for (lbl, w) in
                                            [("290", 0.29f32), ("300", 0.30), ("400", 0.40)]
                                        {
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
                                        if r0.drag_stopped()
                                            || r0.lost_focus()
                                            || r1.drag_stopped()
                                            || r1.lost_focus()
                                        {
                                            arc_cm = true;
                                        }
                                    });
                                    if rr.changed()
                                        || arc_ch
                                        || rr.drag_stopped()
                                        || rr.lost_focus()
                                        || arc_cm
                                    {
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
                                        if r_h.changed()
                                            || r_n.changed()
                                            || r_h.drag_stopped()
                                            || r_n.drag_stopped()
                                        {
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
                                    if ui.selectable_label(!is_blk, crate::tr("Alu")).clicked()
                                        && is_blk
                                    {
                                        set_col = Some("");
                                    }
                                    if ui.selectable_label(is_blk, crate::tr("Black")).clicked()
                                        && !is_blk
                                    {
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
                ui.checkbox(
                    &mut self.oip.pipe_move_fixtures,
                    crate::tr("Move rigged fixtures"),
                );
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
                        self.source.send_command(VizCommand::PipeDelete {
                            uid: pipe.uid.clone(),
                        });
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
}
