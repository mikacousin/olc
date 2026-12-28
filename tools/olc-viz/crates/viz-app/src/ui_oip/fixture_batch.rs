//! Multi-fixture batch inspector for the Object Info Palette.

use super::optical_widgets::*;
use crate::*;

impl VizApp {
    pub(super) fn oip_fixture_batch(
        &mut self,
        ui: &mut egui::Ui,
        patch: &viz_core::Patch,
        selected_list: &[viz_core::Fixture],
    ) {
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
            for f in selected_list {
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
            for f in selected_list {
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
            for f in selected_list {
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
            for f in selected_list {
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
                        for f in selected_list {
                            self.mirror_fixture_x_as_plot(f);
                        }
                    }
                });
                ui.horizontal(|ui| {
                    if ui.button(crate::tr("Dup all")).clicked() {
                        for f in selected_list {
                            self.duplicate_fixture_as_plot(f);
                        }
                    }
                    let mut patched_channels: Vec<u32> = Vec::new();
                    for f in selected_list {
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
                            self.send_z_batch(selected_list, self.oip.batch_z, false);
                        }
                        if z_resp.drag_stopped()
                            || z_resp.lost_focus()
                            || ui.button(crate::tr("Set")).clicked()
                        {
                            self.send_z_batch(selected_list, self.oip.batch_z, true);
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
                for f in selected_list {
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
                        for f in selected_list {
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
                        for f in selected_list {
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
                        for f in selected_list {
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
                        for f in selected_list {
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
                            for f in selected_list {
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
                            for f in selected_list {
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
                        for f in selected_list {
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
    }
}
