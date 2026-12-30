//! Live channels view with Flexi filtering and custom-painted intensity cards.

use eframe::egui::{self, Color32, CornerRadius, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;

use crate::theme::DARK;

/// Flexi filter mode for the Live Channels grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveFilter {
    #[default]
    All,
    Active,
    Selected,
}

/// Return channel numbers visible under `filter`.
pub fn filter_channels(core: &CoreApp, filter: LiveFilter) -> Vec<u32> {
    let mut channels = core.available_channels();
    if channels.is_empty() {
        channels = (1..=24).collect();
    }
    let arbitrated = core.arbitrate();

    match filter {
        LiveFilter::All => channels,
        LiveFilter::Active => channels
            .into_iter()
            .filter(|&ch| {
                arbitrated.channels.get(&ch).copied().unwrap_or(0.0) > 0.0
                    || core.live.has_manual(ch)
                    || core.show.park.is_parked(ch)
            })
            .collect(),
        LiveFilter::Selected => core.selection.as_slice().to_vec(),
    }
}

/// Render the Live Channels view with Flexi toolbar and tactile channel cards.
pub fn show_live_channels(ui: &mut egui::Ui, core: &mut CoreApp, filter: &mut LiveFilter) {
    ui.horizontal_wrapped(|ui| {
        for (mode, label) in [
            (LiveFilter::All, "All"),
            (LiveFilter::Active, "Active"),
            (LiveFilter::Selected, "Selected"),
        ] {
            let active = *filter == mode;
            let btn = egui::Button::new(RichText::new(label).color(if active {
                DARK.text_primary
            } else {
                DARK.text_secondary
            }))
            .fill(if active {
                DARK.accent_fill
            } else {
                DARK.bg_control
            });
            if ui.add(btn).clicked() {
                *filter = mode;
            }
        }

        if core.edit_context.is_blind() {
            ui.separator();
            ui.label(
                RichText::new(core.edit_context.badge_label())
                    .monospace()
                    .strong()
                    .color(DARK.selected),
            );
        }

        ui.separator();

        for (label, cmd) in [
            ("FULL", "AT FULL"),
            ("50%", "AT 50"),
            ("OUT", "OUT"),
            ("PARK", "PARK"),
            ("UNPARK", "UNPARK"),
            ("SNEAK", "SNEAK"),
            ("CLEAR", "CLEAR"),
        ] {
            if ui.button(label).clicked() {
                let _ = core.execute(cmd);
            }
        }
    });

    ui.separator();

    let channels = filter_channels(core, *filter);
    if channels.is_empty() {
        ui.label(
            RichText::new("No channels match the current Flexi filter.").color(DARK.text_muted),
        );
        return;
    }

    let arbitrated = core.arbitrate();
    ui.horizontal_wrapped(|ui| {
        for ch in channels {
            let level = arbitrated.channels.get(&ch).copied().unwrap_or(0.0);
            let is_selected = core.selection.contains(ch);
            let is_parked = core.show.park.is_parked(ch);
            let is_manual = core.live.has_manual(ch);

            let border_color = if is_selected {
                DARK.selected
            } else if is_parked {
                DARK.parked
            } else if is_manual {
                DARK.manual
            } else {
                DARK.border_control
            };

            let (rect, resp) =
                ui.allocate_exact_size(Vec2::new(72.0, 96.0), Sense::click_and_drag());

            if resp.clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    core.selection.add([ch]);
                } else {
                    core.selection.select([ch]);
                }
            }

            if resp.dragged() {
                let dy = resp.drag_delta().y;
                if dy.abs() > 0.0 {
                    let base = core.live.intensity(ch).unwrap_or(level);
                    let next = (base - dy / 110.0).clamp(0.0, 1.0);
                    core.live.set_intensity(ch, next);
                }
            }

            let painter = ui.painter();
            painter.rect(
                rect,
                CornerRadius::same(5),
                DARK.bg_card,
                Stroke::new(if is_selected { 2.0 } else { 1.0 }, border_color),
                egui::StrokeKind::Inside,
            );

            // Optional RGB color dot when channel has RGB attributes
            if let Some(attrs) = arbitrated.attributes.get(&ch)
                && (attrs.contains_key("red")
                    || attrs.contains_key("green")
                    || attrs.contains_key("blue"))
            {
                let r = (attrs.get("red").copied().unwrap_or(0.0) * 255.0).round() as u8;
                let g = (attrs.get("green").copied().unwrap_or(0.0) * 255.0).round() as u8;
                let b = (attrs.get("blue").copied().unwrap_or(0.0) * 255.0).round() as u8;
                painter.circle_filled(
                    egui::pos2(rect.right() - 10.0, rect.top() + 12.0),
                    4.0,
                    Color32::from_rgb(r, g, b),
                );
            }

            // Vertical intensity track with subtle 25/50/75% ticks
            let bar_rect = egui::Rect::from_min_max(
                egui::pos2(rect.left() + 10.0, rect.top() + 26.0),
                egui::pos2(rect.right() - 10.0, rect.bottom() - 26.0),
            );
            painter.rect_filled(bar_rect, 3.0, DARK.bg_input);
            for frac in [0.25f32, 0.5, 0.75] {
                let y = bar_rect.bottom() - bar_rect.height() * frac;
                painter.line_segment(
                    [
                        egui::pos2(bar_rect.left() + 2.0, y),
                        egui::pos2(bar_rect.right() - 2.0, y),
                    ],
                    Stroke::new(1.0, DARK.border_subtle),
                );
            }

            if level > 0.0 {
                let fill_h = bar_rect.height() * level.clamp(0.0, 1.0);
                let fill_rect = egui::Rect::from_min_max(
                    egui::pos2(bar_rect.left(), bar_rect.bottom() - fill_h),
                    bar_rect.right_bottom(),
                );
                let fill_color = if is_parked {
                    DARK.parked
                } else if is_manual {
                    DARK.manual
                } else {
                    DARK.tracking_up
                };
                painter.rect_filled(fill_rect, 2.0, fill_color);
            }

            painter.text(
                egui::pos2(rect.left() + 8.0, rect.top() + 12.0),
                egui::Align2::LEFT_CENTER,
                format!("CH {ch}"),
                egui::FontId::monospace(11.5),
                if is_selected {
                    DARK.selected
                } else {
                    DARK.text_primary
                },
            );

            let pct = (level * 100.0).round() as u32;
            painter.text(
                egui::pos2(rect.center().x, rect.bottom() - 13.0),
                egui::Align2::CENTER_CENTER,
                format!("{pct}%"),
                egui::FontId::monospace(11.5),
                if level > 0.0 {
                    DARK.text_primary
                } else {
                    DARK.text_muted
                },
            );

            if is_manual {
                painter.text(
                    egui::pos2(rect.left() + 7.0, rect.bottom() - 13.0),
                    egui::Align2::LEFT_CENTER,
                    "M",
                    egui::FontId::monospace(10.0),
                    DARK.manual,
                );
            }
            if is_parked {
                painter.text(
                    egui::pos2(rect.right() - 7.0, rect.bottom() - 13.0),
                    egui::Align2::RIGHT_CENTER,
                    "P",
                    egui::FontId::monospace(10.0),
                    DARK.parked,
                );
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flexi_filter_selects_active_and_selected_channels() {
        let mut core = CoreApp::default();
        core.execute("1 AT 50").expect("set 1");
        core.execute("2 AT 75").expect("set 2");
        core.execute("2 SNEAK").expect("sneak 2");
        core.selection.select([2]);

        let active = filter_channels(&core, LiveFilter::Active);
        assert_eq!(active, vec![1]);

        let selected = filter_channels(&core, LiveFilter::Selected);
        assert_eq!(selected, vec![2]);
    }
}
