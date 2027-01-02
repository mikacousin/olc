//! Live runtime effects engine evaluating active parametric and step-based effects.

use olc_show::{
    ActiveEffectInstance, CurveManager, DistributeDirection, EffectDefinition, EffectEnvelopeMode,
    EffectManager, EffectMode, EffectStep, WaveformType, evaluate_layer_waveform,
};
use serde::{Deserialize, Serialize};

use crate::playback::ArbitratedOutput;

fn default_one() -> f32 {
    1.0
}

/// Interactive BPM tap tracker averaging recent tap intervals (`20..=300` BPM).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct BpmTapTracker {
    timestamps: Vec<f64>,
    bpm: Option<f32>,
}

impl BpmTapTracker {
    /// Record a tap at `now_secs` and return the updated BPM when at least 2 taps exist.
    pub fn tap(&mut self, now_secs: f64) -> Option<f32> {
        if let Some(&last) = self.timestamps.last() {
            let gap = now_secs - last;
            if gap <= 0.0 {
                return self.bpm;
            }
            if gap > 3.0 {
                self.timestamps.clear();
            }
        }
        self.timestamps.push(now_secs);
        if self.timestamps.len() > 5 {
            let excess = self.timestamps.len() - 5;
            self.timestamps.drain(..excess);
        }
        if self.timestamps.len() >= 2 {
            let mut sum = 0.0;
            for w in self.timestamps.windows(2) {
                sum += w[1] - w[0];
            }
            let avg_interval = sum / (self.timestamps.len() - 1) as f64;
            if avg_interval > 0.0 {
                self.bpm = Some(((60.0 / avg_interval) as f32).clamp(20.0, 300.0));
            }
        }
        self.bpm
    }

    /// Return the currently computed BPM, if any.
    pub fn bpm(&self) -> Option<f32> {
        self.bpm
    }

    /// Reset tap history and computed BPM.
    pub fn reset(&mut self) {
        self.timestamps.clear();
        self.bpm = None;
    }
}

/// Compute normalized per-channel phase offsets in `[0.0, 1.0)` for `count` channels.
pub fn compute_channel_phases(
    count: usize,
    groups: u32,
    blocks: u32,
    wings: u32,
    direction: DistributeDirection,
) -> Vec<f32> {
    if count == 0 {
        return Vec::new();
    }
    if groups == 1 {
        return vec![0.0; count];
    }
    let blocks = blocks.max(1) as usize;
    let wings = wings.max(1) as usize;

    let block_count = count.div_ceil(blocks);
    let wing_span = if wings == 2 {
        block_count.div_ceil(2).max(1)
    } else {
        block_count.div_ceil(wings).max(1)
    };

    let mut phases = Vec::with_capacity(count);
    for ch in 0..count {
        let block_idx = ch / blocks;
        let mirrored = if wings == 2 {
            block_idx.min(block_count.saturating_sub(1 + block_idx))
        } else {
            let wing_idx = block_idx / wing_span;
            let pos_in_wing = block_idx % wing_span;
            if wing_idx % 2 == 1 {
                wing_span.saturating_sub(1 + pos_in_wing)
            } else {
                pos_in_wing
            }
        };

        let ordered = match direction {
            DistributeDirection::Forward => mirrored,
            DistributeDirection::Backward => wing_span.saturating_sub(1 + mirrored),
            DistributeDirection::Bounce => {
                if wing_span <= 1 {
                    0
                } else {
                    let half = wing_span.div_ceil(2);
                    if mirrored < half {
                        mirrored * 2
                    } else {
                        (wing_span - 1 - mirrored) * 2 + 1
                    }
                }
            }
            DistributeDirection::Random => {
                ((mirrored.wrapping_mul(2_654_435_761)) >> 16) % wing_span.max(1)
            }
        };

        let phase = if groups == 0 {
            (ordered as f32 / wing_span as f32).rem_euclid(1.0)
        } else {
            let g = groups as usize;
            ((ordered % g) as f32 / g as f32).rem_euclid(1.0)
        };
        phases.push(phase);
    }
    phases
}

/// Active running effect instance with current phase, envelope, and step cursor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunningEffect {
    pub instance: ActiveEffectInstance,
    pub phase: f32,
    pub step_index: usize,
    pub step_elapsed: f32,
    #[serde(default = "default_one")]
    pub envelope: f32,
    #[serde(default = "default_one")]
    pub envelope_target: f32,
    #[serde(default)]
    pub envelope_time: f32,
    #[serde(default)]
    pub cycles_completed: u32,
    #[serde(default)]
    pub from_cue: bool,
    #[serde(default)]
    pub prev_step: Option<(usize, f32)>,
}

