//! Right Object Info Palette (OIP) inspector and optical widgets.

mod annotation;
mod drapery;
mod fixture_batch;
mod fixture_single;
mod focus_point;
mod optical_widgets;
mod pipe;
mod scene_object;

pub(crate) use optical_widgets::{draw_gel_stack_chips, format_gel_optical_summary};

use crate::*;

impl VizApp {
    pub(crate) fn oip_sidebar(&mut self, ui: &mut egui::Ui) {
        let patch = self.source.patch();
        ui.set_max_width(ui.available_width());
        ui.horizontal(|ui| {
            ui.strong(crate::tr("Object Info"));
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui
                    .small_button("×")
                    .on_hover_text(crate::tr("Hide Object Info Palette"))
                    .clicked()
                {
                    self.show_oip_panel = false;
                }
            });
        });
        ui.separator();

        let selected_list: Vec<viz_core::Fixture> = self
            .selection
            .fixtures
            .iter()
            .filter_map(|sel| patch.fixtures.iter().find(|f| f.id == *sel).cloned())
            .collect();
        let oip_active = self.view_mode.is_2d() || self.view_mode.is_3d();

        if selected_list.is_empty()
            && self.selection.pipe_uid.is_none()
            && self.selection.drapery_uid.is_none()
            && self.selection.focus_point_uid.is_none()
            && self.selection.annotation_uid.is_none()
            && self.selection.scene_object_uid.is_none()
        {
            ui.add_space(6.0);
            ui.label(
                egui::RichText::new(crate::tr("No selection"))
                    .italics()
                    .weak(),
            );
            ui.label(
                egui::RichText::new(format!(
                    "{} fixtures · {} pipes · {} focus pts",
                    patch.fixtures.len(),
                    patch.pipes.len(),
                    patch.focus_points.len()
                ))
                .small()
                .weak(),
            );
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new(crate::tr(
                    "Click a fixture, pipe, drapery or focus point to inspect.",
                ))
                .small()
                .weak(),
            );
            return;
        }

        if oip_active && selected_list.is_empty() && self.oip_annotation(ui, &patch) {
            return;
        }
        if oip_active && selected_list.is_empty() && self.oip_focus_point(ui, &patch) {
            return;
        }
        if oip_active && selected_list.is_empty() && !patch.pipes.is_empty() {
            self.oip_pipe(ui, &patch);
        }
        if oip_active && selected_list.is_empty() && self.selection.pipe_uid.is_none() {
            self.oip_drapery(ui, &patch);
        }
        if oip_active
            && selected_list.is_empty()
            && self.selection.pipe_uid.is_none()
            && self.selection.drapery_uid.is_none()
        {
            self.oip_scene_object(ui, &patch);
        }
        if oip_active && selected_list.len() >= 2 {
            self.oip_fixture_batch(ui, &patch, &selected_list);
        } else if oip_active {
            if let Some(f) = selected_list.into_iter().next() {
                self.oip_fixture_single(ui, &patch, f);
            }
        }
    }
}
