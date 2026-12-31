//! Animated vector Effects editor with live oscilloscope waveform and multi-channel
//! phase distribution meters (`Groups`, `Blocks`, `Wings`, `Direction`).

use std::collections::BTreeMap;
use std::time::Instant;

use eframe::egui::{self, Color32, CornerRadius, Rect, RichText, Sense, Stroke, Vec2};
use olc_core::{BpmTapTracker, CoreApp, compute_channel_phases};
use olc_show::{
    DistributeDirection, EffectDefinition, EffectEnvelopeMode, EffectLayer, EffectMode, EffectStep,
    WaveformType, evaluate_waveform,
};

use crate::theme::DARK;

/// Transient state for the animated Effects editor.
#[derive(Debug, Clone)]
pub struct EffectsEditorState {
    pub selected_effect_id: Option<u32>,
    pub preview_running: bool,
    pub preview_phase: f32,
    pub preview_channels: usize,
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
            preview_channels: 12,
            tap_tracker: BpmTapTracker::default(),
            started_at: Instant::now(),
            step_channel_bufs: BTreeMap::new(),
        }
    }
}

/// Parse `"1:100, 2:50"` into normalized `channel -> level` (`0.0..=1.0`).
pub fn parse_step_channels(raw: &str) -> BTreeMap<u32, f32> {
    let mut map = BTreeMap::new();
    for entry in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        if let Some((ch_s, lvl_s)) = entry.split_once(':') {
            if let (Ok(ch), Ok(lvl)) = (ch_s.trim().parse::<u32>(), lvl_s.trim().parse::<f32>()) {
                map.insert(ch, (lvl / 100.0).clamp(0.0, 1.0));
            }
        } else if let Ok(ch) = entry.parse::<u32>() {
            map.insert(ch, 1.0);
        }
    }
    map
}

