//! Vector channel tiles for `Compact` (80×80) and `Summary+` Tombstone (128×124) modes.

use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use olc_core::{CoreApp, TrackingDisplayState};

use crate::theme::DARK;
use crate::views::live_channels::snapshot::{ChannelSnapshot, family_status_color};
use crate::views::live_channels::{
    LiveViewMode, LiveViewState, apply_channel_click, format_level_readout,
};

const COMPACT_BASE: Vec2 = Vec2::new(80.0, 80.0);
const SUMMARY_BASE: Vec2 = Vec2::new(128.0, 124.0);

/// Render `Compact` or `Summary+` channel tiles in a wrapping responsive grid.
pub fn show_channel_cards(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut LiveViewState,
    snaps: &[ChannelSnapshot],
    visible_channels: &[u32],
) {
    let base = match state.mode {
        LiveViewMode::Compact => COMPACT_BASE,
        LiveViewMode::SummaryPlus | LiveViewMode::Table => SUMMARY_BASE,
    };
    let card_size = base * state.scale.clamp(0.75, 1.6);

    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = Vec2::new(6.0, 6.0);
        for snap in snaps {
            let (rect, resp) = ui.allocate_exact_size(card_size, Sense::click_and_drag());

            if resp.clicked() {
                let (ctrl, shift) =
                    ui.input(|i| (i.modifiers.ctrl || i.modifiers.mac_cmd, i.modifiers.shift));
                apply_channel_click(core, state, snap.channel, visible_channels, ctrl, shift);
            }

            if resp.dragged() {
                let dy = resp.drag_delta().y;
                if dy.abs() > 0.0 {
                    let base_lvl = core.live.intensity(snap.channel).unwrap_or(snap.level);
                    let next = (base_lvl - dy / (110.0 * state.scale)).clamp(0.0, 1.0);
                    core.live.set_intensity(snap.channel, next);
                }
            }

            draw_tile(ui.painter(), rect, snap, state);
        }
    });
}

fn channel_number_color(snap: &ChannelSnapshot) -> Color32 {
    if snap.is_selected {
        DARK.selected
    } else if snap.is_independent {
        Color32::from_rgb(138, 138, 214)
    } else if snap.is_patched {
        Color32::from_rgb(230, 153, 51)
    } else {
        DARK.text_muted
    }
}

fn intensity_color(snap: &ChannelSnapshot) -> Color32 {
    if snap.is_parked {
        DARK.parked
    } else if snap.is_manual {
        DARK.manual
    } else if snap.is_mib {
        Color32::from_rgb(255, 166, 38)
    } else if snap.active_effect.is_some() {
        Color32::from_rgb(217, 89, 242)
    } else {
        match snap.tracking_state {
            TrackingDisplayState::MovedUp => DARK.tracking_up,
            TrackingDisplayState::MovedDown => DARK.tracking_down,
            TrackingDisplayState::Tracked => DARK.text_secondary,
            TrackingDisplayState::Blocked => DARK.text_primary,
            TrackingDisplayState::Manual => DARK.manual,
            TrackingDisplayState::Zero => DARK.text_muted,
        }
    }
}

