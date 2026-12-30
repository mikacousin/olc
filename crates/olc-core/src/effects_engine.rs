//! Live runtime effects engine evaluating active parametric and step-based effects.

use olc_show::{
    ActiveEffectInstance, DistributeDirection, EffectDefinition, EffectManager, EffectMode,
    evaluate_waveform,
};
use serde::{Deserialize, Serialize};

use crate::playback::ArbitratedOutput;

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
    let blocks = blocks.max(1) as usize;
    let groups = groups.max(1) as usize;
    let wings = wings.max(1) as usize;

    let block_count = count.div_ceil(blocks);
    let wing_span = block_count.div_ceil(wings).max(1);

    let mut phases = Vec::with_capacity(count);
    for ch in 0..count {
        let block_idx = ch / blocks;
        let wing_idx = block_idx / wing_span;
        let pos_in_wing = block_idx % wing_span;
        let mirrored = if wing_idx % 2 == 1 {
            wing_span.saturating_sub(1 + pos_in_wing)
        } else {
            pos_in_wing
        };

        let ordered = match direction {
            DistributeDirection::Forward => mirrored,
            DistributeDirection::Backward => wing_span.saturating_sub(1 + mirrored),
            DistributeDirection::Bounce => {
                if mirrored * 2 < wing_span {
                    mirrored * 2
                } else {
                    (wing_span.saturating_sub(mirrored)) * 2 - 1
                }
            }
            DistributeDirection::Random => {
                ((mirrored.wrapping_mul(2_654_435_761)) >> 16) % wing_span.max(1)
            }
        };

        let phase = ((ordered * groups) as f32 / wing_span as f32).rem_euclid(1.0);
        phases.push(phase);
    }
    phases
}

/// Active running effect instance with current phase and step cursor.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct RunningEffect {
    pub instance: ActiveEffectInstance,
    pub phase: f32,
    pub step_index: usize,
    pub step_elapsed: f32,
}

/// Evaluates active effects and modulates [`ArbitratedOutput`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct EffectsEngine {
    running: Vec<RunningEffect>,
}

impl EffectsEngine {
    /// Create an empty effects engine.
    pub fn new() -> Self {
        Self::default()
    }

    /// Start (or restart with new channels) effect `effect_number` on `channels`.
    pub fn start(&mut self, effect_number: u32, channels: Vec<u32>) {
        self.running
            .retain(|r| r.instance.effect_number != effect_number);
        if channels.is_empty() {
            return;
        }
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
        });
    }

    /// Stop `effect_number`, returning `true` if it was running.
    pub fn stop(&mut self, effect_number: u32) -> bool {
        let before = self.running.len();
        self.running
            .retain(|r| r.instance.effect_number != effect_number);
        self.running.len() != before
    }

    /// Stop all running effects.
    pub fn stop_all(&mut self) {
        self.running.clear();
    }

    /// Return `true` if `effect_number` is currently running.
    pub fn is_running(&self, effect_number: u32) -> bool {
        self.running
            .iter()
            .any(|r| r.instance.effect_number == effect_number)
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
        for active in &mut self.running {
            let Some(def) = effects.get(active.instance.effect_number) else {
                continue;
            };
            let cycle = effective_cycle_seconds(def);
            let rate = active.instance.rate_scale.max(0.0);
            active.phase = (active.phase + (dt / cycle) * rate).rem_euclid(1.0);

            if !def.steps.is_empty() {
                active.step_elapsed += dt * rate;
                let cur_step = &def.steps[active.step_index % def.steps.len()];
                let step_dur =
                    (cur_step.in_time + cur_step.dwell_time + cur_step.out_time).max(0.05);
                if active.step_elapsed >= step_dur {
                    active.step_elapsed -= step_dur;
                    active.step_index = (active.step_index + 1) % def.steps.len();
                }
            }
        }
    }

    /// Apply active effects onto `output`, respecting `grand_master` on intensities.
    pub fn apply_to_output(
        &self,
        effects: &EffectManager,
        output: &mut ArbitratedOutput,
        grand_master: f32,
    ) {
        let gm = grand_master.clamp(0.0, 1.0);
        for active in &self.running {
            let Some(def) = effects.get(active.instance.effect_number) else {
                continue;
            };
            let channels = &active.instance.channels;
            if channels.is_empty() {
                continue;
            }

            if !def.steps.is_empty() {
                let step = &def.steps[active.step_index % def.steps.len()];
                for (&ch, &lvl) in &step.channels {
                    let scaled = (lvl * active.instance.size_scale * gm).clamp(0.0, 1.0);
                    let entry = output.channels.entry(ch).or_insert(0.0);
                    if scaled > *entry {
                        *entry = scaled;
                    }
                }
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
                    let ch_phase = (active.phase * layer.freq_mult + offsets[idx] + extra_phase)
                        .rem_euclid(1.0);
                    let wave = evaluate_waveform(layer.waveform, ch_phase, layer.duty_cycle)
                        * layer.size
                        * active.instance.size_scale;

                    if layer.parameter.eq_ignore_ascii_case("intensity") {
                        let base = output.channels.get(&ch).copied().unwrap_or(0.0);
                        let raw = match layer.mode {
                            EffectMode::Relative => (base + wave * 0.5).clamp(0.0, 1.0),
                            EffectMode::Absolute => (wave * 0.5 + 0.5).clamp(0.0, 1.0),
                        };
                        output.channels.insert(ch, (raw * gm).clamp(0.0, 1.0));
                    } else {
                        let base = output
                            .attributes
                            .get(&ch)
                            .and_then(|m| m.get(&layer.parameter).copied())
                            .unwrap_or(0.5);
                        let val = match layer.mode {
                            EffectMode::Relative => (base + wave * 0.5).clamp(0.0, 1.0),
                            EffectMode::Absolute => (wave * 0.5 + 0.5).clamp(0.0, 1.0),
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

fn effective_cycle_seconds(def: &EffectDefinition) -> f32 {
    if let Some(bpm) = def.bpm
        && bpm > 0.0
    {
        return (60.0 / bpm).max(0.05);
    }
    def.cycle_time.max(0.05)
}

#[cfg(test)]
mod tests {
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
            }],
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
}
