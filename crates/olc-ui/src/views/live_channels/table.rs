//! Virtualized Fixture Sheet / Table view with dynamic `[F]`, `[C]`, `[B]` sub-columns.

use eframe::egui::{self, Color32, RichText, Sense, Vec2};
use olc_core::{CoreApp, TrackingDisplayState};

use crate::theme::DARK;
use crate::views::live_channels::snapshot::{
    LEGACY_MIB, build_channel_snapshots, discover_family_params, family_status_color,
    format_param_value, legacy_channel_number_color, legacy_intensity_color, param_title,
};
use crate::views::live_channels::{LiveViewState, apply_channel_click, format_level_readout};

/// Render the virtualized Live Channels Fixture Sheet (`Table` mode).
pub fn show_channel_table(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut LiveViewState,
    visible_channels: &[u32],
) {
    // Discover dynamic sub-columns from patched/active channels (fast even when All = 1024)
    let sample_channels = core.available_channels();
    let sample_snaps = build_channel_snapshots(core, &sample_channels, state.readout);
    let focus_cols = if state.expand_focus {
        discover_family_params(&sample_snaps, "focus")
    } else {
        Vec::new()
    };
    let color_cols = if state.expand_color {
        discover_family_params(&sample_snaps, "color")
    } else {
        Vec::new()
    };
    let beam_cols = if state.expand_beam {
        discover_family_params(&sample_snaps, "beam")
    } else {
        Vec::new()
    };

    let row_h = 20.0;
    egui::ScrollArea::both()
        .id_salt("live_table_scroll")
        .auto_shrink([false, false])
        .show_rows(ui, row_h, visible_channels.len(), |ui, row_range| {
            let slice = &visible_channels[row_range];
            let snaps = build_channel_snapshots(core, slice, state.readout);

            egui::Grid::new("live_channels_fixture_sheet")
                .striped(true)
                .spacing(Vec2::new(10.0, 4.0))
                .show(ui, |ui| {
                    // Header row
                    ui.label(RichText::new("Ch").strong().color(DARK.accent));
                    if state.show_labels {
                        ui.label(RichText::new("Fixture").strong().color(DARK.accent));
                    }
                    ui.label(RichText::new("Intensity").strong().color(DARK.accent));
                    ui.label(RichText::new("Src").strong().color(DARK.accent));
                    ui.label(RichText::new("Focus").strong().color(DARK.accent));
                    for k in &focus_cols {
                        ui.label(
                            RichText::new(param_title(k))
                                .small()
                                .strong()
                                .color(DARK.accent),
                        );
                    }
                    ui.label(RichText::new("Color").strong().color(DARK.accent));
                    for k in &color_cols {
                        ui.label(
                            RichText::new(param_title(k))
                                .small()
                                .strong()
                                .color(DARK.accent),
                        );
                    }
                    ui.label(RichText::new("Beam").strong().color(DARK.accent));
                    for k in &beam_cols {
                        ui.label(
                            RichText::new(param_title(k))
                                .small()
                                .strong()
                                .color(DARK.accent),
                        );
                    }
                    ui.label(RichText::new("Address").strong().color(DARK.accent));
                    ui.end_row();

                    for snap in &snaps {
                        let ch_color = if snap.is_selected {
                            DARK.selected
                        } else {
                            legacy_channel_number_color(snap)
                        };

                        let ch_resp = ui.add(
                            egui::Label::new(
                                RichText::new(format!("{:>4}", snap.channel))
                                    .monospace()
                                    .strong()
                                    .color(ch_color),
                            )
                            .sense(Sense::click()),
                        );
                        if ch_resp.clicked() {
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

                        if state.show_labels {
                            ui.label(RichText::new(&snap.fixture_name).small());
                        }

                        let tag = if snap.is_parked {
                            "PARK"
                        } else if snap.is_manual {
                            "MAN"
                        } else if snap.is_mib {
                            "MIB"
                        } else {
                            match snap.tracking_state {
                                TrackingDisplayState::MovedUp => "UP",
                                TrackingDisplayState::MovedDown => "DN",
                                TrackingDisplayState::Tracked => "TRK",
                                TrackingDisplayState::Blocked => "BLK",
                                TrackingDisplayState::Manual => "MAN",
                                TrackingDisplayState::Mib => "MIB",
                                TrackingDisplayState::Zero => "0",
                            }
                        };
                        let lvl_col = if snap.is_mib {
                            LEGACY_MIB
                        } else {
                            legacy_intensity_color(snap)
                        };
                        ui.label(
                            RichText::new(format!(
                                "{} {tag}",
                                format_level_readout(snap.level, state.readout)
                            ))
                            .monospace()
                            .strong()
                            .color(lvl_col),
                        );

                        let src_cue = snap
                            .source_cue
                            .map_or_else(|| "-".into(), |c| format!("Q{c:.1}"));
                        ui.label(
                            RichText::new(src_cue)
                                .monospace()
                                .small()
                                .color(DARK.text_muted),
                        );

                        if let Some(f) = &snap.focus {
                            ui.label(
                                RichText::new(&f.text)
                                    .monospace()
                                    .small()
                                    .color(family_status_color(f.status)),
                            );
                        } else {
                            ui.label(RichText::new("-").small().color(DARK.text_muted));
                        }
                        for k in &focus_cols {
                            let txt = snap.params.get(*k).map_or_else(
                                || "-".into(),
                                |&v| format_param_value(v, state.readout),
                            );
                            ui.label(RichText::new(txt).monospace().small());
                        }

                        if let Some(c) = &snap.color {
                            ui.horizontal(|ui| {
                                if let Some(rgb) = c.swatch_rgb {
                                    let (sw_rect, _) =
                                        ui.allocate_exact_size(Vec2::splat(10.0), Sense::hover());
                                    ui.painter().rect_filled(
                                        sw_rect,
                                        2.0,
                                        Color32::from_rgb(rgb[0], rgb[1], rgb[2]),
                                    );
                                }
                                ui.label(
                                    RichText::new(&c.text)
                                        .monospace()
                                        .small()
                                        .color(family_status_color(c.status)),
                                );
                            });
                        } else {
                            ui.label(RichText::new("-").small().color(DARK.text_muted));
                        }
                        for k in &color_cols {
                            let txt = snap.params.get(*k).map_or_else(
                                || "-".into(),
                                |&v| format_param_value(v, state.readout),
                            );
                            ui.label(RichText::new(txt).monospace().small());
                        }

                        if let Some(b) = &snap.beam {
                            ui.label(
                                RichText::new(&b.text)
                                    .monospace()
                                    .small()
                                    .color(family_status_color(b.status)),
                            );
                        } else {
                            ui.label(RichText::new("-").small().color(DARK.text_muted));
                        }
                        for k in &beam_cols {
                            let txt = snap.params.get(*k).map_or_else(
                                || "-".into(),
                                |&v| format_param_value(v, state.readout),
                            );
                            ui.label(RichText::new(txt).monospace().small());
                        }

                        ui.label(
                            RichText::new(&snap.address)
                                .monospace()
                                .small()
                                .color(DARK.text_secondary),
                        );
                        ui.end_row();
                    }
                });
        });
}