fn format_step_channels(channels: &BTreeMap<u32, f32>) -> String {
    channels
        .iter()
        .map(|(&ch, &lvl)| format!("{ch}:{:.0}", lvl * 100.0))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Create a default Sine intensity [`EffectDefinition`].
pub fn default_effect(number: u32) -> EffectDefinition {
    EffectDefinition {
        number,
        label: format!("Effect {number}"),
        layers: vec![EffectLayer {
            parameter: "intensity".into(),
            waveform: WaveformType::Sine,
            mode: EffectMode::Relative,
            size: 1.0,
            phase_offset_deg: 0.0,
            freq_mult: 1.0,
            duty_cycle: 0.5,
            softness: 0.0,
            low_value: None,
            high_value: None,
        }],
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

    ui.horizontal_top(|ui| {
        // Left sidebar: effect registry
        ui.vertical(|ui| {
            ui.set_width(165.0);
            ui.horizontal(|ui| {
                ui.strong("Effects");
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.small_button("+ New").clicked() {
                        let next_id = core
                            .show
                            .effects
                            .iter()
                            .map(|(&id, _)| id)
                            .max()
                            .map_or(1, |m| m + 1);
                        core.show.effects.insert(default_effect(next_id));
                        state.selected_effect_id = Some(next_id);
                    }
                });
            });
            ui.separator();

            let entries: Vec<(u32, String)> = core
                .show
                .effects
                .iter()
                .map(|(&id, fx)| (id, fx.label.clone()))
                .collect();

            if entries.is_empty() {
                ui.label(RichText::new("No effects yet.").color(DARK.text_muted));
            }
            for (id, label) in entries {
                let active = state.selected_effect_id == Some(id);
                let btn = egui::Button::new(RichText::new(format!("FX {id}: {label}")).color(
                    if active {
                        DARK.text_primary
                    } else {
                        DARK.text_secondary
                    },
                ))
                .fill(if active {
                    DARK.accent_fill
                } else {
                    DARK.bg_control
                })
                .min_size(Vec2::new(160.0, 24.0));
                if ui.add(btn).clicked() {
                    state.selected_effect_id = Some(id);
                }
            }
        });

        ui.separator();

        // Right area: animated oscilloscope + phase meters + parameter controls
        ui.vertical(|ui| {
            let Some(sel_id) = state.selected_effect_id else {
                if ui.button("Create First Effect (FX 1)").clicked() {
                    core.show.effects.insert(default_effect(1));
                    state.selected_effect_id = Some(1);
                }
                return;
            };

            let mut delete_fx = false;
            let is_live = core.effects.is_running(sel_id);
            let mut toggle_live: Option<bool> = None;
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
            });
            if let Some(fx) = core.show.effects.get_mut(sel_id) {
                if fx.layers.is_empty() {
                    fx.layers.push(default_effect(sel_id).layers[0].clone());
                }

                if state.preview_running && fx.cycle_time > 0.05 {
                    state.preview_phase =
                        (state.preview_phase + dt / fx.cycle_time).rem_euclid(1.0);
                }

                let layer = &fx.layers[0];
                draw_oscilloscope(ui, layer, state.preview_phase);
                ui.add_space(6.0);

                let meter_count = core
                    .selection
                    .len()
                    .max(state.preview_channels)
                    .clamp(4, 24);
                draw_phase_meters(ui, fx, state.preview_phase, meter_count);
                ui.add_space(8.0);

                // Controls strip
                ui.horizontal_wrapped(|ui| {
                    let play_txt = if state.preview_running {
                        "Pause Preview"
                    } else {
                        "Play Preview"
                    };
                    if ui.button(play_txt).clicked() {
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
                        toggle_live = Some(!is_live);
                    }
                    if is_live {
                        ui.label(
                            RichText::new("ACTIVE")
                                .monospace()
                                .small()
                                .color(DARK.success),
                        );
                    }
                    ui.add(egui::TextEdit::singleline(&mut fx.label).desired_width(130.0));
                    if ui.button("Delete FX").clicked() {
                        delete_fx = true;
                    }
                });

                ui.horizontal_wrapped(|ui| {
                    let layer = &mut fx.layers[0];
                    egui::ComboBox::from_id_salt(("fx_waveform", sel_id))
                        .selected_text(format!("{:?}", layer.waveform))
                        .show_ui(ui, |ui| {
                            for wf in [
                                WaveformType::Sine,
                                WaveformType::Cosine,
                                WaveformType::Triangle,
                                WaveformType::Square,
                                WaveformType::SawUp,
                                WaveformType::SawDown,
                                WaveformType::Pulse,
                            ] {
                                ui.selectable_value(&mut layer.waveform, wf, format!("{wf:?}"));
                            }
                        });

                    egui::ComboBox::from_id_salt(("fx_mode", sel_id))
                        .selected_text(format!("{:?}", layer.mode))
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut layer.mode, EffectMode::Relative, "Relative");
                            ui.selectable_value(&mut layer.mode, EffectMode::Absolute, "Absolute");
                        });

                    ui.add(egui::Slider::new(&mut layer.size, 0.0..=1.0).text("Size"));
                    ui.add(egui::Slider::new(&mut layer.duty_cycle, 0.05..=0.95).text("Duty"));
                });

                ui.horizontal_wrapped(|ui| {
                    ui.add(
                        egui::Slider::new(&mut fx.cycle_time, 0.2..=20.0)
                            .text("Cycle")
                            .suffix("s"),
                    );
                    let bpm = 60.0 / fx.cycle_time.max(0.05);
                    ui.label(
                        RichText::new(format!("({bpm:.0} BPM)"))
                            .monospace()
                            .small()
                            .color(DARK.text_secondary),
                    );

                    egui::ComboBox::from_id_salt(("fx_dir", sel_id))
                        .selected_text(format!("{:?}", fx.direction))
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

                    ui.label("Groups:");
                    ui.add(egui::DragValue::new(&mut fx.groups).range(1..=16));
                    ui.label("Blocks:");
                    ui.add(egui::DragValue::new(&mut fx.blocks).range(1..=16));
                    ui.label("Wings:");
                    ui.add(egui::DragValue::new(&mut fx.wings).range(1..=4));
                    ui.checkbox(&mut fx.single_shot, olc_i18n::tr("Single Shot"));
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

                ui.horizontal_wrapped(|ui| {
                    ui.label(
                        RichText::new(format!("Layers ({}):", fx.layers.len()))
                            .small()
                            .color(DARK.text_secondary),
                    );
                    if ui.small_button("+ Layer").clicked() {
                        fx.layers.push(EffectLayer {
                            parameter: "pan".into(),
                            waveform: WaveformType::Sine,
                            mode: EffectMode::Relative,
                            size: 0.5,
                            phase_offset_deg: 0.0,
                            freq_mult: 1.0,
                            duty_cycle: 0.5,
                            softness: 0.0,
                            low_value: None,
                            high_value: None,
                        });
                    }
                    if fx.layers.len() > 1 && ui.small_button("- Layer").clicked() {
                        fx.layers.pop();
                    }
                    ui.separator();
                    ui.label(
                        RichText::new(format!("Steps ({}):", fx.steps.len()))
                            .small()
                            .color(DARK.text_secondary),
                    );
                    if ui.small_button("+ Step").clicked() {
                        let next_num = fx.steps.len() + 1;
                        fx.steps.push(EffectStep {
                            channels: std::collections::BTreeMap::new(),
                            in_time: 0.1,
                            dwell_time: 0.5,
                            out_time: 0.1,
                            label: format!("Step {next_num}"),
                        });
                    }
                });

                if !fx.steps.is_empty() {
                    let mut remove_step: Option<usize> = None;
                    for (idx, st) in fx.steps.iter_mut().enumerate() {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(
                                RichText::new(format!("S{}", idx + 1))
                                    .monospace()
                                    .small()
                                    .color(DARK.accent),
                            );
                            ui.label("In:");
                            ui.add(
                                egui::DragValue::new(&mut st.in_time)
                                    .speed(0.05)
                                    .range(0.0..=30.0)
                                    .suffix("s"),
                            );
                            ui.label("Dwell:");
                            ui.add(
                                egui::DragValue::new(&mut st.dwell_time)
                                    .speed(0.05)
                                    .range(0.05..=30.0)
                                    .suffix("s"),
                            );
                            ui.label("Out:");
                            ui.add(
                                egui::DragValue::new(&mut st.out_time)
                                    .speed(0.05)
                                    .range(0.0..=30.0)
                                    .suffix("s"),
                            );
                            let buf = state
                                .step_channel_bufs
                                .entry(idx)
                                .or_insert_with(|| format_step_channels(&st.channels));
                            if ui
                                .add(
                                    egui::TextEdit::singleline(buf)
                                        .desired_width(120.0)
                                        .hint_text("1:100, 2:50"),
                                )
                                .changed()
                            {
                                st.channels = parse_step_channels(buf);
                            }
                            if ui.small_button("×").clicked() {
                                remove_step = Some(idx);
                            }
                        });
                    }
                    if let Some(idx) = remove_step {
                        fx.steps.remove(idx);
                    }
                }
            }

            if let Some(start) = toggle_live {
                if start {
                    let mut targets = core.selection.as_slice().to_vec();
                    if targets.is_empty() {
                        targets = core.available_channels();
                    }
                    core.start_effect(sel_id, targets);
                } else {
                    core.stop_effect(sel_id);
                }
            }

            if delete_fx {
                core.stop_effect(sel_id);
                core.show.effects.remove(sel_id);
                state.selected_effect_id = core.show.effects.iter().next().map(|(&id, _)| id);
            }
        });
    });
}

