//! Scaled PDF / SVG & Focus Notes export dialog.

use crate::*;

impl VizApp {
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
                                .selected_text(crate::tr(
                                    self.plan_settings.tilt_convention.short_label(),
                                ))
                                .width(140.0)
                                .show_ui(ui, |ui| {
                                    for c in [
                                        TiltConvention::FromHorizontal,
                                        TiltConvention::FromVertical,
                                    ] {
                                        ui.selectable_value(
                                            &mut self.plan_settings.tilt_convention,
                                            c,
                                            crate::tr(c.short_label()),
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
