//! Navigation sidebar tab: layers.

use crate::*;

impl VizApp {
    pub(super) fn nav_layers(
        &mut self,
        ui: &mut egui::Ui,
        patch: &viz_core::Patch,
        layers: &[viz_core::PlanLayer],
    ) {
        ui.horizontal(|ui| {
            ui.label(crate::tr("Options:"));
            egui::ComboBox::from_id_salt("nav_layer_options")
                .selected_text(crate::tr(self.plan_settings.layer_options.label()))
                .width(128.0)
                .show_ui(ui, |ui| {
                    for opt in [
                        viz_core::LayerOptions::ActiveOnly,
                        viz_core::LayerOptions::GraySnapOthers,
                        viz_core::LayerOptions::ShowSnapOthers,
                        viz_core::LayerOptions::ShowSnapModifyOthers,
                    ] {
                        ui.selectable_value(
                            &mut self.plan_settings.layer_options,
                            opt,
                            crate::tr(opt.label()),
                        );
                    }
                });
        });
        ui.add_space(3.0);

        // Display layers top-to-bottom (highest stacking order first)
        let mut rev_layers = layers.to_vec();
        rev_layers.reverse();
        let mut layer_to_upsert: Option<viz_core::PlanLayer> = None;
        let mut swap_orders: Option<(viz_core::PlanLayer, viz_core::PlanLayer)> = None;

        egui::ScrollArea::vertical()
            .id_salt("nav_layers_scroll")
            .max_height((ui.available_height() - 155.0).max(110.0))
            .show(ui, |ui| {
                for l in rev_layers {
                    let is_active = self.plan_settings.active_layer == l.id;
                    let is_selected = self.nav.selected_layer_id == l.id;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 3.0;
                        // Active layer indicator
                        let act_lbl = if is_active { "✓" } else { "·" };
                        if ui
                            .selectable_label(is_active, act_lbl)
                            .on_hover_text(crate::tr("Set as Active Layer"))
                            .clicked()
                        {
                            self.plan_settings.active_layer.clone_from(&l.id);
                            if let Some(dz) = l.default_z {
                                self.plan_state.insert_height_z = dz;
                            }
                        }
                        // 3-state visibility cycle: V / G / H
                        let vis_col = match l.visibility {
                            viz_core::LayerVisibility::Visible => {
                                egui::Color32::from_rgb(100, 210, 130)
                            }
                            viz_core::LayerVisibility::Gray => {
                                egui::Color32::from_rgb(235, 185, 80)
                            }
                            viz_core::LayerVisibility::Hidden => {
                                egui::Color32::from_rgb(150, 85, 85)
                            }
                        };
                        if ui
                            .small_button(
                                egui::RichText::new(l.visibility.short_label())
                                    .monospace()
                                    .color(vis_col),
                            )
                            .on_hover_text("Cycle visibility: Visible (V) → Gray (G) → Hidden (H)")
                            .clicked()
                        {
                            let mut updated = l.clone();
                            updated.visibility = updated.visibility.cycle();
                            layer_to_upsert = Some(updated);
                        }
                        // Lock toggle
                        let lock_col = if l.locked {
                            egui::Color32::from_rgb(235, 130, 80)
                        } else {
                            egui::Color32::from_gray(115)
                        };
                        if ui
                            .small_button(egui::RichText::new("L").monospace().color(lock_col))
                            .on_hover_text(crate::tr("Lock / Unlock layer"))
                            .clicked()
                        {
                            let mut updated = l.clone();
                            updated.locked = !updated.locked;
                            layer_to_upsert = Some(updated);
                        }
                        // Print toggle
                        let print_col = if l.printable {
                            egui::Color32::from_rgb(120, 185, 235)
                        } else {
                            egui::Color32::from_gray(100)
                        };
                        if ui
                            .small_button(egui::RichText::new("P").monospace().color(print_col))
                            .on_hover_text(crate::tr("Include / Exclude in PDF/SVG Export"))
                            .clicked()
                        {
                            let mut updated = l.clone();
                            updated.printable = !updated.printable;
                            layer_to_upsert = Some(updated);
                        }
                        if ui.selectable_label(is_selected, &l.name).clicked() {
                            self.nav.selected_layer_id.clone_from(&l.id);
                            self.nav.layer_synced_id = None;
                        }
                    });
                }
            });

        // Selected layer properties editor
        if let Some(sel_idx) = layers
            .iter()
            .position(|l| l.id == self.nav.selected_layer_id)
        {
            let sel = layers[sel_idx].clone();
            if self.nav.layer_synced_id.as_deref() != Some(sel.id.as_str()) {
                self.nav.layer_synced_id = Some(sel.id.clone());
                self.nav.layer_name_buf.clone_from(&sel.name);
            }
            ui.separator();
            ui.horizontal(|ui| {
                ui.strong(&sel.name);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if !sel.builtin
                        && ui
                            .small_button("Del")
                            .on_hover_text(crate::tr("Delete user layer (reassigns objects)"))
                            .clicked()
                    {
                        self.delete_layer(&sel.id);
                    }
                    if sel_idx > 0
                        && ui
                            .small_button("↓")
                            .on_hover_text(crate::tr("Send layer lower in stacking order"))
                            .clicked()
                    {
                        let mut a = sel.clone();
                        let mut b = layers[sel_idx - 1].clone();
                        if a.order == b.order {
                            a.order -= 1;
                        } else {
                            std::mem::swap(&mut a.order, &mut b.order);
                        }
                        swap_orders = Some((a, b));
                    }
                    if sel_idx + 1 < layers.len()
                        && ui
                            .small_button("↑")
                            .on_hover_text(crate::tr("Bring layer higher in stacking order"))
                            .clicked()
                    {
                        let mut a = sel.clone();
                        let mut b = layers[sel_idx + 1].clone();
                        if a.order == b.order {
                            a.order += 1;
                        } else {
                            std::mem::swap(&mut a.order, &mut b.order);
                        }
                        swap_orders = Some((a, b));
                    }
                });
            });
            if !sel.builtin {
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Name:"));
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut self.nav.layer_name_buf)
                            .desired_width(120.0),
                    );
                    if (r.lost_focus()
                        || (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter))))
                        && !self.nav.layer_name_buf.trim().is_empty()
                        && self.nav.layer_name_buf.trim() != sel.name
                    {
                        let mut updated = sel.clone();
                        updated.name = self.nav.layer_name_buf.trim().to_string();
                        layer_to_upsert = Some(updated);
                    }
                });
            }
            let mut op_pct = (sel.opacity * 100.0).round();
            ui.horizontal(|ui| {
                ui.label(crate::tr("Opacity:"));
                let r = ui.add(
                    egui::Slider::new(&mut op_pct, 10.0..=100.0)
                        .fixed_decimals(0)
                        .suffix("%"),
                );
                if r.changed() {
                    let mut updated = sel.clone();
                    updated.opacity = (op_pct / 100.0).clamp(0.1, 1.0);
                    layer_to_upsert = Some(updated);
                }
            });
            let mut has_z = sel.default_z.is_some();
            let mut dz = sel.default_z.unwrap_or(self.plan_state.insert_height_z);
            ui.horizontal(|ui| {
                if ui.checkbox(&mut has_z, crate::tr("Default Z:")).changed() {
                    let mut updated = sel.clone();
                    updated.default_z = has_z.then_some(dz);
                    layer_to_upsert = Some(updated);
                }
                if has_z {
                    let r = ui.add(
                        egui::DragValue::new(&mut dz)
                            .speed(0.1)
                            .range(0.0..=15.0)
                            .fixed_decimals(2)
                            .suffix(" m"),
                    );
                    if r.changed() {
                        let mut updated = sel.clone();
                        updated.default_z = Some(dz);
                        if self.plan_settings.active_layer == sel.id {
                            self.plan_state.insert_height_z = dz;
                        }
                        layer_to_upsert = Some(updated);
                    }
                }
            });

            // Dedicated Underlay controls when the Underlay layer is selected
            if sel.id == viz_core::LAYER_UNDERLAY {
                ui.separator();
                ui.strong(crate::tr("Floorplans & Sections"));
                ui.horizontal(|ui| {
                    if ui
                        .button("+ Import Plan…")
                        .on_hover_text(crate::tr("Load a theatre floorplan (PDF, DXF, DWG, PNG or JPEG)"))
                        .clicked()
                    {
                        self.open_underlay_file_picker();
                    }
                    if ui
                        .button("DWG Import Wizard…")
                        .on_hover_text(crate::tr("Step-by-step guided DWG import (scale, origin, optional section, fixtures & patch)"))
                        .clicked()
                    {
                        self.view_mode = ViewMode::Plan2D;
                        self.plan_settings.projection = PlanProjection::Top;
                        self.plan_state.underlay_calib = None;
                        let has_section = patch.underlays.iter().any(|u| {
                            matches!(
                                u.plane,
                                viz_core::UnderlayPlane::Side
                                    | viz_core::UnderlayPlane::Front
                            ) && crate::underlay::is_cad_vector_path(&u.path)
                        });
                        self.underlay.dwg_discovery_dialog =
                            Some(crate::dwg_detect::DwgDiscoveryState {
                                step: crate::dwg_detect::DwgWizardStep::SetupTop,
                                show_advanced: false,
                                use_section_view: has_section,
                                scanned: false,
                                views_summary: String::new(),
                                tol_m: 0.40,
                                default_z: 6.5,
                                include_all_layers: false,
                                import_gel: true,
                                import_circuit: true,
                                create_pipes: true,
                                create_draperies: true,
                                patch_from_circuit: true,
                                remember_mappings: true,
                                target_layer: viz_core::LAYER_LIGHTING.to_string(),
                                groups: Vec::new(),
                                pipes: Vec::new(),
                                draperies: Vec::new(),
                                status_msg: String::new(),
                                inspected_group_idx: None,
                                inspector_zoom: 1.0,
                                inspector_pan: [0.0, 0.0],
                                section_alignment: None,
                                section_alignment_key: None,
                            });
                    }
                });
                if self.underlay.rt.is_loading() {
                    ui.label(
                        egui::RichText::new(crate::tr("Loading floorplan…"))
                            .small()
                            .weak(),
                    );
                }
                if !patch.underlays.is_empty() {
                    let active_uid = self
                        .underlay
                        .selected_uid
                        .clone()
                        .filter(|id| patch.underlays.iter().any(|u| u.uid == *id))
                        .unwrap_or_else(|| patch.underlays[0].uid.clone());
                    if self.underlay.selected_uid.as_deref() != Some(active_uid.as_str()) {
                        self.underlay.selected_uid = Some(active_uid.clone());
                    }
                    let mut to_upsert: Option<viz_core::PlanUnderlay> = None;
                    let mut to_delete: Option<String> = None;
                    for item in &patch.underlays {
                        let is_sel = item.uid == active_uid;
                        let display_name = if item.name.trim().is_empty() {
                            std::path::Path::new(&item.path)
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or(&item.path)
                                .to_string()
                        } else {
                            item.name.clone()
                        };
                        ui.horizontal(|ui| {
                            let ptag = match item.plane {
                                viz_core::UnderlayPlane::Top => "Top",
                                viz_core::UnderlayPlane::Front => "Front",
                                viz_core::UnderlayPlane::Side => "Side",
                            };
                            if ui
                                .selectable_label(is_sel, format!("[{ptag}] {display_name}"))
                                .clicked()
                            {
                                self.underlay.selected_uid = Some(item.uid.clone());
                                self.plan_settings.projection = match item.plane {
                                    viz_core::UnderlayPlane::Top => PlanProjection::Top,
                                    viz_core::UnderlayPlane::Front => PlanProjection::Front,
                                    viz_core::UnderlayPlane::Side => PlanProjection::Side,
                                };
                            }
                            let mut v2d = item.visible;
                            if ui
                                .selectable_label(v2d, "2D")
                                .on_hover_text(crate::tr("Toggle visibility in 2D plan"))
                                .clicked()
                            {
                                v2d = !v2d;
                                let mut u = item.clone();
                                u.visible = v2d;
                                to_upsert = Some(u);
                            }
                            let mut v3d = item.visible_in_3d;
                            if ui
                                .selectable_label(v3d, "3D")
                                .on_hover_text(crate::tr("Toggle visibility in 3D view"))
                                .clicked()
                            {
                                v3d = !v3d;
                                let mut u = item.clone();
                                u.visible_in_3d = v3d;
                                to_upsert = Some(u);
                            }
                            if ui
                                .small_button("×")
                                .on_hover_text(crate::tr("Remove underlay"))
                                .clicked()
                            {
                                to_delete = Some(item.uid.clone());
                            }
                        });
                    }
                    if let Some(u) = to_upsert {
                        self.upsert_underlay(u);
                    }
                    if let Some(del_uid) = to_delete {
                        if self.underlay.selected_uid.as_deref() == Some(del_uid.as_str()) {
                            self.underlay.selected_uid = None;
                        }
                        self.plan_state.underlay_calib = None;
                        self.underlay.calib_dialog = None;
                        self.delete_underlay(&del_uid);
                    }
                }

                if let Some(mut ul) = self
                    .underlay
                    .selected_uid
                    .as_deref()
                    .and_then(|id| patch.underlays.iter().find(|u| u.uid == id))
                    .or_else(|| patch.underlays.first())
                    .cloned()
                {
                    ui.separator();
                    let plane_tag = match ul.plane {
                        viz_core::UnderlayPlane::Top => "Top",
                        viz_core::UnderlayPlane::Front => "Front",
                        viz_core::UnderlayPlane::Side => "Side",
                    };
                    ui.label(
                        egui::RichText::new(format!("Selected: {} [{plane_tag}]", ul.name))
                            .small()
                            .strong(),
                    );
                    if let Some(err) = self.underlay.rt.error_for(&ul.path) {
                        ui.colored_label(egui::Color32::from_rgb(230, 95, 95), err);
                    }
                    let mut ul_changed = false;
                    let switch_proj = |app: &mut VizApp, plane: viz_core::UnderlayPlane| {
                        app.plan_settings.projection = match plane {
                            viz_core::UnderlayPlane::Top => PlanProjection::Top,
                            viz_core::UnderlayPlane::Front => PlanProjection::Front,
                            viz_core::UnderlayPlane::Side => PlanProjection::Side,
                        };
                    };

                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Name:"));
                        if ui.text_edit_singleline(&mut ul.name).changed() {
                            ul_changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Plane:"));
                        for p in viz_core::UnderlayPlane::ALL {
                            let lbl = match p {
                                viz_core::UnderlayPlane::Top => "Top",
                                viz_core::UnderlayPlane::Front => "Front",
                                viz_core::UnderlayPlane::Side => "Side",
                            };
                            if ui.selectable_value(&mut ul.plane, p, lbl).changed() {
                                ul_changed = true;
                                switch_proj(self, p);
                            }
                        }
                    });
                    ui.horizontal(|ui| {
                        let elev_lbl = match ul.plane {
                            viz_core::UnderlayPlane::Top => "Z Elev:",
                            viz_core::UnderlayPlane::Front => "Y Pos:",
                            viz_core::UnderlayPlane::Side => "X Pos:",
                        };
                        ui.label(elev_lbl);
                        if ui
                            .add(
                                egui::DragValue::new(&mut ul.elevation)
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix("m"),
                            )
                            .changed()
                        {
                            ul_changed = true;
                        }
                        ui.label("3D α:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut ul.opacity_3d)
                                    .speed(0.02)
                                    .range(0.05..=1.0)
                                    .fixed_decimals(2),
                            )
                            .changed()
                        {
                            ul_changed = true;
                        }
                    });

                    // PDF page & DPI selectors
                    if ul.path.to_ascii_lowercase().ends_with(".pdf") {
                        ui.horizontal(|ui| {
                            let max_p = self.underlay.rt.page_count_for(&ul.path).max(1);
                            if max_p > 1 {
                                ui.label(crate::tr("Page:"));
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut ul.page)
                                            .speed(0.1)
                                            .range(1..=max_p),
                                    )
                                    .changed()
                                {
                                    ul_changed = true;
                                }
                                ui.weak(format!("/ {max_p}"));
                            }
                            ui.label(crate::tr("DPI:"));
                            for d in [150u32, 200, 300] {
                                if ui.selectable_label(ul.dpi == d, format!("{d}")).clicked()
                                    && ul.dpi != d
                                {
                                    ul.dpi = d;
                                    ul_changed = true;
                                }
                            }
                        });
                    }

                    // Interactive calibration buttons (operate in underlay's own plane)
                    ui.horizontal(|ui| {
                        let cal_active = matches!(
                            self.plan_state.underlay_calib,
                            Some(UnderlayCalibMode::CalibrateScale { .. })
                        );
                        if ui
                            .selectable_label(cal_active, "Calibrate 2 pts")
                            .on_hover_text("Click 2 points of a known dimension to set exact scale")
                            .clicked()
                        {
                            switch_proj(self, ul.plane);
                            self.plan_state.underlay_calib = (!cal_active)
                                .then_some(UnderlayCalibMode::CalibrateScale { p1: None });
                        }
                        let ah_active = matches!(
                            self.plan_state.underlay_calib,
                            Some(UnderlayCalibMode::AlignHorizontal { .. })
                        );
                        if ui
                            .selectable_label(ah_active, "Align Horiz")
                            .on_hover_text(
                                "Click 2 points along stage edge/pipe to level a skewed scan",
                            )
                            .clicked()
                        {
                            switch_proj(self, ul.plane);
                            self.plan_state.underlay_calib = (!ah_active)
                                .then_some(UnderlayCalibMode::AlignHorizontal { p1: None });
                        }
                    });
                    ui.horizontal(|ui| {
                        let orig_active = matches!(
                            self.plan_state.underlay_calib,
                            Some(UnderlayCalibMode::SetOrigin)
                        );
                        if ui
                            .selectable_label(orig_active, "Origin (0,0)")
                            .on_hover_text(crate::tr("Click stage center / floor Z=0 to align with (0, 0)"))
                            .clicked()
                        {
                            switch_proj(self, ul.plane);
                            self.plan_state.underlay_calib =
                                (!orig_active).then_some(UnderlayCalibMode::SetOrigin);
                        }
                        let move_active = matches!(
                            self.plan_state.underlay_calib,
                            Some(UnderlayCalibMode::Move { .. })
                        );
                        if ui
                            .selectable_label(move_active, "Move")
                            .on_hover_text(
                                "Drag underlay with mouse · OSnap grab · snaps to axes & stage edges",
                            )
                            .clicked()
                        {
                            switch_proj(self, ul.plane);
                            self.plan_state.underlay_calib = (!move_active).then_some(
                                UnderlayCalibMode::Move {
                                    grab_world: None,
                                    start_origin: [0.0, 0.0],
                                    snap_x: None,
                                    snap_y: None,
                                },
                            );
                        }
                        if ui.small_button("-90°").clicked() {
                            ul.rotation_deg = wrap_deg_180(ul.rotation_deg - 90.0);
                            ul_changed = true;
                        }
                        if ui.small_button("+90°").clicked() {
                            ul.rotation_deg = wrap_deg_180(ul.rotation_deg + 90.0);
                            ul_changed = true;
                        }
                    });

                    ui.horizontal(|ui| {
                        let ext_active = matches!(
                            self.plan_state.underlay_calib,
                            Some(UnderlayCalibMode::ExtractSectionCrop { .. })
                        );
                        if ui
                            .selectable_label(ext_active, "Extract Section…")
                            .on_hover_text(
                                "Drag a crop rectangle around a section view in this plan to create a vertical Front/Side underlay",
                            )
                            .clicked()
                        {
                            switch_proj(self, ul.plane);
                            self.plan_state.underlay_calib = (!ext_active).then_some(
                                UnderlayCalibMode::ExtractSectionCrop { p1: None },
                            );
                        }
                        let hide_active = matches!(
                            self.plan_state.underlay_calib,
                            Some(UnderlayCalibMode::ExcludeArea { .. })
                        );
                        if ui
                            .selectable_label(hide_active, "Hide Area…")
                            .on_hover_text(
                                "Drag a rectangle to mask a legend, title block, or unwanted area from this plan",
                            )
                            .clicked()
                        {
                            switch_proj(self, ul.plane);
                            self.plan_state.underlay_calib = (!hide_active).then_some(
                                UnderlayCalibMode::ExcludeArea { p1: None },
                            );
                        }
                        if ul.crop.is_some()
                            && ui
                                .small_button("Reset Crop")
                                .on_hover_text(crate::tr("Remove crop rectangle"))
                                .clicked()
                        {
                            ul.crop = None;
                            ul_changed = true;
                        }
                        if !ul.exclude_crops.is_empty()
                            && ui
                                .small_button(format!("Restore ({})", ul.exclude_crops.len()))
                                .on_hover_text(crate::tr("Restore areas hidden by extracted sections"))
                                .clicked()
                        {
                            ul.exclude_crops.clear();
                            ul_changed = true;
                        }
                    });

                    // Fine transform & visual filters
                    ui.horizontal(|ui| {
                        ui.label("U:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut ul.origin[0])
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix("m"),
                            )
                            .changed()
                        {
                            ul_changed = true;
                        }
                        ui.label("V:");
                        if ui
                            .add(
                                egui::DragValue::new(&mut ul.origin[1])
                                    .speed(0.05)
                                    .fixed_decimals(2)
                                    .suffix("m"),
                            )
                            .changed()
                        {
                            ul_changed = true;
                        }
                    });
                    ui.horizontal(|ui| {
                        ui.label(crate::tr("Rot:"));
                        if ui
                            .add(
                                egui::DragValue::new(&mut ul.rotation_deg)
                                    .speed(0.2)
                                    .range(-180.0..=180.0)
                                    .fixed_decimals(1)
                                    .suffix("°"),
                            )
                            .changed()
                        {
                            ul_changed = true;
                        }
                        if ui.checkbox(&mut ul.flip_x, crate::tr("Flip X")).changed() {
                            ul_changed = true;
                        }
                        if ui.checkbox(&mut ul.invert, crate::tr("Invert")).changed() {
                            ul_changed = true;
                        }
                        if ui.checkbox(&mut ul.grayscale, crate::tr("Gray")).changed() {
                            ul_changed = true;
                        }
                    });

                    // Collapsible DXF/DWG sub-layers panel (toggle individual CAD layers)
                    if let Some(dxf) = self.underlay.rt.dxf_plan_for(&ul.path).cloned() {
                        ui.add_space(3.0);
                        ui.horizontal(|ui| {
                            let has_top = patch.underlays.iter().any(|u| {
                                u.visible
                                    && u.plane == viz_core::UnderlayPlane::Top
                                    && crate::underlay::is_cad_vector_path(&u.path)
                                    && self.underlay.rt.dxf_plan_for(&u.path).is_some()
                            });
                            if ui
                                .add_enabled(has_top, egui::Button::new("Detect Fixtures…"))
                                .on_hover_text(
                                    "Discover fixtures from Top DWG plan(s) and reconstruct 3D (X,Y,Z) & pipes from Side/Front sections",
                                )
                                .clicked()
                            {
                                let tol_m = 0.25;
                                let default_z = 6.5;
                                let (groups, pipes, draperies, views_summary) =
                                    crate::dwg_detect::discover_all_top_and_reconstruct(
                                        patch,
                                        &self.underlay.rt,
                                        tol_m,
                                        default_z,
                                        false,
                                    );
                                let count: usize =
                                    groups.iter().map(|g| g.fixtures.len()).sum();
                                let p_count = pipes.len();
                                let d_count = draperies.len();
                                self.underlay.dwg_discovery_dialog =
                                    Some(crate::dwg_detect::DwgDiscoveryState {
                                        step: crate::dwg_detect::DwgWizardStep::ReviewFixtures,
                                        show_advanced: false,
                                        use_section_view: false,
                                        scanned: true,
                                        views_summary,
                                        tol_m,
                                        default_z,
                                        include_all_layers: false,
                                        import_gel: true,
                                        import_circuit: true,
                                        create_pipes: !pipes.is_empty(),
                                        create_draperies: !draperies.is_empty(),
                                        patch_from_circuit: true,
                                        remember_mappings: true,
                                        target_layer: viz_core::LAYER_LIGHTING.to_string(),
                                        groups,
                                        pipes,
                                        draperies,
                                        status_msg: format!(
                                            "Found {count} fixture(s), {p_count} pipe(s), {d_count} drapery item(s)"
                                        ),
                                        inspected_group_idx: None,
                                        inspector_zoom: 1.0,
                                        inspector_pan: [0.0, 0.0],
                                        section_alignment: None,
                                        section_alignment_key: None,
                                    });
                            }
                            let shape_active = matches!(
                                self.plan_state.underlay_calib,
                                Some(UnderlayCalibMode::SelectFixtureExample { .. })
                            );
                            if ui
                                .add_enabled(
                                    ul.plane == viz_core::UnderlayPlane::Top,
                                    egui::Button::selectable(shape_active, "Find Shape…"),
                                )
                                .on_hover_text(
                                    "Box-select 1 exploded fixture symbol on the Top DWG to find all similar shapes",
                                )
                                .clicked()
                            {
                                switch_proj(self, viz_core::UnderlayPlane::Top);
                                self.plan_state.underlay_calib =
                                    (!shape_active).then_some(
                                        UnderlayCalibMode::SelectFixtureExample {
                                            p1: None,
                                        },
                                    );
                            }
                        });
                        ui.add_space(3.0);
                        // 1-click CAD unit presets + live world span readout
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(crate::tr("Units:")).small().weak());
                            for (lbl, factor) in [
                                ("mm", 0.001f32),
                                ("cm", 0.01),
                                ("m", 1.0),
                                ("in", 0.0254),
                                ("ft", 0.3048),
                            ] {
                                let active = (ul.scale_x - factor).abs() / factor < 0.02
                                    && (ul.scale_y - factor).abs() / factor < 0.02;
                                if ui
                                    .selectable_label(active, egui::RichText::new(lbl).small())
                                    .on_hover_text(format!(
                                        "Set underlay scale to 1 CAD unit = 1 {lbl} ({factor} m)"
                                    ))
                                    .clicked()
                                {
                                    ul.scale_x = factor;
                                    ul.scale_y = factor;
                                    ul_changed = true;
                                }
                            }
                        });
                        let span_m_x = dxf.span_native[0] * ul.scale_x;
                        let span_m_y = dxf.span_native[1] * ul.scale_y;
                        ui.label(
                            egui::RichText::new(format!(
                                "Span: {span_m_x:.1} × {span_m_y:.1} m  (file: {})",
                                dxf.units_label
                            ))
                            .monospace()
                            .small()
                            .weak(),
                        );
                        ui.add_space(2.0);
                        let vis_cnt = dxf
                            .layers
                            .iter()
                            .filter(|g| !ul.hidden_dxf_layers.contains(&g.name))
                            .count();
                        egui::CollapsingHeader::new(format!(
                            "DXF Layers ({vis_cnt}/{}) · {} seg · {}",
                            dxf.layers.len(),
                            dxf.total_segments,
                            dxf.units_label
                        ))
                        .id_salt("underlay_dxf_layers_hdr")
                        .default_open(true)
                        .show(ui, |ui| {
                            if !dxf.skipped_entities.is_empty() {
                                let skipped_total: usize =
                                    dxf.skipped_entities.iter().map(|(_, c)| *c).sum();
                                let tip = dxf
                                    .skipped_entities
                                    .iter()
                                    .map(|(k, c)| format!("{k}: {c}"))
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                ui.colored_label(
                                    theme::DARK.warning,
                                    format!("⚠ {skipped_total} skipped entities"),
                                )
                                .on_hover_text(format!("Non-segment CAD entities ignored:\n{tip}"));
                            }
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.underlay.dxf_layer_filter)
                                        .hint_text(crate::tr("Filter…"))
                                        .desired_width(82.0),
                                );
                                if ui.small_button(crate::tr("All")).clicked() {
                                    ul.hidden_dxf_layers.clear();
                                    ul_changed = true;
                                }
                                if ui.small_button(crate::tr("None")).clicked() {
                                    ul.hidden_dxf_layers =
                                        dxf.layers.iter().map(|g| g.name.clone()).collect();
                                    ul_changed = true;
                                }
                                if ui
                                    .small_button("CAD")
                                    .on_hover_text(
                                        "Restore original DWG/DXF layer visibility (off/frozen)",
                                    )
                                    .clicked()
                                {
                                    ul.hidden_dxf_layers = dxf.default_hidden_layers();
                                    ul_changed = true;
                                }
                            });
                            let q = self.underlay.dxf_layer_filter.trim().to_ascii_lowercase();
                            egui::ScrollArea::vertical()
                                .id_salt("underlay_dxf_layers_scroll")
                                .max_height(130.0)
                                .show(ui, |ui| {
                                    for grp in &dxf.layers {
                                        if !q.is_empty()
                                            && !grp.name.to_ascii_lowercase().contains(&q)
                                        {
                                            continue;
                                        }
                                        let mut shown = !ul.hidden_dxf_layers.contains(&grp.name);
                                        let lbl = if grp.locked {
                                            format!("{} ({}) [L]", grp.name, grp.segments.len())
                                        } else {
                                            format!("{} ({})", grp.name, grp.segments.len())
                                        };
                                        let cb = ui.checkbox(&mut shown, lbl);
                                        let cb = if grp.locked {
                                            cb.on_hover_text(crate::tr("Locked in source CAD file"))
                                        } else {
                                            cb
                                        };
                                        if cb.changed() {
                                            if shown {
                                                ul.hidden_dxf_layers.retain(|h| h != &grp.name);
                                            } else if !ul.hidden_dxf_layers.contains(&grp.name) {
                                                ul.hidden_dxf_layers.push(grp.name.clone());
                                            }
                                            ul_changed = true;
                                        }
                                    }
                                });
                        });
                    }

                    if ul_changed {
                        self.upsert_underlay(ul);
                    }
                }
            }
        }

        if let Some(updated) = layer_to_upsert {
            self.upsert_layer(updated);
        }
        if let Some((a, b)) = swap_orders {
            self.upsert_layer(a);
            self.upsert_layer(b);
        }

        ui.separator();
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.nav.new_layer_name_buf)
                    .hint_text(crate::tr("New layer (Face, Sol…)"))
                    .desired_width((ui.available_width() - 34.0).max(80.0)),
            );
            let create = (r.has_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
                || ui
                    .small_button("+")
                    .on_hover_text(crate::tr("Create user layer"))
                    .clicked();
            if create {
                let clean = self.nav.new_layer_name_buf.trim().to_string();
                if !clean.is_empty() {
                    let base_slug: String = clean
                        .to_ascii_lowercase()
                        .chars()
                        .map(|c| if c.is_ascii_alphanumeric() { c } else { '_' })
                        .collect::<String>()
                        .trim_matches('_')
                        .to_string();
                    let mut slug = if base_slug.is_empty() {
                        "layer".to_string()
                    } else {
                        base_slug
                    };
                    let mut suffix = 2u32;
                    while layers.iter().any(|l| l.id == slug) {
                        slug = format!("{slug}_{suffix}");
                        suffix += 1;
                    }
                    let max_ord = layers.iter().map(|l| l.order).max().unwrap_or(40);
                    let new_layer = viz_core::PlanLayer {
                        id: slug.clone(),
                        name: clean,
                        visibility: viz_core::LayerVisibility::Visible,
                        locked: false,
                        printable: true,
                        opacity: 1.0,
                        default_z: None,
                        order: max_ord + 5,
                        builtin: false,
                    };
                    self.upsert_layer(new_layer);
                    self.plan_settings.active_layer.clone_from(&slug);
                    self.nav.selected_layer_id = slug;
                    self.nav.layer_synced_id = None;
                    self.nav.new_layer_name_buf.clear();
                }
            }
        });
    }
}
