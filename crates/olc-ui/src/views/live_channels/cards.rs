//! Virtualized vector channel tiles for `Compact` (80×80) and `Summary+` Tombstone (128×124) modes.

use eframe::egui::{self, Color32, CornerRadius, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use olc_core::CoreApp;

use crate::theme::DARK;
use crate::views::live_channels::snapshot::{
    ChannelSnapshot, LEGACY_HEADER_BG, LEGACY_HEADER_SEL_BG, LEGACY_INACTIVE, LEGACY_MIB,
    LEGACY_PARK, LEGACY_TILE_BODY, LEGACY_TILE_BORDER, LEGACY_TILE_SEL_FRAME, LEGACY_TRACK_DOWN,
    LEGACY_TRACK_UP, build_channel_snapshots, family_status_color, legacy_channel_number_color,
    legacy_intensity_color,
};
use crate::views::live_channels::{
    LiveViewMode, LiveViewState, apply_channel_click, format_level_readout,
};

const COMPACT_BASE: Vec2 = Vec2::new(80.0, 80.0);
const SUMMARY_BASE: Vec2 = Vec2::new(128.0, 124.0);

/// Render virtualized `Compact` or `Summary+` channel tiles at 60 FPS even for 1,024+ channels.
pub fn show_channel_cards(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut LiveViewState,
    visible_channels: &[u32],
) {
    let base = match state.mode {
        LiveViewMode::Compact => COMPACT_BASE,
        LiveViewMode::SummaryPlus | LiveViewMode::Table => SUMMARY_BASE,
    };
    let s = state.scale.clamp(0.75, 1.6);
    let card_size = base * s;
    let spacing = 6.0;
    let avail_w = ui.available_width().max(card_size.x);
    let cols = ((avail_w + spacing) / (card_size.x + spacing))
        .floor()
        .max(1.0) as usize;
    let num_rows = visible_channels.len().div_ceil(cols);

    egui::ScrollArea::vertical()
        .id_salt("live_cards_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, card_size.y, num_rows, |ui, row_range| {
            let start_idx = row_range.start * cols;
            let end_idx = (row_range.end * cols).min(visible_channels.len());
            if start_idx >= end_idx {
                return;
            }
            let slice = &visible_channels[start_idx..end_idx];
            let snaps = build_channel_snapshots(core, slice, state.readout);

            ui.spacing_mut().item_spacing = Vec2::splat(spacing);
            for row_snaps in snaps.chunks(cols) {
                ui.horizontal(|ui| {
                    for snap in row_snaps {
                        let (rect, resp) =
                            ui.allocate_exact_size(card_size, Sense::click_and_drag());

                        if resp.clicked() {
                            let (ctrl, shift) = ui.input(|i| {
                                (i.modifiers.ctrl || i.modifiers.mac_cmd, i.modifiers.shift)
                            });
                            apply_channel_click(
                                core,
                                state,
                                snap.channel,
                                visible_channels,
                                ctrl,
                                shift,
                            );
                        }

                        if resp.dragged() {
                            let dy = resp.drag_delta().y;
                            if dy.abs() > 0.0 {
                                let base_lvl =
                                    core.live.intensity(snap.channel).unwrap_or(snap.level);
                                let next = (base_lvl - dy / (110.0 * s)).clamp(0.0, 1.0);
                                core.live.set_intensity(snap.channel, next);
                            }
                        }

                        draw_tile(ui.painter(), rect, snap, state);
                    }
                });
            }
        });
}

