//! Single-fixture inspector for the Object Info Palette.

use super::optical_widgets::*;
use crate::*;

impl VizApp {
    pub(super) fn oip_fixture_single(
        &mut self,
        ui: &mut egui::Ui,
        patch: &viz_core::Patch,
        f: viz_core::Fixture,
    ) {
        if self.oip.synced_id.as_deref() != Some(f.id.as_str()) {
            self.oip.synced_id = Some(f.id.clone());
            self.oip.label_buf.clone_from(&f.name);
            self.oip.gel_buf.clone_from(&f.gel);
            self.oip.notes_buf.clone_from(&f.notes);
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
        let subtitle = if f.model.is_empty() {
            format!("{:?}", f.fixture_type)
        } else {
            f.model.clone()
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
                    ui.colored_label(egui::Color32::from_rgb(245, 190, 80), "Not placed in 3D");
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
                                        .map_or(cur_id, |l| l.name.as_str());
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
                                    let fill =
                                        swatch_col.unwrap_or(egui::Color32::from_rgb(40, 42, 48));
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
                                        .on_hover_text(crate::tr(
                                            "Open Gel Swatchbook (1,301 filters)",
                                        ))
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
                        if ui.selectable_label(is_floor, crate::tr("Floor")).clicked() && !is_floor
                        {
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
                        ui.strong(crate::tr("Aim / Rigging"));
                        egui::ComboBox::from_id_salt("oip_tilt_conv")
                            .selected_text(crate::tr(match conv {
                                TiltConvention::FromHorizontal => "Horizontal",
                                TiltConvention::FromVertical => "Vertical",
                            }))
                            .width(78.0)
                            .show_ui(ui, |ui| {
                                for c in
                                    [TiltConvention::FromHorizontal, TiltConvention::FromVertical]
                                {
                                    ui.selectable_value(
                                        &mut self.plan_settings.tilt_convention,
                                        c,
                                        crate::tr(c.short_label()),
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
                            .map_or("None (Free)", |fp| fp.name.as_str());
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
                                        self.send_fixture_focus_link(&f, String::new(), None);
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
                    let eff_beam = gel_stack.diffusion.map_or(beam_angle, |d| {
                        (beam_angle + d.spread_deg).clamp(2.0, 120.0)
                    });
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
                                    if let Some(entry) =
                                        patch.catalog.iter().find(|c| c.model.contains(code))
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
                        let (dc, dcom) = show_par_rotation_dial(ui, &mut beam_rot, beam_ratio);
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
                            let mut has = acc_list.iter().any(|a| a.eq_ignore_ascii_case(key));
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
                        let has_iris = acc_list.iter().any(|a| a.eq_ignore_ascii_case("iris"));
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
                        let reset_grot = if !has_gh && f.static_gobo_rotation.abs() > 1e-3 {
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
                            .map_or_else(
                                || {
                                    if f.static_gobo.is_empty() {
                                        "Open"
                                    } else {
                                        f.static_gobo.as_str()
                                    }
                                },
                                |(_, l)| *l,
                            );
                        let mut next_gobo: Option<String> = None;
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Gobo:"));
                            egui::ComboBox::from_id_salt("oip_static_gobo_combo")
                                .selected_text(cur_lbl)
                                .width(110.0)
                                .show_ui(ui, |ui| {
                                    for &(gid, glbl) in &GOBOS {
                                        if ui.selectable_label(f.static_gobo == gid, glbl).clicked()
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
                        ui.selectable_value(&mut self.oip.shutter_physical_handles, false, "Beam")
                            .on_hover_text(crate::tr(
                                "Edit projected beam edges directly (WYSIWYG)",
                            ));
                        ui.selectable_value(
                            &mut self.oip.shutter_physical_handles,
                            true,
                            "Handles",
                        )
                        .on_hover_text("Edit physical shutter handles (inverted 180° by lens)");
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
                                .on_hover_text("Assign console channel and add to OLC patch")
                                .clicked();
                        if submit {
                            if let Ok(ch) = self.oip.channel_buf.trim().parse::<u32>() {
                                if ch > 0 {
                                    self.source.send_command(VizCommand::PlotAssignChannel {
                                        uid: uid.to_string(),
                                        channel: ch,
                                    });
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
                            self.source
                                .send_command(VizCommand::DeviceDelete { channels: vec![ch] });
                            self.selection.fixtures.clear();
                        }
                    });
                }
            });

        if pos_changed || (pos_commit && (pos != [f.position.x, f.position.y, f.position.z])) {
            self.send_fixture_transform(&f, Some(pos), None, None, None, None, None, pos_commit);
        }
        if let Some((fp, commit)) = focus_update {
            self.send_fixture_transform(&f, None, Some(fp), None, None, None, None, commit);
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
