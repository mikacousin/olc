//! Reusable Craft-style custom `egui` widgets for `olc-viz`.

use std::ops::RangeInclusive;

use eframe::egui::{self, Color32, CornerRadius, Margin, Sense, Stroke, Vec2};

use crate::theme::DARK;

/// Clamp a 2D/3D split ratio to a safe `[0.2, 0.8]` range.
pub fn clamp_split_ratio(ratio: f32) -> f32 {
    if !ratio.is_finite() {
        return 0.5;
    }
    ratio.clamp(0.2, 0.8)
}

/// Thin 2 px slider with accent fill, hollow circular thumb, and monospace readout.
pub fn thin_slider(
    ui: &mut egui::Ui,
    value: &mut f32,
    range: RangeInclusive<f32>,
    track_width: f32,
) -> egui::Response {
    let min = *range.start();
    let max = *range.end();
    let span = (max - min).max(1e-6);

    let mut response = ui
        .horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 6.0;
            let (rect, mut resp) = ui.allocate_exact_size(
                Vec2::new(track_width.max(40.0), 18.0),
                Sense::click_and_drag(),
            );

            if resp.dragged() || resp.clicked() {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let t = ((pos.x - (rect.left() + 5.0)) / (rect.width() - 10.0).max(1.0))
                        .clamp(0.0, 1.0);
                    let next = min + t * span;
                    if (next - *value).abs() > 1e-5 {
                        *value = next;
                        resp.mark_changed();
                    }
                }
            }

            let t = ((*value - min) / span).clamp(0.0, 1.0);
            let y = rect.center().y;
            let x0 = rect.left() + 5.0;
            let x1 = rect.right() - 5.0;
            let thumb_x = egui::lerp(x0..=x1, t);

            let painter = ui.painter();
            painter.line_segment(
                [egui::pos2(x0, y), egui::pos2(x1, y)],
                Stroke::new(2.0, DARK.border_control),
            );
            if thumb_x > x0 {
                painter.line_segment(
                    [egui::pos2(x0, y), egui::pos2(thumb_x, y)],
                    Stroke::new(2.0, DARK.accent),
                );
            }
            let thumb_r = if resp.hovered() || resp.dragged() {
                5.0
            } else {
                4.2
            };
            let thumb_stroke = if resp.hovered() || resp.dragged() {
                Stroke::new(1.6, Color32::WHITE)
            } else {
                Stroke::new(1.5, DARK.accent)
            };
            painter.circle(
                egui::pos2(thumb_x, y),
                thumb_r,
                DARK.bg_window,
                thumb_stroke,
            );

            ui.label(
                egui::RichText::new(format!("{:.2}", *value))
                    .monospace()
                    .size(11.0)
                    .color(DARK.text_secondary),
            );

            resp
        })
        .inner;

    if response.double_clicked() {
        let mid = ((min + max) * 0.5).clamp(min, max);
        if (mid - *value).abs() > 1e-5 {
            *value = mid;
            response.mark_changed();
        }
    }
    response
}

/// Crisp segmented button for view mode / tool mode switchers.
pub fn segmented_value<T: PartialEq>(
    ui: &mut egui::Ui,
    current: &mut T,
    value: T,
    label: &str,
) -> egui::Response {
    let selected = *current == value;
    let text_color = if selected {
        Color32::WHITE
    } else {
        DARK.text_secondary
    };
    let fill = if selected {
        DARK.accent_fill
    } else {
        DARK.bg_control
    };
    let stroke = if selected {
        Stroke::new(1.0, DARK.accent)
    } else {
        Stroke::new(1.0, DARK.border_subtle)
    };
    let btn = egui::Button::new(egui::RichText::new(label).size(11.5).color(text_color))
        .fill(fill)
        .stroke(stroke)
        .corner_radius(CornerRadius::same(3));
    let resp = ui.add(btn);
    if resp.clicked() && !selected {
        *current = value;
    }
    resp
}

/// Two-column aligned property row (fixed label column on the left, controls on the right).
#[allow(dead_code)]
pub fn property_row(ui: &mut egui::Ui, label: &str, add_contents: impl FnOnce(&mut egui::Ui)) {
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(82.0, 18.0),
            egui::Layout::left_to_right(egui::Align::Center),
            |ui| {
                ui.label(
                    egui::RichText::new(label)
                        .size(11.5)
                        .color(DARK.text_secondary),
                );
            },
        );
        ui.with_layout(
            egui::Layout::left_to_right(egui::Align::Center),
            add_contents,
        );
    });
}

