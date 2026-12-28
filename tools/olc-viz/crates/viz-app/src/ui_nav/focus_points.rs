//! Navigation sidebar tab: focus_points.

use crate::*;

impl VizApp {
    pub(super) fn nav_focus_points(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        ui.horizontal(|ui| {
            if ui
                .small_button("+ Add Focus Point")
                .on_hover_text(crate::tr(
                    "Activate Focus tool in + New Focus Point placement mode",
                ))
                .clicked()
            {
                self.view_mode = ViewMode::Plan2D;
                self.select_plan_tool(PlanTool::Focus);
                self.plan_state.focus_create_mode = true;
            }
        });
        ui.add_space(2.0);
        let mut sorted_fps: Vec<&viz_core::FocusPoint> = patch.focus_points.iter().collect();
        sorted_fps.sort_by(|a, b| {
            a.name
                .to_ascii_lowercase()
                .cmp(&b.name.to_ascii_lowercase())
        });
        let mut delete_uid: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("nav_focus_points_scroll")
            .show(ui, |ui| {
                if sorted_fps.is_empty() {
                    ui.weak("No named focus points");
                }
                for fp in sorted_fps {
                    let is_sel = self.selection.focus_point_uid.as_deref() == Some(fp.uid.as_str());
                    let linked_cnt = patch
                        .fixtures
                        .iter()
                        .filter(|f| f.focus_point_uid == fp.uid)
                        .count();
                    ui.horizontal(|ui| {
                        let rgb = viz_render::math::parse_hex_color(&fp.color);
                        let swatch = egui::Color32::from_rgb(
                            (rgb[0] * 255.0) as u8,
                            (rgb[1] * 255.0) as u8,
                            (rgb[2] * 255.0) as u8,
                        );
                        let (sr, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().circle_filled(sr.center(), 4.5, swatch);
                        let lbl = format!("{}  (Z={:.1}m · {} fix)", fp.name, fp.z, linked_cnt);
                        let avail = (ui.available_width() - 22.0).max(80.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(avail, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                if ui
                                    .selectable_label(is_sel, lbl)
                                    .on_hover_text(format!(
                                        "({:.2}, {:.2}, {:.2}) m · Layer: {}",
                                        fp.x,
                                        fp.y,
                                        fp.z,
                                        fp.effective_layer()
                                    ))
                                    .clicked()
                                {
                                    self.selection.fixtures.clear();
                                    self.selection.pipe_uid = None;
                                    self.selection.drapery_uid = None;
                                    self.selection.focus_point_uid = Some(fp.uid.clone());
                                    self.oip.fp_synced_uid = None;
                                    self.oip.synced_id = None;
                                }
                            },
                        );
                        if ui
                            .small_button("×")
                            .on_hover_text(crate::tr(
                                "Delete focus point (detaches linked fixtures)",
                            ))
                            .clicked()
                        {
                            delete_uid = Some(fp.uid.clone());
                        }
                    });
                }
            });
        if let Some(uid) = delete_uid {
            self.source.apply_focus_point_delete_local(&uid);
            self.source
                .send_command(VizCommand::FocusPointDelete { uid: uid.clone() });
            if self.selection.focus_point_uid.as_deref() == Some(uid.as_str()) {
                self.selection.focus_point_uid = None;
                self.oip.fp_synced_uid = None;
            }
        }
    }
}
