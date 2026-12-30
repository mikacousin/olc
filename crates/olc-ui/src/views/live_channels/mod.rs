//! Live channels view with full Flexi filtering, Compact/Summary+/Table modes,
//! Auto/Label/Ref/%/DMX readouts, IFCB expansion, and multi-modifier selection.

pub mod cards;
pub mod snapshot;
pub mod table;

use std::collections::BTreeSet;

use eframe::egui::{self, Key, RichText};
use olc_core::CoreApp;
use olc_devices::FixtureType;

use crate::theme::DARK;
use cards::show_channel_cards;
use table::show_channel_table;

/// Default maximum channel count shown in `All` mode (matches legacy `MAX_CHANNELS = 1024`).
pub const DEFAULT_MAX_CHANNELS: u32 = 1024;

/// Flexi filter mode for the Live Channels grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveFilter {
    #[default]
    All,
    Patched,
    Active,
    Devices,
    Selected,
    Manual,
}

/// Visual layout mode for Live Channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LiveViewMode {
    Compact,
    #[default]
    SummaryPlus,
    Table,
}

/// Level/parameter readout format (`Auto`, `Label`, `Ref`, `%`, or `0..=255` DMX).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LevelReadout {
    Auto,
    Label,
    Ref,
    #[default]
    Percent,
    Dmx255,
}

/// Persistent view options for the Live Channels panel.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LiveViewState {
    pub filter: LiveFilter,
    pub mode: LiveViewMode,
    pub readout: LevelReadout,
    pub show_labels: bool,
    pub scale: f32,
    pub expand_focus: bool,
    pub expand_color: bool,
    pub expand_beam: bool,
    pub last_clicked: Option<u32>,
}

impl Default for LiveViewState {
    fn default() -> Self {
        Self {
            filter: LiveFilter::All,
            mode: LiveViewMode::SummaryPlus,
            readout: LevelReadout::Percent,
            show_labels: true,
            scale: 1.0,
            expand_focus: false,
            expand_color: false,
            expand_beam: false,
            last_clicked: None,
        }
    }
}

/// Format a normalized `[0.0, 1.0]` intensity level according to `readout`.
pub fn format_level_readout(level: f32, readout: LevelReadout) -> String {
    let clamped = level.clamp(0.0, 1.0);
    match readout {
        LevelReadout::Dmx255 => format!("{}", (clamped * 255.0).round() as u32),
        LevelReadout::Auto | LevelReadout::Label | LevelReadout::Ref | LevelReadout::Percent => {
            format!("{}%", (clamped * 100.0).round() as u32)
        }
    }
}

/// Return channel numbers visible under `filter`.
pub fn filter_channels(core: &CoreApp, filter: LiveFilter) -> Vec<u32> {
    let channels = core.available_channels();
    let arbitrated = core.arbitrate();

    match filter {
        LiveFilter::All => {
            let max_ch = channels
                .into_iter()
                .max()
                .unwrap_or(0)
                .max(DEFAULT_MAX_CHANNELS);
            (1..=max_ch).collect()
        }
        LiveFilter::Patched => channels
            .into_iter()
            .filter(|&ch| core.show.patch.get(ch).is_some())
            .collect(),
        LiveFilter::Active => channels
            .into_iter()
            .filter(|&ch| {
                arbitrated.channels.get(&ch).copied().unwrap_or(0.0) > 0.0
                    || core.live.has_manual(ch)
                    || core.show.park.is_parked(ch)
            })
            .collect(),
        LiveFilter::Devices => channels
            .into_iter()
            .filter(|&ch| {
                core.show
                    .patch
                    .get(ch)
                    .is_some_and(|d| d.channels.len() > 1 || d.fixture_type != FixtureType::Dimmer)
            })
            .collect(),
        LiveFilter::Selected => core.selection.as_slice().to_vec(),
        LiveFilter::Manual => {
            let mut set = BTreeSet::new();
            set.extend(core.live.intensities().keys().copied());
            set.extend(core.live.attributes().keys().copied());
            set.into_iter().collect()
        }
    }
}

/// Apply legacy-parity click selection (`Click` = single, `Ctrl` = toggle, `Shift` = Thru range).
pub fn apply_channel_click(
    core: &mut CoreApp,
    state: &mut LiveViewState,
    ch: u32,
    visible_channels: &[u32],
    ctrl: bool,
    shift: bool,
) {
    if shift {
        let anchor = state
            .last_clicked
            .or_else(|| core.selection.as_slice().last().copied())
            .unwrap_or(ch);
        if let (Some(a), Some(b)) = (
            visible_channels.iter().position(|&c| c == anchor),
            visible_channels.iter().position(|&c| c == ch),
        ) {
            let (lo, hi) = if a <= b { (a, b) } else { (b, a) };
            core.selection
                .add(visible_channels[lo..=hi].iter().copied());
        } else {
            core.selection.select([ch]);
        }
    } else if ctrl {
        if core.selection.contains(ch) {
            core.selection.remove([ch]);
        } else {
            core.selection.add([ch]);
        }
    } else {
        core.selection.select([ch]);
    }
    state.last_clicked = Some(ch);
}

