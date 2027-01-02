//! Animated vector Effects editor with multi-layer 1D oscilloscope, 2D Pan/Tilt XY
//! visualizer, multi-channel phase distribution meters, templates, and Step FX editor.

use std::collections::BTreeMap;
use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::{BpmTapTracker, CoreApp, compute_channel_phases};
use olc_show::{
    CurveManager, DistributeDirection, EffectDefinition, EffectEnvelopeMode, EffectLayer,
    EffectMode, EffectStep, WaveformType, evaluate_layer_waveform, evaluate_waveform_shaped,
};

use crate::theme::DARK;

const EFFECT_PARAMETERS: [&str; 14] = [
    "intensity",
    "pan",
    "tilt",
    "color",
    "red",
    "green",
    "blue",
    "white",
    "amber",
    "zoom",
    "focus",
    "iris",
    "strobe",
    "color_temp",
];

const LAYER_COLORS: [Color32; 6] = [
    Color32::from_rgb(56, 174, 204),
    Color32::from_rgb(235, 168, 52),
    Color32::from_rgb(92, 204, 128),
    Color32::from_rgb(224, 96, 112),
    Color32::from_rgb(174, 132, 232),
    Color32::from_rgb(232, 212, 88),
];

/// Visualizer display mode in the Effects editor.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PreviewMode {
    #[default]
    Auto,
    Waveform1D,
    PanTilt2D,
}

impl PreviewMode {
    fn label(self) -> &'static str {
        match self {
            Self::Auto => "Auto (1D / 2D)",
            Self::Waveform1D => "1D Waveform",
            Self::PanTilt2D => "2D Pan/Tilt XY",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum EffectSectionTab {
    #[default]
    Layers,
    Steps,
}

/// Built-in effect presets matching the legacy template library.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EffectTemplate {
    DimmerSine,
    ChaseCanCan,
    CandleFlicker,
    CirclePanTilt,
    Figure8PanTilt,
    TiltWave,
    FlyInOut,
    TwoColorChase,
    ColorRainbow,
    ZoomPulse,
    StrobePulse,
    FourStepChase,
}

impl EffectTemplate {
    pub const ALL: [Self; 12] = [
        Self::DimmerSine,
        Self::ChaseCanCan,
        Self::CandleFlicker,
        Self::CirclePanTilt,
        Self::Figure8PanTilt,
        Self::TiltWave,
        Self::FlyInOut,
        Self::TwoColorChase,
        Self::ColorRainbow,
        Self::ZoomPulse,
        Self::StrobePulse,
        Self::FourStepChase,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::DimmerSine => "Dimmer Sine",
            Self::ChaseCanCan => "Chase Can-Can",
            Self::CandleFlicker => "Candle Flicker",
            Self::CirclePanTilt => "Circle (Pan/Tilt)",
            Self::Figure8PanTilt => "Figure-8 (Pan/Tilt)",
            Self::TiltWave => "Tilt Wave",
            Self::FlyInOut => "Fly-In / Fly-Out",
            Self::TwoColorChase => "Two-Color Chase",
            Self::ColorRainbow => "Color Rainbow (RGB)",
            Self::ZoomPulse => "Zoom Pulse",
            Self::StrobePulse => "Strobe Pulse",
            Self::FourStepChase => "4-Step Chase",
        }
    }
}

/// Transient state for the animated Effects editor.
#[derive(Debug, Clone)]
pub struct EffectsEditorState {
    pub selected_effect_id: Option<u32>,
    pub preview_running: bool,
    pub preview_phase: f32,
    pub preview_cycle: u32,
    pub preview_channels: usize,
    pub preview_mode: PreviewMode,
    pub selected_template: EffectTemplate,
    pub selected_step_idx: Option<usize>,
    section_tab: EffectSectionTab,
    last_fx_id: Option<u32>,
    pub tap_tracker: BpmTapTracker,
    pub started_at: Instant,
    pub step_channel_bufs: BTreeMap<usize, String>,
}

impl Default for EffectsEditorState {
    fn default() -> Self {
        Self {
            selected_effect_id: Some(1),
            preview_running: true,
            preview_phase: 0.0,
            preview_cycle: 0,
            preview_channels: 12,
            preview_mode: PreviewMode::Auto,
            selected_template: EffectTemplate::DimmerSine,
            selected_step_idx: None,
            section_tab: EffectSectionTab::Layers,
            last_fx_id: None,
            tap_tracker: BpmTapTracker::default(),
            started_at: Instant::now(),
            step_channel_bufs: BTreeMap::new(),
        }
    }
}

/// Parse `"1@100, 2@50"` or `"1:100; 2:50%"` into normalized `channel -> level` (`0.0..=1.0`).
pub fn parse_step_channels(raw: &str) -> BTreeMap<u32, f32> {
    let mut map = BTreeMap::new();
    for entry in raw
        .split([',', ';'])
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if let Some((ch_s, lvl_s)) = entry.split_once('@').or_else(|| entry.split_once(':')) {
            let lvl_clean = lvl_s.trim().trim_end_matches('%').trim();
            if let (Ok(ch), Ok(lvl)) = (ch_s.trim().parse::<u32>(), lvl_clean.parse::<f32>())
                && ch >= 1
            {
                map.insert(ch, (lvl / 100.0).clamp(0.0, 1.0));
            }
        } else if let Ok(ch) = entry.parse::<u32>()
            && ch >= 1
        {
            map.insert(ch, 1.0);
        }
    }
    map
}

/// Format normalized `channel -> level` into `"1@100, 2@50"`.
pub fn format_step_channels(channels: &BTreeMap<u32, f32>) -> String {
    channels
        .iter()
        .map(|(&ch, &lvl)| format!("{ch}@{:.0}", lvl * 100.0))
        .collect::<Vec<_>>()
        .join(", ")
}

fn make_layer(
    parameter: &str,
    waveform: WaveformType,
    mode: EffectMode,
    size: f32,
    phase_offset_deg: f32,
    freq_mult: f32,
    duty_cycle: f32,
) -> EffectLayer {
    EffectLayer {
        parameter: parameter.into(),
        waveform,
        mode,
        size,
        phase_offset_deg,
        freq_mult,
        duty_cycle,
        softness: 0.0,
        low_value: None,
        high_value: None,
        curve_id: None,
    }
}

/// Create a default Sine intensity [`EffectDefinition`].
pub fn default_effect(number: u32) -> EffectDefinition {
    EffectDefinition {
        number,
        label: format!("Effect {number}"),
        layers: vec![make_layer(
            "intensity",
            WaveformType::Sine,
            EffectMode::Relative,
            1.0,
            0.0,
            1.0,
            0.5,
        )],
        steps: Vec::new(),
        single_shot: false,
        background_level: None,
        cycle_time: 2.0,
        bpm: None,
        direction: DistributeDirection::Forward,
        groups: 1,
        blocks: 1,
        wings: 1,
        envelope_mode: EffectEnvelopeMode::Immediate,
    }
}

/// Create a default 2-step chaser [`EffectDefinition`].
pub fn default_step_effect(number: u32) -> EffectDefinition {
    let mut ch1 = BTreeMap::new();
    ch1.insert(1, 1.0);
    let mut ch2 = BTreeMap::new();
    ch2.insert(2, 1.0);
    EffectDefinition {
        number,
        label: format!("Chase {number}"),
        layers: Vec::new(),
        steps: vec![
            EffectStep {
                channels: ch1,
                in_time: 0.05,
                dwell_time: 0.45,
                out_time: 0.05,
                label: "Step 1".into(),
                ..Default::default()
            },
            EffectStep {
                channels: ch2,
                in_time: 0.05,
                dwell_time: 0.45,
                out_time: 0.05,
                label: "Step 2".into(),
                ..Default::default()
            },
        ],
        single_shot: false,
        background_level: None,
        cycle_time: 2.0,
        bpm: None,
        direction: DistributeDirection::Forward,
        groups: 1,
        blocks: 1,
        wings: 1,
        envelope_mode: EffectEnvelopeMode::Immediate,
    }
}

