//! Saved DWG catalog mappings manager dialog.

use crate::*;

impl VizApp {
    pub(crate) fn dwg_mappings_manager_dialog(&mut self, ctx: &egui::Context) {
        let Some(mut dlg) = self.underlay.dwg_mappings_dialog.take() else {
            return;
        };
        let patch = self.source.patch();
        let mut open = true;
        let mut close_now = false;
        let mut changed = false;

        if let Some(rx) = self.underlay.dwg_mappings_io_rx.take() {
            match rx.try_recv() {
                Ok(DwgMappingsIoResult::Imported(imported)) => {
                    let n = imported.by_name.len() + imported.by_shape.len();
                    dlg.mappings.merge_from(imported);
                    dlg.status_msg = format!("Imported {n} mapping(s).");
                    changed = true;
                }
                Ok(DwgMappingsIoResult::Exported(Ok(path))) => {
                    dlg.status_msg = format!("Exported to {}", path.display());
                }
                Ok(DwgMappingsIoResult::Exported(Err(e))) => {
                    dlg.status_msg = format!("Export failed: {e}");
                }
                Ok(DwgMappingsIoResult::Cancelled) | Err(mpsc::TryRecvError::Disconnected) => {}
                Err(mpsc::TryRecvError::Empty) => {
                    self.underlay.dwg_mappings_io_rx = Some(rx);
                    ctx.request_repaint_after(std::time::Duration::from_millis(100));
                }
            }
        }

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
                    if ui.button(crate::tr("Import JSON…")).clicked()
                        && self.underlay.dwg_mappings_io_rx.is_none()
                    {
                        let (tx, rx) = mpsc::channel();
                        self.underlay.dwg_mappings_io_rx = Some(rx);
                        let repaint_ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let res = match rfd::FileDialog::new()
                                .add_filter("JSON", &["json"])
                                .pick_file()
                            {
                                Some(path) => DwgMappingsIoResult::Imported(
                                    crate::dwg_rules::UserCatalogMappings::load_from_path(&path),
                                ),
                                None => DwgMappingsIoResult::Cancelled,
                            };
                            let _ = tx.send(res);
                            repaint_ctx.request_repaint();
                        });
                    }
                    if ui.button(crate::tr("Export JSON…")).clicked()
                        && self.underlay.dwg_mappings_io_rx.is_none()
                    {
                        let mappings_snapshot = dlg.mappings.clone();
                        let (tx, rx) = mpsc::channel();
                        self.underlay.dwg_mappings_io_rx = Some(rx);
                        let repaint_ctx = ctx.clone();
                        std::thread::spawn(move || {
                            let res = match rfd::FileDialog::new()
                                .set_file_name("dwg_mappings.json")
                                .add_filter("JSON", &["json"])
                                .save_file()
                            {
                                Some(path) => DwgMappingsIoResult::Exported(
                                    mappings_snapshot
                                        .save_to_path(&path)
                                        .map(|()| path)
                                        .map_err(|e| e.to_string()),
                                ),
                                None => DwgMappingsIoResult::Cancelled,
                            };
                            let _ = tx.send(res);
                            repaint_ctx.request_repaint();
                        });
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
}