fn draw_tile(painter: &egui::Painter, rect: Rect, snap: &ChannelSnapshot, state: &LiveViewState) {
    let border_color = if snap.is_selected {
        DARK.selected
    } else if snap.is_parked {
        DARK.parked
    } else if snap.is_manual {
        DARK.manual
    } else {
        DARK.border_control
    };
    painter.rect(
        rect,
        CornerRadius::same(5),
        DARK.bg_card,
        Stroke::new(if snap.is_selected { 2.0 } else { 1.0 }, border_color),
        egui::StrokeKind::Inside,
    );

    let s = state.scale.clamp(0.75, 1.6);
    let ch_color = channel_number_color(snap);
    let lvl_color = intensity_color(snap);
    let lvl_text = format_level_readout(snap.level, state.readout);

    if state.mode == LiveViewMode::Compact {
        // Channel #
        painter.text(
            Pos2::new(rect.left() + 6.0 * s, rect.top() + 10.0 * s),
            egui::Align2::LEFT_CENTER,
            format!("{}", snap.channel),
            FontId::monospace(11.5 * s),
            ch_color,
        );

        // Badges (P / MIB / FX)
        let badge = if snap.is_parked {
            Some(("P", DARK.parked))
        } else if snap.is_mib {
            Some(("MIB", Color32::from_rgb(255, 166, 38)))
        } else if snap.active_effect.is_some() {
            Some(("FX", Color32::from_rgb(217, 89, 242)))
        } else {
            None
        };
        if let Some((txt, col)) = badge {
            painter.text(
                Pos2::new(rect.right() - 5.0 * s, rect.top() + 10.0 * s),
                egui::Align2::RIGHT_CENTER,
                txt,
                FontId::monospace(9.5 * s),
                col,
            );
        }

        // Level text
        painter.text(
            Pos2::new(rect.center().x, rect.center().y - 2.0 * s),
            egui::Align2::CENTER_CENTER,
            lvl_text,
            FontId::monospace(13.0 * s),
            if snap.level > 0.0 {
                lvl_color
            } else {
                DARK.text_muted
            },
        );

        // Next level arrow if changing
        if let Some(nl) = snap.next_level
            && (nl - snap.level).abs() > 0.01
        {
            let (arrow, col) = if nl > snap.level {
                ("↑", DARK.tracking_up)
            } else {
                ("↓", DARK.tracking_down)
            };
            painter.text(
                Pos2::new(rect.right() - 6.0 * s, rect.center().y - 2.0 * s),
                egui::Align2::RIGHT_CENTER,
                arrow,
                FontId::monospace(11.0 * s),
                col,
            );
        }

        // Horizontal level bar
        let bar = Rect::from_min_max(
            Pos2::new(rect.left() + 6.0 * s, rect.bottom() - 22.0 * s),
            Pos2::new(rect.right() - 6.0 * s, rect.bottom() - 16.0 * s),
        );
        painter.rect_filled(bar, 2.0, DARK.bg_input);
        if snap.level > 0.0 {
            let fill = Rect::from_min_max(
                bar.min,
                Pos2::new(
                    bar.left() + bar.width() * snap.level.clamp(0.0, 1.0),
                    bar.bottom(),
                ),
            );
            painter.rect_filled(fill, 2.0, lvl_color);
        }

        // Compact IFCB markers (F / C / B)
        let mut x = rect.left() + 7.0 * s;
        let y = rect.bottom() - 8.0 * s;
        for (lbl, fam) in [
            ("F", snap.focus.as_ref()),
            ("C", snap.color.as_ref()),
            ("B", snap.beam.as_ref()),
        ] {
            if let Some(f) = fam {
                painter.text(
                    Pos2::new(x, y),
                    egui::Align2::LEFT_CENTER,
                    lbl,
                    FontId::monospace(9.5 * s),
                    family_status_color(f.status),
                );
                x += 12.0 * s;
            }
        }
        if let Some(rgb) = snap.color.as_ref().and_then(|c| c.swatch_rgb) {
            painter.circle_filled(
                Pos2::new(rect.right() - 10.0 * s, y),
                4.0 * s,
                Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
            );
        }
        return;
    }

    // Summary+ (Eos Tombstone)
    // 1. Header: Channel # + badges + fixture label
    painter.text(
        Pos2::new(rect.left() + 7.0 * s, rect.top() + 11.0 * s),
        egui::Align2::LEFT_CENTER,
        format!("{}", snap.channel),
        FontId::monospace(12.5 * s),
        ch_color,
    );
    if snap.is_parked {
        painter.text(
            Pos2::new(rect.right() - 7.0 * s, rect.top() + 11.0 * s),
            egui::Align2::RIGHT_CENTER,
            "PARK",
            FontId::monospace(9.0 * s),
            DARK.parked,
        );
    } else if snap.is_mib {
        painter.text(
            Pos2::new(rect.right() - 7.0 * s, rect.top() + 11.0 * s),
            egui::Align2::RIGHT_CENTER,
            "MIB",
            FontId::monospace(9.0 * s),
            Color32::from_rgb(255, 166, 38),
        );
    } else if let Some(fx) = snap.active_effect {
        painter.text(
            Pos2::new(rect.right() - 7.0 * s, rect.top() + 11.0 * s),
            egui::Align2::RIGHT_CENTER,
            format!("FX{fx}"),
            FontId::monospace(9.0 * s),
            Color32::from_rgb(217, 89, 242),
        );
    }

    if state.show_labels {
        let mut lbl = snap.fixture_name.clone();
        if lbl.chars().count() > 16 {
            lbl = format!("{}…", lbl.chars().take(15).collect::<String>());
        }
        painter.text(
            Pos2::new(rect.left() + 7.0 * s, rect.top() + 25.0 * s),
            egui::Align2::LEFT_CENTER,
            lbl,
            FontId::proportional(10.0 * s),
            DARK.text_secondary,
        );
    }

    // 2. Body: vertical level bar + current & next intensity
    let bar = Rect::from_min_max(
        Pos2::new(rect.left() + 8.0 * s, rect.top() + 36.0 * s),
        Pos2::new(rect.left() + 20.0 * s, rect.bottom() - 46.0 * s),
    );
    painter.rect_filled(bar, 2.0, DARK.bg_input);
    for frac in [0.25f32, 0.5, 0.75] {
        let y = bar.bottom() - bar.height() * frac;
        painter.line_segment(
            [
                Pos2::new(bar.left() + 1.0, y),
                Pos2::new(bar.right() - 1.0, y),
            ],
            Stroke::new(1.0, DARK.border_subtle),
        );
    }
    if snap.level > 0.0 {
        let fill_h = bar.height() * snap.level.clamp(0.0, 1.0);
        let fill = Rect::from_min_max(
            Pos2::new(bar.left(), bar.bottom() - fill_h),
            bar.right_bottom(),
        );
        painter.rect_filled(fill, 2.0, lvl_color);
    }

    painter.text(
        Pos2::new(rect.left() + 28.0 * s, rect.top() + 47.0 * s),
        egui::Align2::LEFT_CENTER,
        lvl_text,
        FontId::monospace(14.5 * s),
        if snap.level > 0.0 {
            lvl_color
        } else {
            DARK.text_muted
        },
    );

    if let Some(nl) = snap.next_level
        && (nl - snap.level).abs() > 0.01
    {
        let (arrow, col) = if nl > snap.level {
            ("↑", DARK.tracking_up)
        } else {
            ("↓", DARK.tracking_down)
        };
        let next_txt = format!("{arrow}{}", format_level_readout(nl, state.readout));
        painter.text(
            Pos2::new(rect.left() + 28.0 * s, rect.top() + 63.0 * s),
            egui::Align2::LEFT_CENTER,
            next_txt,
            FontId::monospace(10.0 * s),
            col,
        );
    }

    // 3. Footer: IFCB family rows
    let footer_top = rect.bottom() - 40.0 * s;
    painter.line_segment(
        [
            Pos2::new(rect.left() + 5.0 * s, footer_top),
            Pos2::new(rect.right() - 5.0 * s, footer_top),
        ],
        Stroke::new(1.0, DARK.border_subtle),
    );

    let rows: [(
        &str,
        Option<&crate::views::live_channels::snapshot::FamilySummary>,
    ); 3] = [
        ("F", snap.focus.as_ref()),
        ("C", snap.color.as_ref()),
        ("B", snap.beam.as_ref()),
    ];
    for (idx, (tag, fam)) in rows.into_iter().enumerate() {
        let y = footer_top + (7.0 + idx as f32 * 12.0) * s;
        if let Some(f) = fam {
            let col = family_status_color(f.status);
            painter.text(
                Pos2::new(rect.left() + 7.0 * s, y),
                egui::Align2::LEFT_CENTER,
                tag,
                FontId::monospace(9.5 * s),
                col,
            );
            let mut text_x = rect.left() + 19.0 * s;
            if let Some(rgb) = f.swatch_rgb {
                let sw =
                    Rect::from_center_size(Pos2::new(text_x + 4.0 * s, y), Vec2::splat(8.0 * s));
                painter.rect_filled(sw, 2.0, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                text_x += 12.0 * s;
            }
            let mut txt = f.text.clone();
            if txt.chars().count() > 13 {
                txt = format!("{}…", txt.chars().take(12).collect::<String>());
            }
            painter.text(
                Pos2::new(text_x, y),
                egui::Align2::LEFT_CENTER,
                txt,
                FontId::monospace(9.0 * s),
                col,
            );
        }
    }
}
