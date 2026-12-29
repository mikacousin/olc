//! Navigation sidebar tab: pipes.

use crate::*;

impl VizApp {
    pub(super) fn nav_pipes(
        &mut self,
        ui: &mut egui::Ui,
        patch: &viz_core::Patch,
        auto_pipes: &[plan_view::DetectedPipe],
    ) {
        ui.horizontal(|ui| {
            if ui
                .small_button("+ Add Pipe")
                .on_hover_text(crate::tr("Activate interactive pipe placement tool (P)"))
                .clicked()
            {
                self.view_mode = ViewMode::Plan2D;
                self.activate_insert_pipe_tool();
            }
            if !auto_pipes.is_empty()
                && ui
                    .small_button("Convert all")
                    .on_hover_text("Convert all auto-detected pipes into editable explicit pipes")
                    .clicked()
            {
                let base = patch.pipes.len();
                for (idx, dp) in auto_pipes.iter().enumerate() {
                    self.source.send_command(VizCommand::PipeAdd {
                        name: Some(format!("LX {}", base + idx + 1)),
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
        });
        ui.add_space(2.0);
        egui::ScrollArea::vertical()
            .id_salt("nav_pipes_scroll")
            .show(ui, |ui| {
                if patch.pipes.is_empty() && auto_pipes.is_empty() {
                    ui.weak("No pipes");
                }
                for p in &patch.pipes {
                    let is_sel = self.selection.pipe_uid.as_deref() == Some(p.uid.as_str());
                    let lbl = format!(
                        "[{}] {}  (Y={:.1}m, Z={:.2}m)",
                        p.kind.short_badge(),
                        p.name,
                        p.y,
                        p.z
                    );
                    if ui.selectable_label(is_sel, lbl).clicked() {
                        self.selection.fixtures.clear();
                        self.selection.pipe_uid = Some(p.uid.clone());
                        self.oip.pipe_synced_uid = None;
                        self.oip.synced_id = None;
                    }
                }
                if !auto_pipes.is_empty() {
                    if !patch.pipes.is_empty() {
                        ui.separator();
                    }
                    ui.weak(format!("Auto-detected ({})", auto_pipes.len()));
                    for (idx, dp) in auto_pipes.iter().enumerate() {
                        ui.horizontal(|ui| {
                            let lbl = format!(
                                "Auto #{}  (Y={:.1}m, Z={:.2}m · {} fix)",
                                idx + 1,
                                dp.y,
                                dp.z,
                                dp.count
                            );
                            if ui
                                .selectable_label(false, lbl)
                                .on_hover_text(crate::tr(
                                    "Click to select fixtures on this auto pipe",
                                ))
                                .clicked()
                            {
                                self.selection.pipe_uid = None;
                                self.selection.fixtures =
                                    plan_view::fixtures_on_detected_pipe(patch, dp);
                                self.oip.synced_id = None;
                            }
                            if ui
                                .small_button("Convert")
                                .on_hover_text(
                                    "Convert to an editable explicit pipe saved in the show",
                                )
                                .clicked()
                            {
                                self.source.send_command(VizCommand::PipeAdd {
                                    name: Some(format!("LX {}", patch.pipes.len() + idx + 1)),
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
                        });
                    }
                }
            });
    }
}
