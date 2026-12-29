//! Left Navigation sidebar (Fixtures, Pipes, Drapery, Scene, Focus Points, Layers).

mod drapery;
mod fixtures;
mod focus_points;
mod layers;
mod pipes;
mod scene;

use crate::*;

impl VizApp {
    pub(crate) fn navigation_sidebar(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();
        ui.horizontal(|ui| {
            ui.strong(crate::tr("Navigation"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text(crate::tr("Hide Navigation panel"))
                    .clicked()
                {
                    self.show_nav_panel = false;
                }
                if self.nav.tab == NavTab::Fixtures {
                    if !self.selection.fixtures.is_empty()
                        && ui
                            .small_button("None")
                            .on_hover_text(crate::tr("Clear selection (Esc)"))
                            .clicked()
                    {
                        self.selection.fixtures.clear();
                        self.oip.synced_id = None;
                    }
                    if !patch.fixtures.is_empty()
                        && ui
                            .small_button("All")
                            .on_hover_text(crate::tr("Select all interactive fixtures (Ctrl+A)"))
                            .clicked()
                    {
                        self.selection.fixtures = patch
                            .fixtures
                            .iter()
                            .filter(|f| {
                                patch
                                    .resolve_layer(
                                        f.effective_layer(),
                                        &self.plan_settings.active_layer,
                                        self.plan_settings.layer_options,
                                    )
                                    .interactive
                            })
                            .map(|f| f.id.clone())
                            .collect();
                        self.selection.pipe_uid = None;
                        self.oip.synced_id = None;
                    }
                }
            });
        });

        let layers = patch.effective_layers();
        let auto_pipes: Vec<plan_view::DetectedPipe> =
            self.plan_state.uncovered_auto_pipes_cached(&patch).to_vec();
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 3.0;
            // 1. Fixtures (lamp silhouette)
            if ui_widgets::nav_icon_tab(
                ui,
                self.nav.tab == NavTab::Fixtures,
                patch.fixtures.len(),
                &format!("Fixtures ({})", patch.fixtures.len()),
                &|p, r, c| {
                    let s = egui::Stroke::new(1.4, c);
                    let top = egui::pos2(r.center().x, r.top() + 1.0);
                    let bot_l = egui::pos2(r.left() + 2.0, r.bottom() - 2.0);
                    let bot_r = egui::pos2(r.right() - 2.0, r.bottom() - 2.0);
                    p.add(egui::Shape::closed_line(vec![top, bot_l, bot_r], s));
                },
            ) {
                self.nav.tab = NavTab::Fixtures;
            }
            // 2. Rigging / Pipes (truss bar)
            let rig_count = patch.pipes.len() + auto_pipes.len();
            if ui_widgets::nav_icon_tab(
                ui,
                self.nav.tab == NavTab::Pipes,
                rig_count,
                &format!("Rigging / Pipes ({rig_count})"),
                &|p, r, c| {
                    let s = egui::Stroke::new(1.4, c);
                    let y0 = r.top() + 4.0;
                    let y1 = r.bottom() - 4.0;
                    p.line_segment([egui::pos2(r.left(), y0), egui::pos2(r.right(), y0)], s);
                    p.line_segment([egui::pos2(r.left(), y1), egui::pos2(r.right(), y1)], s);
                    p.line_segment(
                        [egui::pos2(r.left() + 2.0, y0), egui::pos2(r.center().x, y1)],
                        s,
                    );
                    p.line_segment(
                        [
                            egui::pos2(r.center().x, y1),
                            egui::pos2(r.right() - 2.0, y0),
                        ],
                        s,
                    );
                },
            ) {
                self.nav.tab = NavTab::Pipes;
            }
            // 3. Drapery (curtain folds)
            if ui_widgets::nav_icon_tab(
                ui,
                self.nav.tab == NavTab::Drapery,
                patch.draperies.len(),
                &format!("Drapery ({})", patch.draperies.len()),
                &|p, r, c| {
                    let s = egui::Stroke::new(1.4, c);
                    p.rect_stroke(
                        r.shrink2(egui::vec2(1.0, 1.5)),
                        1.0,
                        s,
                        egui::StrokeKind::Inside,
                    );
                    p.line_segment(
                        [
                            egui::pos2(r.center().x - 2.5, r.top() + 1.5),
                            egui::pos2(r.center().x - 2.5, r.bottom() - 1.5),
                        ],
                        s,
                    );
                    p.line_segment(
                        [
                            egui::pos2(r.center().x + 2.5, r.top() + 1.5),
                            egui::pos2(r.center().x + 2.5, r.bottom() - 1.5),
                        ],
                        s,
                    );
                },
            ) {
                self.nav.tab = NavTab::Drapery;
            }
            // 4. Scene (3D box)
            if ui_widgets::nav_icon_tab(
                ui,
                self.nav.tab == NavTab::Scene,
                patch.scene_objects.len(),
                &format!("Scene Objects ({})", patch.scene_objects.len()),
                &|p, r, c| {
                    let s = egui::Stroke::new(1.3, c);
                    let cx = r.center().x;
                    let cy = r.center().y;
                    let dx = r.width() * 0.42;
                    let dy = r.height() * 0.25;
                    let top = egui::pos2(cx, r.top() + 1.0);
                    let tl = egui::pos2(cx - dx, cy - dy * 0.4);
                    let tr = egui::pos2(cx + dx, cy - dy * 0.4);
                    let mid = egui::pos2(cx, cy + dy * 0.4);
                    let bl = egui::pos2(cx - dx, r.bottom() - 2.0);
                    let br = egui::pos2(cx + dx, r.bottom() - 2.0);
                    let bot = egui::pos2(cx, r.bottom() - 0.5);
                    p.add(egui::Shape::closed_line(vec![top, tr, br, bot, bl, tl], s));
                    p.line_segment([tl, mid], s);
                    p.line_segment([tr, mid], s);
                    p.line_segment([mid, bot], s);
                },
            ) {
                self.nav.tab = NavTab::Scene;
            }
            // 5. Focus Points (crosshair)
            if ui_widgets::nav_icon_tab(
                ui,
                self.nav.tab == NavTab::FocusPoints,
                patch.focus_points.len(),
                &format!("Focus Points ({})", patch.focus_points.len()),
                &|p, r, c| {
                    let s = egui::Stroke::new(1.4, c);
                    p.circle_stroke(r.center(), r.width().min(r.height()) * 0.36, s);
                    p.line_segment(
                        [
                            egui::pos2(r.center().x, r.top()),
                            egui::pos2(r.center().x, r.bottom()),
                        ],
                        s,
                    );
                    p.line_segment(
                        [
                            egui::pos2(r.left(), r.center().y),
                            egui::pos2(r.right(), r.center().y),
                        ],
                        s,
                    );
                },
            ) {
                self.nav.tab = NavTab::FocusPoints;
            }
            // 6. Layers (stacked diamonds)
            if ui_widgets::nav_icon_tab(
                ui,
                self.nav.tab == NavTab::Layers,
                layers.len(),
                &format!("Layers ({})", layers.len()),
                &|p, r, c| {
                    let s = egui::Stroke::new(1.3, c);
                    let cx = r.center().x;
                    let dx = r.width() * 0.45;
                    for y in [r.top() + 3.5, r.center().y + 1.0, r.bottom() - 2.5] {
                        p.line_segment([egui::pos2(cx - dx, y), egui::pos2(cx, y - 2.5)], s);
                        p.line_segment([egui::pos2(cx, y - 2.5), egui::pos2(cx + dx, y)], s);
                        p.line_segment([egui::pos2(cx - dx, y), egui::pos2(cx, y + 2.5)], s);
                        p.line_segment([egui::pos2(cx, y + 2.5), egui::pos2(cx + dx, y)], s);
                    }
                },
            ) {
                self.nav.tab = NavTab::Layers;
            }
        });
        let active_tab_title = match self.nav.tab {
            NavTab::Fixtures => format!("Fixtures ({})", patch.fixtures.len()),
            NavTab::Pipes => format!("Rigging & Pipes ({})", patch.pipes.len() + auto_pipes.len()),
            NavTab::Drapery => format!("Drapery ({})", patch.draperies.len()),
            NavTab::Scene => format!("Scene Objects ({})", patch.scene_objects.len()),
            NavTab::FocusPoints => format!("Focus Points ({})", patch.focus_points.len()),
            NavTab::Layers => format!("Layers ({})", layers.len()),
        };
        ui.label(
            egui::RichText::new(active_tab_title)
                .size(11.0)
                .strong()
                .color(theme::DARK.text_secondary),
        );
        ui.separator();

        match self.nav.tab {
            NavTab::Fixtures => self.nav_fixtures(ui, &patch),
            NavTab::Pipes => self.nav_pipes(ui, &patch, &auto_pipes),
            NavTab::Drapery => self.nav_drapery(ui, &patch),
            NavTab::Scene => self.nav_scene(ui, &patch),
            NavTab::FocusPoints => self.nav_focus_points(ui, &patch),
            NavTab::Layers => self.nav_layers(ui, &patch, &layers),
        }
    }
}
