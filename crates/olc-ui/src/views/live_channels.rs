//! Live channels view with Flexi filtering, Cards/Compact/Table modes, `%`/`DMX` readout, and tracking colors.

use eframe::egui::{self, Color32, CornerRadius, Margin, RichText, Sense, Stroke, Vec2};
use olc_core::{CoreApp, TrackingDisplayState, TrackingEngine};

use crate::theme::DARK;

/// Flexi filter mode for the Live Channels grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveFilter {
    #[default]
    All,
    Active,
    Selected,
}

/// Visual layout mode for Live Channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveViewMode {
    #[default]
    Cards,
    Compact,
    Table,
}

/// Level display unit (`%` or `0..=255` DMX).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LevelReadout {
    #[default]
    Percent,
    Dmx255,
}

/// Persistent view options for the Live Channels panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct LiveViewState {
    pub filter: LiveFilter,
    pub mode: LiveViewMode,
    pub readout: LevelReadout,
}

/// Format a normalized `[0.0, 1.0]` level according to `readout`.
pub fn format_level_readout(level: f32, readout: LevelReadout) -> String {
    let clamped = level.clamp(0.0, 1.0);
    match readout {
        LevelReadout::Percent => format!("{}%", (clamped * 100.0).round() as u32),
        LevelReadout::Dmx255 => format!("{}", (clamped * 255.0).round() as u32),
    }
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

/// Render the Live Channels view with Flexi toolbar, view modes, readout switcher, and tracking colors.
pub fn show_live_channels(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut LiveViewState) {
    ui.horizontal_wrapped(|ui| {
        for (mode, label) in [
            (LiveFilter::All, "All"),
            (LiveFilter::Active, "Active"),
            (LiveFilter::Selected, "Selected"),
        ] {
            let active = state.filter == mode;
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
                state.filter = mode;
            }
        }

        ui.separator();
        for (m, lbl) in [
            (LiveViewMode::Cards, "Cards"),
            (LiveViewMode::Compact, "Compact"),
            (LiveViewMode::Table, "Table"),
        ] {
            if ui.selectable_label(state.mode == m, lbl).clicked() {
                state.mode = m;
            }
        }

        ui.separator();
        for (r, lbl) in [(LevelReadout::Percent, "%"), (LevelReadout::Dmx255, "DMX")] {
            if ui.selectable_label(state.readout == r, lbl).clicked() {
                state.readout = r;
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
            ("HOME", "HOME"),
            ("SNEAK", "SNEAK"),
            ("CLEAR", "CLEAR"),
        ] {
            if ui.button(label).clicked() {
                let _ = core.execute(cmd);
            }
        }
    });

    ui.separator();

    let channels = filter_channels(core, state.filter);
    if channels.is_empty() {
        ui.label(
            RichText::new("No channels match the current Flexi filter.").color(DARK.text_muted),
        );
        return;
    }

    let resolved_cue = core
        .show
        .sequences
        .get(&core.active_sequence)
        .and_then(|seq| {
            core.runners
                .get(&core.active_sequence)
                .and_then(|r| r.current_cue_number(seq))
                .map(|cue_num| TrackingEngine::resolve(seq, cue_num))
        });
    let arbitrated = core.arbitrate();

    if state.mode == LiveViewMode::Table {
        for ch in channels {
            let level = arbitrated.channels.get(&ch).copied().unwrap_or(0.0);
            let is_selected = core.selection.contains(ch);
            let is_parked = core.show.park.is_parked(ch);
            let is_manual = core.live.has_manual(ch);
            let track_info = resolved_cue.as_ref().and_then(|r| r.channels.get(&ch));

            let (state_lbl, level_color) = if is_parked {
                ("PARK", DARK.parked)
            } else if is_manual {
                ("MAN", DARK.manual)
            } else if let Some(ti) = track_info {
                match ti.state {
                    TrackingDisplayState::MovedUp => ("UP", DARK.tracking_up),
                    TrackingDisplayState::MovedDown => ("DN", DARK.tracking_down),
                    TrackingDisplayState::Tracked => ("TRK", DARK.text_secondary),
                    TrackingDisplayState::Blocked => ("BLK", DARK.text_primary),
                    TrackingDisplayState::Manual => ("MAN", DARK.manual),
                    TrackingDisplayState::Zero => ("0", DARK.text_muted),
                }
            } else {
                ("-", DARK.text_secondary)
            };

            let dev_name = core
                .show
                .patch
                .get(ch)
                .map_or_else(|| format!("Ch {ch}"), |d| d.name.clone());
            let src_cue = track_info
                .and_then(|t| t.source_cue)
                .map_or_else(|| "-".into(), |c| format!("Q{c}"));

            let row_fill = if is_selected {
                DARK.accent_fill
            } else {
                DARK.bg_card
            };
            let resp = egui::Frame::new()
                .fill(row_fill)
                .stroke(Stroke::new(
                    1.0,
                    if is_selected {
                        DARK.selected
                    } else {
                        DARK.border_subtle
                    },
                ))
                .corner_radius(CornerRadius::same(3))
                .inner_margin(Margin::symmetric(8, 3))
                .show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new(format!("{ch:<4}"))
                                .monospace()
                                .strong()
                                .color(if is_selected {
                                    DARK.selected
                                } else {
                                    DARK.accent
                                }),
                        );
                        ui.label(RichText::new(format!("{dev_name:<18}")).small());
                        ui.label(
                            RichText::new(format!(
                                "{:<5}",
                                format_level_readout(level, state.readout)
                            ))
                            .monospace()
                            .strong()
                            .color(level_color),
                        );
                        ui.label(
                            RichText::new(format!("{state_lbl:<4}"))
                                .monospace()
                                .small()
                                .color(level_color),
                        );
                        ui.label(
                            RichText::new(src_cue)
                                .monospace()
                                .small()
                                .color(DARK.text_muted),
                        );
                        if let Some(attrs) = arbitrated.attributes.get(&ch) {
                            if attrs.contains_key("pan") || attrs.contains_key("tilt") {
                                ui.label(RichText::new("P/T").small().color(DARK.accent));
                            }
                            if attrs.contains_key("red")
                                || attrs.contains_key("green")
                                || attrs.contains_key("blue")
                            {
                                ui.label(RichText::new("RGB").small().color(DARK.success));
                            }
                            if attrs.contains_key("zoom")
                                || attrs.contains_key("focus")
                                || attrs.contains_key("gobo")
                            {
                                ui.label(RichText::new("Beam").small().color(DARK.parked));
                            }
                        }
                    });
                })
                .response;

            if resp.interact(Sense::click()).clicked() {
                if ui.input(|i| i.modifiers.shift) {
                    core.selection.add([ch]);
                } else {
                    core.selection.select([ch]);
                }
            }
        }
        return;
    }

    let card_size = if state.mode == LiveViewMode::Compact {
        Vec2::new(50.0, 44.0)
    } else {
        Vec2::new(72.0, 96.0)
    };

    ui.horizontal_wrapped(|ui| {
        for ch in channels {
            let level = arbitrated.channels.get(&ch).copied().unwrap_or(0.0);
            let is_selected = core.selection.contains(ch);
            let is_parked = core.show.park.is_parked(ch);
            let is_manual = core.live.has_manual(ch);
            let track_state = resolved_cue
                .as_ref()
                .and_then(|r| r.channels.get(&ch))
                .map(|ti| ti.state);

            let border_color = if is_selected {
                DARK.selected
            } else if is_parked {
                DARK.parked
            } else if is_manual {
                DARK.manual
            } else {
                DARK.border_control
            };

            let (rect, resp) = ui.allocate_exact_size(card_size, Sense::click_and_drag());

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

            let level_color = if is_parked {
                DARK.parked
            } else if is_manual {
                DARK.manual
            } else {
                match track_state {
                    Some(TrackingDisplayState::MovedUp) => DARK.tracking_up,
                    Some(TrackingDisplayState::MovedDown) => DARK.tracking_down,
                    Some(TrackingDisplayState::Tracked) => DARK.text_secondary,
                    _ => DARK.tracking_up,
                }
            };

            let painter = ui.painter();
            painter.rect(
                rect,
                CornerRadius::same(5),
                DARK.bg_card,
                Stroke::new(if is_selected { 2.0 } else { 1.0 }, border_color),
                egui::StrokeKind::Inside,
            );

            let lvl_text = format_level_readout(level, state.readout);
            if state.mode == LiveViewMode::Compact {
                painter.text(
                    egui::pos2(rect.center().x, rect.top() + 13.0),
                    egui::Align2::CENTER_CENTER,
                    format!("{ch}"),
                    egui::FontId::monospace(11.0),
                    if is_selected {
                        DARK.selected
                    } else {
                        DARK.text_primary
                    },
                );
                painter.text(
                    egui::pos2(rect.center().x, rect.bottom() - 13.0),
                    egui::Align2::CENTER_CENTER,
                    lvl_text,
                    egui::FontId::monospace(11.0),
                    if level > 0.0 {
                        level_color
                    } else {
                        DARK.text_muted
                    },
                );
                continue;
            }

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
                painter.rect_filled(fill_rect, 2.0, level_color);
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

            painter.text(
                egui::pos2(rect.center().x, rect.bottom() - 13.0),
                egui::Align2::CENTER_CENTER,
                lvl_text,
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
    fn flexi_filter_and_readout_format_work() {
        assert_eq!(format_level_readout(0.5, LevelReadout::Percent), "50%");
        assert_eq!(format_level_readout(1.0, LevelReadout::Dmx255), "255");

        let mut core = CoreApp::default();
        core.execute("1 AT 50").expect("set 1");
        core.execute("2 AT 75").expect("set 2");
        core.selection.select([2]);

        let active = filter_channels(&core, LiveFilter::Active);
        assert_eq!(active, vec![1, 2]);
        let selected = filter_channels(&core, LiveFilter::Selected);
        assert_eq!(selected, vec![2]);
    }
}
