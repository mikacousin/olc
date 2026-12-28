//! Navigation sidebar tab: drapery.

use crate::*;

impl VizApp {
    pub(super) fn nav_drapery(&mut self, ui: &mut egui::Ui, patch: &viz_core::Patch) {
        ui.horizontal(|ui| {
            if ui
                .small_button("+ Add Drapery")
                .on_hover_text(crate::tr("Activate interactive drapery placement tool (D)"))
                .clicked()
            {
                self.view_mode = ViewMode::Plan2D;
                self.activate_insert_drapery_tool();
            }
            if ui
                .small_button("Black Box…")
                .on_hover_text(crate::tr(
                    "Generate symmetric legs, borders & backdrop/cyc kit",
                ))
                .clicked()
            {
                self.black_box.open = true;
            }
        });
        ui.add_space(2.0);
        let mut sorted_drapes: Vec<&viz_core::Drapery> = patch.draperies.iter().collect();
        sorted_drapes.sort_by(|a, b| {
            let rank = |k: viz_core::DraperyKind| match k {
                viz_core::DraperyKind::Leg => 0u8,
                viz_core::DraperyKind::Border => 1,
                viz_core::DraperyKind::Curtain => 2,
                viz_core::DraperyKind::Cyc => 3,
                viz_core::DraperyKind::Scrim => 4,
            };
            rank(a.kind).cmp(&rank(b.kind)).then_with(|| {
                a.name
                    .to_ascii_lowercase()
                    .cmp(&b.name.to_ascii_lowercase())
            })
        });
        let mut delete_uid: Option<String> = None;
        egui::ScrollArea::vertical()
            .id_salt("nav_drapery_scroll")
            .show(ui, |ui| {
                if sorted_drapes.is_empty() {
                    ui.weak("No drapery");
                }
                for d in sorted_drapes {
                    let is_sel = self.selection.drapery_uid.as_deref() == Some(d.uid.as_str());
                    ui.horizontal(|ui| {
                        let rgb = viz_render::math::parse_hex_color(&d.color);
                        let swatch = egui::Color32::from_rgb(
                            (rgb[0] * 255.0) as u8,
                            (rgb[1] * 255.0) as u8,
                            (rgb[2] * 255.0) as u8,
                        );
                        let (sr, _) =
                            ui.allocate_exact_size(egui::vec2(10.0, 10.0), egui::Sense::hover());
                        ui.painter().rect(
                            sr,
                            2.0,
                            swatch,
                            egui::Stroke::new(0.8, ui.visuals().weak_text_color()),
                            egui::StrokeKind::Inside,
                        );
                        let display = if d.name.trim().is_empty() {
                            d.kind.label().to_string()
                        } else {
                            d.name.clone()
                        };
                        let lbl = format!(
                            "{}  ({:.1}×{:.1}m · Z={:.1}m)",
                            display,
                            d.length(),
                            d.height,
                            d.z_top
                        );
                        let avail = (ui.available_width() - 22.0).max(80.0);
                        ui.allocate_ui_with_layout(
                            egui::vec2(avail, 18.0),
                            egui::Layout::left_to_right(egui::Align::Center),
                            |ui| {
                                if ui
                                    .selectable_label(is_sel, lbl)
                                    .on_hover_text(format!(
                                        "{} · Layer: {}",
                                        d.kind.label(),
                                        d.effective_layer()
                                    ))
                                    .clicked()
                                {
                                    self.selection.fixtures.clear();
                                    self.selection.pipe_uid = None;
                                    self.selection.drapery_uid = Some(d.uid.clone());
                                    self.oip.drapery_synced_uid = None;
                                    self.oip.synced_id = None;
                                }
                            },
                        );
                        if ui
                            .small_button("×")
                            .on_hover_text(crate::tr("Delete drapery"))
                            .clicked()
                        {
                            delete_uid = Some(d.uid.clone());
                        }
                    });
                }
            });
        if let Some(uid) = delete_uid {
            self.source.apply_drapery_delete_local(&uid);
            self.source
                .send_command(VizCommand::DraperyDelete { uid: uid.clone() });
            if self.selection.drapery_uid.as_deref() == Some(uid.as_str()) {
                self.selection.drapery_uid = None;
                self.oip.drapery_synced_uid = None;
            }
        }
    }
}