/// Instantiate an [`EffectDefinition`] from a built-in [`EffectTemplate`].
pub fn effect_from_template(number: u32, template: EffectTemplate) -> EffectDefinition {
    match template {
        EffectTemplate::DimmerSine => {
            let mut fx = default_effect(number);
            fx.label = "Dimmer Sine".into();
            fx
        }
        EffectTemplate::ChaseCanCan => {
            let mut layer = make_layer(
                "intensity",
                WaveformType::Pulse,
                EffectMode::Absolute,
                1.0,
                0.0,
                1.0,
                0.25,
            );
            layer.softness = 0.2;
            layer.low_value = Some(0.0);
            layer.high_value = Some(1.0);
            EffectDefinition {
                number,
                label: "Chase Can-Can".into(),
                layers: vec![layer],
                steps: Vec::new(),
                single_shot: false,
                background_level: None,
                cycle_time: 1.5,
                bpm: None,
                direction: DistributeDirection::Forward,
                groups: 4,
                blocks: 1,
                wings: 1,
                envelope_mode: EffectEnvelopeMode::Immediate,
            }
        }
        EffectTemplate::CandleFlicker => {
            let mut layer = make_layer(
                "intensity",
                WaveformType::Random,
                EffectMode::Relative,
                0.25,
                0.0,
                1.0,
                0.5,
            );
            layer.softness = 0.8;
            EffectDefinition {
                number,
                label: "Candle Flicker".into(),
                layers: vec![layer],
                steps: Vec::new(),
                single_shot: false,
                background_level: None,
                cycle_time: 0.4,
                bpm: None,
                direction: DistributeDirection::Random,
                groups: 1,
                blocks: 1,
                wings: 1,
                envelope_mode: EffectEnvelopeMode::Immediate,
            }
        }
        EffectTemplate::TiltWave => EffectDefinition {
            number,
            label: "Tilt Wave".into(),
            layers: vec![make_layer(
                "tilt",
                WaveformType::Sine,
                EffectMode::Relative,
                0.5,
                0.0,
                1.0,
                0.5,
            )],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 3.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 2,
            envelope_mode: EffectEnvelopeMode::Immediate,
        },
        EffectTemplate::FlyInOut => {
            let mut int_layer = make_layer(
                "intensity",
                WaveformType::Pulse,
                EffectMode::Absolute,
                1.0,
                90.0,
                1.0,
                0.5,
            );
            int_layer.softness = 0.5;
            int_layer.low_value = Some(0.0);
            int_layer.high_value = Some(1.0);
            EffectDefinition {
                number,
                label: "Fly-In / Fly-Out".into(),
                layers: vec![
                    make_layer(
                        "tilt",
                        WaveformType::SawUp,
                        EffectMode::Relative,
                        0.5,
                        0.0,
                        1.0,
                        0.5,
                    ),
                    int_layer,
                ],
                steps: Vec::new(),
                single_shot: false,
                background_level: None,
                cycle_time: 4.0,
                bpm: None,
                direction: DistributeDirection::Forward,
                groups: 1,
                blocks: 1,
                wings: 1,
                envelope_mode: EffectEnvelopeMode::Immediate,
            }
        }
        EffectTemplate::TwoColorChase => EffectDefinition {
            number,
            label: "Two-Color Chase".into(),
            layers: vec![
                make_layer(
                    "red",
                    WaveformType::Square,
                    EffectMode::Absolute,
                    1.0,
                    0.0,
                    1.0,
                    0.5,
                ),
                make_layer(
                    "blue",
                    WaveformType::Square,
                    EffectMode::Absolute,
                    1.0,
                    180.0,
                    1.0,
                    0.5,
                ),
            ],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 2.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 2,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        },
        EffectTemplate::ZoomPulse => EffectDefinition {
            number,
            label: "Zoom Pulse".into(),
            layers: vec![make_layer(
                "zoom",
                WaveformType::Sine,
                EffectMode::Relative,
                0.5,
                0.0,
                1.0,
                0.5,
            )],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 2.5,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 2,
            envelope_mode: EffectEnvelopeMode::Immediate,
        },
        EffectTemplate::CirclePanTilt => EffectDefinition {
            number,
            label: "Circle".into(),
            layers: vec![
                make_layer(
                    "pan",
                    WaveformType::Sine,
                    EffectMode::Relative,
                    0.5,
                    0.0,
                    1.0,
                    0.5,
                ),
                make_layer(
                    "tilt",
                    WaveformType::Cosine,
                    EffectMode::Relative,
                    0.5,
                    0.0,
                    1.0,
                    0.5,
                ),
            ],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 4.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        },
        EffectTemplate::Figure8PanTilt => EffectDefinition {
            number,
            label: "Figure-8".into(),
            layers: vec![
                make_layer(
                    "pan",
                    WaveformType::Sine,
                    EffectMode::Relative,
                    0.6,
                    0.0,
                    1.0,
                    0.5,
                ),
                make_layer(
                    "tilt",
                    WaveformType::Sine,
                    EffectMode::Relative,
                    0.4,
                    0.0,
                    2.0,
                    0.5,
                ),
            ],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 5.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        },
        EffectTemplate::ColorRainbow => EffectDefinition {
            number,
            label: "Color Rainbow".into(),
            layers: vec![
                make_layer(
                    "red",
                    WaveformType::Sine,
                    EffectMode::Absolute,
                    1.0,
                    0.0,
                    1.0,
                    0.5,
                ),
                make_layer(
                    "green",
                    WaveformType::Sine,
                    EffectMode::Absolute,
                    1.0,
                    120.0,
                    1.0,
                    0.5,
                ),
                make_layer(
                    "blue",
                    WaveformType::Sine,
                    EffectMode::Absolute,
                    1.0,
                    240.0,
                    1.0,
                    0.5,
                ),
            ],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 6.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        },
        EffectTemplate::StrobePulse => EffectDefinition {
            number,
            label: "Strobe Pulse".into(),
            layers: vec![make_layer(
                "intensity",
                WaveformType::Pulse,
                EffectMode::Absolute,
                1.0,
                0.0,
                1.0,
                0.15,
            )],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 0.5,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        },
        EffectTemplate::FourStepChase => {
            let steps = (1..=4u32)
                .map(|ch| {
                    let mut channels = BTreeMap::new();
                    channels.insert(ch, 1.0);
                    EffectStep {
                        channels,
                        in_time: 0.05,
                        dwell_time: 0.4,
                        out_time: 0.05,
                        label: format!("Step {ch}"),
                        ..Default::default()
                    }
                })
                .collect();
            EffectDefinition {
                number,
                label: "4-Step Chase".into(),
                layers: Vec::new(),
                steps,
                single_shot: false,
                background_level: None,
                cycle_time: 2.0,
                bpm: None,
                direction: DistributeDirection::Forward,
                groups: 1,
                blocks: 1,
                wings: 1,
                envelope_mode: EffectEnvelopeMode::Immediate,
            }
        }
    }
}

/// Capture live arbitrated channel levels for a new or updated [`EffectStep`].
pub fn capture_live_step_channels(core: &CoreApp) -> BTreeMap<u32, f32> {
    let arb = core.arbitrate();
    if core.selection.is_empty() {
        arb.channels
            .into_iter()
            .filter(|&(_ch, lvl)| lvl > 0.001)
            .collect()
    } else {
        core.selection
            .as_slice()
            .iter()
            .map(|&ch| (ch, arb.channels.get(&ch).copied().unwrap_or(0.0)))
            .collect()
    }
}

enum PoolAction {
    None,
    Apply(u32),
    Stop(u32),
    StopAll,
    Delete(u32),
}

enum StepLiveAction {
    None,
    AddFromLive,
    CaptureToSelected(usize),
}