/// Evaluates active effects and modulates [`ArbitratedOutput`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectsEngine {
    running: Vec<RunningEffect>,
    #[serde(default = "default_one")]
    pub global_rate_master: f32,
    #[serde(default = "default_one")]
    pub global_size_master: f32,
    #[serde(default)]
    pub bpm_override: Option<f32>,
}

impl Default for EffectsEngine {
    fn default() -> Self {
        Self {
            running: Vec::new(),
            global_rate_master: 1.0,
            global_size_master: 1.0,
            bpm_override: None,
        }
    }
}

impl EffectsEngine {
    /// Create an empty effects engine.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start (or restart with new channels) effect `effect_number` on `channels` immediately.
    pub fn start(&mut self, effect_number: u32, channels: Vec<u32>) {
        self.start_with_envelope(effect_number, channels, 0.0, false);
    }

    /// Start effect `effect_number` on `channels` with optional `fade_in_secs` envelope.
    pub fn start_with_envelope(
        &mut self,
        effect_number: u32,
        channels: Vec<u32>,
        fade_in_secs: f32,
        from_cue: bool,
    ) {
        self.running
            .retain(|r| r.instance.effect_number != effect_number);
        let fade = fade_in_secs.max(0.0);
        self.running.push(RunningEffect {
            instance: ActiveEffectInstance {
                effect_number,
                channels,
                rate_scale: 1.0,
                size_scale: 1.0,
                phase_offset_deg: 0.0,
            },
            phase: 0.0,
            step_index: 0,
            step_elapsed: 0.0,
            envelope: if fade <= 0.0 { 1.0 } else { 0.0 },
            envelope_target: 1.0,
            envelope_time: fade,
            cycles_completed: 0,
            from_cue,
            prev_step: None,
        });
    }

    /// Stop `effect_number` immediately, returning `true` if it was running.
    pub fn stop(&mut self, effect_number: u32) -> bool {
        let before = self.running.len();
        self.running
            .retain(|r| r.instance.effect_number != effect_number);
        self.running.len() != before
    }

    /// Fade out `effect_number` over `fade_out_secs` (removes immediately if `<= 0.0`).
    pub fn stop_with_envelope(&mut self, effect_number: u32, fade_out_secs: f32) -> bool {
        if fade_out_secs <= 0.0 {
            return self.stop(effect_number);
        }
        let mut found = false;
        for r in &mut self.running {
            if r.instance.effect_number == effect_number {
                r.envelope_target = 0.0;
                r.envelope_time = fade_out_secs;
                found = true;
            }
        }
        found
    }

    /// Stop all running effects.
    pub fn stop_all(&mut self) {
        self.running.clear();
    }

    /// Stop only channels in `stop_masks` whose running effect category mask matches.
    pub fn stop_channels_by_mask(
        &mut self,
        effects: &EffectManager,
        stop_masks: &std::collections::BTreeMap<u32, u32>,
    ) {
        if stop_masks.is_empty() {
            return;
        }
        self.running.retain(|active| {
            let eff_mask = effects
                .get(active.instance.effect_number)
                .map_or(1, effect_category_mask);
            let mut chs = active.instance.channels.clone();
            chs.retain(|ch| match stop_masks.get(ch) {
                None => true,
                Some(&sm) => sm != 0 && (eff_mask & sm) != eff_mask,
            });
            // Keep running if channels remain (we mutate via retain_mut below if needed)
            !chs.is_empty()
        });
        for active in &mut self.running {
            let eff_mask = effects
                .get(active.instance.effect_number)
                .map_or(1, effect_category_mask);
            active
                .instance
                .channels
                .retain(|ch| match stop_masks.get(ch) {
                    None => true,
                    Some(&sm) => sm != 0 && (eff_mask & sm) != eff_mask,
                });
        }
    }

    /// Return `true` if `effect_number` is currently running.
    pub fn is_running(&self, effect_number: u32) -> bool {
        self.running
            .iter()
            .any(|r| r.instance.effect_number == effect_number)
    }

    /// Update `(rate_scale, size_scale)` on all active instances of `effect_number`.
    pub fn set_instance_scales(
        &mut self,
        effect_number: u32,
        rate_scale: f32,
        size_scale: f32,
    ) -> bool {
        let mut updated = false;
        for r in &mut self.running {
            if r.instance.effect_number == effect_number {
                r.instance.rate_scale = rate_scale.max(0.0);
                r.instance.size_scale = size_scale.max(0.0);
                updated = true;
            }
        }
        updated
    }

    /// Return `true` if any effect is currently running.
    pub fn has_active(&self) -> bool {
        !self.running.is_empty()
    }

    /// Read-only slice of running effects.
    pub fn active_instances(&self) -> &[RunningEffect] {
        &self.running
    }

