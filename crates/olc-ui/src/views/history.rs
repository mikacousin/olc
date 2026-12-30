//! Undo/Redo history inspector panel with click-to-step navigation.

use eframe::egui::{self, RichText, Vec2};
use olc_core::CoreApp;
use olc_i18n::tr;

use crate::theme::DARK;

/// Render the Undo/Redo history stack panel.
pub fn show_history(ui: &mut egui::Ui, core: &mut CoreApp) {
    let undo_count = core.history_undo_descriptions().len();
    let redo_count = core.history_redo_descriptions().len();

    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr("Undo History"))
                .strong()
                .color(DARK.text_primary),
        );
        ui.separator();
        if ui
            .add_enabled(
                core.can_undo(),
                egui::Button::new(format!("{} ({undo_count})", tr("Undo"))),
            )
            .clicked()
        {
            core.undo();
        }
        if ui
            .add_enabled(
                core.can_redo(),
                egui::Button::new(format!("{} ({redo_count})", tr("Redo"))),
            )
            .clicked()
        {
            core.redo();
        }
    });
    ui.separator();

    let undo_list: Vec<String> = core
        .history_undo_descriptions()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let redo_list: Vec<String> = core
        .history_redo_descriptions()
        .into_iter()
        .map(str::to_owned)
        .collect();

    if undo_list.is_empty() && redo_list.is_empty() {
        ui.label(RichText::new("No recorded actions yet.").color(DARK.text_secondary));
        return;
    }

    let mut steps_to_undo: usize = 0;
    let mut steps_to_redo: usize = 0;

    egui::ScrollArea::vertical().show(ui, |ui| {
        if !redo_list.is_empty() {
            ui.label(
                RichText::new("Redo Stack")
                    .small()
                    .strong()
                    .color(DARK.text_secondary),
            );
            for (idx, desc) in redo_list.iter().enumerate().rev() {
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("↷ {desc}")).color(DARK.text_secondary),
                        )
                        .min_size(Vec2::new(ui.available_width(), 22.0))
                        .fill(DARK.bg_panel),
                    )
                    .clicked()
                {
                    steps_to_redo = idx + 1;
                }
            }
            ui.add_space(6.0);
        }

        if !undo_list.is_empty() {
            ui.label(
                RichText::new("Undo Stack (newest first)")
                    .small()
                    .strong()
                    .color(DARK.accent),
            );
            for (idx, desc) in undo_list.iter().enumerate() {
                let prefix = if idx == 0 { "● " } else { "  " };
                if ui
                    .add(
                        egui::Button::new(
                            RichText::new(format!("{prefix}{desc}")).color(DARK.text_primary),
                        )
                        .min_size(Vec2::new(ui.available_width(), 22.0))
                        .fill(DARK.bg_card),
                    )
                    .clicked()
                {
                    steps_to_undo = idx + 1;
                }
            }
        }
    });

    for _ in 0..steps_to_undo {
        core.undo();
    }
    for _ in 0..steps_to_redo {
        core.redo();
    }
}