/// Render the animated Effects editor view.
pub fn show_effects_editor(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut EffectsEditorState,
    dt: f32,
) {
    if state.selected_effect_id.is_none() {
        state.selected_effect_id = core.show.effects.iter().next().map(|(&id, _)| id);
    }

    if state.last_fx_id != state.selected_effect_id {
        state.last_fx_id = state.selected_effect_id;
        state.step_channel_bufs.clear();
        state.selected_step_idx = None;
        if let Some(id) = state.selected_effect_id
            && let Some(fx) = core.show.effects.get(id)
        {
            state.section_tab = if !fx.steps.is_empty() && fx.layers.is_empty() {
                EffectSectionTab::Steps
            } else {
                EffectSectionTab::Layers
            };
        }
    }

    let avail = ui.available_size();
    let left_w = (avail.x * 0.27).clamp(245.0, 320.0);
    let pane_h = avail.y.max(260.0);
    let mut pool_action = PoolAction::None;

    ui.horizontal_top(|ui| {
        ui.allocate_ui_with_layout(
            Vec2::new(left_w, pane_h),
            egui::Layout::top_down(egui::Align::Min),
            |ui| {
                pool_action = show_left_pool_panel(ui, core, state, pane_h);
            },
        );

        ui.separator();

        ui.vertical(|ui| {
            ui.set_min_height(pane_h);
            show_right_editor_panel(ui, core, state, dt, &mut pool_action);
        });
    });

    match pool_action {
        PoolAction::None => {}
        PoolAction::Apply(id) => {
            let mut targets = core.selection.as_slice().to_vec();
            if targets.is_empty() {
                targets = core.available_channels();
            }
            core.start_effect(id, targets);
        }
        PoolAction::Stop(id) => {
            core.stop_effect(id);
        }
        PoolAction::StopAll => {
            core.stop_all_effects();
        }
        PoolAction::Delete(id) => {
            core.stop_effect(id);
            core.show.effects.remove(id);
            state.selected_effect_id = core.show.effects.iter().next().map(|(&nid, _)| nid);
        }
    }
}

fn next_effect_id(core: &CoreApp) -> u32 {
    core.show
        .effects
        .iter()
        .map(|(&id, _)| id)
        .max()
        .map_or(1, |m| m + 1)
}

fn show_left_pool_panel(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut EffectsEditorState,
    pane_h: f32,
) -> PoolAction {
    let mut action = PoolAction::None;

    ui.horizontal(|ui| {
        if ui.small_button("+ New").clicked() {
            let id = next_effect_id(core);
            core.show.effects.insert(default_effect(id));
            state.selected_effect_id = Some(id);
            state.section_tab = EffectSectionTab::Layers;
        }
        if ui.small_button("+ Step FX").clicked() {
            let id = next_effect_id(core);
            core.show.effects.insert(default_step_effect(id));
            state.selected_effect_id = Some(id);
            state.section_tab = EffectSectionTab::Steps;
        }
        if ui
            .add_enabled(
                state.selected_effect_id.is_some(),
                egui::Button::new("Delete").small(),
            )
            .clicked()
            && let Some(id) = state.selected_effect_id
        {
            action = PoolAction::Delete(id);
        }
    });

    ui.horizontal(|ui| {
        egui::ComboBox::from_id_salt("fx_template_combo")
            .selected_text(state.selected_template.label())
            .width((ui.available_width() - 48.0).max(120.0))
            .show_ui(ui, |ui| {
                for tpl in EffectTemplate::ALL {
                    ui.selectable_value(&mut state.selected_template, tpl, tpl.label());
                }
            });
        if ui.small_button("+ Tpl").clicked() {
            let id = next_effect_id(core);
            let fx = effect_from_template(id, state.selected_template);
            let is_step = !fx.steps.is_empty() && fx.layers.is_empty();
            core.show.effects.insert(fx);
            state.selected_effect_id = Some(id);
            state.section_tab = if is_step {
                EffectSectionTab::Steps
            } else {
                EffectSectionTab::Layers
            };
        }
    });

    ui.separator();

    let entries: Vec<(u32, String, String, bool)> = core
        .show
        .effects
        .iter()
        .map(|(&id, fx)| {
            let rate = if let Some(bpm) = fx.bpm {
                format!("{bpm:.0}B")
            } else {
                format!("{:.1}s", fx.cycle_time)
            };
            (id, fx.label.clone(), rate, core.effects.is_running(id))
        })
        .collect();

    let list_h = (pane_h - 104.0).max(100.0);
    egui::ScrollArea::vertical()
        .id_salt("effects_pool_scroll")
        .max_height(list_h)
        .auto_shrink([false, false])
        .show(ui, |ui| {
            if entries.is_empty() {
                ui.label(RichText::new("No effects yet.").color(DARK.text_muted));
                return;
            }
            egui::Grid::new("effects_pool_grid")
                .striped(true)
                .spacing([6.0, 3.0])
                .show(ui, |ui| {
                    for hdr in ["#", "Label", "Rate", "Run"] {
                        ui.label(
                            RichText::new(hdr)
                                .small()
                                .strong()
                                .color(DARK.text_secondary),
                        );
                    }
                    ui.end_row();

                    for (id, label, rate, running) in entries {
                        let selected = state.selected_effect_id == Some(id);
                        let r_id =
                            ui.selectable_label(selected, RichText::new(format!("{id}")).strong());
                        let r_lbl = ui.selectable_label(selected, label);
                        ui.label(
                            RichText::new(rate)
                                .monospace()
                                .small()
                                .color(DARK.text_secondary),
                        );
                        if running {
                            ui.label(RichText::new("RUN").monospace().small().color(DARK.success));
                        } else {
                            ui.label(RichText::new("—").small().color(DARK.text_muted));
                        }
                        ui.end_row();

                        if r_id.clicked() || r_lbl.clicked() {
                            state.selected_effect_id = Some(id);
                        }
                    }
                });
        });

    ui.separator();
    ui.horizontal(|ui| {
        if ui
            .add_enabled(
                state.selected_effect_id.is_some(),
                egui::Button::new("Apply").small(),
            )
            .clicked()
            && let Some(id) = state.selected_effect_id
        {
            action = PoolAction::Apply(id);
        }
        if ui
            .add_enabled(
                state
                    .selected_effect_id
                    .is_some_and(|id| core.effects.is_running(id)),
                egui::Button::new("Stop").small(),
            )
            .clicked()
            && let Some(id) = state.selected_effect_id
        {
            action = PoolAction::Stop(id);
        }
        if ui.small_button("All Off").clicked() {
            action = PoolAction::StopAll;
        }
    });

    action
}

