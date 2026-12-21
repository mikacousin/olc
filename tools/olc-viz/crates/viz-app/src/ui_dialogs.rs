//! Modal dialogs and floating windows (export, calibration, gel & symbol pickers).

use super::*;

impl VizApp {
    pub(crate) fn underlay_calibrate_dialog(&mut self, ctx: &egui::Context) {
        let Some((p1, p2)) = self.underlay_calib_dialog else {
            return;
        };
        let measured = (p2[0] - p1[0]).hypot(p2[1] - p1[1]);
        let mut open = true;
        let mut apply = false;
        let mut cancel = false;
        egui::Window::new("Calibrate Underlay Scale")
            .collapsible(false)
            .resizable(false)
            .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
            .open(&mut open)
            .show(ctx, |ui| {
                ui.label(format!("Measured on plan: {measured:.2} m"));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label("Real distance:");
                    let r = ui.add(
                        egui::DragValue::new(&mut self.underlay_calib_dist_m)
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
                    ui.label("Axis:");
                    for ax in [
                        CalibrateAxis::Uniform,
                        CalibrateAxis::XOnly,
                        CalibrateAxis::YOnly,
                    ] {
                        ui.selectable_value(&mut self.underlay_calib_axis, ax, ax.label());
                    }
                });
                ui.add_space(6.0);
                ui.horizontal(|ui| {
                    if ui.button("Apply").clicked() {
                        apply = true;
                    }
                    if ui.button("Cancel").clicked() {
                        cancel = true;
                    }
                });
            });
        if apply {
            let patch = self.source.patch();
            if let Some(mut ul) = patch.underlay.clone() {
                let (sx, sy) = calibrate_scale_from_two_points(
                    &ul,
                    p1,
                    p2,
                    self.underlay_calib_dist_m,
                    self.underlay_calib_axis,
                );
                ul.scale_x = sx;
                ul.scale_y = sy;
                self.set_underlay(Some(ul));
            }
            self.underlay_calib_dialog = None;
        } else if cancel || !open {
            self.underlay_calib_dialog = None;
        }
    }

    pub(crate) fn export_svg_dialog(&mut self, ctx: &egui::Context) {
        if let Some(rx) = &self.export_save_rx {
            match rx.try_recv() {
                Ok(Ok(Some(path))) => {
                    if let Some(parent) = path.parent() {
                        if parent.is_dir() {
                            self.export_last_dir = Some(parent.to_path_buf());
                        }
                    }
                    self.export_status = Some((true, format!("Saved: {}", path.display())));
                    self.export_save_rx = None;
                }
                Ok(Ok(None)) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.export_save_rx = None;
                }
                Ok(Err(e)) => {
                    self.export_status = Some((false, format!("Error: {e}")));
                    self.export_save_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        if !self.export_dialog_open {
            return;
        }
        let mut open = self.export_dialog_open;
        egui::Window::new("Export")
            .open(&mut open)
            .collapsible(false)
            .resizable(false)
            .default_width(380.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.export_kind, ExportKind::Plot, "Lighting Plot");
                    ui.selectable_value(
                        &mut self.export_kind,
                        ExportKind::FocusNotes,
                        "Focus Notes",
                    );
                });
                ui.separator();

                if self.export_kind == ExportKind::FocusNotes {
                    egui::Grid::new("export_focus_notes_grid")
                        .num_columns(2)
                        .spacing([10.0, 6.0])
                        .show(ui, |ui| {
                            ui.label("Format:");
                            ui.horizontal(|ui| {
                                ui.selectable_value(
                                    &mut self.focus_notes_format,
                                    FocusNotesFormat::TablePdf,
                                    "Table PDF",
                                );
                                ui.selectable_value(
                                    &mut self.focus_notes_format,
                                    FocusNotesFormat::CardsPdf,
                                    "Cards PDF",
                                );
                                ui.selectable_value(
                                    &mut self.focus_notes_format,
                                    FocusNotesFormat::Csv,
                                    "CSV",
                                );
                            });
                            ui.end_row();

                            ui.label("Group by:");
                            ui.horizontal(|ui| {
                                for g in [
                                    FocusNotesGroupBy::Channel,
                                    FocusNotesGroupBy::Pipe,
                                    FocusNotesGroupBy::FocusPoint,
                                ] {
                                    ui.selectable_value(
                                        &mut self.focus_notes_group_by,
                                        g,
                                        g.label(),
                                    );
                                }
                            });
                            ui.end_row();

                            if self.focus_notes_format == FocusNotesFormat::CardsPdf {
                                ui.label("Mini-plan:");
                                ui.horizontal(|ui| {
                                    for mode in
                                        [CardPlanScale::AutoFitBeam, CardPlanScale::FullStage]
                                    {
                                        ui.selectable_value(
                                            &mut self.focus_notes_card_scale,
                                            mode,
                                            mode.label(),
                                        );
                                    }
                                });
                                ui.end_row();
                            }

                            ui.label("Filter:");
                            ui.vertical(|ui| {
                                ui.checkbox(
                                    &mut self.focus_notes_include_plot,
                                    "Include plot-only fixtures",
                                );
                                ui.checkbox(
                                    &mut self.focus_notes_visible_only,
                                    "Visible layers only",
                                );
                            });
                            ui.end_row();

                            ui.label("Title:");
                            ui.text_edit_singleline(&mut self.export_title_block.title);
                            ui.end_row();

                            ui.label("Venue:");
                            ui.text_edit_singleline(&mut self.export_title_block.venue);
                            ui.end_row();

                            ui.label("Designer:");
                            ui.text_edit_singleline(&mut self.export_title_block.designer);
                            ui.end_row();

                            ui.label("Date:");
                            ui.text_edit_singleline(&mut self.export_title_block.date);
                            ui.end_row();
                        });

                    ui.separator();
                    ui.horizontal(|ui| {
                        let saving = self.export_save_rx.is_some();
                        let save_label = match self.focus_notes_format {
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
                                group_by: self.focus_notes_group_by,
                                card_plan_scale: self.focus_notes_card_scale,
                                include_plot_only: self.focus_notes_include_plot,
                                visible_layers_only: self.focus_notes_visible_only,
                                title: self.export_title_block.title.clone(),
                                venue: self.export_title_block.venue.clone(),
                                designer: self.export_title_block.designer.clone(),
                                date: self.export_title_block.date.clone(),
                            };
                            let fmt = self.focus_notes_format;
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
                            let base_title = if self.export_title_block.title.trim().is_empty() {
                                suffix.to_string()
                            } else {
                                format!("{}-{suffix}", self.export_title_block.title.trim())
                            };
                            let suggested = default_export_filename(&base_title, ext);
                            let last_dir = self.export_last_dir.clone();
                            let (tx, rx) = mpsc::channel();
                            self.export_save_rx = Some(rx);
                            self.export_status = None;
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
                                    FocusNotesFormat::Csv => dialog.add_filter("CSV table", &["csv"]),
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
                            ui.label("Choosing file…");
                        }
                    });
                    if let Some((ok, msg)) = &self.export_status {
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
                        ui.label("Format:");
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut self.export_format, ExportFormat::Pdf, "PDF");
                            ui.selectable_value(&mut self.export_format, ExportFormat::Svg, "SVG");
                        });
                        ui.end_row();

                        if self.export_format == ExportFormat::Pdf {
                            ui.label("Pages:");
                            ui.checkbox(
                                &mut self.export_all_views,
                                "All views (Top + Front + Side)",
                            );
                            ui.end_row();
                        }

                        ui.label("Paper:");
                        ui.horizontal(|ui| {
                            for (p, lbl) in [
                                (Paper::A4, "A4"),
                                (Paper::A3, "A3"),
                                (Paper::A2, "A2"),
                                (Paper::A1, "A1"),
                                (Paper::A0, "A0"),
                            ] {
                                ui.selectable_value(&mut self.export_paper, p, lbl);
                            }
                        });
                        ui.end_row();

                        ui.label("Scale:");
                        ui.horizontal(|ui| {
                            for sc in [
                                ExportScale::Auto,
                                ExportScale::Fixed(25),
                                ExportScale::Fixed(50),
                                ExportScale::Fixed(100),
                                ExportScale::Fixed(200),
                            ] {
                                ui.selectable_value(&mut self.export_scale, sc, sc.label());
                            }
                        });
                        ui.end_row();

                        ui.label("Title:");
                        ui.text_edit_singleline(&mut self.export_title_block.title);
                        ui.end_row();

                        ui.label("Venue:");
                        ui.text_edit_singleline(&mut self.export_title_block.venue);
                        ui.end_row();

                        ui.label("Designer:");
                        ui.text_edit_singleline(&mut self.export_title_block.designer);
                        ui.end_row();

                        ui.label("Date:");
                        ui.text_edit_singleline(&mut self.export_title_block.date);
                        ui.end_row();

                        ui.label("Angles:");
                        ui.horizontal(|ui| {
                            ui.checkbox(&mut self.plan_settings.show_angles, "Show");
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
                        ui.label("Gel Cut List:");
                        let gel_mode_lbl = match self.export_gel_cut_list {
                            GelCutListMode::Auto => "Auto (on plot / dedicated page)",
                            GelCutListMode::DedicatedPage => "Dedicated PDF page",
                            GelCutListMode::Off => "Off",
                        };
                        egui::ComboBox::from_id_salt("export_gel_cut_mode")
                            .selected_text(gel_mode_lbl)
                            .width(210.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut self.export_gel_cut_list,
                                    GelCutListMode::Auto,
                                    "Auto (on plot / dedicated page)",
                                );
                                ui.selectable_value(
                                    &mut self.export_gel_cut_list,
                                    GelCutListMode::DedicatedPage,
                                    "Dedicated PDF page",
                                );
                                ui.selectable_value(
                                    &mut self.export_gel_cut_list,
                                    GelCutListMode::Off,
                                    "Off",
                                );
                            });
                        ui.end_row();
                    });

                ui.separator();
                ui.horizontal(|ui| {
                    let saving = self.export_save_rx.is_some();
                    let save_label = match self.export_format {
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
                                            .get(&(g.clone(), self.model_quality))
                                            .or_else(|| {
                                                all.get(&(
                                                    g.clone(),
                                                    FixtureModelQuality::Standard,
                                                ))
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
                        let opts = ExportOptions {
                            paper: self.export_paper,
                            scale: self.export_scale,
                            projection: self.plan_settings.projection,
                            title_block: self.export_title_block.clone(),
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
                            gel_cut_list: self.export_gel_cut_list,
                            gdtf_models,
                        };
                        let fmt = self.export_format;
                        let payload: Vec<u8> = match fmt {
                            ExportFormat::Pdf => {
                                if self.export_all_views {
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
                            ExportFormat::Svg => render_plan_svg(&patch, &scenery, &opts).into_bytes(),
                        };
                        let ext = match fmt {
                            ExportFormat::Pdf => "pdf",
                            ExportFormat::Svg => "svg",
                        };
                        let suggested = default_export_filename(&self.export_title_block.title, ext);
                        let last_dir = self.export_last_dir.clone();
                        let (tx, rx) = mpsc::channel();
                        self.export_save_rx = Some(rx);
                        self.export_status = None;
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
                    if ui.button("Close").clicked() {
                        self.export_dialog_open = false;
                    }
                });

                if let Some((ok, msg)) = &self.export_status {
                    let color = if *ok {
                        egui::Color32::from_rgb(80, 200, 120)
                    } else {
                        egui::Color32::from_rgb(220, 90, 90)
                    };
                    ui.colored_label(color, msg);
                }
            });
        self.export_dialog_open = open && self.export_dialog_open;
    }

    pub(crate) fn black_box_dialog(&mut self, ctx: &egui::Context) {
        if !self.black_box_open {
            return;
        }
        let mut open = self.black_box_open;
        let mut generate = false;
        let patch = self.source.patch();
        let stage_w = patch.stage.width.max(4.0);
        let stage_d = patch.stage.depth.max(4.0);
        egui::Window::new("Black Box Masking Generator")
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
                        ui.label("Leg pairs:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_pairs)
                                .speed(0.1)
                                .range(1..=8),
                        );
                        ui.end_row();

                        ui.label("Leg width:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_leg_w)
                                .speed(0.1)
                                .range(0.5..=6.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();

                        ui.label("Trim Z:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_trim_z)
                                .speed(0.1)
                                .range(3.0..=20.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();

                        ui.label("Border drop:");
                        ui.add(
                            egui::DragValue::new(&mut self.black_box_border_drop)
                                .speed(0.1)
                                .range(0.5..=4.0)
                                .fixed_decimals(1)
                                .suffix(" m"),
                        );
                        ui.end_row();
                    });
                ui.add_space(4.0);
                ui.checkbox(&mut self.black_box_backdrop, "Include Black Backdrop");
                ui.checkbox(&mut self.black_box_cyc, "Include Cyclorama (white)");
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.button("Generate").clicked() {
                        generate = true;
                    }
                    if ui.button("Cancel").clicked() {
                        self.black_box_open = false;
                    }
                });
            });
        if generate {
            let half_w = stage_w * 0.5;
            let half_d = stage_d * 0.5;
            let leg_w = self.black_box_leg_w.min(half_w * 0.8);
            let pairs = self.black_box_pairs.clamp(1, 8);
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
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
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
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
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
                    z_top: Some(self.black_box_trim_z + 0.5),
                    height: Some(self.black_box_border_drop),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            if self.black_box_backdrop {
                bb_cmds.push(VizCommand::DraperyAdd {
                    name: Some("Backdrop".into()),
                    kind: Some(viz_core::DraperyKind::Curtain),
                    x1: -half_w,
                    y1: half_d - 0.5,
                    x2: half_w,
                    y2: half_d - 0.5,
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
                    pleated: Some(true),
                    pleat_depth: None,
                    opening: None,
                    color: Some("#141418".into()),
                    opacity: Some(1.0),
                    layer: None,
                });
            }
            if self.black_box_cyc {
                bb_cmds.push(VizCommand::DraperyAdd {
                    name: Some("Cyclorama".into()),
                    kind: Some(viz_core::DraperyKind::Cyc),
                    x1: -half_w,
                    y1: half_d - 0.15,
                    x2: half_w,
                    y2: half_d - 0.15,
                    z_top: Some(self.black_box_trim_z),
                    height: Some(self.black_box_trim_z),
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
            self.black_box_open = false;
        }
        self.black_box_open = open && self.black_box_open;
    }

    pub(crate) fn gel_picker_dialog(&mut self, ctx: &egui::Context) {
        if !self.gel_picker_open {
            return;
        }
        let mut open = self.gel_picker_open;
        let mut chosen_gel: Option<String> = None;
        let mut append_gel: Option<String> = None;
        let mut remove_idx: Option<usize> = None;

        // Shared active gel stack across selection (when all selected share the same gel)
        let shared_gel: Option<String> = {
            let patch = self.source.patch();
            let mut gels = self
                .selected_fixtures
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

        egui::Window::new("Gel Swatchbook")
            .open(&mut open)
            .collapsible(false)
            .resizable(true)
            .default_size([380.0, 460.0])
            .min_size([320.0, 300.0])
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(&mut self.gel_picker_query)
                            .hint_text("Search L201, R80, Congo, Frost…")
                            .desired_width(220.0),
                    );
                    if !self.gel_picker_query.is_empty() && ui.small_button("×").clicked() {
                        self.gel_picker_query.clear();
                    }
                    if ui
                        .button("Open")
                        .on_hover_text("Clear gel (Open white)")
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
                    ui.selectable_value(&mut self.gel_picker_mfg, "All".to_string(), "All");
                    for &mfg in GEL_MANUFACTURERS {
                        ui.selectable_value(&mut self.gel_picker_mfg, mfg.to_string(), mfg);
                    }
                });

                let matches = filter_gel_catalog(&self.gel_picker_query, &self.gel_picker_mfg);
                ui.label(
                    egui::RichText::new(format!(
                        "{} gels  (click = replace, + = stack on {} selected)",
                        matches.len(),
                        self.selected_fixtures.len()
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
                                    .selectable_label(self.oip_gel_buf == gel.code, label)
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
                .selected_fixtures
                .iter()
                .filter_map(|id| patch.fixtures.iter().find(|f| &f.id == id).cloned())
                .collect();
            if let Some(code) = chosen_gel {
                let cmds: Vec<VizCommand> = targets
                    .iter()
                    .filter_map(|f| self.build_fixture_gel_cmd(f, code.clone()))
                    .collect();
                self.send_batch("Set Gel", cmds);
                self.oip_gel_buf = code.clone();
                self.batch_gel_buf = code;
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
                    self.oip_gel_buf = last_expr.clone();
                    self.batch_gel_buf = last_expr;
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
                self.oip_gel_buf = last_expr.clone();
                self.batch_gel_buf = last_expr;
            }
        }
        self.gel_picker_open = open;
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
                patch.fixtures.iter().map(|f| (f.name.trim(), f.gel.as_str())),
            );
            self.plan_state.summary_cache_version = Some(patch.version);
        }
        let rows = &self.plan_state.cached_gel_cut_list;
        let total_sheets: usize = rows.iter().map(|r| r.count).sum();

        egui::Window::new("Gel Cut List")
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
                            .on_hover_text("Copy complete Gel Cut List as CSV to clipboard")
                            .clicked()
                        {
                            let mut csv = String::from(
                                "Code,Name,Brand,Type,Transmission%,Qty,Fixtures\n",
                            );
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
                    ui.label("No gels assigned to fixtures.");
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
                                    let fill = r
                                        .rgb
                                        .map(|rgb| egui::Color32::from_rgb(rgb[0], rgb[1], rgb[2]))
                                        .unwrap_or(egui::Color32::from_gray(80));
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
                                        r.transmission_y
                                            .map(|v| format!("{v:.0}%"))
                                            .unwrap_or_else(|| "—".to_string()),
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
            || self.view_mode != ViewMode::Plan2D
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

        egui::Window::new("Symbol Selector")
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
                    self.model_quality,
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
