//! Black Box generator, Gel Swatchbook, Gel Cut List, and Symbol Picker dialogs.

use crate::*;

impl VizApp {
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