fn show_right_editor_panel(
    ui: &mut egui::Ui,
    core: &mut CoreApp,
    state: &mut EffectsEditorState,
    dt: f32,
    pool_action: &mut PoolAction,
) {
    let Some(sel_id) = state.selected_effect_id else {
        if ui.button("Create First Effect (FX 1)").clicked() {
            core.show.effects.insert(default_effect(1));
            state.selected_effect_id = Some(1);
        }
        return;
    };

    let is_live = core.effects.is_running(sel_id);
    ui.horizontal_wrapped(|ui| {
        if ui.button(olc_i18n::tr("Tap BPM")).clicked() {
            let now = state.started_at.elapsed().as_secs_f64();
            if let Some(bpm) = state.tap_tracker.tap(now) {
                core.effects.bpm_override = Some(bpm);
            }
        }
        if let Some(bpm) = core.effects.bpm_override {
            ui.label(
                RichText::new(format!("Tap: {bpm:.1} BPM"))
                    .monospace()
                    .small()
                    .color(DARK.accent),
            );
            if ui.small_button("×").clicked() {
                core.effects.bpm_override = None;
                state.tap_tracker.reset();
            }
        }
        ui.separator();
        ui.label("Rate:");
        ui.add(
            egui::DragValue::new(&mut core.effects.global_rate_master)
                .range(0.0..=4.0)
                .speed(0.05),
        );
        ui.label("Size:");
        ui.add(
            egui::DragValue::new(&mut core.effects.global_size_master)
                .range(0.0..=2.0)
                .speed(0.05),
        );
        ui.separator();
        let play_txt = if state.preview_running {
            "Pause Preview"
        } else {
            "Play Preview"
        };
        if ui.small_button(play_txt).clicked() {
            state.preview_running = !state.preview_running;
        }
        let live_btn = egui::Button::new(
            RichText::new(if is_live {
                "Stop Live FX"
            } else {
                "Run on Selection"
            })
            .color(if is_live {
                DARK.text_primary
            } else {
                DARK.success
            }),
        )
        .fill(if is_live {
            DARK.danger
        } else {
            DARK.bg_control
        });
        if ui.add(live_btn).clicked() {
            *pool_action = if is_live {
                PoolAction::Stop(sel_id)
            } else {
                PoolAction::Apply(sel_id)
            };
        }
    });

    ui.separator();

    let live_step_channels = capture_live_step_channels(core);
    let selected_channels: Vec<u32> = core.selection.as_slice().to_vec();
    let curves = &core.show.curves;

    let Some(fx) = core.show.effects.get_mut(sel_id) else {
        return;
    };

    let preview_period = if !fx.steps.is_empty() && fx.layers.is_empty() {
        step_preview_total_duration(fx)
    } else {
        fx.cycle_time
    };
    if state.preview_running && preview_period > 0.05 {
        let next = state.preview_phase + dt / preview_period;
        if next >= 1.0 {
            state.preview_cycle = state.preview_cycle.wrapping_add(next.floor() as u32);
        }
        state.preview_phase = next.rem_euclid(1.0);
    }

    // Top split: Properties (left) | Visualizer (right), strictly bounded in height
    // so the vertical separator never stretches across the entire pane.
    let top_row_w = ui.available_width();
    ui.allocate_ui_with_layout(
        Vec2::new(top_row_w, 234.0),
        egui::Layout::left_to_right(egui::Align::Min),
        |ui| {
            ui.vertical(|ui| {
                ui.set_width(335.0);
                show_global_properties_grid(ui, fx, sel_id);
            });
            ui.separator();
            ui.vertical(|ui| {
                show_visualizer_panel(ui, fx, state, &selected_channels, curves);
            });
        },
    );

    ui.separator();

    // Bottom section: Layers / Steps tabs filling remaining height
    ui.horizontal(|ui| {
        ui.selectable_value(
            &mut state.section_tab,
            EffectSectionTab::Layers,
            format!("Effect Layers ({})", fx.layers.len()),
        );
        ui.selectable_value(
            &mut state.section_tab,
            EffectSectionTab::Steps,
            format!("Effect Steps ({})", fx.steps.len()),
        );
    });
    ui.separator();

    match state.section_tab {
        EffectSectionTab::Layers => show_layers_table(ui, fx, sel_id, curves),
        EffectSectionTab::Steps => {
            let live_action = show_steps_table(ui, fx, state);
            match live_action {
                StepLiveAction::None => {}
                StepLiveAction::AddFromLive => {
                    let next_num = fx.steps.len() + 1;
                    fx.steps.push(EffectStep {
                        channels: live_step_channels,
                        in_time: 0.1,
                        dwell_time: 0.5,
                        out_time: 0.1,
                        label: format!("Step {next_num}"),
                        ..Default::default()
                    });
                    state.selected_step_idx = Some(fx.steps.len() - 1);
                    state.step_channel_bufs.clear();
                }
                StepLiveAction::CaptureToSelected(idx) => {
                    if let Some(st) = fx.steps.get_mut(idx) {
                        st.channels = live_step_channels;
                        state.step_channel_bufs.clear();
                    }
                }
            }
        }
    }
}

fn show_global_properties_grid(ui: &mut egui::Ui, fx: &mut EffectDefinition, sel_id: u32) {
    egui::Grid::new(("fx_props_grid", sel_id))
        .spacing([8.0, 4.0])
        .show(ui, |ui| {
            ui.label("Label:");
            ui.add(egui::TextEdit::singleline(&mut fx.label).desired_width(120.0));
            ui.checkbox(&mut fx.single_shot, olc_i18n::tr("Single Shot"));
            ui.end_row();

            ui.label("Cycle (s):");
            if ui
                .add(
                    egui::DragValue::new(&mut fx.cycle_time)
                        .range(0.05..=120.0)
                        .speed(0.05)
                        .suffix("s"),
                )
                .changed()
                && fx.bpm.is_some()
            {
                fx.bpm = Some(60.0 / fx.cycle_time.max(0.05));
            }
            let mut use_bpm = fx.bpm.is_some();
            ui.horizontal(|ui| {
                if ui.checkbox(&mut use_bpm, "BPM").changed() {
                    fx.bpm = if use_bpm {
                        Some(60.0 / fx.cycle_time.max(0.05))
                    } else {
                        None
                    };
                }
                let mut bpm_val = fx.bpm.unwrap_or(60.0 / fx.cycle_time.max(0.05));
                if ui
                    .add_enabled(
                        use_bpm,
                        egui::DragValue::new(&mut bpm_val)
                            .range(1.0..=600.0)
                            .speed(1.0),
                    )
                    .changed()
                {
                    fx.bpm = Some(bpm_val);
                    fx.cycle_time = 60.0 / bpm_val.max(1.0);
                }
            });
            ui.end_row();

            ui.label("Dir:");
            egui::ComboBox::from_id_salt(("fx_dir", sel_id))
                .selected_text(format!("{:?}", fx.direction))
                .width(105.0)
                .show_ui(ui, |ui| {
                    for dir in [
                        DistributeDirection::Forward,
                        DistributeDirection::Backward,
                        DistributeDirection::Bounce,
                        DistributeDirection::Random,
                    ] {
                        ui.selectable_value(&mut fx.direction, dir, format!("{dir:?}"));
                    }
                });
            let is_step_only = !fx.steps.is_empty() && fx.layers.is_empty();
            ui.horizontal(|ui| {
                ui.label("Grp:");
                ui.add_enabled(
                    !is_step_only,
                    egui::DragValue::new(&mut fx.groups).range(0..=64),
                );
            });
            ui.end_row();

            ui.label("Blocks:");
            ui.add_enabled(
                !is_step_only,
                egui::DragValue::new(&mut fx.blocks).range(1..=64),
            );
            ui.horizontal(|ui| {
                ui.label("Wings:");
                ui.add_enabled(
                    !is_step_only,
                    egui::DragValue::new(&mut fx.wings).range(1..=16),
                );
            });
            ui.end_row();

            ui.label("Envelope:");
            egui::ComboBox::from_id_salt(("fx_env", sel_id))
                .selected_text(format!("{:?}", fx.envelope_mode))
                .width(120.0)
                .show_ui(ui, |ui| {
                    for env in [
                        EffectEnvelopeMode::Immediate,
                        EffectEnvelopeMode::FadeBySize,
                        EffectEnvelopeMode::FadeByRate,
                        EffectEnvelopeMode::FadeBySizeAndRate,
                    ] {
                        ui.selectable_value(&mut fx.envelope_mode, env, format!("{env:?}"));
                    }
                });
            ui.horizontal(|ui| {
                let mut has_bg = fx.background_level.is_some();
                if ui.checkbox(&mut has_bg, "BG").changed() {
                    fx.background_level = if has_bg { Some(0.1) } else { None };
                }
                if let Some(bg) = &mut fx.background_level {
                    let mut pct = *bg * 100.0;
                    if ui
                        .add(
                            egui::DragValue::new(&mut pct)
                                .range(0.0..=100.0)
                                .suffix("%"),
                        )
                        .changed()
                    {
                        *bg = (pct / 100.0).clamp(0.0, 1.0);
                    }
                }
            });
            ui.end_row();
        });
}

