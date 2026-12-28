//! Navigation sidebar tab: fixtures.

use crate::*;

impl VizApp {
    pub(super) fn nav_fixtures(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        ui.horizontal(|ui| {
            let w = (ui.available_width() - 24.0).max(80.0);
            ui.add(
                egui::TextEdit::singleline(&mut self.nav.filter)
                    .hint_text(crate::tr("Filter fixtures…"))
                    .desired_width(w),
            );
            if !self.nav.filter.is_empty() && ui.small_button("×").clicked() {
                self.nav.filter.clear();
            }
        });
        ui.add_space(2.0);
        if self.render3d.focus_mode && self.selection.fixtures.is_empty() {
            ui.colored_label(
                egui::Color32::from_rgb(245, 190, 80),
                "Select a fixture to use Focus 3D",
            );
            ui.separator();
        }
        let unplaced_count = patch.fixtures.iter().filter(|f| !f.placed).count();
        if unplaced_count == 0 && self.nav.fixture_filter != NavFixtureFilter::All {
            self.nav.fixture_filter = NavFixtureFilter::All;
        }
        if unplaced_count > 0 {
            ui.horizontal(|ui| {
                ui.selectable_value(&mut self.nav.fixture_filter, NavFixtureFilter::All, "All");
                ui.selectable_value(
                    &mut self.nav.fixture_filter,
                    NavFixtureFilter::Placed,
                    "Placed",
                );
                ui.selectable_value(
                    &mut self.nav.fixture_filter,
                    NavFixtureFilter::Unplaced,
                    format!("Unplaced ({unplaced_count})"),
                );
            });
            if ui
                .small_button("Auto-layout Grid")
                .on_hover_text(
                    "Place selected (or all) unplaced fixtures in a 0.6 m grid at Z = 5 m",
                )
                .clicked()
            {
                let sel = self.selection.fixtures.clone();
                self.auto_layout_unplaced_fixtures(patch, &sel);
            }
            ui.add_space(2.0);
        }
        let q = self.nav.filter.trim().to_ascii_lowercase();
        let (shift_held, cmd_held) = ui.input(|i| (i.modifiers.shift, i.modifiers.command));
        egui::ScrollArea::vertical()
            .id_salt("nav_fixtures_scroll")
            .show(ui, |ui| {
                if patch.fixtures.is_empty() {
                    ui.label(crate::tr("No fixtures"));
                }
                for (row_idx, f) in patch.fixtures.iter().enumerate() {
                    match self.nav.fixture_filter {
                        NavFixtureFilter::All => {}
                        NavFixtureFilter::Placed if !f.placed => continue,
                        NavFixtureFilter::Unplaced if f.placed => continue,
                        _ => {}
                    }
                    let base_text = match (f.channel, f.patch_part()) {
                        (Some(ch), Some(p)) => format!("#{ch} P{p} {}", f.name),
                        (Some(ch), None) => format!("#{ch} {}", f.name),
                        (None, _) => format!("[Plan] {}", f.name),
                    };
                    let text = if f.placed {
                        base_text
                    } else {
                        format!("{base_text} [unplaced]")
                    };
                    if !q.is_empty() && !text.to_ascii_lowercase().contains(&q) {
                        continue;
                    }
                    let selected = self.selection.fixtures.iter().any(|id| id == &f.id);
                    let rich = if f.placed {
                        egui::RichText::new(text)
                    } else {
                        egui::RichText::new(text).weak()
                    };
                    if ui.selectable_label(selected, rich).clicked() {
                        self.selection.pipe_uid = None;
                        if shift_held {
                            let anchor_idx = self
                                .selection
                                .fixtures
                                .last()
                                .and_then(|last_id| {
                                    patch.fixtures.iter().position(|x| &x.id == last_id)
                                })
                                .unwrap_or(row_idx);
                            let (lo, hi) = if anchor_idx <= row_idx {
                                (anchor_idx, row_idx)
                            } else {
                                (row_idx, anchor_idx)
                            };
                            for item in &patch.fixtures[lo..=hi] {
                                if !self.selection.fixtures.contains(&item.id) {
                                    self.selection.fixtures.push(item.id.clone());
                                }
                            }
                        } else if cmd_held {
                            if let Some(pos) =
                                self.selection.fixtures.iter().position(|id| id == &f.id)
                            {
                                self.selection.fixtures.remove(pos);
                            } else {
                                self.selection.fixtures.push(f.id.clone());
                            }
                        } else if selected && self.selection.fixtures.len() == 1 {
                            self.selection.fixtures.clear();
                        } else {
                            self.selection.fixtures.clear();
                            self.selection.fixtures.push(f.id.clone());
                        }
                        self.oip.synced_id = None;
                    }
                }
            });
    }
}