    /// Advance all active effects by `dt` seconds.
    pub fn tick(&mut self, dt: f32, effects: &EffectManager) {
        if dt <= 0.0 {
            return;
        }
        let global_rate = self.global_rate_master.max(0.0);
        let bpm_override = self.bpm_override;
        let mut finished_indices = Vec::new();

        for (idx, active) in self.running.iter_mut().enumerate() {
            // Advance startup/shutdown envelope
            if active.envelope_time <= 0.0 {
                active.envelope = active.envelope_target;
            } else if (active.envelope - active.envelope_target).abs() > 1e-4 {
                let step = dt / active.envelope_time;
                if active.envelope < active.envelope_target {
                    active.envelope = (active.envelope + step).min(active.envelope_target);
                } else {
                    active.envelope = (active.envelope - step).max(active.envelope_target);
                }
            }
            if active.envelope_target <= 0.0 && active.envelope <= 1e-4 {
                finished_indices.push(idx);
                continue;
            }

            let Some(def) = effects.get(active.instance.effect_number) else {
                continue;
            };
            let rate_env = match def.envelope_mode {
                EffectEnvelopeMode::FadeByRate | EffectEnvelopeMode::FadeBySizeAndRate => {
                    active.envelope
                }
                _ => 1.0,
            };
            let cycle = effective_cycle_seconds(def, bpm_override);
            let rate = active.instance.rate_scale.max(0.0) * global_rate * rate_env;
            let is_step_only = !def.steps.is_empty() && def.layers.is_empty();
            let next_phase = active.phase + (dt / cycle) * rate;
            if next_phase >= 1.0 {
                active.cycles_completed += next_phase.floor() as u32;
                if def.single_shot && !is_step_only && active.cycles_completed >= 1 {
                    finished_indices.push(idx);
                    continue;
                }
            }
            active.phase = next_phase.rem_euclid(1.0);

            if !def.steps.is_empty() {
                let step_count = def.steps.len();
                let pass_len = if def.direction == DistributeDirection::Bounce && step_count > 1 {
                    2 * (step_count - 1)
                } else {
                    step_count
                };
                if let Some((prev_idx, prev_elapsed)) = active.prev_step.as_mut() {
                    *prev_elapsed += dt * rate;
                    if *prev_elapsed >= def.steps[*prev_idx].out_time.max(0.0) {
                        active.prev_step = None;
                    }
                }
                active.step_elapsed += dt * rate;
                loop {
                    let cur_idx = resolve_step_order_index(
                        active.step_index,
                        step_count,
                        def.direction,
                        active.cycles_completed,
                    );
                    let step_dur = step_duration_secs(def, &def.steps[cur_idx], bpm_override);
                    if active.step_elapsed < step_dur {
                        break;
                    }
                    active.step_elapsed -= step_dur;
                    if def.steps[cur_idx].out_time > 0.0 {
                        active.prev_step = Some((cur_idx, active.step_elapsed));
                    } else {
                        active.prev_step = None;
                    }
                    active.step_index += 1;
                    if active.step_index >= pass_len {
                        active.step_index = 0;
                        active.cycles_completed += 1;
                        if def.single_shot {
                            finished_indices.push(idx);
                            break;
                        }
                    }
                }
            }
        }

        for idx in finished_indices.into_iter().rev() {
            self.running.remove(idx);
        }
    }

    /// Apply active effects onto `output`, respecting `grand_master`, `global_size_master`,
    /// `background_level`, envelopes, and step fade curves.
    pub fn apply_to_output(
        &self,
        effects: &EffectManager,
        output: &mut ArbitratedOutput,
        grand_master: f32,
    ) {
        self.apply_to_output_with_curves(effects, None, output, grand_master);
    }