fn show_visualizer_panel(
    ui: &mut egui::Ui,
    fx: &EffectDefinition,
    state: &mut EffectsEditorState,
    selected_channels: &[u32],
    curves: &CurveManager,
) {
    let is_step_only = !fx.steps.is_empty() && fx.layers.is_empty();
    if is_step_only {
        draw_step_based_visualizer(ui, fx, state.preview_phase);
        return;
    }

    let using_selection = !selected_channels.is_empty();
    let meter_count = if using_selection {
        selected_channels.len().clamp(1, 24)
    } else {
        state.preview_channels.clamp(4, 24)
    };

    ui.horizontal(|ui| {
        ui.label(
            RichText::new("Visualizer:")
                .small()
                .color(DARK.text_secondary),
        );
        egui::ComboBox::from_id_salt("fx_preview_mode")
            .selected_text(state.preview_mode.label())
            .show_ui(ui, |ui| {
                for mode in [
                    PreviewMode::Auto,
                    PreviewMode::Waveform1D,
                    PreviewMode::PanTilt2D,
                ] {
                    ui.selectable_value(&mut state.preview_mode, mode, mode.label());
                }
            });
        ui.label(
            RichText::new("Preview Ch:")
                .small()
                .color(DARK.text_secondary),
        )
        .on_hover_text("Number of simulated channels when no fixtures are selected");
        ui.add_enabled(
            !using_selection,
            egui::DragValue::new(&mut state.preview_channels).range(4..=24),
        )
        .on_hover_text("Number of simulated channels when no fixtures are selected");
    });

    let has_pan = fx
        .layers
        .iter()
        .any(|l| l.parameter.eq_ignore_ascii_case("pan"));
    let has_tilt = fx
        .layers
        .iter()
        .any(|l| l.parameter.eq_ignore_ascii_case("tilt"));
    let show_2d = match state.preview_mode {
        PreviewMode::Auto => has_pan && has_tilt,
        PreviewMode::PanTilt2D => true,
        PreviewMode::Waveform1D => false,
    };

    if show_2d {
        draw_pan_tilt_2d(
            ui,
            fx,
            state.preview_phase,
            state.preview_cycle,
            meter_count,
            curves,
        );
    } else {
        draw_oscilloscope_multi(
            ui,
            fx,
            state.preview_phase,
            state.preview_cycle,
            meter_count,
            curves,
        );
    }
    ui.add_space(4.0);
    draw_phase_meters(
        ui,
        fx,
        state.preview_phase,
        state.preview_cycle,
        selected_channels,
        meter_count,
        curves,
    );
}

fn show_layers_table(
    ui: &mut egui::Ui,
    fx: &mut EffectDefinition,
    sel_id: u32,
    curves: &CurveManager,
) {
    ui.horizontal(|ui| {
        if ui.small_button("+ Add Layer").clicked() {
            let param = if fx.layers.is_empty() {
                "intensity"
            } else {
                "pan"
            };
            fx.layers.push(make_layer(
                param,
                WaveformType::Sine,
                EffectMode::Relative,
                0.5,
                0.0,
                1.0,
                0.5,
            ));
        }
    });

    if fx.layers.is_empty() {
        ui.label(RichText::new("No modulation layers (Step-based effect).").color(DARK.text_muted));
        return;
    }

    let can_remove = fx.layers.len() > 1 || !fx.steps.is_empty();
    let mut remove_idx = None;
    egui::ScrollArea::both()
        .id_salt("fx_layers_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("fx_layers_grid")
                .striped(true)
                .spacing([6.0, 4.0])
                .show(ui, |ui| {
                    for hdr in [
                        "#", "Param", "Mode", "Wave", "Curve", "Size", "Ph°", "Freq", "Duty%",
                        "Soft%", "Low", "High", "",
                    ] {
                        ui.label(RichText::new(hdr).small().strong());
                    }
                    ui.end_row();

                    for (i, layer) in fx.layers.iter_mut().enumerate() {
                        let color = LAYER_COLORS[i % LAYER_COLORS.len()];
                        ui.label(
                            RichText::new(format!("L{}", i + 1))
                                .monospace()
                                .small()
                                .color(color),
                        );
                        egui::ComboBox::from_id_salt(("fx_l_param", sel_id, i))
                            .selected_text(&layer.parameter)
                            .width(82.0)
                            .show_ui(ui, |ui| {
                                for p in EFFECT_PARAMETERS {
                                    ui.selectable_value(&mut layer.parameter, p.into(), p);
                                }
                            });
                        egui::ComboBox::from_id_salt(("fx_l_mode", sel_id, i))
                            .selected_text(format!("{:?}", layer.mode))
                            .width(72.0)
                            .show_ui(ui, |ui| {
                                ui.selectable_value(
                                    &mut layer.mode,
                                    EffectMode::Relative,
                                    "Relative",
                                );
                                ui.selectable_value(
                                    &mut layer.mode,
                                    EffectMode::Absolute,
                                    "Absolute",
                                );
                            });
                        egui::ComboBox::from_id_salt(("fx_l_wave", sel_id, i))
                            .selected_text(format!("{:?}", layer.waveform))
                            .width(78.0)
                            .show_ui(ui, |ui| {
                                for wf in [
                                    WaveformType::Sine,
                                    WaveformType::Cosine,
                                    WaveformType::Triangle,
                                    WaveformType::Square,
                                    WaveformType::SawUp,
                                    WaveformType::SawDown,
                                    WaveformType::Pulse,
                                    WaveformType::Rainbow,
                                    WaveformType::Random,
                                    WaveformType::Curve,
                                ] {
                                    ui.selectable_value(&mut layer.waveform, wf, format!("{wf:?}"));
                                }
                            });
                        if layer.waveform == WaveformType::Curve {
                            let cur_label =
                                layer.curve_id.and_then(|cid| curves.get(cid)).map_or_else(
                                    || "Linear".to_string(),
                                    |c| format!("{} {}", c.id, c.name),
                                );
                            egui::ComboBox::from_id_salt(("fx_l_curve", sel_id, i))
                                .selected_text(cur_label)
                                .width(84.0)
                                .show_ui(ui, |ui| {
                                    ui.selectable_value(&mut layer.curve_id, None, "None");
                                    for (&cid, c) in curves.iter() {
                                        ui.selectable_value(
                                            &mut layer.curve_id,
                                            Some(cid),
                                            format!("{cid} {}", c.name),
                                        );
                                    }
                                });
                        } else {
                            ui.label(RichText::new("-").color(DARK.text_muted));
                        }
                        ui.add(
                            egui::DragValue::new(&mut layer.size)
                                .range(0.0..=1.0)
                                .speed(0.02),
                        );
                        ui.add(
                            egui::DragValue::new(&mut layer.phase_offset_deg)
                                .range(-360.0..=360.0)
                                .speed(5.0)
                                .suffix("°"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut layer.freq_mult)
                                .range(0.25..=8.0)
                                .speed(0.05)
                                .prefix("×"),
                        );
                        let mut duty_pct = layer.duty_cycle * 100.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut duty_pct)
                                    .range(5.0..=95.0)
                                    .speed(1.0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            layer.duty_cycle = (duty_pct / 100.0).clamp(0.05, 0.95);
                        }
                        let mut soft_pct = layer.softness * 100.0;
                        if ui
                            .add(
                                egui::DragValue::new(&mut soft_pct)
                                    .range(0.0..=100.0)
                                    .speed(1.0)
                                    .suffix("%"),
                            )
                            .changed()
                        {
                            layer.softness = (soft_pct / 100.0).clamp(0.0, 1.0);
                        }

                        let mut has_low = layer.low_value.is_some();
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut has_low, "").changed() {
                                layer.low_value = has_low.then_some(0.0);
                            }
                            if let Some(lv) = &mut layer.low_value {
                                ui.add(egui::DragValue::new(lv).range(0.0..=1.0).speed(0.02));
                            }
                        });

                        let mut has_high = layer.high_value.is_some();
                        ui.horizontal(|ui| {
                            if ui.checkbox(&mut has_high, "").changed() {
                                layer.high_value = has_high.then_some(1.0);
                            }
                            if let Some(hv) = &mut layer.high_value {
                                ui.add(egui::DragValue::new(hv).range(0.0..=1.0).speed(0.02));
                            }
                        });

                        if ui
                            .add_enabled(can_remove, egui::Button::new("×").small())
                            .clicked()
                        {
                            remove_idx = Some(i);
                        }
                        ui.end_row();
                    }
                });
        });

    if let Some(idx) = remove_idx {
        fx.layers.remove(idx);
    }
}