fn draw_tile(painter: &egui::Painter, rect: Rect, snap: &ChannelSnapshot, state: &LiveViewState) {
    let s = state.scale.clamp(0.75, 1.6);

    // 1. Legacy outer selection frame + 1px border
    if snap.is_selected {
        painter.rect_filled(rect, CornerRadius::same(3), LEGACY_TILE_SEL_FRAME);
    }
    painter.rect_stroke(
        rect,
        CornerRadius::same(3),
        Stroke::new(1.0, LEGACY_TILE_BORDER),
        egui::StrokeKind::Inside,
    );

    // 2. Legacy inner panel body (#33393B)
    let inner = rect.shrink(3.5);
    painter.rect_filled(inner, CornerRadius::same(2), LEGACY_TILE_BODY);

    // 3. Legacy header strip
    let hdr_h = (18.0 * s).min(inner.height() * 0.4);
    let hdr_rect = Rect::from_min_max(inner.min, Pos2::new(inner.max.x, inner.min.y + hdr_h));
    painter.rect_filled(
        hdr_rect,
        CornerRadius::ZERO,
        if snap.is_selected {
            LEGACY_HEADER_SEL_BG
        } else {
            LEGACY_HEADER_BG
        },
    );

    let ch_color = legacy_channel_number_color(snap);
    let lvl_color = legacy_intensity_color(snap);
    let lvl_text = format_level_readout(snap.level, state.readout);

    if state.mode == LiveViewMode::Compact {
        // Channel #
        painter.text(
            Pos2::new(hdr_rect.left() + 5.0 * s, hdr_rect.center().y),
            egui::Align2::LEFT_CENTER,
            format!("{}", snap.channel),
            FontId::monospace(11.0 * s),
            ch_color,
        );

        // Badges (P / MIB / FX)
        let badge = if snap.is_parked {
            Some(("P", LEGACY_PARK))
        } else if snap.is_mib {
            Some(("MIB", LEGACY_MIB))
        } else if snap.active_effect.is_some() {
            Some(("FX", Color32::from_rgb(217, 89, 242)))
        } else {
            None
        };
        if let Some((txt, col)) = badge {
            painter.text(
                Pos2::new(hdr_rect.right() - 4.0 * s, hdr_rect.center().y),
                egui::Align2::RIGHT_CENTER,
                txt,
                FontId::monospace(9.0 * s),
                col,
            );
        }

        // Level text
        painter.text(
            Pos2::new(inner.center().x, inner.center().y + 1.0 * s),
            egui::Align2::CENTER_CENTER,
            lvl_text,
            FontId::monospace(13.0 * s),
            if snap.level > 0.0 {
                lvl_color
            } else {
                LEGACY_INACTIVE
            },
        );

        if let Some(nl) = snap.next_level
            && (nl - snap.level).abs() > 0.01
        {
            let (arrow, col) = if nl > snap.level {
                ("↑", LEGACY_TRACK_UP)
            } else {
                ("↓", LEGACY_TRACK_DOWN)
            };
            painter.text(
                Pos2::new(inner.right() - 5.0 * s, inner.center().y + 1.0 * s),
                egui::Align2::RIGHT_CENTER,
                arrow,
                FontId::monospace(11.0 * s),
                col,
            );
        }

        // Horizontal level bar
        let bar = Rect::from_min_max(
            Pos2::new(inner.left() + 5.0 * s, inner.bottom() - 20.0 * s),
            Pos2::new(inner.right() - 5.0 * s, inner.bottom() - 15.0 * s),
        );
        painter.rect_filled(bar, 1.5, DARK.bg_input);
        if snap.level > 0.0 {
            let fill = Rect::from_min_max(
                bar.min,
                Pos2::new(
                    bar.left() + bar.width() * snap.level.clamp(0.0, 1.0),
                    bar.bottom(),
                ),
            );
            painter.rect_filled(fill, 1.5, lvl_color);
        }

        // Compact IFCB markers (F / C / B)
        let mut x = inner.left() + 6.0 * s;
        let y = inner.bottom() - 7.0 * s;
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
                Pos2::new(inner.right() - 8.0 * s, y),
                3.5 * s,
                Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
            );
        }
        return;
    }

    // Summary+ (Eos Tombstone)
    // Header: Park badge + Channel # + effect/MIB badge
    if snap.is_parked {
        painter.text(
            Pos2::new(hdr_rect.left() + 4.0 * s, hdr_rect.center().y),
            egui::Align2::LEFT_CENTER,
            "P",
            FontId::monospace(10.0 * s),
            LEGACY_PARK,
        );
    }
    painter.text(
        Pos2::new(hdr_rect.center().x, hdr_rect.center().y),
        egui::Align2::CENTER_CENTER,
        format!("{}", snap.channel),
        FontId::monospace(12.0 * s),
        ch_color,
    );
    if snap.is_mib {
        painter.text(
            Pos2::new(hdr_rect.right() - 4.0 * s, hdr_rect.center().y),
            egui::Align2::RIGHT_CENTER,
            "MIB",
            FontId::monospace(9.0 * s),
            LEGACY_MIB,
        );
    } else if let Some(fx) = snap.active_effect {
        painter.text(
            Pos2::new(hdr_rect.right() - 4.0 * s, hdr_rect.center().y),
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
            Pos2::new(inner.left() + 5.0 * s, hdr_rect.bottom() + 8.0 * s),
            egui::Align2::LEFT_CENTER,
            lbl,
            FontId::proportional(9.5 * s),
            DARK.text_secondary,
        );
    }

    // Body: vertical level bar + current & next intensity
    let bar = Rect::from_min_max(
        Pos2::new(inner.left() + 6.0 * s, hdr_rect.bottom() + 18.0 * s),
        Pos2::new(inner.left() + 17.0 * s, inner.bottom() - 44.0 * s),
    );
    painter.rect_filled(bar, 1.5, DARK.bg_input);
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
        painter.rect_filled(fill, 1.5, lvl_color);
    }

    painter.text(
        Pos2::new(inner.left() + 24.0 * s, hdr_rect.bottom() + 28.0 * s),
        egui::Align2::LEFT_CENTER,
        lvl_text,
        FontId::monospace(14.0 * s),
        if snap.level > 0.0 {
            lvl_color
        } else {
            LEGACY_INACTIVE
        },
    );

    if let Some(nl) = snap.next_level
        && (nl - snap.level).abs() > 0.01
    {
        let (arrow, col) = if nl > snap.level {
            ("↑", LEGACY_TRACK_UP)
        } else {
            ("↓", LEGACY_TRACK_DOWN)
        };
        let next_txt = format!("{arrow}{}", format_level_readout(nl, state.readout));
        painter.text(
            Pos2::new(inner.left() + 24.0 * s, hdr_rect.bottom() + 43.0 * s),
            egui::Align2::LEFT_CENTER,
            next_txt,
            FontId::monospace(10.0 * s),
            col,
        );
    }

    // Footer: IFCB family rows
    let footer_top = inner.bottom() - 39.0 * s;
    painter.line_segment(
        [
            Pos2::new(inner.left() + 3.0 * s, footer_top),
            Pos2::new(inner.right() - 3.0 * s, footer_top),
        ],
        Stroke::new(1.0, LEGACY_TILE_BORDER),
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
        let y = footer_top + (7.0 + idx as f32 * 11.5) * s;
        if let Some(f) = fam {
            let col = family_status_color(f.status);
            painter.text(
                Pos2::new(inner.left() + 5.0 * s, y),
                egui::Align2::LEFT_CENTER,
                tag,
                FontId::monospace(9.5 * s),
                col,
            );
            let mut text_x = inner.left() + 17.0 * s;
            if let Some(rgb) = f.swatch_rgb {
                let sw =
                    Rect::from_center_size(Pos2::new(text_x + 4.0 * s, y), Vec2::splat(7.5 * s));
                painter.rect_filled(sw, 1.5, Color32::from_rgb(rgb[0], rgb[1], rgb[2]));
                text_x += 11.0 * s;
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
