//! Ordered channel Groups Direct Select view (`#1..N`, Select, Add, Reverse, Sort).

use eframe::egui::{self, CornerRadius, Margin, RichText, Stroke};
use olc_core::CoreApp;
use olc_show::Group;

use crate::theme::DARK;

/// Transient UI state for the Groups view.
#[derive(Debug, Clone, Default)]
pub struct GroupsViewState {
    pub new_label: String,
}

/// Suggest the next unused group number.
pub fn next_group_number(core: &CoreApp) -> u32 {
    core.show
        .groups
        .iter()
        .map(|(&id, _)| id)
        .max()
        .map_or(1, |m| m + 1)
}

/// Render the Groups Direct Select view.
pub fn show_groups(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut GroupsViewState) {
    let next_id = next_group_number(core);
    ui.horizontal_wrapped(|ui| {
        ui.add(
            egui::TextEdit::singleline(&mut state.new_label)
                .hint_text("Group label")
                .desired_width(140.0),
        );
        if ui.button(format!("Record Group #{next_id}")).clicked() {
            let cmd = if state.new_label.trim().is_empty() {
                format!("RECORD GROUP {next_id}")
            } else {
                format!(
                    "RECORD GROUP {next_id} LABEL \"{}\"",
                    state.new_label.trim().replace('"', "\\\"")
                )
            };
            if core.execute(&cmd).is_ok() {
                state.new_label.clear();
            }
        }
        ui.label(
            RichText::new(format!("({} channel(s) selected)", core.selection.len()))
                .small()
                .color(DARK.text_muted),
        );
    });

    ui.separator();

    let groups: Vec<Group> = core.show.groups.iter().map(|(_, g)| g.clone()).collect();

    if groups.is_empty() {
        ui.label(
            RichText::new("No groups recorded yet. Select channels and click Record Group.")
                .color(DARK.text_muted),
        );
        return;
    }

    ui.horizontal_wrapped(|ui| {
        for grp in groups {
            let ch_preview = if grp.channels.is_empty() {
                "(empty)".to_string()
            } else {
                let mut items: Vec<String> =
                    grp.channels.iter().take(6).map(u32::to_string).collect();
                if grp.channels.len() > 6 {
                    items.push("...".into());
                }
                items.join(", ")
            };

            egui::Frame::new()
                .fill(DARK.bg_card)
                .stroke(Stroke::new(1.0, DARK.border_control))
                .corner_radius(CornerRadius::same(5))
                .inner_margin(Margin::symmetric(8, 6))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new(format!("#{}", grp.index))
                                    .monospace()
                                    .strong()
                                    .color(DARK.accent),
                            );
                            ui.label(RichText::new(&grp.text).strong());
                        });
                        ui.label(
                            RichText::new(ch_preview)
                                .monospace()
                                .small()
                                .color(DARK.text_secondary),
                        );
                        ui.horizontal(|ui| {
                            if ui.small_button("Select").clicked() {
                                core.selection.select(grp.channels.iter().copied());
                            }
                            if ui
                                .small_button("+")
                                .on_hover_text("Add to selection")
                                .clicked()
                            {
                                core.selection.add(grp.channels.iter().copied());
                            }
                            if ui
                                .small_button("Rev")
                                .on_hover_text("Reverse order")
                                .clicked()
                                && let Some(g) = core.show.groups.get_mut(grp.index)
                            {
                                g.reverse();
                            }
                            if ui.small_button("Sort").clicked()
                                && let Some(g) = core.show.groups.get_mut(grp.index)
                            {
                                g.sort();
                            }
                            if ui.small_button("Del").clicked() {
                                core.show.groups.remove(grp.index);
                            }
                        });
                    });
                });
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn suggests_incremented_group_number() {
        let mut core = CoreApp::default();
        assert_eq!(next_group_number(&core), 1);
        core.execute("1 THRU 3").expect("sel");
        core.execute("RECORD GROUP 2 LABEL Wash").expect("rec");
        assert_eq!(next_group_number(&core), 3);
    }
}