fn show_steps_table(
    ui: &mut egui::Ui,
    fx: &mut EffectDefinition,
    state: &mut EffectsEditorState,
) -> StepLiveAction {
    let mut live_action = StepLiveAction::None;
    let sel_step = state.selected_step_idx.filter(|&i| i < fx.steps.len());

    ui.horizontal_wrapped(|ui| {
        if ui.small_button("+ Step").clicked() {
            let next_num = fx.steps.len() + 1;
            fx.steps.push(EffectStep {
                channels: BTreeMap::new(),
                in_time: 0.1,
                dwell_time: 0.5,
                out_time: 0.1,
                label: format!("Step {next_num}"),
                ..Default::default()
            });
            state.selected_step_idx = Some(fx.steps.len() - 1);
            state.step_channel_bufs.clear();
        }
        if ui.small_button("+ From Live").clicked() {
            live_action = StepLiveAction::AddFromLive;
        }
        if ui
            .add_enabled(
                sel_step.is_some(),
                egui::Button::new("Capture Live").small(),
            )
            .clicked()
            && let Some(idx) = sel_step
        {
            live_action = StepLiveAction::CaptureToSelected(idx);
        }
        if ui
            .add_enabled(sel_step.is_some(), egui::Button::new("Duplicate").small())
            .clicked()
            && let Some(idx) = sel_step
        {
            let mut copy = fx.steps[idx].clone();
            copy.label = format!("{} (Copy)", copy.label);
            fx.steps.insert(idx + 1, copy);
            state.selected_step_idx = Some(idx + 1);
            state.step_channel_bufs.clear();
        }
        if ui
            .add_enabled(
                sel_step.is_some_and(|i| i > 0),
                egui::Button::new("▲").small(),
            )
            .clicked()
            && let Some(idx) = sel_step
        {
            fx.steps.swap(idx, idx - 1);
            state.selected_step_idx = Some(idx - 1);
            state.step_channel_bufs.clear();
        }
        if ui
            .add_enabled(
                sel_step.is_some_and(|i| i + 1 < fx.steps.len()),
                egui::Button::new("▼").small(),
            )
            .clicked()
            && let Some(idx) = sel_step
        {
            fx.steps.swap(idx, idx + 1);
            state.selected_step_idx = Some(idx + 1);
            state.step_channel_bufs.clear();
        }
        if ui
            .add_enabled(sel_step.is_some(), egui::Button::new("- Remove").small())
            .clicked()
            && let Some(idx) = sel_step
        {
            fx.steps.remove(idx);
            state.selected_step_idx = if fx.steps.is_empty() {
                None
            } else {
                Some(idx.min(fx.steps.len() - 1))
            };
            state.step_channel_bufs.clear();
        }
    });

    if fx.steps.is_empty() {
        ui.label(
            RichText::new("No steps defined. Click + Step or + From Live.").color(DARK.text_muted),
        );
        return live_action;
    }

    egui::ScrollArea::both()
        .id_salt("fx_steps_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            egui::Grid::new("fx_steps_grid")
                .striped(true)
                .spacing([8.0, 4.0])
                .show(ui, |ui| {
                    for hdr in ["#", "Label", "Channels", "In (s)", "Dwell (s)", "Out (s)"] {
                        ui.label(RichText::new(hdr).small().strong());
                    }
                    ui.end_row();

                    for (idx, st) in fx.steps.iter_mut().enumerate() {
                        let is_sel = state.selected_step_idx == Some(idx);
                        if ui
                            .selectable_label(
                                is_sel,
                                RichText::new(format!("S{}", idx + 1)).monospace(),
                            )
                            .clicked()
                        {
                            state.selected_step_idx = Some(idx);
                        }
                        ui.add(egui::TextEdit::singleline(&mut st.label).desired_width(110.0));
                        let buf = state
                            .step_channel_bufs
                            .entry(idx)
                            .or_insert_with(|| format_step_channels(&st.channels));
                        if ui
                            .add(
                                egui::TextEdit::singleline(buf)
                                    .desired_width(200.0)
                                    .hint_text("1@100, 2@50"),
                            )
                            .changed()
                        {
                            st.channels = parse_step_channels(buf);
                        }
                        ui.add(
                            egui::DragValue::new(&mut st.in_time)
                                .speed(0.05)
                                .range(0.0..=30.0)
                                .suffix("s"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut st.dwell_time)
                                .speed(0.05)
                                .range(0.0..=30.0)
                                .suffix("s"),
                        );
                        ui.add(
                            egui::DragValue::new(&mut st.out_time)
                                .speed(0.05)
                                .range(0.0..=30.0)
                                .suffix("s"),
                        );
                        ui.end_row();
                    }
                });
        });

    live_action
}

fn eval_layer_at(
    layer: &EffectLayer,
    phase: f32,
    cycle_index: u32,
    channel_seed: u32,
    curves: &CurveManager,
) -> f32 {
    if layer.waveform == WaveformType::Random {
        let seg = (phase.rem_euclid(1.0) * 8.0).floor() as u32;
        let local_p = (phase.rem_euclid(1.0) * 8.0).fract();
        return evaluate_waveform_shaped(
            WaveformType::Random,
            local_p,
            layer.duty_cycle,
            layer.softness,
            cycle_index.wrapping_add(seg),
            channel_seed,
        ) * layer.size;
    }
    let p = (phase * layer.freq_mult + layer.phase_offset_deg / 360.0).rem_euclid(1.0);
    evaluate_layer_waveform(layer, p, cycle_index, channel_seed, Some(curves)) * layer.size
}

fn draw_oscilloscope_multi(
    ui: &mut egui::Ui,
    fx: &EffectDefinition,
    playhead: f32,
    preview_cycle: u32,
    channel_count: usize,
    curves: &CurveManager,
) {
    let width = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 130.0), Sense::hover());
    let painter = ui.painter();

    painter.rect(
        rect,
        CornerRadius::same(5),
        DARK.bg_input,
        Stroke::new(1.0, DARK.border_control),
        egui::StrokeKind::Inside,
    );

    let mid_y = rect.center().y;
    let amp_h = (rect.height() * 0.42).max(10.0);

    for i in 1..4 {
        let x = rect.left() + (i as f32 / 4.0) * rect.width();
        painter.line_segment(
            [egui::pos2(x, rect.top()), egui::pos2(x, rect.bottom())],
            Stroke::new(1.0, DARK.border_subtle),
        );
    }
    painter.line_segment(
        [
            egui::pos2(rect.left(), mid_y),
            egui::pos2(rect.right(), mid_y),
        ],
        Stroke::new(1.0, DARK.border_control),
    );

    let samples = 140usize;
    for (idx, layer) in fx.layers.iter().enumerate() {
        let color = LAYER_COLORS[idx % LAYER_COLORS.len()];
        let mut pts = Vec::with_capacity(samples + 1);
        for i in 0..=samples {
            let phase = i as f32 / samples as f32;
            let val = eval_layer_at(layer, phase, preview_cycle, 1, curves);
            let x = rect.left() + phase * rect.width();
            let y = mid_y - val * amp_h;
            pts.push(egui::pos2(x, y));
        }

        if idx == 0 {
            let fill_color = Color32::from_rgba_unmultiplied(56, 174, 204, 32);
            for win in pts.windows(2) {
                let p0 = win[0];
                let p1 = win[1];
                painter.add(egui::Shape::convex_polygon(
                    vec![egui::pos2(p0.x, mid_y), p0, p1, egui::pos2(p1.x, mid_y)],
                    fill_color,
                    Stroke::NONE,
                ));
            }
        }
        painter.add(egui::Shape::line(pts, Stroke::new(2.0, color)));
    }

    // Animated per-channel markers along the first layer (matching legacy EffectPreviewArea)
    if let Some(layer) = fx.layers.first() {
        let offsets =
            compute_channel_phases(channel_count, fx.groups, fx.blocks, fx.wings, fx.direction);
        let stroke_col = LAYER_COLORS[0];
        for (idx, offset) in offsets.into_iter().enumerate() {
            let ch_phase = (playhead - offset).rem_euclid(1.0);
            let layer_x_phase = if layer.waveform == WaveformType::Random {
                ch_phase
            } else {
                (ch_phase * layer.freq_mult + layer.phase_offset_deg / 360.0).rem_euclid(1.0)
            };
            let val = eval_layer_at(layer, ch_phase, preview_cycle, (idx as u32) + 1, curves);
            let mx = rect.left() + layer_x_phase * rect.width();
            let my = mid_y - val * amp_h;
            painter.circle(
                egui::pos2(mx, my),
                4.0,
                Color32::WHITE,
                Stroke::new(1.5, stroke_col),
            );
        }
    }

    let px = rect.left() + playhead * rect.width();
    painter.line_segment(
        [egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())],
        Stroke::new(1.2, DARK.selected),
    );

    if !fx.layers.is_empty() {
        let legend = fx
            .layers
            .iter()
            .enumerate()
            .map(|(i, l)| format!("L{}:{}", i + 1, l.parameter))
            .collect::<Vec<_>>()
            .join("  ");
        painter.text(
            rect.left_top() + Vec2::new(6.0, 4.0),
            egui::Align2::LEFT_TOP,
            legend,
            egui::FontId::monospace(10.0),
            DARK.text_secondary,
        );
    }
}