/// Subtle elevated card with a clean collapsible header for OIP sections.
pub fn inspector_section(
    ui: &mut egui::Ui,
    id_salt: &str,
    title: &str,
    default_open: bool,
    add_contents: impl FnOnce(&mut egui::Ui),
) {
    egui::Frame::NONE
        .fill(DARK.bg_card)
        .stroke(Stroke::new(1.0, DARK.border_subtle))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            egui::CollapsingHeader::new(
                egui::RichText::new(title)
                    .size(11.5)
                    .strong()
                    .color(DARK.text_primary),
            )
            .id_salt(id_salt)
            .default_open(default_open)
            .show(ui, add_contents);
        });
    ui.add_space(4.0);
}

/// Compact summary card at the top of the Object Info Palette.
pub fn oip_header_card(
    ui: &mut egui::Ui,
    title: &str,
    badge: Option<&str>,
    subtitle: Option<&str>,
) {
    egui::Frame::NONE
        .fill(DARK.bg_card)
        .stroke(Stroke::new(1.0, DARK.border_subtle))
        .corner_radius(CornerRadius::same(4))
        .inner_margin(Margin::symmetric(8, 6))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.strong(title);
                if let Some(badge_txt) = badge {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(
                            egui::RichText::new(badge_txt)
                                .monospace()
                                .size(11.0)
                                .color(DARK.accent),
                        );
                    });
                }
            });
            if let Some(sub_txt) = subtitle.filter(|s| !s.is_empty()) {
                ui.label(
                    egui::RichText::new(sub_txt)
                        .size(11.0)
                        .color(DARK.text_secondary),
                );
            }
        });
    ui.add_space(4.0);
}

/// Translucent floating HUD pill frame for viewport overlays.
pub fn hud_pill_frame() -> egui::Frame {
    egui::Frame::NONE
        .fill(Color32::from_rgba_unmultiplied(22, 24, 29, 220))
        .stroke(Stroke::new(1.0, DARK.border_control))
        .corner_radius(CornerRadius::same(6))
        .inner_margin(Margin::symmetric(8, 4))
}

/// Compact single-row vector icon tab for the Navigation sidebar.
pub fn nav_icon_tab(
    ui: &mut egui::Ui,
    active: bool,
    count: usize,
    tooltip: &str,
    draw_icon: &dyn Fn(&egui::Painter, egui::Rect, Color32),
) -> bool {
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(30.0, 26.0), Sense::click());
    let bg = if active {
        DARK.accent_soft
    } else if resp.hovered() {
        DARK.bg_control_hover
    } else {
        Color32::TRANSPARENT
    };
    let painter = ui.painter();
    painter.rect_filled(rect, 3.0, bg);
    if active {
        painter.line_segment(
            [
                egui::pos2(rect.left() + 4.0, rect.bottom() - 1.0),
                egui::pos2(rect.right() - 4.0, rect.bottom() - 1.0),
            ],
            Stroke::new(2.0, DARK.accent),
        );
    }
    let fg = if active {
        DARK.accent
    } else if resp.hovered() {
        DARK.text_primary
    } else {
        DARK.text_secondary
    };
    let icon_rect = rect.shrink2(Vec2::new(7.0, 5.0));
    draw_icon(painter, icon_rect, fg);

    if count > 0 {
        let badge = if count > 99 {
            "99+".to_owned()
        } else {
            count.to_string()
        };
        painter.text(
            rect.right_top() + egui::vec2(-1.5, 1.0),
            egui::Align2::RIGHT_TOP,
            badge,
            egui::FontId::monospace(7.5),
            if active {
                DARK.text_primary
            } else {
                DARK.text_muted
            },
        );
    }

    resp.on_hover_text(tooltip).clicked()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_ratio_clamps_safely() {
        assert_eq!(clamp_split_ratio(0.05), 0.2);
        assert_eq!(clamp_split_ratio(0.95), 0.8);
        assert_eq!(clamp_split_ratio(0.55), 0.55);
        assert_eq!(clamp_split_ratio(f32::NAN), 0.5);
        assert_eq!(clamp_split_ratio(f32::INFINITY), 0.5);
    }
}