/// Render the Live Channels view with Flexi toolbar, view modes, readout switcher, and IFCB sheet.
pub fn show_live_channels(ui: &mut egui::Ui, core: &mut CoreApp, state: &mut LiveViewState) {
    // View-specific Alt+Shift shortcuts (F=format, D=readout, L=labels)
    let (cycle_fmt, cycle_ro, toggle_lbl, alt_scroll) = ui.input(|i| {
        let alt_shift = i.modifiers.alt && i.modifiers.shift;
        (
            alt_shift && i.key_pressed(Key::F),
            alt_shift && i.key_pressed(Key::D),
            alt_shift && i.key_pressed(Key::L),
            if i.modifiers.alt {
                i.smooth_scroll_delta.y
            } else {
                0.0
            },
        )
    });
    if cycle_fmt {
        state.mode = match state.mode {
            LiveViewMode::Compact => LiveViewMode::SummaryPlus,
            LiveViewMode::SummaryPlus => LiveViewMode::Table,
            LiveViewMode::Table => LiveViewMode::Compact,
        };
    }
    if cycle_ro {
        state.readout = match state.readout {
            LevelReadout::Auto => LevelReadout::Label,
            LevelReadout::Label => LevelReadout::Ref,
            LevelReadout::Ref => LevelReadout::Percent,
            LevelReadout::Percent => LevelReadout::Dmx255,
            LevelReadout::Dmx255 => LevelReadout::Auto,
        };
    }
    if toggle_lbl {
        state.show_labels = !state.show_labels;
    }
    if alt_scroll.abs() > 0.5 && !core.selection.is_empty() {
        let delta = alt_scroll.signum() * 0.02;
        let arb = core.arbitrate();
        for &ch in core.selection.as_slice() {
            let cur = core
                .live
                .intensity(ch)
                .or_else(|| arb.channels.get(&ch).copied())
                .unwrap_or(0.0);
            core.live.set_intensity(ch, (cur + delta).clamp(0.0, 1.0));
        }
    }

    ui.horizontal_wrapped(|ui| {
        for (mode, label) in [
            (LiveFilter::All, "All"),
            (LiveFilter::Patched, "Patched"),
            (LiveFilter::Active, "Active"),
            (LiveFilter::Devices, "Devices"),
            (LiveFilter::Selected, "Selected"),
            (LiveFilter::Manual, "Manual"),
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
            (LiveViewMode::Compact, "Compact"),
            (LiveViewMode::SummaryPlus, "Summary+"),
            (LiveViewMode::Table, "Table"),
        ] {
            if ui.selectable_label(state.mode == m, lbl).clicked() {
                state.mode = m;
            }
        }

        ui.separator();
        for (r, lbl) in [
            (LevelReadout::Auto, "Auto"),
            (LevelReadout::Label, "Label"),
            (LevelReadout::Ref, "Ref"),
            (LevelReadout::Percent, "%"),
            (LevelReadout::Dmx255, "DMX"),
        ] {
            if ui.selectable_label(state.readout == r, lbl).clicked() {
                state.readout = r;
            }
        }

        ui.separator();
        ui.toggle_value(&mut state.show_labels, "Labels");

        if state.mode == LiveViewMode::Table {
            ui.toggle_value(&mut state.expand_focus, "F");
            ui.toggle_value(&mut state.expand_color, "C");
            ui.toggle_value(&mut state.expand_beam, "B");
        } else {
            ui.add(egui::Slider::new(&mut state.scale, 0.75..=1.6).show_value(false))
                .on_hover_text("Tile zoom");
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

    if state.mode == LiveViewMode::Table {
        show_channel_table(ui, core, state, &channels);
    } else {
        show_channel_cards(ui, core, state, &channels);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use olc_show::{Independent, IndependentType};
    use snapshot::{
        LEGACY_CH_INDEP, LEGACY_CH_PATCHED, LEGACY_CH_UNPATCHED, LEGACY_MANUAL, LEGACY_PARK,
        LEGACY_TRACK_UP, build_channel_snapshots, legacy_channel_number_color,
        legacy_intensity_color,
    };
    use std::collections::BTreeMap;

    #[test]
    fn flexi_filters_and_readouts_cover_all_modes() {
        assert_eq!(format_level_readout(0.5, LevelReadout::Percent), "50%");
        assert_eq!(format_level_readout(1.0, LevelReadout::Dmx255), "255");
        assert_eq!(format_level_readout(0.25, LevelReadout::Auto), "25%");

        let mut core = CoreApp::default();
        assert_eq!(
            filter_channels(&core, LiveFilter::All).len(),
            DEFAULT_MAX_CHANNELS as usize
        );

        core.execute("1 PATCH 1 / 1").expect("patch 1");
        core.execute("2 PATCH 1 / 10").expect("patch 2");
        if let Some(dev) = core.show.patch.get_mut(2) {
            dev.fixture_type = FixtureType::MovingHead;
        }

        core.execute("1 AT 50").expect("set 1");
        core.selection.select([2]);

        assert_eq!(
            filter_channels(&core, LiveFilter::All).len(),
            DEFAULT_MAX_CHANNELS as usize
        );
        assert_eq!(filter_channels(&core, LiveFilter::Patched), vec![1, 2]);
        assert_eq!(filter_channels(&core, LiveFilter::Active), vec![1]);
        assert_eq!(filter_channels(&core, LiveFilter::Devices), vec![2]);
        assert_eq!(filter_channels(&core, LiveFilter::Selected), vec![2]);
        assert_eq!(filter_channels(&core, LiveFilter::Manual), vec![1]);

        let snaps = build_channel_snapshots(&core, &[1, 3], LevelReadout::Percent);
        assert_eq!(legacy_channel_number_color(&snaps[0]), LEGACY_CH_PATCHED);
        assert_eq!(legacy_channel_number_color(&snaps[1]), LEGACY_CH_UNPATCHED);
        assert_eq!(legacy_intensity_color(&snaps[0]), LEGACY_MANUAL);
    }

    #[test]
    fn legacy_color_precedence_for_park_indep_and_tracking() {
        let mut core = CoreApp::default();
        core.execute("1 PATCH 1 / 1").expect("patch 1");
        core.execute("1 AT 80").expect("set 1");
        core.execute("RECORD CUE 1").expect("cue 1");
        core.execute("CLEAR").expect("clear");
        core.execute("GO").expect("go");

        let mut ch_map = BTreeMap::new();
        ch_map.insert(1, 0.5);
        core.show.independents.insert(Independent {
            index: 1,
            kind: IndependentType::Knob,
            text: "Ind".into(),
            level: 1.0,
            channels: ch_map,
        });

        let snaps = build_channel_snapshots(&core, &[1], LevelReadout::Percent);
        assert_eq!(legacy_channel_number_color(&snaps[0]), LEGACY_CH_INDEP);
        assert_eq!(legacy_intensity_color(&snaps[0]), LEGACY_TRACK_UP);

        core.execute("1 PARK AT 40").expect("park 1");
        let snaps_park = build_channel_snapshots(&core, &[1], LevelReadout::Percent);
        assert_eq!(legacy_intensity_color(&snaps_park[0]), LEGACY_PARK);
    }

    #[test]
    fn click_selection_supports_single_ctrl_toggle_and_shift_thru() {
        let mut core = CoreApp::default();
        let mut state = LiveViewState::default();
        let visible = vec![1, 2, 3, 4, 5];

        apply_channel_click(&mut core, &mut state, 2, &visible, false, false);
        assert_eq!(core.selection.as_slice(), &[2]);

        apply_channel_click(&mut core, &mut state, 4, &visible, false, true);
        assert_eq!(core.selection.as_slice(), &[2, 3, 4]);

        apply_channel_click(&mut core, &mut state, 3, &visible, true, false);
        assert_eq!(core.selection.as_slice(), &[2, 4]);

        apply_channel_click(&mut core, &mut state, 5, &visible, true, false);
        assert_eq!(core.selection.as_slice(), &[2, 4, 5]);
    }

    #[test]
    fn snapshots_compute_next_level_independent_effect_and_dynamic_cols() {
        let mut core = CoreApp::default();
        core.execute("1 AT 50").expect("1 at 50");
        core.execute("RECORD CUE 1").expect("cue 1");
        core.execute("1 AT 100").expect("1 at 100");
        core.execute("RECORD CUE 2").expect("cue 2");
        core.execute("CLEAR").expect("clear");
        core.execute("GO").expect("go cue 1");

        let mut ch_map = BTreeMap::new();
        ch_map.insert(1, 0.5);
        core.show.independents.insert(Independent {
            index: 1,
            kind: IndependentType::Knob,
            text: "Ind".into(),
            level: 1.0,
            channels: ch_map,
        });
        core.live.set_attr(1, "pan", 0.5);

        let snaps = build_channel_snapshots(&core, &[1], LevelReadout::Percent);
        assert_eq!(snaps.len(), 1);
        assert!(snaps[0].is_independent);
        assert_eq!(snaps[0].next_level, Some(1.0));
        assert!(snaps[0].focus.is_some());
        assert_eq!(
            snapshot::discover_family_params(&snaps, "focus"),
            vec!["pan"]
        );
    }
}