fn draw_pan_tilt_2d(
    ui: &mut egui::Ui,
    fx: &EffectDefinition,
    playhead: f32,
    preview_cycle: u32,
    channel_count: usize,
    curves: &CurveManager,
) {
    let width = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 130.0), Sense::hover());
    let painter = ui.painter();

    painter.rect(
        rect,
        CornerRadius::same(5),
        DARK.bg_input,
        Stroke::new(1.0, DARK.border_control),
        egui::StrokeKind::Inside,
    );

    let side = rect.height().min(rect.width()) * 0.44;
    let center = rect.center();
    painter.line_segment(
        [
            egui::pos2(center.x - side, center.y),
            egui::pos2(center.x + side, center.y),
        ],
        Stroke::new(1.0, DARK.border_subtle),
    );
    painter.line_segment(
        [
            egui::pos2(center.x, center.y - side),
            egui::pos2(center.x, center.y + side),
        ],
        Stroke::new(1.0, DARK.border_subtle),
    );
    painter.circle_stroke(center, side, Stroke::new(1.0, DARK.border_subtle));

    let pan_layer = fx
        .layers
        .iter()
        .find(|l| l.parameter.eq_ignore_ascii_case("pan"));
    let tilt_layer = fx
        .layers
        .iter()
        .find(|l| l.parameter.eq_ignore_ascii_case("tilt"));

    let samples = 160usize;
    let mut pts = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let phase = i as f32 / samples as f32;
        let x_val = pan_layer.map_or(0.0, |l| eval_layer_at(l, phase, preview_cycle, 1, curves));
        let y_val = tilt_layer.map_or(0.0, |l| eval_layer_at(l, phase, preview_cycle, 1, curves));
        pts.push(egui::pos2(center.x + x_val * side, center.y - y_val * side));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(2.0, DARK.accent)));

    // Animated per-channel fixture markers along the 2D trajectory
    let offsets =
        compute_channel_phases(channel_count, fx.groups, fx.blocks, fx.wings, fx.direction);
    let marker_fill = Color32::from_rgb(64, 230, 250);
    for (idx, offset) in offsets.into_iter().enumerate() {
        let ch_phase = (playhead - offset).rem_euclid(1.0);
        let seed = (idx as u32) + 1;
        let cur_x = pan_layer.map_or(0.0, |l| {
            eval_layer_at(l, ch_phase, preview_cycle, seed, curves)
        });
        let cur_y = tilt_layer.map_or(0.0, |l| {
            eval_layer_at(l, ch_phase, preview_cycle, seed, curves)
        });
        painter.circle(
            egui::pos2(center.x + cur_x * side, center.y - cur_y * side),
            4.5,
            marker_fill,
            Stroke::new(1.2, Color32::WHITE),
        );
    }

    painter.text(
        rect.left_top() + Vec2::new(6.0, 4.0),
        egui::Align2::LEFT_TOP,
        "2D Pan/Tilt XY",
        egui::FontId::monospace(10.0),
        DARK.text_secondary,
    );
}

fn draw_phase_meters(
    ui: &mut egui::Ui,
    fx: &EffectDefinition,
    base_phase: f32,
    preview_cycle: u32,
    selected_channels: &[u32],
    channel_count: usize,
    curves: &CurveManager,
) {
    let width = ui.available_width().max(240.0);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(width, 68.0), Sense::hover());
    resp.on_hover_text(
        "Live per-channel output preview showing how Groups, Blocks, Wings, and Direction distribute phase across fixtures.",
    );
    let painter = ui.painter();

    painter.rect(
        rect,
        CornerRadius::same(4),
        DARK.bg_surface,
        Stroke::new(1.0, DARK.border_subtle),
        egui::StrokeKind::Inside,
    );

    let src = if selected_channels.is_empty() {
        "preview"
    } else {
        "selected"
    };
    let header = format!(
        "Phase Spread ({channel_count} {src} ch · G:{} B:{} W:{} {:?})",
        fx.groups, fx.blocks, fx.wings, fx.direction
    );
    painter.text(
        rect.left_top() + Vec2::new(6.0, 3.0),
        egui::Align2::LEFT_TOP,
        header,
        egui::FontId::monospace(9.5),
        DARK.text_secondary,
    );

    let Some(layer) = fx.layers.first() else {
        painter.text(
            rect.center(),
            egui::Align2::CENTER_CENTER,
            "Step-based effect",
            egui::FontId::proportional(11.0),
            DARK.text_muted,
        );
        return;
    };

    let offsets =
        compute_channel_phases(channel_count, fx.groups, fx.blocks, fx.wings, fx.direction);
    let slot_w = rect.width() / (channel_count.max(1) as f32);
    let bars_top = rect.top() + 18.0;
    let bars_bottom = rect.bottom() - 14.0;

    for (idx, offset) in offsets.into_iter().enumerate() {
        let phase = (base_phase - offset).rem_euclid(1.0);
        let raw = eval_layer_at(layer, phase, preview_cycle, (idx as u32) + 1, curves);
        let norm = (raw * 0.5 + 0.5).clamp(0.0, 1.0);

        let bar_rect = Rect::from_min_max(
            egui::pos2(rect.left() + idx as f32 * slot_w + 3.0, bars_top),
            egui::pos2(rect.left() + (idx + 1) as f32 * slot_w - 3.0, bars_bottom),
        );
        painter.rect_filled(bar_rect, 2.0, DARK.bg_input);
        let fill_h = bar_rect.height() * norm;
        let fill_rect = Rect::from_min_max(
            egui::pos2(bar_rect.left(), bar_rect.bottom() - fill_h),
            bar_rect.right_bottom(),
        );
        painter.rect_filled(fill_rect, 2.0, DARK.tracking_up);

        if slot_w >= 12.0 {
            let ch_label = selected_channels
                .get(idx)
                .map_or_else(|| format!("{}", idx + 1), |ch| format!("{ch}"));
            painter.text(
                egui::pos2(bar_rect.center().x, bars_bottom + 2.0),
                egui::Align2::CENTER_TOP,
                ch_label,
                egui::FontId::monospace(8.5),
                DARK.text_muted,
            );
        }
    }
}

fn step_preview_total_duration(fx: &EffectDefinition) -> f32 {
    if fx.steps.is_empty() {
        return fx.cycle_time.max(0.05);
    }
    if let Some(bpm) = fx.bpm
        && bpm > 0.0
    {
        return (fx.steps.len() as f32 * (60.0 / bpm)).max(0.05);
    }
    fx.steps
        .iter()
        .map(|st| (st.in_time + st.dwell_time + st.out_time).max(0.05))
        .sum::<f32>()
        .max(0.05)
}