    /// Apply active effects onto `output` with optional `curves` for [`WaveformType::Curve`] layers.
    pub fn apply_to_output_with_curves(
        &self,
        effects: &EffectManager,
        curves: Option<&CurveManager>,
        output: &mut ArbitratedOutput,
        grand_master: f32,
    ) {
        let gm = grand_master.clamp(0.0, 1.0);
        let global_size = self.global_size_master.max(0.0);

        for active in &self.running {
            let Some(def) = effects.get(active.instance.effect_number) else {
                continue;
            };
            let channels = &active.instance.channels;
            if channels.is_empty() && def.steps.is_empty() {
                continue;
            }

            let size_env = match def.envelope_mode {
                EffectEnvelopeMode::FadeBySize | EffectEnvelopeMode::FadeBySizeAndRate => {
                    active.envelope
                }
                EffectEnvelopeMode::Immediate => 1.0,
                EffectEnvelopeMode::FadeByRate => {
                    if active.envelope_target <= 0.0 && active.envelope <= 0.0 {
                        0.0
                    } else {
                        1.0
                    }
                }
            };
            let eff_size = active.instance.size_scale * global_size * size_env;

            // Optional background floor across participating channels and step channels.
            if let Some(bg) = def.background_level {
                let floor = (bg.clamp(0.0, 1.0) * gm).clamp(0.0, 1.0);
                for &ch in channels {
                    let entry = output.channels.entry(ch).or_insert(0.0);
                    if floor > *entry {
                        *entry = floor;
                    }
                }
                for st in &def.steps {
                    for &ch in st.channels.keys() {
                        let entry = output.channels.entry(ch).or_insert(0.0);
                        if floor > *entry {
                            *entry = floor;
                        }
                    }
                }
            }

            if !def.steps.is_empty() {
                let step_idx = resolve_step_order_index(
                    active.step_index,
                    def.steps.len(),
                    def.direction,
                    active.cycles_completed,
                );
                let step = &def.steps[step_idx];
                let step_factor = compute_step_envelope(step, active.step_elapsed);
                for (&ch, &lvl) in &step.channels {
                    let scaled = (lvl * step_factor * eff_size * gm).clamp(0.0, 1.0);
                    let entry = output.channels.entry(ch).or_insert(0.0);
                    if scaled > *entry {
                        *entry = scaled;
                    }
                }
                for (&ch, attrs) in &step.device_values {
                    let entry = output.attributes.entry(ch).or_default();
                    for (attr, &v) in attrs {
                        let base = entry.get(attr).copied().unwrap_or(0.0);
                        entry.insert(
                            attr.clone(),
                            (base + (v - base) * step_factor * eff_size.clamp(0.0, 1.0))
                                .clamp(0.0, 1.0),
                        );
                    }
                }
                if let Some((prev_idx, prev_elapsed)) = active.prev_step
                    && let Some(prev) = def.steps.get(prev_idx)
                    && prev.out_time > 0.0
                {
                    let tail = (1.0 - prev_elapsed / prev.out_time).clamp(0.0, 1.0);
                    for (&ch, &lvl) in &prev.channels {
                        let scaled = (lvl * tail * eff_size * gm).clamp(0.0, 1.0);
                        let entry = output.channels.entry(ch).or_insert(0.0);
                        if scaled > *entry {
                            *entry = scaled;
                        }
                    }
                }
            }

            if channels.is_empty() || def.layers.is_empty() {
                continue;
            }

            let offsets = compute_channel_phases(
                channels.len(),
                def.groups,
                def.blocks,
                def.wings,
                def.direction,
            );

            for layer in &def.layers {
                let extra_phase =
                    (layer.phase_offset_deg + active.instance.phase_offset_deg) / 360.0;
                for (idx, &ch) in channels.iter().enumerate() {
                    let ch_phase = (active.phase * layer.freq_mult - offsets[idx] + extra_phase)
                        .rem_euclid(1.0);
                    if layer.waveform == WaveformType::Rainbow {
                        let (r, g, b) = hsv_to_rgb(ch_phase, 1.0, 1.0);
                        let blend = eff_size.clamp(0.0, 1.0);
                        let attrs = output.attributes.entry(ch).or_default();
                        for (comp, target) in [("red", r), ("green", g), ("blue", b)] {
                            let base = attrs.get(comp).copied().unwrap_or(0.0);
                            attrs.insert(
                                comp.to_string(),
                                (base + (target - base) * blend).clamp(0.0, 1.0),
                            );
                        }
                        continue;
                    }

                    let mut raw_wave = evaluate_layer_waveform(
                        layer,
                        ch_phase,
                        active.cycles_completed,
                        ch,
                        curves,
                    );
                    if layer.waveform == WaveformType::Pulse && layer.mode == EffectMode::Relative {
                        raw_wave = (raw_wave + 1.0) * 0.5;
                    }

                    if layer.parameter.eq_ignore_ascii_case("intensity") {
                        let base = output.channels.get(&ch).copied().unwrap_or(0.0);
                        let out_val = match layer.mode {
                            EffectMode::Relative => {
                                let delta = raw_wave * layer.size * eff_size * gm;
                                (base + delta).clamp(0.0, gm.clamp(0.0, 1.0))
                            }
                            EffectMode::Absolute => {
                                let low = layer.low_value.unwrap_or(0.0);
                                let high = layer.high_value.unwrap_or(1.0);
                                let u = (raw_wave + 1.0) * 0.5;
                                let target = (low + (high - low) * u).clamp(0.0, 1.0) * gm;
                                (base + (target - base) * eff_size.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                            }
                        };
                        output.channels.insert(ch, out_val);
                    } else {
                        let base = output
                            .attributes
                            .get(&ch)
                            .and_then(|m| m.get(&layer.parameter).copied())
                            .unwrap_or(0.5);
                        let val = match layer.mode {
                            EffectMode::Relative => {
                                (base + raw_wave * layer.size * eff_size).clamp(0.0, 1.0)
                            }
                            EffectMode::Absolute => {
                                let low = layer.low_value.unwrap_or(0.0);
                                let high = layer.high_value.unwrap_or(1.0);
                                let u = (raw_wave + 1.0) * 0.5;
                                let target = (low + (high - low) * u).clamp(0.0, 1.0);
                                (base + (target - base) * eff_size.clamp(0.0, 1.0)).clamp(0.0, 1.0)
                            }
                        };
                        output
                            .attributes
                            .entry(ch)
                            .or_default()
                            .insert(layer.parameter.clone(), val);
                    }
                }
            }
        }
    }
}

fn effect_category_mask(def: &EffectDefinition) -> u32 {
    if def.layers.is_empty() {
        return 1;
    }
    let mut mask = 0u32;
    for layer in &def.layers {
        let p = layer.parameter.to_ascii_lowercase();
        if p == "intensity" {
            mask |= 1;
        } else if p == "pan" || p == "tilt" {
            mask |= 2;
        } else if matches!(
            p.as_str(),
            "red" | "green" | "blue" | "cyan" | "magenta" | "yellow" | "white" | "amber"
        ) || p.starts_with("color")
        {
            mask |= 4;
        } else {
            mask |= 8;
        }
    }
    mask.max(1)
}

fn hsv_to_rgb(h: f32, s: f32, v: f32) -> (f32, f32, f32) {
    let h6 = h.rem_euclid(1.0) * 6.0;
    let c = v * s;
    let x = c * (1.0 - ((h6 % 2.0) - 1.0).abs());
    let m = v - c;
    let (r, g, b) = if h6 < 1.0 {
        (c, x, 0.0)
    } else if h6 < 2.0 {
        (x, c, 0.0)
    } else if h6 < 3.0 {
        (0.0, c, x)
    } else if h6 < 4.0 {
        (0.0, x, c)
    } else if h6 < 5.0 {
        (x, 0.0, c)
    } else {
        (c, 0.0, x)
    };
    (r + m, g + m, b + m)
}

fn step_duration_secs(def: &EffectDefinition, step: &EffectStep, bpm_override: Option<f32>) -> f32 {
    if let Some(bpm) = bpm_override.or(def.bpm)
        && bpm > 0.0
    {
        return (60.0 / bpm).max(0.05);
    }
    (step.in_time + step.dwell_time).max(0.05)
}

fn resolve_step_order_index(
    step_cursor: usize,
    step_count: usize,
    direction: DistributeDirection,
    cycle_seed: u32,
) -> usize {
    if step_count <= 1 {
        return 0;
    }
    match direction {
        DistributeDirection::Forward => step_cursor % step_count,
        DistributeDirection::Backward => (step_count - 1) - (step_cursor % step_count),
        DistributeDirection::Bounce => {
            let period = 2 * (step_count - 1);
            let pos = step_cursor % period;
            if pos < step_count { pos } else { period - pos }
        }
        DistributeDirection::Random => {
            let h = (step_cursor as u32)
                .wrapping_mul(2_654_435_761)
                .wrapping_add(cycle_seed.wrapping_mul(0x9E37_79B9));
            ((h >> 16) as usize) % step_count
        }
    }
}

fn compute_step_envelope(step: &EffectStep, elapsed: f32) -> f32 {
    let t = elapsed.max(0.0);
    if step.in_time > 0.0 && t < step.in_time {
        return (t / step.in_time).clamp(0.0, 1.0);
    }
    let after_in = t - step.in_time.max(0.0);
    if after_in <= step.dwell_time.max(0.0) {
        return 1.0;
    }
    let after_dwell = after_in - step.dwell_time.max(0.0);
    if step.out_time > 0.0 {
        return (1.0 - after_dwell / step.out_time).clamp(0.0, 1.0);
    }
    1.0
}

fn effective_cycle_seconds(def: &EffectDefinition, bpm_override: Option<f32>) -> f32 {
    if let Some(bpm) = bpm_override.or(def.bpm)
        && bpm > 0.0
    {
        return (60.0 / bpm).max(0.05);
    }
    def.cycle_time.max(0.05)
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use olc_show::{EffectEnvelopeMode, EffectLayer, WaveformType};

    use crate::CoreApp;

    use super::*;

    fn sample_effect(number: u32, mode: EffectMode) -> EffectDefinition {
        EffectDefinition {
            number,
            label: "Sine Int".into(),
            layers: vec![EffectLayer {
                parameter: "intensity".into(),
                waveform: WaveformType::Sine,
                mode,
                size: 1.0,
                phase_offset_deg: 0.0,
                freq_mult: 1.0,
                duty_cycle: 0.5,
                softness: 0.0,
                low_value: None,
                high_value: None,
                curve_id: None,
            }],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 4.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        }
    }

    #[test]
    fn ticks_and_modulates_intensity_while_park_stays_immune() {
        let mut core = CoreApp::default();
        core.show
            .effects
            .insert(sample_effect(1, EffectMode::Absolute));
        core.execute("1 PARK AT 90").expect("park 1");
        core.start_effect(1, vec![1, 2]);
        assert!(core.effects.is_running(1));

        // At t = 1.0s of 4.0s cycle, phase = 0.25; ch 2 (offset 0.5) is at 0.75 -> sin = -1.0 -> 0.0
        core.tick(1.0);
        let out = core.arbitrate();
        assert!((out.channels[&2] - 0.0).abs() < 1e-4);
        // Channel 1 is parked at 0.9, immune to effect modulation
        assert!((out.channels[&1] - 0.9).abs() < 1e-4);

        // At t = 3.0s (phase = 0.75), ch 2 (offset 0.5) is at 0.25 -> sin = +1.0 -> 1.0
        core.tick(2.0);
        let out2 = core.arbitrate();
        assert!((out2.channels[&2] - 1.0).abs() < 1e-4);

        assert!(core.stop_effect(1));
        assert!(!core.effects.has_active());
    }

    #[test]
    fn bpm_tap_single_shot_background_and_step_envelopes_work() {
        let mut tapper = BpmTapTracker::default();
        assert_eq!(tapper.tap(0.0), None);
        let bpm = tapper.tap(0.5).expect("120 bpm");
        assert!((bpm - 120.0).abs() < 1e-3);

        let mut engine = EffectsEngine::new();
        let mut mgr = EffectManager::new();
        let mut fx = sample_effect(2, EffectMode::Absolute);
        fx.single_shot = true;
        fx.background_level = Some(0.2);
        fx.cycle_time = 2.0;
        mgr.insert(fx);

        engine.start(2, vec![5]);
        assert!(engine.is_running(2));
        let mut out = ArbitratedOutput::default();
        engine.apply_to_output(&mgr, &mut out, 1.0);
        assert!(out.channels[&5] >= 0.2);

        // Advance past 1 full cycle -> single_shot stops automatically
        engine.tick(2.1, &mgr);
        assert!(!engine.is_running(2));

        // Step-based chaser with in_time/dwell/out_time
        let mut chaser = EffectDefinition {
            number: 3,
            label: "Chaser".into(),
            layers: Vec::new(),
            steps: vec![EffectStep {
                channels: BTreeMap::from([(10, 1.0)]),
                device_values: BTreeMap::new(),
                palette_refs: BTreeMap::new(),
                in_time: 1.0,
                dwell_time: 1.0,
                out_time: 1.0,
                label: "S1".into(),
            }],
            single_shot: false,
            background_level: None,
            cycle_time: 3.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::FadeBySize,
        };
        chaser.envelope_mode = EffectEnvelopeMode::FadeBySize;
        mgr.insert(chaser);
        engine.start_with_envelope(3, vec![10], 0.0, false);
        engine.tick(0.5, &mgr);
        let mut out2 = ArbitratedOutput::default();
        engine.apply_to_output(&mgr, &mut out2, 1.0);
        assert!((out2.channels[&10] - 0.5).abs() < 1e-4);
    }

    #[test]
    fn step_fx_supports_bpm_direction_and_empty_selection_with_bg() {
        let mut engine = EffectsEngine::new();
        let mut mgr = EffectManager::new();
        let chaser = EffectDefinition {
            number: 4,
            label: "3-Step".into(),
            layers: Vec::new(),
            steps: vec![
                EffectStep {
                    channels: BTreeMap::from([(1, 1.0)]),
                    device_values: BTreeMap::new(),
                    palette_refs: BTreeMap::new(),
                    in_time: 0.0,
                    dwell_time: 5.0,
                    out_time: 0.0,
                    label: "S1".into(),
                },
                EffectStep {
                    channels: BTreeMap::from([(2, 1.0)]),
                    device_values: BTreeMap::new(),
                    palette_refs: BTreeMap::new(),
                    in_time: 0.0,
                    dwell_time: 5.0,
                    out_time: 0.0,
                    label: "S2".into(),
                },
                EffectStep {
                    channels: BTreeMap::from([(3, 1.0)]),
                    device_values: BTreeMap::new(),
                    palette_refs: BTreeMap::new(),
                    in_time: 0.0,
                    dwell_time: 5.0,
                    out_time: 0.0,
                    label: "S3".into(),
                },
            ],
            single_shot: false,
            background_level: Some(0.15),
            cycle_time: 2.0,
            bpm: Some(120.0), // 0.5s per step regardless of 5s dwell_time
            direction: DistributeDirection::Backward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        };
        mgr.insert(chaser);

        // Start with empty selection: step FX still outputs and applies BG floor
        engine.start(4, Vec::new());
        let mut out = ArbitratedOutput::default();
        engine.apply_to_output(&mgr, &mut out, 1.0);
        // Backward starts at step 2 (ch 3)
        assert!((out.channels[&3] - 1.0).abs() < 1e-4);
        assert!((out.channels[&1] - 0.15).abs() < 1e-4);

        // Advance 0.55s at 120 BPM -> moves to step 1 (ch 2)
        engine.tick(0.55, &mgr);
        let mut out2 = ArbitratedOutput::default();
        engine.apply_to_output(&mgr, &mut out2, 1.0);
        assert!((out2.channels[&2] - 1.0).abs() < 1e-4);

        // Verify Bounce order on 3 steps: 0, 1, 2, 1, 0
        assert_eq!(
            (0..5)
                .map(|i| resolve_step_order_index(i, 3, DistributeDirection::Bounce, 0))
                .collect::<Vec<_>>(),
            vec![0, 1, 2, 1, 0]
        );
    }

    #[test]
    fn effects_no_double_grand_master_on_intensity() {
        let mut mgr = EffectManager::new();
        let fx = EffectDefinition {
            number: 1,
            label: "SinInt".into(),
            layers: vec![EffectLayer {
                parameter: "intensity".into(),
                waveform: WaveformType::Sine,
                mode: EffectMode::Relative,
                size: 0.5,
                phase_offset_deg: 0.0,
                freq_mult: 1.0,
                duty_cycle: 0.5,
                softness: 0.0,
                low_value: None,
                high_value: None,
                curve_id: None,
            }],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 2.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        };
        mgr.insert(fx);
        let mut engine = EffectsEngine::new();
        engine.start(1, vec![1]);

        let mut out = ArbitratedOutput::default();
        // Base already scaled by gm=0.5 (0.8 * 0.5 = 0.4). At phase=0, sin(0)=0 -> must stay 0.4.
        out.channels.insert(1, 0.4);
        engine.apply_to_output(&mgr, &mut out, 0.5);
        assert!((out.channels[&1] - 0.4).abs() < 1e-4);
    }

    #[test]
    fn effects_absolute_mode_uses_low_high_and_blends_to_base_at_zero_size() {
        let mut mgr = EffectManager::new();
        let fx = EffectDefinition {
            number: 2,
            label: "AbsPan".into(),
            layers: vec![EffectLayer {
                parameter: "pan".into(),
                waveform: WaveformType::SawUp,
                mode: EffectMode::Absolute,
                size: 1.0,
                phase_offset_deg: 0.0,
                freq_mult: 1.0,
                duty_cycle: 0.5,
                softness: 0.0,
                low_value: Some(0.1),
                high_value: Some(0.9),
                curve_id: None,
            }],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 2.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        };
        mgr.insert(fx);
        let mut engine = EffectsEngine::new();
        engine.start(2, vec![1]);

        engine.global_size_master = 0.0;
        let mut out_zero = ArbitratedOutput::default();
        out_zero
            .attributes
            .entry(1)
            .or_default()
            .insert("pan".into(), 0.72);
        engine.apply_to_output(&mgr, &mut out_zero, 1.0);
        assert!((out_zero.attributes[&1]["pan"] - 0.72).abs() < 1e-4);

        engine.global_size_master = 1.0;
        let mut out_full = ArbitratedOutput::default();
        engine.apply_to_output(&mgr, &mut out_full, 1.0);
        assert!((out_full.attributes[&1]["pan"] - 0.1).abs() < 1e-4);
    }

    #[test]
    fn effects_phase_groups_zero_spread_one_unison_and_negative_propagation() {
        assert_eq!(
            compute_channel_phases(4, 1, 1, 1, DistributeDirection::Forward),
            vec![0.0, 0.0, 0.0, 0.0]
        );
        assert_eq!(
            compute_channel_phases(4, 0, 1, 1, DistributeDirection::Forward),
            vec![0.0, 0.25, 0.5, 0.75]
        );
        assert_eq!(
            compute_channel_phases(4, 2, 1, 1, DistributeDirection::Forward),
            vec![0.0, 0.5, 0.0, 0.5]
        );
        // Wings=2 on odd count 3 -> [0.0, 0.5, 0.0]
        assert_eq!(
            compute_channel_phases(3, 0, 1, 2, DistributeDirection::Forward),
            vec![0.0, 0.5, 0.0]
        );
    }

    #[test]
    fn effects_pulse_relative_unipolar_and_rainbow_hsv_rgb() {
        let mut mgr = EffectManager::new();
        mgr.insert(EffectDefinition {
            number: 3,
            label: "PulseRel".into(),
            layers: vec![EffectLayer {
                parameter: "intensity".into(),
                waveform: WaveformType::Pulse,
                mode: EffectMode::Relative,
                size: 0.4,
                phase_offset_deg: 0.0,
                freq_mult: 1.0,
                duty_cycle: 0.25,
                softness: 0.0,
                low_value: None,
                high_value: None,
                curve_id: None,
            }],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 1.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        });
        mgr.insert(EffectDefinition {
            number: 4,
            label: "Rainbow".into(),
            layers: vec![EffectLayer {
                parameter: "color".into(),
                waveform: WaveformType::Rainbow,
                mode: EffectMode::Absolute,
                size: 1.0,
                phase_offset_deg: 0.0,
                freq_mult: 1.0,
                duty_cycle: 0.5,
                softness: 0.0,
                low_value: None,
                high_value: None,
                curve_id: None,
            }],
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 3.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        });

        let mut engine = EffectsEngine::new();
        engine.start(3, vec![1]);
        engine.tick(0.5, &mgr); // off phase (0.5 >= duty 0.25) -> unipolar = 0, must not dip below base 0.6
        let mut out = ArbitratedOutput::default();
        out.channels.insert(1, 0.6);
        engine.apply_to_output(&mgr, &mut out, 1.0);
        assert!((out.channels[&1] - 0.6).abs() < 1e-4);

        engine.stop_all();
        engine.start(4, vec![2]);
        engine.tick(1.0, &mgr); // 1/3 cycle -> pure green (0, 1, 0)
        let mut out_rb = ArbitratedOutput::default();
        engine.apply_to_output(&mgr, &mut out_rb, 1.0);
        let a = &out_rb.attributes[&2];
        assert!(a["red"] < 0.01);
        assert!((a["green"] - 1.0).abs() < 0.01);
        assert!(a["blue"] < 0.01);
    }

    #[test]
    fn effects_step_chaser_overlaps_out_time_htp_and_applies_device_values() {
        let mut mgr = EffectManager::new();
        let mut dv1 = BTreeMap::new();
        dv1.insert("pan".into(), 0.9);
        mgr.insert(EffectDefinition {
            number: 5,
            label: "OverlapStep".into(),
            layers: Vec::new(),
            steps: vec![
                EffectStep {
                    channels: BTreeMap::from([(1, 1.0)]),
                    device_values: BTreeMap::new(),
                    palette_refs: BTreeMap::new(),
                    in_time: 0.0,
                    dwell_time: 0.5,
                    out_time: 1.0,
                    label: "S1".into(),
                },
                EffectStep {
                    channels: BTreeMap::from([(2, 1.0)]),
                    device_values: BTreeMap::from([(2, dv1)]),
                    palette_refs: BTreeMap::new(),
                    in_time: 0.0,
                    dwell_time: 0.5,
                    out_time: 0.0,
                    label: "S2".into(),
                },
            ],
            single_shot: false,
            background_level: None,
            cycle_time: 1.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        });

        let mut engine = EffectsEngine::new();
        engine.start(5, Vec::new());
        // Advance 0.75s: step 0 ended at 0.5s, so step 1 is active and step 0 has 0.25s elapsed of 1.0s out_time -> 0.75
        engine.tick(0.75, &mgr);
        let mut out = ArbitratedOutput::default();
        engine.apply_to_output(&mgr, &mut out, 1.0);
        assert!((out.channels[&2] - 1.0).abs() < 1e-4);
        assert!((out.channels[&1] - 0.75).abs() < 1e-4);
        assert!((out.attributes[&2]["pan"] - 0.9).abs() < 1e-4);
    }

    #[test]
    fn effects_stop_channels_by_mask_stops_intensity_while_preserving_focus() {
        let mut mgr = EffectManager::new();
        mgr.insert(sample_effect(1, EffectMode::Relative)); // intensity -> mask 1
        let mut focus_fx = sample_effect(2, EffectMode::Relative);
        focus_fx.layers[0].parameter = "pan".into(); // focus -> mask 2
        mgr.insert(focus_fx);

        let mut engine = EffectsEngine::new();
        engine.start(1, vec![1]);
        engine.start(2, vec![1]);
        assert!(engine.is_running(1));
        assert!(engine.is_running(2));

        let masks = std::collections::BTreeMap::from([(1u32, 1u32)]);
        engine.stop_channels_by_mask(&mgr, &masks);
        assert!(
            !engine.is_running(1),
            "intensity effect must stop on mask 1"
        );
        assert!(engine.is_running(2), "focus effect must survive mask 1");
    }
}
