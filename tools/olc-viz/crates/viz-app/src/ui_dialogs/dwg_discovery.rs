//! DWG/DXF fixture & rigging discovery wizard dialog.

use super::draw_symbol_preview;
use crate::*;

impl VizApp {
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
}
