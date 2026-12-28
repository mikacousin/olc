//! Modal dialogs and floating windows (export, calibration, gel & symbol pickers).

use super::*;

fn draw_symbol_preview(
    painter: &egui::Painter,
    rect: egui::Rect,
    segs: &[crate::dxf_loader::Seg2D],
    zoom: f32,
    pan: [f32; 2],
    yaw_deg: Option<f32>,
    show_grid: bool,
) {
    painter.rect_filled(rect, 3.0, egui::Color32::from_gray(28));
    let tc = rect.center() + egui::vec2(pan[0], pan[1]);
    let tr = (rect.width().min(rect.height()) * 0.42) * zoom;
    if show_grid {
        let gcol = egui::Color32::from_gray(48);
        painter.line_segment(
            [
                egui::pos2(rect.left(), tc.y),
                egui::pos2(rect.right(), tc.y),
            ],
            egui::Stroke::new(0.8, gcol),
        );
        painter.line_segment(
            [
                egui::pos2(tc.x, rect.top()),
                egui::pos2(tc.x, rect.bottom()),
            ],
            egui::Stroke::new(0.8, gcol),
        );
    }
    let stroke = egui::Stroke::new(1.15, egui::Color32::from_rgb(165, 205, 240));
    for &(a, b) in segs {
        painter.line_segment(
            [
                egui::pos2(tc.x + a[0] * tr, tc.y - a[1] * tr),
                egui::pos2(tc.x + b[0] * tr, tc.y - b[1] * tr),
            ],
            stroke,
        );
    }
    if let Some(yaw) = yaw_deg {
        let rad = yaw.to_radians();
        let dir = egui::vec2(-rad.sin(), -rad.cos());
        let tip = tc + dir * (tr * 0.85).min(45.0);
        let arrow_col = egui::Color32::from_rgb(245, 175, 60);
        painter.line_segment([tc, tip], egui::Stroke::new(1.6, arrow_col));
        painter.circle_filled(tip, 2.5, arrow_col);
    }
}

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

    pub(crate) fn dwg_fixture_discovery_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.underlay.dwg_discovery_dialog.clone() else {
            return;
        };
        let patch = self.source.patch();
        let mut open = true;
        let mut rescan = false;
        let mut create_all = false;
        let mut close_now = false;

        let mut locate_target: Option<(usize, [f32; 2])> = None;
        let occupied_channels: std::collections::HashSet<u32> = patch
            .fixtures
            .iter()
            .filter_map(|f| f.channel.filter(|&ch| ch > 0))
            .collect();

        egui::Window::new(crate::tr("DWG Import Wizard"))
            .collapsible(true)
            .resizable(true)
            .default_width(540.0)
            .default_height(480.0)
            .open(&mut open)
            .show(ctx, |ui| {
                // Clickable 4-step progress bar
                ui.horizontal_wrapped(|ui| {
                    let steps = [
                        (crate::dwg_detect::DwgWizardStep::SetupTop, "1. Top Plan"),
                        (crate::dwg_detect::DwgWizardStep::SectionHeight, "2. Section / Z"),
                        (crate::dwg_detect::DwgWizardStep::ReviewFixtures, "3. Fixtures"),
                        (crate::dwg_detect::DwgWizardStep::ConfirmImport, "4. Import"),
                    ];
                    for (idx, (st, lbl)) in steps.iter().enumerate() {
                        if idx > 0 {
                            ui.weak("›");
                        }
                        if ui.selectable_label(dlg.step == *st, *lbl).clicked() {
                            dlg.step = *st;
                            if matches!(
                                *st,
                                crate::dwg_detect::DwgWizardStep::ReviewFixtures
                                    | crate::dwg_detect::DwgWizardStep::ConfirmImport
                            ) && !dlg.scanned
                            {
                                rescan = true;
                                self.plan_settings.projection = PlanProjection::Top;
                                self.plan_state.underlay_calib = None;
                            }
                        }
                    }
                });
                ui.separator();

                let top_ul = patch
                    .underlays
                    .iter()
                    .find(|u| {
                        u.plane == viz_core::UnderlayPlane::Top
                            && crate::underlay::is_cad_vector_path(&u.path)
                    })
                    .cloned();
                let sec_ul = patch
                    .underlays
                    .iter()
                    .find(|u| {
                        matches!(
                            u.plane,
                            viz_core::UnderlayPlane::Side | viz_core::UnderlayPlane::Front
                        ) && crate::underlay::is_cad_vector_path(&u.path)
                    })
                    .cloned();

                // Precompute direct-patch vs plot-only counts for Step 4
                let mut direct_count = 0usize;
                let mut plot_count = 0usize;
                let use_direct_patch = dlg.import_circuit && dlg.patch_from_circuit;
                let mut preview_claimed = occupied_channels.clone();
                for grp in dlg.groups.iter().filter(|g| g.enabled) {
                    for fx in &grp.fixtures {
                        let can_patch = use_direct_patch
                            && fx
                                .circuit
                                .as_deref()
                                .and_then(crate::dwg_detect::parse_dwg_circuit_number)
                                .is_some_and(|ch| preview_claimed.insert(ch));
                        if can_patch {
                            direct_count += 1;
                        } else {
                            plot_count += 1;
                        }
                    }
                }
                let total_selected = direct_count + plot_count;

                match dlg.step {
                    crate::dwg_detect::DwgWizardStep::SetupTop => {
                        ui.strong(crate::tr("Step 1 — Prepare Top Floorplan"));
                        ui.weak("Load your DWG/DXF plan, check scale, and click stage center (0,0).");
                        ui.add_space(6.0);
                        if let Some(ul) = &top_ul {
                            let dxf_info = self
                                .underlay.rt
                                .dxf_plan_for(&ul.path).map_or_else(|| ul.name.clone(), |d| {
                                    format!(
                                        "{} · units: {} · span ≈ {:.1} × {:.1} m",
                                        ul.name,
                                        d.units_label,
                                        d.span_native[0] * ul.scale_x,
                                        d.span_native[1] * ul.scale_y
                                    )
                                });
                            ui.colored_label(
                                egui::Color32::from_rgb(90, 200, 120),
                                format!("✓ Plan loaded: {dxf_info}"),
                            );
                            ui.add_space(6.0);
                            let calib_active = matches!(
                                self.plan_state.underlay_calib,
                                Some(UnderlayCalibMode::CalibrateScale { .. })
                            );
                            let orig_active = matches!(
                                self.plan_state.underlay_calib,
                                Some(UnderlayCalibMode::SetOrigin)
                            );
                            let align_active = matches!(
                                self.plan_state.underlay_calib,
                                Some(UnderlayCalibMode::AlignHorizontal { .. })
                            );
                            ui.horizontal_wrapped(|ui| {
                                if ui
                                    .selectable_label(calib_active, "1. Calibrate Scale")
                                    .on_hover_text(crate::tr("Click 2 points of known distance on the Top plan"))
                                    .clicked()
                                {
                                    self.view_mode = ViewMode::Plan2D;
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.underlay.selected_uid = Some(ul.uid.clone());
                                    self.plan_state.underlay_calib = (!calib_active)
                                        .then_some(UnderlayCalibMode::CalibrateScale { p1: None });
                                }
                                if ui
                                    .selectable_label(orig_active, "2. Set Origin (0,0)")
                                    .on_hover_text(crate::tr("Click stage center / plaster line to align with (0,0)"))
                                    .clicked()
                                {
                                    self.view_mode = ViewMode::Plan2D;
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.underlay.selected_uid = Some(ul.uid.clone());
                                    self.plan_state.underlay_calib =
                                        (!orig_active).then_some(UnderlayCalibMode::SetOrigin);
                                }
                                if ui
                                    .selectable_label(align_active, "3. Align Horizontal")
                                    .on_hover_text(crate::tr("Optional: click 2 points along a horizontal stage edge"))
                                    .clicked()
                                {
                                    self.view_mode = ViewMode::Plan2D;
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.underlay.selected_uid = Some(ul.uid.clone());
                                    self.plan_state.underlay_calib = (!align_active)
                                        .then_some(UnderlayCalibMode::AlignHorizontal { p1: None });
                                }
                                let excl_active = matches!(
                                    self.plan_state.underlay_calib,
                                    Some(UnderlayCalibMode::ExcludeArea { .. })
                                );
                                if ui
                                    .selectable_label(excl_active, "4. Exclude Area (legend…)")
                                    .on_hover_text(
                                        "Optional: click 2 opposite corners to exclude a legend, title block, or unwanted area",
                                    )
                                    .clicked()
                                {
                                    self.view_mode = ViewMode::Plan2D;
                                    self.plan_settings.projection = PlanProjection::Top;
                                    self.underlay.selected_uid = Some(ul.uid.clone());
                                    self.plan_state.underlay_calib = (!excl_active)
                                        .then_some(UnderlayCalibMode::ExcludeArea { p1: None });
                                }
                            });
                            if !ul.exclude_crops.is_empty() {
                                ui.add_space(4.0);
                                ui.horizontal(|ui| {
                                    ui.weak(format!(
                                        "{} excluded area(s) on Top plan",
                                        ul.exclude_crops.len()
                                    ));
                                    if ui
                                        .small_button("Clear")
                                        .on_hover_text(crate::tr("Remove all excluded areas from Top plan"))
                                        .clicked()
                                    {
                                        let mut updated = ul.clone();
                                        updated.exclude_crops.clear();
                                        self.upsert_underlay(updated);
                                    }
                                });
                            }
                            if let Some(calib) = &self.plan_state.underlay_calib {
                                let hint = match calib {
                                    UnderlayCalibMode::CalibrateScale { p1: None } => {
                                        "Click the first reference point on the Top plan…"
                                    }
                                    UnderlayCalibMode::CalibrateScale { p1: Some(_) } => {
                                        "Click the second reference point on the Top plan…"
                                    }
                                    UnderlayCalibMode::SetOrigin => {
                                        "Click stage center / plaster line to place (0,0)…"
                                    }
                                    UnderlayCalibMode::AlignHorizontal { p1: None } => {
                                        "Click the first point on a horizontal line…"
                                    }
                                    UnderlayCalibMode::AlignHorizontal { p1: Some(_) } => {
                                        "Click the second point on that horizontal line…"
                                    }
                                    UnderlayCalibMode::ExcludeArea { p1: None } => {
                                        "Click the first corner of the area to exclude (legend, title block)…"
                                    }
                                    UnderlayCalibMode::ExcludeArea { p1: Some(_) } => {
                                        "Click the opposite corner to exclude this area…"
                                    }
                                    _ => "",
                                };
                                if !hint.is_empty() {
                                    ui.add_space(4.0);
                                    ui.colored_label(
                                        egui::Color32::from_rgb(80, 190, 245),
                                        hint,
                                    );
                                }
                            }
                        } else {
                            ui.colored_label(
                                egui::Color32::from_rgb(235, 180, 70),
                                "No DWG / DXF Top plan loaded yet.",
                            );
                            ui.add_space(4.0);
                            if ui.button(crate::tr("Load DWG / DXF…")).clicked() {
                                self.open_underlay_file_picker();
                            }
                        }
                        ui.add_space(10.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(top_ul.is_some(), egui::Button::new("Next: Section / Z →"))
                                .clicked()
                            {
                                self.plan_state.underlay_calib = None;
                                dlg.step = crate::dwg_detect::DwgWizardStep::SectionHeight;
                            }
                            if ui.button(crate::tr("Close")).clicked() {
                                close_now = true;
                            }
                        });
                    }
                    crate::dwg_detect::DwgWizardStep::SectionHeight => {
                        ui.strong(crate::tr("Step 2 — Fixture Heights (Z)"));
                        ui.weak("Choose between a fixed trim height or extracting a Side/Front section view.");
                        ui.add_space(6.0);
                        ui.radio_value(
                            &mut dlg.use_section_view,
                            false,
                            "Use a fixed height for all fixtures",
                        );
                        if !dlg.use_section_view {
                            ui.horizontal(|ui| {
                                ui.add_space(20.0);
                                ui.label(crate::tr("Default Z:"));
                                ui.add(
                                    egui::DragValue::new(&mut dlg.default_z)
                                        .speed(0.1)
                                        .range(0.0..=25.0)
                                        .fixed_decimals(2)
                                        .suffix(" m"),
                                );
                            });
                        }
                        ui.add_space(4.0);
                        ui.radio_value(
                            &mut dlg.use_section_view,
                            true,
                            "Extract a Side / Front section from the DWG for 3D heights",
                        );
                        if dlg.use_section_view {
                            ui.indent("wiz_sec_indent", |ui| {
                                let ext_active = matches!(
                                    self.plan_state.underlay_calib,
                                    Some(UnderlayCalibMode::ExtractSectionCrop { .. })
                                );
                                if let Some(ul) = &top_ul {
                                    if ui
                                        .selectable_label(
                                            ext_active,
                                            "1. Draw rectangle around section on Top plan",
                                        )
                                        .on_hover_text(
                                            "Click two corners around the Side/Front section view in the Top drawing",
                                        )
                                        .clicked()
                                    {
                                        self.view_mode = ViewMode::Plan2D;
                                        self.plan_settings.projection = PlanProjection::Top;
                                        self.underlay.selected_uid = Some(ul.uid.clone());
                                        self.plan_state.underlay_calib = (!ext_active).then_some(
                                            UnderlayCalibMode::ExtractSectionCrop { p1: None },
                                        );
                                    }
                                }
                                if let Some(sul) = &sec_ul {
                                    let ptag = match sul.plane {
                                        viz_core::UnderlayPlane::Side => "Side",
                                        viz_core::UnderlayPlane::Front => "Front",
                                        viz_core::UnderlayPlane::Top => "Top",
                                    };
                                    ui.colored_label(
                                        egui::Color32::from_rgb(90, 200, 120),
                                        format!("✓ Section ready: {} [{ptag}]", sul.name),
                                    );
                                    let key = (
                                        patch.version,
                                        sul.uid.clone(),
                                        dlg.tol_m,
                                        dlg.include_all_layers,
                                    );
                                    if dlg.section_alignment_key.as_ref() != Some(&key) {
                                        dlg.section_alignment = Some(
                                            crate::dwg_detect::analyze_section_alignment(
                                                &patch,
                                                &self.underlay.rt,
                                                sul,
                                                dlg.tol_m,
                                                dlg.include_all_layers,
                                            ),
                                        );
                                        dlg.section_alignment_key = Some(key);
                                    }
                                    if let Some(rep) = &dlg.section_alignment {
                                        if rep.matched_count > 0 {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(90, 200, 120),
                                                format!(
                                                    "✓ {}/{} fixtures matched with section ({} anchors found)",
                                                    rep.matched_count,
                                                    rep.total_top,
                                                    rep.section_anchor_count
                                                ),
                                            );
                                        } else {
                                            ui.colored_label(
                                                egui::Color32::from_rgb(235, 180, 70),
                                                format!(
                                                    "⚠ 0/{} fixtures aligned with section ({} anchors found)",
                                                    rep.total_top, rep.section_anchor_count
                                                ),
                                            );
                                        }
                                        if let Some((sug_plane, sug_flip, sug_count)) =
                                            rep.best_suggestion
                                        {
                                            let sug_lbl = match sug_plane {
                                                viz_core::UnderlayPlane::Side => "Side",
                                                viz_core::UnderlayPlane::Front => "Front",
                                                viz_core::UnderlayPlane::Top => "Top",
                                            };
                                            if ui
                                                .button(format!(
                                                    "↻ Auto-fix ({sug_lbl}, Flip X={sug_flip} → {sug_count}/{})",
                                                    rep.total_top
                                                ))
                                                .clicked()
                                            {
                                                let mut updated = sul.clone();
                                                updated.plane = sug_plane;
                                                updated.flip_x = sug_flip;
                                                self.plan_settings.projection = match sug_plane {
                                                    viz_core::UnderlayPlane::Top => {
                                                        PlanProjection::Top
                                                    }
                                                    viz_core::UnderlayPlane::Front => {
                                                        PlanProjection::Front
                                                    }
                                                    viz_core::UnderlayPlane::Side => {
                                                        PlanProjection::Side
                                                    }
                                                };
                                                self.underlay.selected_uid =
                                                    Some(updated.uid.clone());
                                                self.upsert_underlay(updated);
                                                dlg.section_alignment_key = None;
                                            }
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        let mut next_plane = sul.plane;
                                        let clicked_plane = ui
                                            .selectable_value(
                                                &mut next_plane,
                                                viz_core::UnderlayPlane::Side,
                                                "Side (Y/Z)",
                                            )
                                            .clicked()
                                            || ui
                                                .selectable_value(
                                                    &mut next_plane,
                                                    viz_core::UnderlayPlane::Front,
                                                    "Front (X/Z)",
                                                )
                                                .clicked();
                                        if clicked_plane && next_plane != sul.plane {
                                            let mut updated = sul.clone();
                                            updated.plane = next_plane;
                                            self.plan_settings.projection = match next_plane {
                                                viz_core::UnderlayPlane::Top => {
                                                    PlanProjection::Top
                                                }
                                                viz_core::UnderlayPlane::Front => {
                                                    PlanProjection::Front
                                                }
                                                viz_core::UnderlayPlane::Side => {
                                                    PlanProjection::Side
                                                }
                                            };
                                            self.underlay.selected_uid =
                                                Some(updated.uid.clone());
                                            self.upsert_underlay(updated);
                                            dlg.section_alignment_key = None;
                                        }
                                        let mut flip = sul.flip_x;
                                        if ui.checkbox(&mut flip, crate::tr("Flip X")).changed() {
                                            let mut updated = sul.clone();
                                            updated.flip_x = flip;
                                            self.upsert_underlay(updated);
                                            dlg.section_alignment_key = None;
                                        }
                                        if ui.button("↻ 90°").clicked() {
                                            let mut updated = sul.clone();
                                            updated.rotation_deg =
                                                (updated.rotation_deg + 90.0).rem_euclid(360.0);
                                            self.upsert_underlay(updated);
                                            dlg.section_alignment_key = None;
                                        }
                                    });
                                    let orig_active = matches!(
                                        self.plan_state.underlay_calib,
                                        Some(UnderlayCalibMode::SetOrigin)
                                    );
                                    if ui
                                        .selectable_label(
                                            orig_active,
                                            "2. Set Floor Z=0 on Section",
                                        )
                                        .on_hover_text(
                                            "Switch to the section view and click floor Z=0 / stage center",
                                        )
                                        .clicked()
                                    {
                                        self.view_mode = ViewMode::Plan2D;
                                        self.plan_settings.projection = match sul.plane {
                                            viz_core::UnderlayPlane::Top => PlanProjection::Top,
                                            viz_core::UnderlayPlane::Front => PlanProjection::Front,
                                            viz_core::UnderlayPlane::Side => PlanProjection::Side,
                                        };
                                        self.underlay.selected_uid = Some(sul.uid.clone());
                                        self.plan_state.underlay_calib =
                                            (!orig_active).then_some(UnderlayCalibMode::SetOrigin);
                                    }
                                } else {
                                    ui.weak("No section extracted yet (optional — falls back to Default Z).");
                                }
                            });
                        }
                        ui.add_space(10.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button(crate::tr("← Back")).clicked() {
                                self.plan_state.underlay_calib = None;
                                dlg.step = crate::dwg_detect::DwgWizardStep::SetupTop;
                            }
                            if ui
                                .add_enabled(
                                    top_ul.is_some(),
                                    egui::Button::new("Next: Detect Fixtures →"),
                                )
                                .clicked()
                            {
                                self.plan_state.underlay_calib = None;
                                self.view_mode = ViewMode::Plan2D;
                                self.plan_settings.projection = PlanProjection::Top;
                                if let Some(ul) = &top_ul {
                                    self.underlay.selected_uid = Some(ul.uid.clone());
                                }
                                dlg.step = crate::dwg_detect::DwgWizardStep::ReviewFixtures;
                                rescan = true;
                            }
                            if ui.button(crate::tr("Close")).clicked() {
                                close_now = true;
                            }
                        });
                    }
                    crate::dwg_detect::DwgWizardStep::ReviewFixtures => {
                        let total_found: usize = dlg.groups.iter().map(|g| g.fixtures.len()).sum();
                        let to_verify = dlg
                            .groups
                            .iter()
                            .filter(|g| {
                                g.enabled
                                    && g.match_confidence
                                        == crate::dwg_detect::MatchConfidence::Fallback
                            })
                            .count();
                        ui.horizontal_wrapped(|ui| {
                            ui.strong(format!(
                                "Step 3 — Verify Fixtures ({total_found} in {} groups)",
                                dlg.groups.len()
                            ));
                            if to_verify > 0 {
                                ui.colored_label(
                                    egui::Color32::from_rgb(235, 180, 70),
                                    format!("· {to_verify} type(s) to verify (?)"),
                                );
                            } else if !dlg.groups.is_empty() {
                                ui.colored_label(
                                    egui::Color32::from_rgb(90, 200, 120),
                                    "· All types matched",
                                );
                            }
                        });
                        if !dlg.views_summary.is_empty() {
                            ui.label(egui::RichText::new(&dlg.views_summary).small().weak());
                        }
                        ui.collapsing("⚙ Advanced options", |ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.label(crate::tr("Section Tol:"));
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut dlg.tol_m)
                                            .speed(0.02)
                                            .range(0.05..=1.5)
                                            .fixed_decimals(2)
                                            .suffix(" m"),
                                    )
                                    .changed()
                                {
                                    rescan = true;
                                }
                                ui.label(crate::tr("Default Z:"));
                                if ui
                                    .add(
                                        egui::DragValue::new(&mut dlg.default_z)
                                            .speed(0.1)
                                            .range(0.0..=25.0)
                                            .fixed_decimals(2)
                                            .suffix(" m"),
                                    )
                                    .changed()
                                {
                                    rescan = true;
                                }
                                if ui
                                    .checkbox(&mut dlg.include_all_layers, "Include legends/all")
                                    .changed()
                                {
                                    rescan = true;
                                }
                                if ui.button(crate::tr("Re-scan")).clicked() {
                                    rescan = true;
                                }
                            });
                            ui.horizontal_wrapped(|ui| {
                                ui.checkbox(
                                    &mut dlg.remember_mappings,
                                    "Remember manual model choices",
                                );
                                ui.checkbox(&mut dlg.show_advanced, crate::tr("Show Z source details"));
                                if ui
                                    .button("Saved Mappings…")
                                    .on_hover_text(crate::tr("View, edit, or delete saved DWG-to-catalog mappings"))
                                    .clicked()
                                {
                                    self.underlay.dwg_mappings_dialog = Some(crate::DwgMappingsDialogState {
                                        mappings: crate::dwg_rules::UserCatalogMappings::load_default(),
                                        filter: String::new(),
                                        new_key_buf: String::new(),
                                        new_catalog_idx: 0,
                                        confirm_clear: false,
                                        status_msg: String::new(),
                                    });
                                }
                            });
                        });
                        ui.separator();

                        egui::ScrollArea::vertical()
                            .max_height(280.0)
                            .show(ui, |ui| {
                                if dlg.groups.is_empty() {
                                    ui.weak("No fixture blocks found. Check Top plan calibration or enable 'Include legends/all' in Advanced options.");
                                }
                                for (g_idx, grp) in dlg.groups.iter_mut().enumerate() {
                            ui.horizontal(|ui| {
                                ui.checkbox(&mut grp.enabled, "");

                                // 36x36 clickable thumbnail with 180x180 hover magnifier
                                let (trect, tresp) = ui.allocate_exact_size(
                                    egui::vec2(36.0, 36.0),
                                    egui::Sense::click(),
                                );
                                let is_inspected = dlg.inspected_group_idx == Some(g_idx);
                                let tp = ui.painter_at(trect);
                                let thumb_segs =
                                    &grp.preview_segments[..grp.preview_segments.len().min(256)];
                                let first_yaw = grp.fixtures.first().map(|f| f.yaw_deg);
                                draw_symbol_preview(
                                    &tp,
                                    trect,
                                    thumb_segs,
                                    1.0,
                                    [0.0, 0.0],
                                    first_yaw,
                                    false,
                                );
                                if is_inspected {
                                    tp.rect_stroke(
                                        trect,
                                        3.0,
                                        egui::Stroke::new(1.5, egui::Color32::from_rgb(90, 185, 255)),
                                        egui::StrokeKind::Inside,
                                    );
                                }
                                if tresp.clicked() {
                                    dlg.inspected_group_idx = if is_inspected {
                                        None
                                    } else {
                                        Some(g_idx)
                                    };
                                    dlg.inspector_zoom = 1.0;
                                    dlg.inspector_pan = [0.0, 0.0];
                                }
                                tresp.on_hover_ui(|ui| {
                                    let (hrect, _) = ui.allocate_exact_size(
                                        egui::vec2(180.0, 180.0),
                                        egui::Sense::hover(),
                                    );
                                    draw_symbol_preview(
                                        &ui.painter_at(hrect),
                                        hrect,
                                        &grp.preview_segments,
                                        1.0,
                                        [0.0, 0.0],
                                        first_yaw,
                                        true,
                                    );
                                    ui.add_space(4.0);
                                    ui.strong(&grp.display_name);
                                    ui.label(
                                        egui::RichText::new(format!(
                                            "Block: {}  ·  {:.0} × {:.0} cm",
                                            if grp.block_name.is_empty() {
                                                "-"
                                            } else {
                                                grp.block_name.as_str()
                                            },
                                            grp.size_m[0] * 100.0,
                                            grp.size_m[1] * 100.0
                                        ))
                                        .small(),
                                    );
                                    if !grp.sample_attrs.is_empty() {
                                        let attr_str = grp
                                            .sample_attrs
                                            .iter()
                                            .map(|(k, v)| format!("{k}={v}"))
                                            .collect::<Vec<_>>()
                                            .join(" · ");
                                        ui.label(egui::RichText::new(attr_str).small().weak());
                                    }
                                    ui.weak("Click thumbnail to open zoomable inspector");
                                });

                                ui.vertical(|ui| {
                                    ui.horizontal(|ui| {
                                        ui.strong(format!(
                                            "{}  (×{})",
                                            grp.display_name,
                                            grp.fixtures.len()
                                        ));
                                        ui.weak(format!("[{}]", grp.layer));
                                        if ui
                                            .small_button("🔍")
                                            .on_hover_text(crate::tr("Inspect & zoom symbol"))
                                            .clicked()
                                        {
                                            dlg.inspected_group_idx = Some(g_idx);
                                            dlg.inspector_zoom = 1.0;
                                            dlg.inspector_pan = [0.0, 0.0];
                                        }
                                        if ui
                                            .small_button("↻ 90°")
                                            .on_hover_text(
                                                "Rotate this group's Front direction by +90° (saved with mapping)",
                                            )
                                            .clicked()
                                        {
                                            crate::dwg_detect::rotate_group_yaw(grp, 90.0);
                                            if dlg.remember_mappings {
                                                if let Some(entry) = patch.catalog.get(grp.catalog_idx) {
                                                    let mut maps =
                                                        crate::dwg_rules::UserCatalogMappings::load_default();
                                                    if crate::dwg_detect::is_anonymous_block(&grp.block_name) {
                                                        let sig = crate::dwg_rules::ShapeSignature::from_group(
                                                            grp.size_m,
                                                            &grp.preview_segments,
                                                        );
                                                        maps.record_shape_with_offset(
                                                            sig,
                                                            &entry.manufacturer,
                                                            &entry.model,
                                                            grp.yaw_offset_deg,
                                                        );
                                                    } else {
                                                        let key = if grp.size_split {
                                                            crate::dwg_rules::size_qualified_key(&grp.block_name, grp.size_m)
                                                        } else {
                                                            grp.block_name.clone()
                                                        };
                                                        maps.record_name_with_offset(
                                                            &key,
                                                            &entry.manufacturer,
                                                            &entry.model,
                                                            grp.yaw_offset_deg,
                                                        );
                                                    }
                                                    if !crate::dwg_detect::is_anonymous_block(&grp.display_name) {
                                                        let key = if grp.size_split {
                                                            crate::dwg_rules::size_qualified_key(&grp.display_name, grp.size_m)
                                                        } else {
                                                            grp.display_name.clone()
                                                        };
                                                        maps.record_name_with_offset(
                                                            &key,
                                                            &entry.manufacturer,
                                                            &entry.model,
                                                            grp.yaw_offset_deg,
                                                        );
                                                    }
                                                    maps.save_default();
                                                    grp.match_confidence =
                                                        crate::dwg_detect::MatchConfidence::UserSaved;
                                                }
                                            }
                                        }
                                        if let Some(first) = grp.fixtures.first() {
                                            if ui
                                                .small_button("⌖")
                                                .on_hover_text(crate::tr("Locate & zoom on 2D Top plan"))
                                                .clicked()
                                            {
                                                locate_target =
                                                    Some((g_idx, [first.pos[0], first.pos[1]]));
                                            }
                                        }
                                    });
                                    ui.horizontal(|ui| {
                                        if !patch.catalog.is_empty() {
                                            let cur_lbl = patch
                                                .catalog
                                                .get(grp.catalog_idx).map_or_else(|| "Select model…".into(), |c| {
                                                    format!("{} {}", c.manufacturer, c.model)
                                                });
                                            let prev_idx = grp.catalog_idx;
                                            egui::ComboBox::from_id_salt(("dwg_cat", g_idx))
                                                .width(190.0)
                                                .selected_text(cur_lbl)
                                                .show_ui(ui, |ui| {
                                                    for (ci, c) in patch.catalog.iter().enumerate()
                                                    {
                                                        ui.selectable_value(
                                                            &mut grp.catalog_idx,
                                                            ci,
                                                            format!(
                                                                "{} {}",
                                                                c.manufacturer, c.model
                                                            ),
                                                        );
                                                    }
                                                });
                                            if grp.catalog_idx != prev_idx {
                                                grp.match_confidence =
                                                    crate::dwg_detect::MatchConfidence::UserSaved;
                                                if dlg.remember_mappings {
                                                    if let Some(entry) =
                                                        patch.catalog.get(grp.catalog_idx)
                                                    {
                                                        let mut maps =
                                                            crate::dwg_rules::UserCatalogMappings::load_default();
                                                        if crate::dwg_detect::is_anonymous_block(
                                                            &grp.block_name,
                                                        ) {
                                                            let sig =
                                                                crate::dwg_rules::ShapeSignature::from_group(
                                                                    grp.size_m,
                                                                    &grp.preview_segments,
                                                                );
                                                            maps.record_shape_with_offset(
                                                                sig,
                                                                &entry.manufacturer,
                                                                &entry.model,
                                                                grp.yaw_offset_deg,
                                                            );
                                                        } else {
                                                            let key = if grp.size_split {
                                                                crate::dwg_rules::size_qualified_key(
                                                                    &grp.block_name,
                                                                    grp.size_m,
                                                                )
                                                            } else {
                                                                grp.block_name.clone()
                                                            };
                                                            maps.record_name_with_offset(
                                                                &key,
                                                                &entry.manufacturer,
                                                                &entry.model,
                                                                grp.yaw_offset_deg,
                                                            );
                                                        }
                                                        if !crate::dwg_detect::is_anonymous_block(
                                                            &grp.display_name,
                                                        ) {
                                                            let key = if grp.size_split {
                                                                crate::dwg_rules::size_qualified_key(
                                                                    &grp.display_name,
                                                                    grp.size_m,
                                                                )
                                                            } else {
                                                                grp.display_name.clone()
                                                            };
                                                            maps.record_name_with_offset(
                                                                &key,
                                                                &entry.manufacturer,
                                                                &entry.model,
                                                                grp.yaw_offset_deg,
                                                            );
                                                        }
                                                        maps.save_default();
                                                    }
                                                }
                                            }
                                            match grp.match_confidence {
                                                crate::dwg_detect::MatchConfidence::UserSaved => {
                                                    ui.colored_label(
                                                        egui::Color32::from_rgb(100, 175, 250),
                                                        egui::RichText::new(crate::tr("saved")).small(),
                                                    )
                                                    .on_hover_text(
                                                        "Matched from your saved DWG mappings",
                                                    );
                                                    if ui
                                                        .small_button("×")
                                                        .on_hover_text(
                                                            "Forget saved mapping and re-run auto-match",
                                                        )
                                                        .clicked()
                                                    {
                                                        let mut maps =
                                                            crate::dwg_rules::UserCatalogMappings::load_default();
                                                        crate::dwg_detect::forget_group_mapping(
                                                            grp, &mut maps,
                                                        );
                                                        maps.save_default();
                                                        crate::dwg_detect::rematch_groups_with_mappings(
                                                            std::slice::from_mut(grp),
                                                            &maps,
                                                            &patch.catalog,
                                                        );
                                                        if let Some(mdlg) =
                                                            self.underlay.dwg_mappings_dialog.as_mut()
                                                        {
                                                            mdlg.mappings = maps;
                                                        }
                                                    }
                                                }
                                                crate::dwg_detect::MatchConfidence::AutoText => {
                                                    ui.colored_label(
                                                        egui::Color32::from_rgb(90, 200, 120),
                                                        egui::RichText::new(crate::tr("auto")).small(),
                                                    )
                                                    .on_hover_text(
                                                        "Model matched automatically from DWG text",
                                                    );
                                                }
                                                crate::dwg_detect::MatchConfidence::AutoShape => {
                                                    ui.colored_label(
                                                        egui::Color32::from_rgb(90, 205, 215),
                                                        egui::RichText::new(crate::tr("shape")).small(),
                                                    )
                                                    .on_hover_text(
                                                        "Model guessed from symbol geometry — please verify",
                                                    );
                                                }
                                                crate::dwg_detect::MatchConfidence::Fallback => {
                                                    ui.colored_label(
                                                        egui::Color32::from_rgb(235, 180, 70),
                                                        egui::RichText::new("?").small(),
                                                    )
                                                    .on_hover_text(
                                                        "No automatic catalog match — fell back to default; please verify model",
                                                    );
                                                }
                                            }
                                        }
                                        if dlg.show_advanced {
                                            let sec_cnt = grp
                                                .fixtures
                                                .iter()
                                                .filter(|f| {
                                                    f.z_source
                                                        == crate::dwg_detect::ZSource::SectionExact
                                                })
                                                .count();
                                            let spipe_cnt = grp
                                                .fixtures
                                                .iter()
                                                .filter(|f| {
                                                    f.z_source
                                                        == crate::dwg_detect::ZSource::SectionPipe
                                                })
                                                .count();
                                            let amb_cnt = grp
                                                .fixtures
                                                .iter()
                                                .filter(|f| {
                                                    f.z_source
                                                        == crate::dwg_detect::ZSource::SectionAmbiguous
                                                })
                                                .count();
                                            let flr_cnt = grp
                                                .fixtures
                                                .iter()
                                                .filter(|f| {
                                                    f.z_source == crate::dwg_detect::ZSource::Floor
                                                })
                                                .count();
                                            if sec_cnt > 0 {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(70, 220, 125),
                                                    format!("Sec:{sec_cnt}"),
                                                );
                                            }
                                            if spipe_cnt > 0 {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(55, 210, 195),
                                                    format!("SPipe:{spipe_cnt}"),
                                                );
                                            }
                                            if amb_cnt > 0 {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(245, 200, 65),
                                                    format!("Amb:{amb_cnt}"),
                                                );
                                            }
                                            if flr_cnt > 0 {
                                                ui.colored_label(
                                                    egui::Color32::from_rgb(80, 165, 250),
                                                    format!("Floor:{flr_cnt}"),
                                                );
                                            }
                                        }
                                    });
                                    if dlg.show_advanced {
                                        for (fi, fx) in grp.fixtures.iter_mut().enumerate() {
                                            if fx.z_source
                                                == crate::dwg_detect::ZSource::SectionAmbiguous
                                                && fx.z_alternatives.len() > 1
                                            {
                                                ui.horizontal(|ui| {
                                                    ui.weak(format!(
                                                        "  #{} ({:.1},{:.1}) Z:",
                                                        fi + 1,
                                                        fx.pos[0],
                                                        fx.pos[1]
                                                    ));
                                                    for (zi, &zv) in
                                                        fx.z_alternatives.iter().enumerate()
                                                    {
                                                        ui.selectable_value(
                                                            &mut fx.selected_z_idx,
                                                            zi,
                                                            format!("{zv:.2}m"),
                                                        );
                                                    }
                                                });
                                            }
                                        }
                                    }
                                });
                            });
                            ui.separator();
                        }
                    });

                if let Some(insp_idx) = dlg.inspected_group_idx {
                    if let Some(grp) = dlg.groups.get(insp_idx) {
                        ui.separator();
                        ui.horizontal(|ui| {
                            ui.strong(format!("Symbol Inspector: {}", grp.display_name));
                            if ui.small_button("-").clicked() {
                                dlg.inspector_zoom = (dlg.inspector_zoom * 0.75).clamp(0.5, 8.0);
                            }
                            if ui.small_button("100%").clicked() {
                                dlg.inspector_zoom = 1.0;
                                dlg.inspector_pan = [0.0, 0.0];
                            }
                            if ui.small_button("+").clicked() {
                                dlg.inspector_zoom = (dlg.inspector_zoom * 1.33).clamp(0.5, 8.0);
                            }
                            ui.weak(format!("{:.0}%", dlg.inspector_zoom * 100.0));
                            if ui.small_button("×").clicked() {
                                dlg.inspected_group_idx = None;
                            }
                        });
                        ui.horizontal(|ui| {
                            let (irect, iresp) = ui.allocate_exact_size(
                                egui::vec2(220.0, 170.0),
                                egui::Sense::click_and_drag(),
                            );
                            if iresp.hovered() {
                                let scroll = ui.input(|i| i.smooth_scroll_delta.y);
                                if scroll.abs() > 0.1 {
                                    let factor = if scroll > 0.0 { 1.15 } else { 1.0 / 1.15 };
                                    dlg.inspector_zoom =
                                        (dlg.inspector_zoom * factor).clamp(0.5, 8.0);
                                }
                            }
                            if iresp.dragged() {
                                let d = iresp.drag_delta();
                                dlg.inspector_pan[0] += d.x;
                                dlg.inspector_pan[1] += d.y;
                            }
                            let first_yaw = grp.fixtures.first().map(|f| f.yaw_deg);
                            draw_symbol_preview(
                                &ui.painter_at(irect),
                                irect,
                                &grp.preview_segments,
                                dlg.inspector_zoom,
                                dlg.inspector_pan,
                                first_yaw,
                                true,
                            );
                            ui.vertical(|ui| {
                                ui.label(format!(
                                    "Size: {:.0} × {:.0} cm",
                                    grp.size_m[0] * 100.0,
                                    grp.size_m[1] * 100.0
                                ));
                                ui.label(format!(
                                    "Block: {}",
                                    if grp.block_name.is_empty() {
                                        "-"
                                    } else {
                                        grp.block_name.as_str()
                                    }
                                ));
                                ui.label(format!("Layer: {}", grp.layer));
                                if !grp.sample_attrs.is_empty() {
                                    ui.add_space(4.0);
                                    ui.weak("Attributes:");
                                    for (k, v) in &grp.sample_attrs {
                                        ui.label(
                                            egui::RichText::new(format!("{k}: {v}"))
                                                .monospace()
                                                .small(),
                                        );
                                    }
                                }
                                ui.add_space(4.0);
                                ui.weak("Wheel: zoom · Drag: pan");
                            });
                        });
                    } else {
                        dlg.inspected_group_idx = None;
                    }
                }

                        ui.add_space(6.0);
                        ui.separator();
                        ui.horizontal(|ui| {
                            if ui.button(crate::tr("← Back")).clicked() {
                                dlg.step = crate::dwg_detect::DwgWizardStep::SectionHeight;
                            }
                            if ui
                                .add_enabled(total_selected > 0, egui::Button::new("Next: Import →"))
                                .clicked()
                            {
                                dlg.step = crate::dwg_detect::DwgWizardStep::ConfirmImport;
                            }
                            if ui.button(crate::tr("Close")).clicked() {
                                close_now = true;
                            }
                        });
                    }
                    crate::dwg_detect::DwgWizardStep::ConfirmImport => {
                        ui.strong(crate::tr("Step 4 — Import into OLC"));
                        ui.add_space(6.0);
                        let enabled_pipes = dlg.pipes.iter().filter(|p| p.enabled).count();
                        let enabled_draperies = dlg.draperies.iter().filter(|d| d.enabled).count();
                        if direct_count > 0 {
                            ui.colored_label(
                                egui::Color32::from_rgb(90, 200, 120),
                                format!(
                                    "• {direct_count} fixture(s) with DWG circuit → Patched directly in OLC (no DMX address)"
                                ),
                            );
                        }
                        if plot_count > 0 {
                            ui.label(format!(
                                "• {plot_count} fixture(s) (missing/duplicate circuit) → Added as Plot Fixtures on 2D plan"
                            ));
                        }
                        if !dlg.pipes.is_empty() {
                            ui.label(format!("• {enabled_pipes} detected 3D pipe(s)"));
                        }
                        if !dlg.draperies.is_empty() {
                            ui.label(format!("• {enabled_draperies} detected drapery item(s)"));
                        }
                        ui.add_space(6.0);
                        ui.checkbox(&mut dlg.import_gel, crate::tr("Import Gel"));
                        ui.checkbox(&mut dlg.import_circuit, crate::tr("Import Circuit"));
                        ui.add_enabled(
                            dlg.import_circuit,
                            egui::Checkbox::new(
                                &mut dlg.patch_from_circuit,
                                "Patch from DWG circuit (no DMX address)",
                            ),
                        );
                        if !dlg.pipes.is_empty() {
                            ui.checkbox(
                                &mut dlg.create_pipes,
                                format!("Also create detected pipes ({})", dlg.pipes.len()),
                            );
                            if dlg.create_pipes {
                                egui::CollapsingHeader::new(format!(
                                    "Detected Pipes ({enabled_pipes})"
                                ))
                                .id_salt("dwg_disc_pipes_hdr")
                                .default_open(false)
                                .show(ui, |ui| {
                                    for p in &mut dlg.pipes {
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut p.enabled, "");
                                            ui.label(format!(
                                                "{}  (Y={:.2}m, Z={:.2}m{})",
                                                p.name,
                                                p.y,
                                                p.z,
                                                if p.z_from_section { " · Sec" } else { "" }
                                            ));
                                        });
                                    }
                                });
                            }
                        }
                        if !dlg.draperies.is_empty() {
                            ui.checkbox(
                                &mut dlg.create_draperies,
                                format!("Also create detected draperies ({})", dlg.draperies.len()),
                            );
                            if dlg.create_draperies {
                                egui::CollapsingHeader::new(format!(
                                    "Detected Draperies ({enabled_draperies})"
                                ))
                                .id_salt("dwg_disc_drap_hdr")
                                .default_open(false)
                                .show(ui, |ui| {
                                    for (di, d) in dlg.draperies.iter_mut().enumerate() {
                                        ui.horizontal(|ui| {
                                            ui.checkbox(&mut d.enabled, "");
                                            egui::ComboBox::from_id_salt(("dwg_drap_kind", di))
                                                .width(85.0)
                                                .selected_text(d.kind.label())
                                                .show_ui(ui, |ui| {
                                                    for k in [
                                                        viz_core::DraperyKind::Leg,
                                                        viz_core::DraperyKind::Border,
                                                        viz_core::DraperyKind::Curtain,
                                                        viz_core::DraperyKind::Cyc,
                                                        viz_core::DraperyKind::Scrim,
                                                    ] {
                                                        ui.selectable_value(&mut d.kind, k, k.label());
                                                    }
                                                });
                                            let len_m = (d.x2 - d.x1).hypot(d.y2 - d.y1);
                                            ui.label(format!(
                                                "{}  ({:.2}m, Z={:.2}m{}{})",
                                                d.name,
                                                len_m,
                                                d.z_top,
                                                if d.pleated { ", pleated" } else { "" },
                                                if d.z_from_section { " · Sec" } else { "" }
                                            ));
                                        });
                                    }
                                });
                            }
                        }
                        ui.horizontal(|ui| {
                            ui.label(crate::tr("Target Layer:"));
                            let layers = patch.effective_layers();
                            egui::ComboBox::from_id_salt("dwg_disc_layer")
                                .selected_text(&dlg.target_layer)
                                .show_ui(ui, |ui| {
                                    for lay in &layers {
                                        ui.selectable_value(
                                            &mut dlg.target_layer,
                                            lay.id.clone(),
                                            &lay.name,
                                        );
                                    }
                                });
                        });
                        ui.add_space(8.0);
                        ui.separator();
                        let create_btn_label = if direct_count > 0 && plot_count > 0 {
                            format!("Import {direct_count} Patched + {plot_count} Plot Fixtures")
                        } else if direct_count > 0 {
                            format!("Import {direct_count} Patched Fixtures")
                        } else {
                            format!("Import {total_selected} Plot Fixtures")
                        };
                        ui.horizontal(|ui| {
                            if ui.button(crate::tr("← Back")).clicked() {
                                dlg.step = crate::dwg_detect::DwgWizardStep::ReviewFixtures;
                            }
                            if ui
                                .add_enabled(
                                    total_selected > 0 && !patch.catalog.is_empty(),
                                    egui::Button::new(create_btn_label),
                                )
                                .clicked()
                            {
                                create_all = true;
                            }
                            if ui.button(crate::tr("Close")).clicked() {
                                close_now = true;
                            }
                        });
                    }
                }
            });

        if rescan {
            dlg.scanned = true;
            let (groups, pipes, draperies, views_summary) =
                crate::dwg_detect::discover_all_top_and_reconstruct(
                    &patch,
                    &self.underlay.rt,
                    dlg.tol_m,
                    dlg.default_z,
                    dlg.include_all_layers,
                );
            let count: usize = groups.iter().map(|g| g.fixtures.len()).sum();
            let p_count = pipes.len();
            let d_count = draperies.len();
            dlg.views_summary = views_summary;
            dlg.groups = groups;
            dlg.pipes = pipes;
            dlg.draperies = draperies;
            dlg.inspected_group_idx = None;
            dlg.status_msg =
                format!("Found {count} fixture(s), {p_count} pipe(s), {d_count} drapery item(s)");
        }

        if let Some((g_idx, target_xy)) = locate_target {
            self.view_mode = ViewMode::Plan2D;
            self.plan_settings.projection = PlanProjection::Top;
            let cam = self.active_plan_camera_mut();
            cam.center = target_xy;
            cam.pixels_per_meter = cam.pixels_per_meter.max(140.0);
            dlg.inspected_group_idx = Some(g_idx);
            dlg.inspector_zoom = 1.0;
            dlg.inspector_pan = [0.0, 0.0];
        }

        if create_all {
            let mut cmds = Vec::new();
            if dlg.create_pipes {
                for dp in &dlg.pipes {
                    if !dp.enabled {
                        continue;
                    }
                    cmds.push(VizCommand::PipeAdd {
                        name: Some(dp.name.clone()),
                        x_min: dp.x_min,
                        x_max: dp.x_max,
                        y: dp.y,
                        z: dp.z,
                        y2: None,
                        z2: None,
                        layer: Some(viz_core::LAYER_RIGGING.to_string()),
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
                    });
                }
            }
            if dlg.create_draperies {
                for dd in &dlg.draperies {
                    if !dd.enabled {
                        continue;
                    }
                    let (color, opacity) = match dd.kind {
                        viz_core::DraperyKind::Cyc => ("#e8e8ec".to_string(), 1.0),
                        viz_core::DraperyKind::Scrim => ("#2a2a30".to_string(), 0.45),
                        _ => ("#141418".to_string(), 1.0),
                    };
                    let height = if dd.kind == viz_core::DraperyKind::Border {
                        dd.height.min(1.8)
                    } else {
                        dd.z_top
                    };
                    cmds.push(VizCommand::DraperyAdd {
                        name: Some(dd.name.clone()),
                        kind: Some(dd.kind),
                        x1: dd.x1,
                        y1: dd.y1,
                        x2: dd.x2,
                        y2: dd.y2,
                        z_top: Some(dd.z_top),
                        height: Some(height),
                        pleated: Some(dd.pleated),
                        pleat_depth: None,
                        opening: None,
                        color: Some(color),
                        opacity: Some(opacity),
                        layer: Some(viz_core::LAYER_DRAPERY.to_string()),
                    });
                }
            }
            let use_direct_patch = dlg.import_circuit && dlg.patch_from_circuit;
            let mut claimed_channels = occupied_channels;
            for grp in &dlg.groups {
                if !grp.enabled {
                    continue;
                }
                let Some(entry) = patch.catalog.get(grp.catalog_idx) else {
                    continue;
                };
                for fx in &grp.fixtures {
                    let z = fx.effective_z();
                    let label = if dlg.import_circuit {
                        fx.circuit.clone().or_else(|| fx.dmx_address.clone())
                    } else {
                        None
                    };
                    let direct_channel = if use_direct_patch {
                        fx.circuit
                            .as_deref()
                            .and_then(crate::dwg_detect::parse_dwg_circuit_number)
                            .filter(|&ch| claimed_channels.insert(ch))
                    } else {
                        None
                    };
                    let gel = if dlg.import_gel { fx.gel.clone() } else { None };
                    let is_floor = fx.z_source == crate::dwg_detect::ZSource::Floor || z < 0.35;
                    let roll_deg = if is_floor { 180.0 } else { 0.0 };
                    let focus_point = if is_floor {
                        let rad = fx.yaw_deg.to_radians();
                        let dir = [-rad.sin(), rad.cos()];
                        let tilt_from_up = if fx.pitch_deg.abs() > 1.0 {
                            fx.pitch_deg.abs().clamp(10.0, 75.0)
                        } else {
                            45.0
                        };
                        let target_z = 2.5f32;
                        let horiz = (target_z * tilt_from_up.to_radians().tan()).clamp(0.5, 8.0);
                        Some([
                            fx.pos[0] + dir[0] * horiz,
                            fx.pos[1] + dir[1] * horiz,
                            z + target_z,
                        ])
                    } else if fx.pitch_deg.abs() > 0.5 {
                        let rad = fx.yaw_deg.to_radians();
                        let dir = [-rad.sin(), rad.cos()];
                        let horiz = (z * fx.pitch_deg.abs().to_radians().tan()).clamp(0.5, 12.0);
                        Some([fx.pos[0] + dir[0] * horiz, fx.pos[1] + dir[1] * horiz, 0.0])
                    } else {
                        None
                    };
                    cmds.push(VizCommand::PlotAdd {
                        manufacturer: entry.manufacturer.clone(),
                        model: entry.model.clone(),
                        mode: Some(entry.mode.clone()),
                        label,
                        position: [fx.pos[0], fx.pos[1], z],
                        focus_point,
                        focus_point_uid: None,
                        orientation: Some([fx.yaw_deg, fx.pitch_deg, roll_deg]),
                        beam_angle: Some(entry.beam_angle),
                        beam_ratio: Some(entry.beam_ratio),
                        beam_rotation: None,
                        gel,
                        layer: Some(dlg.target_layer.clone()),
                        channel: direct_channel,
                    });
                }
            }
            if !cmds.is_empty() {
                self.source.send_command(VizCommand::Batch {
                    label: "DWG Fixture Discovery".into(),
                    commands: cmds,
                });
            }
            self.underlay.dwg_discovery_dialog = None;
        } else if close_now || !open {
            self.underlay.dwg_discovery_dialog = None;
        } else {
            self.underlay.dwg_discovery_dialog = Some(dlg);
        }
    }

    pub(crate) fn dwg_mappings_manager_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.underlay.dwg_mappings_dialog.take() else {
            return;
        };
        let patch = self.source.patch();
        let mut open = true;
        let mut close_now = false;
        let mut changed = false;

        egui::Window::new(crate::tr("Saved DWG Mappings"))
            .collapsible(true)
            .resizable(true)
            .default_width(540.0)
            .default_height(420.0)
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(crate::tr("Filter:"));
                    ui.add(
                        egui::TextEdit::singleline(&mut dlg.filter)
                            .desired_width(220.0)
                            .hint_text(crate::tr("Block name or model…")),
                    );
                    if !dlg.filter.is_empty() && ui.small_button("×").clicked() {
                        dlg.filter.clear();
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!(
                            "{} name · {} shape",
                            dlg.mappings.by_name.len(),
                            dlg.mappings.by_shape.len()
                        ));
                    });
                });

                if !patch.catalog.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut dlg.new_key_buf)
                                .desired_width(160.0)
                                .hint_text(crate::tr("Add block / type name…")),
                        );
                        let new_lbl = patch.catalog.get(dlg.new_catalog_idx).map_or_else(
                            || "Select model…".into(),
                            |c| format!("{} {}", c.manufacturer, c.model),
                        );
                        egui::ComboBox::from_id_salt("dwg_map_new_cat")
                            .width(190.0)
                            .selected_text(new_lbl)
                            .show_ui(ui, |ui| {
                                for (ci, c) in patch.catalog.iter().enumerate() {
                                    ui.selectable_value(
                                        &mut dlg.new_catalog_idx,
                                        ci,
                                        format!("{} {}", c.manufacturer, c.model),
                                    );
                                }
                            });
                        let can_add = !dlg.new_key_buf.trim().is_empty();
                        if ui
                            .add_enabled(can_add, egui::Button::new("+ Add"))
                            .clicked()
                        {
                            if let Some(entry) = patch.catalog.get(dlg.new_catalog_idx) {
                                dlg.mappings.record_name(
                                    &dlg.new_key_buf,
                                    &entry.manufacturer,
                                    &entry.model,
                                );
                                dlg.new_key_buf.clear();
                                dlg.status_msg = "Mapping added.".into();
                                changed = true;
                            }
                        }
                    });
                }

                if !dlg.status_msg.is_empty() {
                    ui.label(egui::RichText::new(&dlg.status_msg).small().weak());
                }
                ui.separator();

                let q = dlg.filter.trim().to_lowercase();
                let mut del_name: Option<String> = None;
                let mut edit_name: Option<(String, usize)> = None;
                let mut del_shape: Option<usize> = None;
                let mut edit_shape: Option<(usize, usize)> = None;

                egui::ScrollArea::vertical()
                    .max_height(270.0)
                    .show(ui, |ui| {
                        let mut name_keys: Vec<String> =
                            dlg.mappings.by_name.keys().cloned().collect();
                        name_keys.sort();

                        let mut any_name_shown = false;
                        for key in &name_keys {
                            let target = &dlg.mappings.by_name[key];
                            if !q.is_empty()
                                && !key.to_lowercase().contains(&q)
                                && !target.manufacturer.to_lowercase().contains(&q)
                                && !target.model.to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            if !any_name_shown {
                                ui.strong(crate::tr("By Block / Type Name"));
                                any_name_shown = true;
                            }
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [175.0, 20.0],
                                    egui::Label::new(egui::RichText::new(key).monospace())
                                        .truncate(),
                                );
                                let cur_ci = patch.catalog.iter().position(|c| {
                                    c.manufacturer.eq_ignore_ascii_case(&target.manufacturer)
                                        && c.model.eq_ignore_ascii_case(&target.model)
                                });
                                let mut sel_ci = cur_ci.unwrap_or(usize::MAX);
                                let sel_txt = if cur_ci.is_some() {
                                    egui::RichText::new(format!(
                                        "{} {}",
                                        target.manufacturer, target.model
                                    ))
                                } else {
                                    egui::RichText::new(format!(
                                        "{} {} (missing)",
                                        target.manufacturer, target.model
                                    ))
                                    .color(egui::Color32::from_rgb(235, 180, 70))
                                };
                                egui::ComboBox::from_id_salt(("dwg_map_n", key))
                                    .width(220.0)
                                    .selected_text(sel_txt)
                                    .show_ui(ui, |ui| {
                                        for (ci, c) in patch.catalog.iter().enumerate() {
                                            if ui
                                                .selectable_value(
                                                    &mut sel_ci,
                                                    ci,
                                                    format!("{} {}", c.manufacturer, c.model),
                                                )
                                                .changed()
                                            {
                                                edit_name = Some((key.clone(), ci));
                                            }
                                        }
                                    });
                                if ui
                                    .small_button("×")
                                    .on_hover_text(crate::tr("Delete this mapping"))
                                    .clicked()
                                {
                                    del_name = Some(key.clone());
                                }
                            });
                        }

                        let mut any_shape_shown = false;
                        for (s_idx, sm) in dlg.mappings.by_shape.iter().enumerate() {
                            let dim_lbl = format!(
                                "{:.0}×{:.0} cm ({} segs)",
                                sm.shape.major_m * 100.0,
                                sm.shape.minor_m * 100.0,
                                sm.shape.seg_count
                            );
                            if !q.is_empty()
                                && !dim_lbl.to_lowercase().contains(&q)
                                && !sm.target.manufacturer.to_lowercase().contains(&q)
                                && !sm.target.model.to_lowercase().contains(&q)
                            {
                                continue;
                            }
                            if !any_shape_shown {
                                if any_name_shown {
                                    ui.add_space(6.0);
                                }
                                ui.strong(crate::tr("By Shape (Anonymous Blocks)"));
                                any_shape_shown = true;
                            }
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [175.0, 20.0],
                                    egui::Label::new(egui::RichText::new(dim_lbl).monospace())
                                        .truncate(),
                                );
                                let cur_ci = patch.catalog.iter().position(|c| {
                                    c.manufacturer.eq_ignore_ascii_case(&sm.target.manufacturer)
                                        && c.model.eq_ignore_ascii_case(&sm.target.model)
                                });
                                let mut sel_ci = cur_ci.unwrap_or(usize::MAX);
                                let sel_txt = if cur_ci.is_some() {
                                    egui::RichText::new(format!(
                                        "{} {}",
                                        sm.target.manufacturer, sm.target.model
                                    ))
                                } else {
                                    egui::RichText::new(format!(
                                        "{} {} (missing)",
                                        sm.target.manufacturer, sm.target.model
                                    ))
                                    .color(egui::Color32::from_rgb(235, 180, 70))
                                };
                                egui::ComboBox::from_id_salt(("dwg_map_s", s_idx))
                                    .width(220.0)
                                    .selected_text(sel_txt)
                                    .show_ui(ui, |ui| {
                                        for (ci, c) in patch.catalog.iter().enumerate() {
                                            if ui
                                                .selectable_value(
                                                    &mut sel_ci,
                                                    ci,
                                                    format!("{} {}", c.manufacturer, c.model),
                                                )
                                                .changed()
                                            {
                                                edit_shape = Some((s_idx, ci));
                                            }
                                        }
                                    });
                                if ui
                                    .small_button("×")
                                    .on_hover_text(crate::tr("Delete this shape mapping"))
                                    .clicked()
                                {
                                    del_shape = Some(s_idx);
                                }
                            });
                        }

                        if !any_name_shown && !any_shape_shown {
                            ui.weak("No saved DWG mappings match the current filter.");
                        }
                    });

                if let Some((key, ci)) = edit_name {
                    if let Some(entry) = patch.catalog.get(ci) {
                        dlg.mappings
                            .record_name(&key, &entry.manufacturer, &entry.model);
                        changed = true;
                    }
                }
                if let Some(key) = del_name {
                    if dlg.mappings.remove_name(&key) {
                        changed = true;
                    }
                }
                if let Some((s_idx, ci)) = edit_shape {
                    if let (Some(sm), Some(entry)) =
                        (dlg.mappings.by_shape.get_mut(s_idx), patch.catalog.get(ci))
                    {
                        sm.target = crate::dwg_rules::SavedCatalogTarget {
                            manufacturer: entry.manufacturer.clone(),
                            model: entry.model.clone(),
                            yaw_offset_deg: sm.target.yaw_offset_deg,
                        };
                        changed = true;
                    }
                }
                if let Some(s_idx) = del_shape {
                    if dlg.mappings.remove_shape_at(s_idx) {
                        changed = true;
                    }
                }

                ui.separator();
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::tr("Import JSON…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .add_filter("JSON", &["json"])
                            .pick_file()
                        {
                            let imported =
                                crate::dwg_rules::UserCatalogMappings::load_from_path(&path);
                            let n = imported.by_name.len() + imported.by_shape.len();
                            dlg.mappings.merge_from(imported);
                            dlg.status_msg = format!("Imported {n} mapping(s).");
                            changed = true;
                        }
                    }
                    if ui.button(crate::tr("Export JSON…")).clicked() {
                        if let Some(path) = rfd::FileDialog::new()
                            .set_file_name("dwg_mappings.json")
                            .add_filter("JSON", &["json"])
                            .save_file()
                        {
                            match dlg.mappings.save_to_path(&path) {
                                Ok(()) => {
                                    dlg.status_msg = format!("Exported to {}", path.display());
                                }
                                Err(e) => {
                                    dlg.status_msg = format!("Export failed: {e}");
                                }
                            }
                        }
                    }
                    if dlg.confirm_clear {
                        if ui
                            .button(
                                egui::RichText::new(crate::tr("Confirm clear"))
                                    .color(egui::Color32::from_rgb(230, 90, 90)),
                            )
                            .clicked()
                        {
                            dlg.mappings.clear();
                            dlg.confirm_clear = false;
                            dlg.status_msg = "Cleared all saved mappings.".into();
                            changed = true;
                        }
                        if ui.button(crate::tr("Cancel")).clicked() {
                            dlg.confirm_clear = false;
                        }
                    } else {
                        if ui
                            .add_enabled(
                                !dlg.mappings.by_name.is_empty()
                                    || !dlg.mappings.by_shape.is_empty(),
                                egui::Button::new("Clear all"),
                            )
                            .clicked()
                        {
                            dlg.confirm_clear = true;
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(crate::tr("Close")).clicked() {
                            close_now = true;
                        }
                    });
                });
            });

        if changed {
            dlg.mappings.save_default();
            if let Some(disc) = self.underlay.dwg_discovery_dialog.as_mut() {
                crate::dwg_detect::rematch_groups_with_mappings(
                    &mut disc.groups,
                    &dlg.mappings,
                    &patch.catalog,
                );
            }
        }
        if !close_now && open {
            self.underlay.dwg_mappings_dialog = Some(dlg);
        }
    }

    pub(crate) fn export_svg_dialog(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.export.save_rx {
            match rx.try_recv() {
                Ok(Ok(Some(path))) => {
                    if let Some(parent) = path.parent() {
                        if parent.is_dir() {
                            self.export.last_dir = Some(parent.to_path_buf());
                        }
                    }
                    self.export.status = Some((true, format!("Saved: {}", path.display())));
                    self.export.save_rx = None;
                }
                Ok(Ok(None)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.export.save_rx = None;
                }
                Ok(Err(e)) => {
                    self.export.status = Some((false, format!("Error: {e}")));
                    self.export.save_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if !self.export.open {
            return;
        }
        let mut open = self.export.open;
        egui::Window::new(crate::tr("Export"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(
                        &mut self.export.kind,
                        ExportKind::Plot,
                        crate::tr("Lighting Plot"),
                    );
                    ui.selectable_value(
                        &mut self.export.kind,
                        ExportKind::FocusNotes,
                        "Focus Notes",
                    );
                });
                ui.separator();

                if self.export.kind == ExportKind::FocusNotes {
                    egui::Grid::new("export_focus_notes_grid")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label(crate::tr("Format:"));
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut self.export.focus_notes_format,
                                    FocusNotesFormat::TablePdf,
                                    "Table PDF",
                                );
                                ui.selectable_value(
                                    &mut self.export.focus_notes_format,
                                    FocusNotesFormat::CardsPdf,
                                    "Cards PDF",
                                );
                                ui.selectable_value(
                                    &mut self.export.focus_notes_format,
                                    FocusNotesFormat::Csv,
                                    "CSV",
                                );
                            });
                            ui.end_row();

                            ui.label(crate::tr("Group by:"));
                            ui.horizontal(|ui| {
                                for g in [
                                    FocusNotesGroupBy::Channel,
                                    FocusNotesGroupBy::Pipe,
                                    FocusNotesGroupBy::FocusPoint,
                                ] {
                                    ui.selectable_value(
                                        &mut self.export.focus_notes_group_by,
                                        g,
                                        g.label(),
                                    );
                                }
                            });
                            ui.end_row();

                            if self.export.focus_notes_format == FocusNotesFormat::CardsPdf {
                                ui.label(crate::tr("Mini-plan:"));
                                ui.horizontal(|ui| {
                                    for mode in
                                        [CardPlanScale::AutoFitBeam, CardPlanScale::FullStage]
                                    {
                                        ui.selectable_value(
                                            &mut self.export.focus_notes_card_scale,
                                            mode,
                                            mode.label(),
                                        );
                                    }
                                });
                                ui.end_row();
                            }

                            ui.label(crate::tr("Filter:"));
                            ui.vertical(|ui| {
                                ui.checkbox(
                                    &mut self.export.focus_notes_include_plot,
                                    "Include plot-only fixtures",
                                );
                                ui.checkbox(
                                    &mut self.export.focus_notes_visible_only,
                                    "Visible layers only",
                                );
                            });
                            ui.end_row();

                            ui.label(crate::tr("Title:"));
                            ui.text_edit_singleline(&mut self.export.title_block.title);
                            ui.end_row();

                            ui.label(crate::tr("Venue:"));
                            ui.text_edit_singleline(&mut self.export.title_block.venue);
                            ui.end_row();

                            ui.label(crate::tr("Designer:"));
                            ui.text_edit_singleline(&mut self.export.title_block.designer);
                            ui.end_row();

                            ui.label(crate::tr("Date:"));
                            ui.text_edit_singleline(&mut self.export.title_block.date);
                            ui.end_row();
                        });

                    ui.separator();
                    ui.horizontal(|ui| {
                        let saving = self.export.save_rx.is_some();
                        let save_label = match self.export.focus_notes_format {
                            FocusNotesFormat::TablePdf => "Save Table PDF…",
                            FocusNotesFormat::CardsPdf => "Save Cards PDF…",
                            FocusNotesFormat::Csv => "Save CSV…",
                        };
                        if ui
                            .add_enabled(!saving, egui::Button::new(save_label))
                            .clicked()
                        {
                            let patch = self.source.patch();
                            let opts = FocusNotesOptions {
                                group_by: self.export.focus_notes_group_by,
                                card_plan_scale: self.export.focus_notes_card_scale,
                                include_plot_only: self.export.focus_notes_include_plot,
                                visible_layers_only: self.export.focus_notes_visible_only,
                                title: self.export.title_block.title.clone(),
                                venue: self.export.title_block.venue.clone(),
                                designer: self.export.title_block.designer.clone(),
                                date: self.export.title_block.date.clone(),
                            };
                            let fmt = self.export.focus_notes_format;
                            let payload: Vec<u8> = match fmt {
                                FocusNotesFormat::TablePdf => {
                                    render_focus_notes_table_pdf(&patch, &opts)
                                }
                                FocusNotesFormat::CardsPdf => {
                                    render_focus_notes_cards_pdf(&patch, &opts)
                                }
                                FocusNotesFormat::Csv => {
                                    render_focus_notes_csv(&patch, &opts).into_bytes()
                                }
                            };
                            let (ext, suffix) = match fmt {
                                FocusNotesFormat::TablePdf => ("pdf", "focus-notes"),
                                FocusNotesFormat::CardsPdf => ("pdf", "focus-cards"),
                                FocusNotesFormat::Csv => ("csv", "focus-notes"),
                            };
                            let base_title = if self.export.title_block.title.trim().is_empty() {
                                suffix.to_string()
                            } else {
                                format!("{}-{suffix}", self.export.title_block.title.trim())
                            };
                            let suggested = default_export_filename(&base_title, ext);
                            let last_dir = self.export.last_dir.clone();
                            let (tx, rx) = mpsc::channel();
                            self.export.save_rx = Some(rx);
                            self.export.status = None;
                            std::thread::spawn(move || {
                                let mut dialog = rfd::FileDialog::new().set_file_name(&suggested);
                                if let Some(dir) = last_dir {
                                    if dir.is_dir() {
                                        dialog = dialog.set_directory(dir);
                                    }
                                }
                                dialog = match fmt {
                                    FocusNotesFormat::TablePdf | FocusNotesFormat::CardsPdf => {
                                        dialog.add_filter("PDF document", &["pdf"])
                                    }
                                    FocusNotesFormat::Csv => {
                                        dialog.add_filter("CSV table", &["csv"])
                                    }
                                };
                                let result = match dialog.save_file() {
                                    Some(mut path) => {
                                        if path.extension().is_none() {
                                            path.set_extension(ext);
                                        }
                                        std::fs::write(&path, &payload)
                                            .map(|()| Some(path))
                                            .map_err(|e| e.to_string())
                                    }
                                    None => Ok(None),
                                };
                                let _ = tx.send(result);
                            });
                        }
                        if saving {
                            ui.label(crate::tr("Choosing file…"));
                        }
                    });
                    if let Some((ok, msg)) = &self.export.status {
                        let col = if *ok {
                            egui::Color32::from_rgb(120, 210, 140)
                        } else {
                            egui::Color32::from_rgb(235, 110, 110)
                        };
                        ui.add_space(4.0);
                        ui.colored_label(col, msg);
                    }
                    return;
                }

                egui::Grid::new("export_plot_grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        ui.label(crate::tr("Format:"));
                        ui.horizontal(|ui| {
                            ui.selectable_value(
                                &mut self.export.format,
                                ExportFormat::Pdf,
                                crate::tr("PDF"),
                            );
                            ui.selectable_value(
                                &mut self.export.format,
                                ExportFormat::Svg,
                                crate::tr("SVG"),
                            );
                        });
                        ui.end_row();

                        if self.export.format == ExportFormat::Pdf {
                            ui.label(crate::tr("Pages:"));
                            ui.checkbox(
                                &mut self.export.all_views,
                                "All views (Top + Front + Side)",
                            );
                            ui.end_row();
                        }

                        ui.label(crate::tr("Paper:"));
                        ui.horizontal(|ui| {
                            for (p, lbl) in [
                                (Paper::A4, "A4"),
                                (Paper::A3, "A3"),
                                (Paper::A2, "A2"),
                                (Paper::A1, "A1"),
                                (Paper::A0, "A0"),
                            ] {
                                ui.selectable_value(&mut self.export.paper, p, lbl);
                            }
                        });
                        ui.end_row();

                        ui.label(crate::tr("Scale:"));
                        ui.horizontal(|ui| {
                            for sc in [
                                ExportScale::Auto,
                                ExportScale::Fixed(25),
                                ExportScale::Fixed(50),
                                ExportScale::Fixed(100),
                                ExportScale::Fixed(200),
                            ] {
                                ui.selectable_value(&mut self.export.scale, sc, sc.label());
                            }
                        });
                        ui.end_row();

                        ui.label(crate::tr("Title:"));
                        ui.text_edit_singleline(&mut self.export.title_block.title);
                        ui.end_row();

                        ui.label(crate::tr("Venue:"));
                        ui.text_edit_singleline(&mut self.export.title_block.venue);
                        ui.end_row();

                        ui.label(crate::tr("Designer:"));
                        ui.text_edit_singleline(&mut self.export.title_block.designer);
                        ui.end_row();

                        ui.label(crate::tr("Date:"));
                        ui.text_edit_singleline(&mut self.export.title_block.date);
                        ui.end_row();

                        ui.label(crate::tr("Angles:"));
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.plan_settings.show_angles, crate::tr("Show"));
                            egui::ComboBox::from_id_salt("export_tilt_conv")
                                .selected_text(self.plan_settings.tilt_convention.short_label())
                                .width(140.0)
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
                        ui.end_row();
                        ui.label(crate::tr("Gel Cut List:"));
                        let gel_mode_lbl = match self.export.gel_cut_list {
                            GelCutListMode::Auto => "Auto (on plot / dedicated page)",
                            GelCutListMode::DedicatedPage => "Dedicated PDF page",
                            GelCutListMode::Off => "Off",
                        };
                        egui::ComboBox::from_id_salt("export_gel_cut_mode")
                            .selected_text(gel_mode_lbl)
                            .width(210.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.export.gel_cut_list,
                                    GelCutListMode::Auto,
                                    "Auto (on plot / dedicated page)",
                                );
                                ui.selectable_value(
                                    &mut self.export.gel_cut_list,
                                    GelCutListMode::DedicatedPage,
                                    "Dedicated PDF page",
                                );
                                ui.selectable_value(
                                    &mut self.export.gel_cut_list,
                                    GelCutListMode::Off,
                                    "Off",
                                );
                            });
                        ui.end_row();
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    let saving = self.export.save_rx.is_some();
                    let save_label = match self.export.format {
                        ExportFormat::Pdf => "Save PDF…",
                        ExportFormat::Svg => "Save SVG…",
                    };
                    if ui
                        .add_enabled(!saving, egui::Button::new(save_label))
                        .clicked()
                    {
                        let patch = self.source.patch();
                        let scenery = self.source.scenery();
                        let gdtf_models = if self.plan_settings.use_gdtf_symbols {
                            let all = self.source.fixture_models();
                            let mut map = std::collections::HashMap::new();
                            for f in &patch.fixtures {
                                if let Some(g) = &f.gdtf {
                                    if !map.contains_key(g) {
                                        if let Some(m) = all
                                            .get(&(g.clone(), self.render3d.model_quality))
                                            .or_else(|| {
                                                all.get(&(g.clone(), FixtureModelQuality::Standard))
                                            })
                                        {
                                            map.insert(g.clone(), m.clone());
                                        }
                                    }
                                }
                            }
                            map
                        } else {
                            std::collections::HashMap::new()
                        };
                        let mut underlay_lines = Vec::new();
                        for ul in &patch.underlays {
                            if !ul.visible || !crate::underlay::is_cad_vector_path(&ul.path) {
                                continue;
                            }
                            let Some(dxf) = self.underlay.rt.dxf_plan_for(&ul.path) else {
                                continue;
                            };
                            let export_proj = match ul.plane {
                                viz_core::UnderlayPlane::Top => viz_export::PlanProjection::Top,
                                viz_core::UnderlayPlane::Front => viz_export::PlanProjection::Front,
                                viz_core::UnderlayPlane::Side => viz_export::PlanProjection::Side,
                            };
                            for grp in &dxf.layers {
                                if ul.hidden_dxf_layers.contains(&grp.name) {
                                    continue;
                                }
                                let hex = if ul.grayscale {
                                    "#8a909a".to_string()
                                } else if let Some([r, g, b]) = grp.color_rgb {
                                    format!("#{r:02x}{g:02x}{b:02x}")
                                } else {
                                    "#646a74".to_string()
                                };
                                for &(a, b) in &grp.segments {
                                    for (ca, cb) in crate::underlay::filter_segment_crops(
                                        a,
                                        b,
                                        ul.crop,
                                        &ul.exclude_crops,
                                    ) {
                                        let wa = crate::dxf_loader::dxf_point_to_world(ca, ul);
                                        let wb = crate::dxf_loader::dxf_point_to_world(cb, ul);
                                        underlay_lines.push((export_proj, wa, wb, hex.clone()));
                                    }
                                }
                            }
                        }
                        let opts = ExportOptions {
                            paper: self.export.paper,
                            scale: self.export.scale,
                            projection: self.plan_settings.projection,
                            title_block: self.export.title_block.clone(),
                            show_channel: self.plan_settings.show_channel,
                            show_address: self.plan_settings.show_address,
                            show_gel: self.plan_settings.show_gel,
                            show_z_height: self.plan_settings.show_z_height,
                            show_angles: self.plan_settings.show_angles,
                            tilt_convention: self.plan_settings.tilt_convention,
                            show_focus_lines: self.plan_settings.show_focus_lines,
                            show_pipes: self.plan_settings.show_pipes,
                            show_scenery: self.plan_settings.show_scenery,
                            show_drapery: self.plan_settings.show_drapery,
                            show_summary: self.plan_settings.show_summary,
                            gel_cut_list: self.export.gel_cut_list,
                            gdtf_models,
                            underlay_lines,
                        };
                        let fmt = self.export.format;
                        let payload: Vec<u8> = match fmt {
                            ExportFormat::Pdf => {
                                if self.export.all_views {
                                    render_plan_pdf_pages(
                                        &patch,
                                        &scenery,
                                        &opts,
                                        &[
                                            PlanProjection::Top,
                                            PlanProjection::Front,
                                            PlanProjection::Side,
                                        ],
                                    )
                                } else {
                                    render_plan_pdf(&patch, &scenery, &opts)
                                }
                            }
                            ExportFormat::Svg => {
                                render_plan_svg(&patch, &scenery, &opts).into_bytes()
                            }
                        };
                        let ext = match fmt {
                            ExportFormat::Pdf => "pdf",
                            ExportFormat::Svg => "svg",
                        };
                        let suggested =
                            default_export_filename(&self.export.title_block.title, ext);
                        let last_dir = self.export.last_dir.clone();
                        let (tx, rx) = mpsc::channel();
                        self.export.save_rx = Some(rx);
                        self.export.status = None;
                        std::thread::spawn(move || {
                            let mut dialog = rfd::FileDialog::new().set_file_name(&suggested);
                            if let Some(dir) = last_dir {
                                if dir.is_dir() {
                                    dialog = dialog.set_directory(dir);
                                }
                            }
                            dialog = match fmt {
                                ExportFormat::Pdf => dialog.add_filter("PDF document", &["pdf"]),
                                ExportFormat::Svg => dialog.add_filter("SVG vector", &["svg"]),
                            };
                            let result = match dialog.save_file() {
                                Some(mut path) => {
                                    if path.extension().is_none() {
                                        path.set_extension(ext);
                                    }
                                    match std::fs::write(&path, payload) {
                                        Ok(()) => Ok(Some(path)),
                                        Err(e) => Err(e.to_string()),
                                    }
                                }
                                None => Ok(None),
                            };
                            let _ = tx.send(result);
                        });
                    }
                    if ui.button(crate::tr("Close")).clicked() {
                        self.export.open = false;
                    }
                });

                if let Some((ok, msg)) = &self.export.status {
                    let color = if *ok {
                        egui::Color32::from_rgb(80, 200, 120)
                    } else {
                        egui::Color32::from_rgb(220, 90, 90)
                    };
                    ui.colored_label(color, msg);
                }
            });
        self.export.open = open && self.export.open;
    }

    pub(crate) fn black_box_dialog(&mut self, ctx: &egui::Context) {
        if !self.black_box.open {
            return;
        }
        let mut open = self.black_box.open;
        let mut generate = false;
        let patch = self.source.patch();
        let stage_w = patch.stage.width.max(4.0);
        let stage_d = patch.stage.depth.max(4.0);
        egui::Window::new(crate::tr("Black Box Masking Generator"))
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(300.0)
            .show(ctx, |ui| {
                ui.label(format!(
                    "Stage: {:.1} m × {:.1} m (places items on Drapery layer)",
                    stage_w, stage_d
                ));
                ui.add_space(6.0);
                egui::Grid::new("black_box_grid")
                    .num_columns(2)
                    .spacing([8.0, 4.0])
                    .show(ui, |ui| {
                        ui.label(crate::tr("Leg pairs:"));
                        ui.add(
                            egui::DragValue::new(&mut self.black_box.pairs)
                                .speed(0.1)
                                .range(1..=8),
                        );
                        ui.end_row();

                        ui.label(crate::tr("Leg width:"));
                        ui.add(
                            egui::DragValue::new(&mut self.black_box.leg_w)
                                .speed(0.1)
                                .range(0.5..=6.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();

                        ui.label(crate::tr("Trim Z:"));
                        ui.add(
                            egui::DragValue::new(&mut self.black_box.trim_z)
                                .speed(0.1)
                                .range(3.0..=20.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();

                        ui.label(crate::tr("Border drop:"));
                        ui.add(
                            egui::DragValue::new(&mut self.black_box.border_drop)
                                .speed(0.1)
                                .range(0.5..=4.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.checkbox(
                    &mut self.black_box.backdrop,
                    crate::tr("Include Black Backdrop"),
                );
                ui.checkbox(
                    &mut self.black_box.cyc,
                    crate::tr("Include Cyclorama (white)"),
                );
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button(crate::tr("Generate")).clicked() {
                        generate = true;
                    }
                    if ui.button(crate::tr("Cancel")).clicked() {
                        self.black_box.open = false;
                    }
                });
            });
        if generate {
            let half_w = stage_w * 0.5;
            let half_d = stage_d * 0.5;
            let leg_w = self.black_box.leg_w.min(half_w * 0.8);
            let pairs = self.black_box.pairs.clamp(1, 8);
            let y_front = -half_d + 1.0;
            let y_back = (half_d - 1.2).max(y_front + 0.5);
            let mut bb_cmds: Vec<VizCommand> = Vec::new();
            for i in 0..pairs {
                let t = if pairs == 1 {
                    0.5
                } else {
                    i as f32 / (pairs - 1) as f32
                };
                let y = y_front + t * (y_back - y_front);
                let num = i + 1;
                // SL Leg (-X)
                bb_cmds.push(VizCommand::DraperyAdd {
                    name: Some(format!("Leg SL {num}")),
                    kind: Some(viz_core::DraperyKind::Leg),
                    x1: -half_w,
                    y1: y,
                    x2: -half_w + leg_w,
                    y2: y,
                    z_top: Some(self.black_box.trim_z),
                    height: Some(self.black_box.trim_z),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
                // SR Leg (+X)
                bb_cmds.push(VizCommand::DraperyAdd {
                    name: Some(format!("Leg SR {num}")),
                    kind: Some(viz_core::DraperyKind::Leg),
                    x1: half_w - leg_w,
                    y1: y,
                    x2: half_w,
                    y2: y,
                    z_top: Some(self.black_box.trim_z),
                    height: Some(self.black_box.trim_z),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
                // Matching overhead Border just downstage of the leg pair
                bb_cmds.push(VizCommand::DraperyAdd {
                    name: Some(format!("Border {num}")),
                    kind: Some(viz_core::DraperyKind::Border),
                    x1: -half_w,
                    y1: y - 0.15,
                    x2: half_w,
                    y2: y - 0.15,
                    z_top: Some(self.black_box.trim_z + 0.5),
                    height: Some(self.black_box.border_drop),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            if self.black_box.backdrop {
                bb_cmds.push(VizCommand::DraperyAdd {
                    name: Some("Backdrop".into()),
                    kind: Some(viz_core::DraperyKind::Curtain),
                    x1: -half_w,
                    y1: half_d - 0.5,
                    x2: half_w,
                    y2: half_d - 0.5,
                    z_top: Some(self.black_box.trim_z),
                    height: Some(self.black_box.trim_z),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            if self.black_box.cyc {
                bb_cmds.push(VizCommand::DraperyAdd {
                    name: Some("Cyclorama".into()),
                    kind: Some(viz_core::DraperyKind::Cyc),
                    x1: -half_w,
                    y1: half_d - 0.15,
                    x2: half_w,
                    y2: half_d - 0.15,
                    z_top: Some(self.black_box.trim_z),
                    height: Some(self.black_box.trim_z),
                    pleated: Some(false),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#e8e8ec".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            self.send_batch("Black Box Masking Kit", bb_cmds);
            self.plan_settings.show_drapery = true;
            self.black_box.open = false;
        }
        self.black_box.open = open && self.black_box.open;
    }

    pub(crate) fn gel_picker_dialog(&mut self, ctx: &egui::Context) {
        if !self.gel_picker.open {
            return;
        }
        let mut open = self.gel_picker.open;
        let mut chosen_gel: Option<String> = None;
        let mut append_gel: Option<String> = None;
        let mut remove_idx: Option<usize> = None;

        // Shared active gel stack across selection (when all selected share the same gel)
        let shared_gel: Option<String> = {
            let patch = self.source.patch();
            let mut gels = self
                .selection
                .fixtures
                .iter()
                .filter_map(|id| patch.fixtures.iter().find(|f| &f.id == id))
                .map(|f| f.gel.as_str());
            gels.next().and_then(|first| {
                if !first.is_empty() && gels.all(|g| g == first) {
                    Some(first.to_string())
                } else {
                    None
                }
            })
        };

        egui::Window::new(crate::tr("Gel Swatchbook"))
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([380.0, 460.0])
            .min_size([320.0, 300.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.gel_picker.query)
                            .hint_text(crate::tr("Search L201, R80, Congo, Frost…"))
                            .desired_width(220.0),
                    );
                    if !self.gel_picker.query.is_empty() && ui.small_button("×").clicked() {
                        self.gel_picker.query.clear();
                    }
                    if ui
                        .button("Open")
                        .on_hover_text(crate::tr("Clear gel (Open white)"))
                        .clicked()
                    {
                        chosen_gel = Some(String::new());
                    }
                });

                if let Some(ref cur_gel) = shared_gel {
                    ui.add_space(2.0);
                    if let Some(idx) = draw_gel_stack_chips(ui, cur_gel) {
                        remove_idx = Some(idx);
                    }
                    let summary = format_gel_optical_summary(cur_gel);
                    if !summary.is_empty() {
                        ui.label(egui::RichText::new(summary).small().weak());
                    }
                }

                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(
                        &mut self.gel_picker.mfg,
                        "All".to_string(),
                        crate::tr("All"),
                    );
                    for &mfg in GEL_MANUFACTURERS {
                        ui.selectable_value(&mut self.gel_picker.mfg, mfg.to_string(), mfg);
                    }
                });

                let matches = filter_gel_catalog(&self.gel_picker.query, &self.gel_picker.mfg);
                ui.label(
                    egui::RichText::new(format!(
                        "{} gels  (click = replace, + = stack on {} selected)",
                        matches.len(),
                        self.selection.fixtures.len()
                    ))
                    .small()
                    .weak(),
                );
                ui.separator();

                let row_h = 22.0;
                egui::ScrollArea::vertical()
                    .id_salt("gel_picker_scroll")
                    .auto_shrink([false, false])
                    .show_rows(ui, row_h, matches.len(), |ui, row_range| {
                        for gel in &matches[row_range] {
                            ui.horizontal(|ui| {
                                let (rect, _) = ui.allocate_exact_size(
                                    egui::vec2(22.0, 14.0),
                                    egui::Sense::hover(),
                                );
                                let color =
                                    egui::Color32::from_rgb(gel.rgb[0], gel.rgb[1], gel.rgb[2]);
                                ui.painter().rect_filled(rect, 2.0, color);
                                ui.painter().rect_stroke(
                                    rect,
                                    2.0,
                                    egui::Stroke::new(0.8, egui::Color32::from_gray(110)),
                                    egui::StrokeKind::Middle,
                                );
                                if ui
                                    .small_button("+")
                                    .on_hover_text(format!(
                                        "Add {} to gel holder without replacing",
                                        gel.code
                                    ))
                                    .clicked()
                                {
                                    append_gel = Some(gel.code.clone());
                                }
                                let label = format!(
                                    "{} — {}  ({:.0}%)",
                                    gel.code, gel.name, gel.transmission_y
                                );
                                if ui
                                    .selectable_label(self.oip.gel_buf == gel.code, label)
                                    .clicked()
                                {
                                    chosen_gel = Some(gel.code.clone());
                                }
                            });
                        }
                    });
            });

        if chosen_gel.is_some() || append_gel.is_some() || remove_idx.is_some() {
            let patch = self.source.patch();
            let targets: Vec<viz_core::Fixture> = self
                .selection
                .fixtures
                .iter()
                .filter_map(|id| patch.fixtures.iter().find(|f| &f.id == id).cloned())
                .collect();
            if let Some(code) = chosen_gel {
                let cmds: Vec<VizCommand> = targets
                    .iter()
                    .filter_map(|f| self.build_fixture_gel_cmd(f, code.clone()))
                    .collect();
                self.send_batch("Set Gel", cmds);
                self.oip.gel_buf.clone_from(&code);
                self.oip.batch_gel_buf = code;
            } else if let Some(code) = append_gel {
                let mut last_expr = String::new();
                let mut cmds: Vec<VizCommand> = Vec::new();
                for f in &targets {
                    let next = viz_core::gels::append_gel_code(&f.gel, &code);
                    if let Some(cmd) = self.build_fixture_gel_cmd(f, next.clone()) {
                        cmds.push(cmd);
                    }
                    last_expr = next;
                }
                self.send_batch("Append Gel", cmds);
                if targets.len() == 1 || shared_gel.is_some() {
                    self.oip.gel_buf.clone_from(&last_expr);
                    self.oip.batch_gel_buf = last_expr;
                }
            } else if let Some(idx) = remove_idx {
                let mut last_expr = String::new();
                let mut cmds: Vec<VizCommand> = Vec::new();
                for f in &targets {
                    let next = viz_core::gels::remove_gel_at(&f.gel, idx);
                    if let Some(cmd) = self.build_fixture_gel_cmd(f, next.clone()) {
                        cmds.push(cmd);
                    }
                    last_expr = next;
                }
                self.send_batch("Remove Gel", cmds);
                self.oip.gel_buf.clone_from(&last_expr);
                self.oip.batch_gel_buf = last_expr;
            }
        }
        self.gel_picker.open = open;
    }

    pub(crate) fn gel_cut_list_window(&mut self, ctx: &egui::Context) {
        if !self.plan_state.gel_cut_list_open {
            return;
        }
        let mut open = self.plan_state.gel_cut_list_open;
        let patch = self.source.patch();
        if self.plan_state.summary_cache_version != Some(patch.version) {
            self.plan_state.cached_instrument_summary =
                plan_view::build_instrument_summary(&patch.fixtures);
            self.plan_state.cached_gel_cut_list = viz_core::gels::build_gel_cut_list_by_fixture(
                patch
                    .fixtures
                    .iter()
                    .map(|f| (f.name.trim(), f.gel.as_str())),
            );
            self.plan_state.summary_cache_version = Some(patch.version);
        }
        let rows = &self.plan_state.cached_gel_cut_list;
        let total_sheets: usize = rows.iter().map(|r| r.count).sum();

        egui::Window::new(crate::tr("Gel Cut List"))
            .open(&mut open)
            .collapsible(true)
            .resizable(true)
            .default_size([620.0, 420.0])
            .min_size([420.0, 220.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.strong(format!(
                        "{} filters · {total_sheets} sheets to cut",
                        rows.len()
                    ));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui
                            .button("Copy CSV")
                            .on_hover_text(crate::tr(
                                "Copy complete Gel Cut List as CSV to clipboard",
                            ))
                            .clicked()
                        {
                            let mut csv =
                                String::from("Code,Name,Brand,Type,Transmission%,Qty,Fixtures\n");
                            for r in rows {
                                let kind = if r.is_diffusion { "Diffusion" } else { "Color" };
                                let brand = if r.manufacturer.is_empty() {
                                    "Custom"
                                } else {
                                    &r.manufacturer
                                };
                                let y = r
                                    .transmission_y
                                    .map(|v| format!("{v:.0}"))
                                    .unwrap_or_default();
                                let fix = r
                                    .by_fixture
                                    .iter()
                                    .map(|(n, c)| format!("{c}x {n}"))
                                    .collect::<Vec<_>>()
                                    .join("; ");
                                csv.push_str(&format!(
                                    "\"{}\",\"{}\",\"{}\",\"{}\",{},{},\"{}\"\n",
                                    r.code.replace('"', "\"\""),
                                    r.name.replace('"', "\"\""),
                                    brand.replace('"', "\"\""),
                                    kind,
                                    y,
                                    r.count,
                                    fix.replace('"', "\"\""),
                                ));
                            }
                            ui.ctx().copy_text(csv);
                        }
                    });
                });
                ui.separator();

                if rows.is_empty() {
                    ui.label(crate::tr("No gels assigned to fixtures."));
                    return;
                }

                egui::ScrollArea::vertical()
                    .id_salt("gel_cut_list_window_scroll")
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        egui::Grid::new("gel_cut_list_table")
                            .num_columns(7)
                            .striped(true)
                            .spacing([10.0, 4.0])
                            .show(ui, |ui| {
                                for hdr in [
                                    "",
                                    "Code",
                                    "Name",
                                    "Brand",
                                    "Y%",
                                    "Qty",
                                    "Fixtures (by model)",
                                ] {
                                    ui.strong(hdr);
                                }
                                ui.end_row();

                                for r in rows {
                                    let (sw, _) = ui.allocate_exact_size(
                                        egui::vec2(14.0, 12.0),
                                        egui::Sense::hover(),
                                    );
                                    let fill = r.rgb.map_or(egui::Color32::from_gray(80), |rgb| {
                                        egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2])
                                    });
                                    ui.painter().rect_filled(sw, 2.0, fill);
                                    ui.painter().rect_stroke(
                                        sw,
                                        2.0,
                                        egui::Stroke::new(0.8, egui::Color32::from_gray(110)),
                                        egui::StrokeKind::Middle,
                                    );
                                    let code_lbl = if r.is_diffusion {
                                        format!("░ {}", r.code)
                                    } else {
                                        r.code.clone()
                                    };
                                    ui.monospace(code_lbl);
                                    ui.label(&r.name);
                                    ui.label(if r.manufacturer.is_empty() {
                                        "Custom"
                                    } else {
                                        &r.manufacturer
                                    });
                                    ui.monospace(
                                        r.transmission_y.map_or_else(
                                            || "—".to_string(),
                                            |v| format!("{v:.0}%"),
                                        ),
                                    );
                                    ui.monospace(format!("×{}", r.count));
                                    let fix_str = r
                                        .by_fixture
                                        .iter()
                                        .map(|(n, c)| format!("{c}× {n}"))
                                        .collect::<Vec<_>>()
                                        .join(", ");
                                    ui.label(fix_str);
                                    ui.end_row();
                                }
                            });
                    });
            });
        self.plan_state.gel_cut_list_open = open;
    }

    pub(crate) fn symbol_picker_dialog(&mut self, ctx: &egui::Context) {
        if !self.symbol_picker.open
            || self.symbol_picker.pinned
            || !self.view_mode.is_2d()
            || self.plan_settings.tool != PlanTool::Insert
        {
            return;
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            self.symbol_picker.open = false;
            return;
        }
        let patch = self.source.patch();
        let fixture_models = self.source.fixture_models();
        let mut open = self.symbol_picker.open;
        let mut chosen: Option<usize> = None;

        egui::Window::new(crate::tr("Symbol Selector"))
            .open(&mut open)
            .resizable(true)
            .collapsible(false)
            .default_size([580.0, 430.0])
            .min_size([400.0, 280.0])
            .show(ctx, |ui| {
                chosen = show_symbol_picker_contents(
                    ui,
                    &mut self.symbol_picker,
                    patch.version,
                    &patch.catalog,
                    &patch.fixtures,
                    self.insert_catalog_idx,
                    &mut self.plan_state.footprint_cache,
                    &fixture_models,
                    self.render3d.model_quality,
                    self.plan_settings.use_gdtf_symbols,
                    false,
                );
            });

        if let Some(idx) = chosen {
            self.insert_catalog_idx = idx;
            self.plan_state.insert_anchor = None;
            if !self.symbol_picker.pinned {
                open = false;
            }
        }
        self.symbol_picker.open = open;
    }
}

pub(crate) fn default_export_filename(title: &str, ext: &str) -> String {
    let mut slug = String::new();
    let mut prev_sep = false;
    for ch in title.trim().chars() {
        if ch.is_ascii_alphanumeric() {
            slug.push(ch.to_ascii_lowercase());
            prev_sep = false;
        } else if !prev_sep && !slug.is_empty() {
            slug.push('_');
            prev_sep = true;
        }
    }
    let slug = slug.trim_matches('_');
    if slug.is_empty() {
        format!("lighting_plot.{ext}")
    } else {
        format!("{slug}.{ext}")
    }
}