fn draw_step_based_visualizer(ui: &mut egui::Ui, fx: &EffectDefinition, playhead: f32) {
    let width = ui.available_width().max(240.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 206.0), Sense::hover());
    let painter = ui.painter();

    painter.rect(
        rect,
        CornerRadius::same(5),
        DARK.bg_input,
        Stroke::new(1.0, DARK.border_control),
        egui::StrokeKind::Inside,
    );

    let rate_str = if let Some(bpm) = fx.bpm {
        format!("{bpm:.0} BPM")
    } else {
        format!("{:.2}s", step_preview_total_duration(fx))
    };
    let shot_str = if fx.single_shot { " · 1-shot" } else { "" };
    let hdr = format!(
        "Step-Based · {} steps · {rate_str} · {:?}{shot_str}",
        fx.steps.len(),
        fx.direction
    );
    painter.text(
        rect.left_top() + Vec2::new(8.0, 6.0),
        egui::Align2::LEFT_TOP,
        hdr,
        egui::FontId::monospace(10.5),
        DARK.text_secondary,
    );

    // Collect up to 16 unique channels across all steps
    let mut channels: Vec<u32> = fx
        .steps
        .iter()
        .flat_map(|s| s.channels.keys().copied())
        .collect();
    channels.sort_unstable();
    channels.dedup();
    channels.truncate(16);

    let n_steps = fx.steps.len();
    let durs: Vec<f32> = if fx.bpm.is_some() {
        vec![1.0; n_steps]
    } else {
        fx.steps
            .iter()
            .map(|st| (st.in_time + st.dwell_time + st.out_time).max(0.05))
            .collect()
    };
    let total_dur: f32 = durs.iter().sum::<f32>().max(0.05);
    let target_t = playhead.rem_euclid(1.0) * total_dur;

    let mut active_slot = 0usize;
    let mut local_t = 0.0f32;
    let mut acc = 0.0f32;
    for (i, &d) in durs.iter().enumerate() {
        if target_t < acc + d || i + 1 == n_steps {
            active_slot = i;
            local_t = (target_t - acc).max(0.0);
            break;
        }
        acc += d;
    }

    let mapped_step_idx = match fx.direction {
        DistributeDirection::Backward => n_steps.saturating_sub(1 + active_slot),
        _ => active_slot,
    };
    let active_step = &fx.steps[mapped_step_idx];
    let step_factor = if fx.bpm.is_some() {
        1.0
    } else if active_step.in_time > 0.0 && local_t < active_step.in_time {
        (local_t / active_step.in_time).clamp(0.0, 1.0)
    } else {
        let after_in = local_t - active_step.in_time.max(0.0);
        if after_in <= active_step.dwell_time.max(0.0) {
            1.0
        } else if active_step.out_time > 0.0 {
            let after_dwell = after_in - active_step.dwell_time.max(0.0);
            (1.0 - after_dwell / active_step.out_time).clamp(0.0, 1.0)
        } else {
            1.0
        }
    };

    let bg_floor = fx.background_level.unwrap_or(0.0).clamp(0.0, 1.0);
    let pad_l = rect.left() + 10.0;
    let pad_r = rect.right() - 10.0;
    let bars_top = rect.top() + 26.0;
    let strip_h = 22.0;
    let strip_y = rect.bottom() - 8.0 - strip_h;
    let bars_bottom = strip_y - 20.0;
    let plot_w = (pad_r - pad_l).max(40.0);

    if !channels.is_empty() && bars_bottom > bars_top + 12.0 {
        let slot_w = plot_w / channels.len() as f32;
        let bar_w = (slot_w * 0.65).clamp(8.0, 32.0);
        let bar_fill_col = Color32::from_rgb(242, 184, 46);
        for (idx, &ch) in channels.iter().enumerate() {
            let step_lvl = active_step.channels.get(&ch).copied().unwrap_or(0.0) * step_factor;
            let lvl = step_lvl.max(bg_floor).clamp(0.0, 1.0);
            let bx = pad_l + idx as f32 * slot_w + (slot_w - bar_w) * 0.5;
            let track = Rect::from_min_max(
                egui::pos2(bx, bars_top),
                egui::pos2(bx + bar_w, bars_bottom),
            );
            painter.rect_filled(track, 2.0, DARK.bg_surface);
            if lvl > 0.005 {
                let fh = track.height() * lvl;
                let fill = Rect::from_min_max(
                    egui::pos2(bx, bars_bottom - fh),
                    egui::pos2(bx + bar_w, bars_bottom),
                );
                painter.rect_filled(fill, 2.0, bar_fill_col);
            }
            painter.text(
                egui::pos2(bx + bar_w * 0.5, bars_bottom + 3.0),
                egui::Align2::CENTER_TOP,
                format!("{ch}"),
                egui::FontId::monospace(9.5),
                DARK.text_secondary,
            );
        }
    }

    // Step timeline strip at bottom
    let mut x_acc = 0.0f32;
    for (i, &d) in durs.iter().enumerate() {
        let sx = pad_l + (x_acc / total_dur) * plot_w;
        let sw = ((d / total_dur) * plot_w - 2.0).max(4.0);
        let is_cur = i == active_slot;
        let s_rect = Rect::from_min_size(egui::pos2(sx, strip_y), Vec2::new(sw, strip_h));
        painter.rect_filled(
            s_rect,
            2.0,
            if is_cur {
                DARK.accent_fill
            } else {
                DARK.bg_surface
            },
        );
        if sw >= 14.0 {
            let step_num = match fx.direction {
                DistributeDirection::Backward => n_steps - i,
                _ => i + 1,
            };
            painter.text(
                s_rect.center(),
                egui::Align2::CENTER_CENTER,
                format!("{step_num}"),
                egui::FontId::monospace(10.0),
                if is_cur {
                    DARK.text_primary
                } else {
                    DARK.text_secondary
                },
            );
        }
        x_acc += d;
    }

    let px = pad_l + playhead.rem_euclid(1.0) * plot_w;
    painter.line_segment(
        [
            egui::pos2(px, strip_y - 2.0),
            egui::pos2(px, strip_y + strip_h + 2.0),
        ],
        Stroke::new(2.0, DARK.selected),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn creates_all_builtin_effect_templates() {
        assert_eq!(EffectTemplate::ALL.len(), 12);
        for (i, tpl) in EffectTemplate::ALL.into_iter().enumerate() {
            let fx = effect_from_template((i + 1) as u32, tpl);
            assert!(!fx.label.is_empty());
            match tpl {
                EffectTemplate::CirclePanTilt | EffectTemplate::Figure8PanTilt => {
                    assert_eq!(fx.layers.len(), 2);
                    assert_eq!(fx.layers[0].parameter, "pan");
                    assert_eq!(fx.layers[1].parameter, "tilt");
                }
                EffectTemplate::FlyInOut => {
                    assert_eq!(fx.layers.len(), 2);
                    assert_eq!(fx.layers[0].parameter, "tilt");
                    assert_eq!(fx.layers[1].parameter, "intensity");
                }
                EffectTemplate::TwoColorChase => {
                    assert_eq!(fx.layers.len(), 2);
                    assert_eq!(fx.groups, 2);
                }
                EffectTemplate::ColorRainbow => assert_eq!(fx.layers.len(), 3),
                EffectTemplate::FourStepChase => assert_eq!(fx.steps.len(), 4),
                EffectTemplate::CandleFlicker => {
                    assert_eq!(fx.layers.len(), 1);
                    assert_eq!(fx.layers[0].waveform, WaveformType::Random);
                }
                EffectTemplate::ChaseCanCan => {
                    assert_eq!(fx.layers.len(), 1);
                    assert_eq!(fx.groups, 4);
                }
                EffectTemplate::TiltWave | EffectTemplate::ZoomPulse => {
                    assert_eq!(fx.layers.len(), 1);
                    assert_eq!(fx.wings, 2);
                }
                EffectTemplate::DimmerSine | EffectTemplate::StrobePulse => {
                    assert_eq!(fx.layers.len(), 1);
                }
            }
        }
    }

    #[test]
    fn captures_live_step_channels_for_selection_and_active_output() {
        let mut core = CoreApp::default();
        core.live.set_intensity(1, 0.8);
        core.live.set_intensity(2, 0.5);

        core.selection.select([1]);
        let sel_map = capture_live_step_channels(&core);
        assert_eq!(sel_map.len(), 1);
        assert!((sel_map[&1] - 0.8).abs() < 1e-4);

        core.selection.clear();
        let all_map = capture_live_step_channels(&core);
        assert_eq!(all_map.len(), 2);
    }

    #[test]
    fn parses_and_formats_step_channels_roundtrip() {
        let parsed = parse_step_channels("1@100, 2@50%; 3:75, 4");
        assert_eq!(parsed.len(), 4);
        assert!((parsed[&1] - 1.0).abs() < 1e-4);
        assert!((parsed[&2] - 0.5).abs() < 1e-4);
        assert!((parsed[&3] - 0.75).abs() < 1e-4);
        assert!((parsed[&4] - 1.0).abs() < 1e-4);
        assert_eq!(format_step_channels(&parsed), "1@100, 2@50, 3@75, 4@100");
    }
}
