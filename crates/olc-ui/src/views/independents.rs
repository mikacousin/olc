//! Independents view (rotary knobs & buttons bypassing sequence tracking and GM).

use std::collections::BTreeMap;

use eframe::egui::{self, Color32, Pos2, RichText, Sense, Stroke, Vec2};
use olc_core::CoreApp;
use olc_i18n::tr;
use olc_show::{Independent, IndependentType};

use crate::theme::DARK;

/// Transient UI state for creating new independent controllers.
pub struct IndependentsViewState {
    pub new_kind: IndependentType,
    pub new_label: String,
    pub new_channels: String,
}

impl Default for IndependentsViewState {
    fn default() -> Self {
        Self {
            new_kind: IndependentType::Knob,
            new_label: String::new(),
            new_channels: "1".into(),
        }
    }
}

/// Render the Independents management & control panel.
pub fn show_independents(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut IndependentsViewState) {
    ui.horizontal(|ui| {
        ui.label(
            RichText::new(tr("Independents"))
                .strong()
                .color(DARK.text_primary),
        );
        ui.separator();
        ui.selectable_value(&mut state.new_kind, IndependentType::Knob, tr("Knob"));
        ui.selectable_value(&mut state.new_kind, IndependentType::Button, tr("Button"));
        ui.label("Label:");
        ui.add(egui::TextEdit::singleline(&mut state.new_label).desired_width(110.0));
        ui.label("Chs:");
        ui.add(
            egui::TextEdit::singleline(&mut state.new_channels)
                .desired_width(90.0)
                .hint_text("1,2,3 or 1-4"),
        );
        if ui.button(tr("Add Independent")).clicked() {
            let next_id = core
                .show
                .independents
                .iter()
                .map(|(&id, _)| id)
                .max()
                .unwrap_or(0)
                + 1;
            let channels = parse_channel_list(&state.new_channels);
            let label = if state.new_label.trim().is_empty() {
                format!("Ind {next_id}")
            } else {
                state.new_label.trim().to_string()
            };
            core.show.independents.insert(Independent {
                index: next_id,
                kind: state.new_kind,
                text: label,
                level: 0.0,
                channels,
            });
            state.new_label.clear();
        }
    });
    ui.separator();

    if core.show.independents.is_empty() {
        ui.label(
            RichText::new("No independent controllers yet. Add a Knob or Button above.")
                .color(DARK.text_secondary),
        );
        return;
    }

    let mut to_remove: Option<u32> = None;
    let ids: Vec<u32> = core.show.independents.iter().map(|(&id, _)| id).collect();

    egui::ScrollArea::vertical().show(ui, |ui| {
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = Vec2::new(10.0, 10.0);
            for id in ids {
                let Some(ind) = core.show.independents.get_mut(id) else {
                    continue;
                };
                egui::Frame::new()
                    .fill(DARK.bg_card)
                    .stroke(Stroke::new(1.0, DARK.border_subtle))
                    .corner_radius(6)
                    .inner_margin(egui::Margin::same(10))
                    .show(ui, |ui| {
                        ui.set_width(146.0);
                        ui.vertical_centered(|ui| {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!("#{id} {}", ind.text))
                                        .strong()
                                        .color(DARK.text_primary),
                                );
                                if ui.small_button("×").clicked() {
                                    to_remove = Some(id);
                                }
                            });
                            match ind.kind {
                                IndependentType::Knob => {
                                    let new_lvl = draw_rotary_knob(ui, ind.level, DARK.accent);
                                    ind.level = new_lvl;
                                    ui.label(
                                        RichText::new(format!("{:.0}%", ind.level * 100.0))
                                            .monospace()
                                            .color(DARK.accent),
                                    );
                                }
                                IndependentType::Button => {
                                    let active = ind.level > 0.5;
                                    let fill = if active { DARK.success } else { DARK.bg_panel };
                                    let fg = if active {
                                        DARK.bg_window
                                    } else {
                                        DARK.text_primary
                                    };
                                    let lbl = if active { "ON (100%)" } else { "OFF (0%)" };
                                    if ui
                                        .add(
                                            egui::Button::new(
                                                RichText::new(lbl).strong().color(fg),
                                            )
                                            .min_size(Vec2::new(110.0, 48.0))
                                            .fill(fill),
                                        )
                                        .clicked()
                                    {
                                        ind.level = if active { 0.0 } else { 1.0 };
                                    }
                                }
                            }
                            let ch_list: Vec<String> =
                                ind.channels.keys().map(|c| c.to_string()).collect();
                            ui.label(
                                RichText::new(format!("Ch: {}", ch_list.join(", ")))
                                    .small()
                                    .color(DARK.text_secondary),
                            );
                        });
                    });
            }
        });
    });

    if let Some(id) = to_remove {
        core.show.independents.remove(id);
    }
}

fn draw_rotary_knob(ui: &mut egui::Ui, level: f32, accent: Color32) -> f32 {
    let mut out = level.clamp(0.0, 1.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(58.0, 58.0), Sense::drag());
    if resp.dragged() {
        out = (out - resp.drag_delta().y * 0.006).clamp(0.0, 1.0);
    }
    let painter = ui.painter_at(rect);
    let center = rect.center();
    let radius = 23.0;
    painter.circle_filled(center, radius, DARK.bg_panel);
    painter.circle_stroke(center, radius, Stroke::new(1.5, DARK.border_control));

    // Arc from -225 deg to +45 deg
    let start_ang = -std::f32::consts::FRAC_PI_4 * 5.0;
    let sweep = std::f32::consts::FRAC_PI_2 * 3.0;
    let steps = 24;
    let active_steps = ((steps as f32) * out).round() as usize;
    if active_steps > 0 {
        let pts: Vec<Pos2> = (0..=active_steps)
            .map(|i| {
                let a = start_ang + sweep * (i as f32 / steps as f32);
                Pos2::new(center.x + radius * a.cos(), center.y + radius * a.sin())
            })
            .collect();
        painter.add(egui::Shape::line(pts, Stroke::new(3.0, accent)));
    }
    let cur_ang = start_ang + sweep * out;
    let tip = Pos2::new(
        center.x + (radius - 4.0) * cur_ang.cos(),
        center.y + (radius - 4.0) * cur_ang.sin(),
    );
    painter.line_segment([center, tip], Stroke::new(2.0, DARK.text_primary));
    out
}

fn parse_channel_list(raw: &str) -> BTreeMap<u32, f32> {
    let mut map = BTreeMap::new();
    for part in raw.split([',', ' ']).filter(|s| !s.is_empty()) {
        if let Some((a, b)) = part.split_once('-') {
            if let (Ok(start), Ok(end)) = (a.trim().parse::<u32>(), b.trim().parse::<u32>()) {
                let (lo, hi) = if start <= end {
                    (start, end)
                } else {
                    (end, start)
                };
                for ch in lo..=hi.min(lo + 512) {
                    map.insert(ch, 1.0);
                }
            }
        } else if let Ok(ch) = part.trim().parse::<u32>() {
            map.insert(ch, 1.0);
        }
    }
    map
}