fn draw_oscilloscope(ui: &mut egui::Ui, layer: &EffectLayer, playhead: f32) {
    let width = ui.available_width().max(260.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 145.0), Sense::hover());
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

    // Phase grid + center zero line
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
    let mut pts = Vec::with_capacity(samples + 1);
    for i in 0..=samples {
        let phase = i as f32 / samples as f32;
        let val = evaluate_waveform(layer.waveform, phase, layer.duty_cycle) * layer.size;
        let x = rect.left() + phase * rect.width();
        let y = mid_y - val * amp_h;
        pts.push(egui::pos2(x, y));
    }

    let fill_color = Color32::from_rgba_unmultiplied(56, 174, 204, 38);
    for win in pts.windows(2) {
        let p0 = win[0];
        let p1 = win[1];
        painter.add(egui::Shape::convex_polygon(
            vec![egui::pos2(p0.x, mid_y), p0, p1, egui::pos2(p1.x, mid_y)],
            fill_color,
            Stroke::NONE,
        ));
    }
    painter.add(egui::Shape::line(pts, Stroke::new(2.5, DARK.accent)));

    // Animated playhead cursor
    let px = rect.left() + playhead * rect.width();
    let p_val = evaluate_waveform(layer.waveform, playhead, layer.duty_cycle) * layer.size;
    let py = mid_y - p_val * amp_h;
    painter.line_segment(
        [egui::pos2(px, rect.top()), egui::pos2(px, rect.bottom())],
        Stroke::new(1.2, DARK.selected),
    );
    painter.circle_filled(egui::pos2(px, py), 4.5, DARK.selected);
}

fn draw_phase_meters(
    ui: &mut egui::Ui,
    fx: &EffectDefinition,
    base_phase: f32,
    channel_count: usize,
) {
    let width = ui.available_width().max(260.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 64.0), Sense::hover());
    let painter = ui.painter();

    painter.rect(
        rect,
        CornerRadius::same(4),
        DARK.bg_surface,
        Stroke::new(1.0, DARK.border_subtle),
        egui::StrokeKind::Inside,
    );

    let offsets =
        compute_channel_phases(channel_count, fx.groups, fx.blocks, fx.wings, fx.direction);
    let layer = &fx.layers[0];
    let slot_w = rect.width() / (channel_count.max(1) as f32);

    for (idx, offset) in offsets.into_iter().enumerate() {
        let phase = (base_phase + offset).rem_euclid(1.0);
        let raw = evaluate_waveform(layer.waveform, phase, layer.duty_cycle) * layer.size;
        let norm = (raw * 0.5 + 0.5).clamp(0.0, 1.0);

        let bar_rect = Rect::from_min_max(
            egui::pos2(rect.left() + idx as f32 * slot_w + 3.0, rect.top() + 6.0),
            egui::pos2(
                rect.left() + (idx + 1) as f32 * slot_w - 3.0,
                rect.bottom() - 6.0,
            ),
        );
        painter.rect_filled(bar_rect, 2.0, DARK.bg_input);
        let fill_h = bar_rect.height() * norm;
        let fill_rect = Rect::from_min_max(
            egui::pos2(bar_rect.left(), bar_rect.bottom() - fill_h),
            bar_rect.right_bottom(),
        );
        painter.rect_filled(fill_rect, 2.0, DARK.tracking_up);
    }
}
