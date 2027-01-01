//! Parametric and step-based lighting effects with pure waveform evaluation.

use std::collections::BTreeMap;
use std::f32::consts::{PI, TAU};

use serde::{Deserialize, Serialize};

use crate::curve::CurveManager;
use crate::palette::PaletteCategory;

/// Whether an effect modulates around the base value or outputs absolute levels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectMode {
    #[default]
    Relative,
    Absolute,
}

/// Parametric waveform shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WaveformType {
    #[default]
    Sine,
    Cosine,
    Triangle,
    Square,
    SawUp,
    SawDown,
    Pulse,
    Rainbow,
    Random,
    Curve,
}

/// Phase distribution order across selected channels.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DistributeDirection {
    #[default]
    Forward,
    Backward,
    Bounce,
    Random,
}

/// Effect startup/shutdown envelope behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectEnvelopeMode {
    #[default]
    Immediate,
    FadeBySize,
    FadeByRate,
    FadeBySizeAndRate,
}

/// Single step in a step-based (chaser) effect.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EffectStep {
    pub channels: BTreeMap<u32, f32>,
    #[serde(default)]
    pub device_values: BTreeMap<u32, BTreeMap<String, f32>>,
    #[serde(default)]
    pub palette_refs: BTreeMap<u32, Vec<(PaletteCategory, f64)>>,
    pub in_time: f32,
    pub dwell_time: f32,
    pub out_time: f32,
    pub label: String,
}

/// Single parameter modulation layer inside an [`EffectDefinition`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectLayer {
    pub parameter: String,
    pub waveform: WaveformType,
    pub mode: EffectMode,
    pub size: f32,
    pub phase_offset_deg: f32,
    pub freq_mult: f32,
    pub duty_cycle: f32,
    pub softness: f32,
    pub low_value: Option<f32>,
    pub high_value: Option<f32>,
    #[serde(default)]
    pub curve_id: Option<u16>,
}

/// Reusable parametric or step-based effect definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct EffectDefinition {
    pub number: u32,
    pub label: String,
    pub layers: Vec<EffectLayer>,
    pub steps: Vec<EffectStep>,
    pub single_shot: bool,
    pub background_level: Option<f32>,
    pub cycle_time: f32,
    pub bpm: Option<f32>,
    pub direction: DistributeDirection,
    pub groups: u32,
    pub blocks: u32,
    pub wings: u32,
    pub envelope_mode: EffectEnvelopeMode,
}

/// Active running effect instance bound to a channel list and FX Master scales.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ActiveEffectInstance {
    pub effect_number: u32,
    pub channels: Vec<u32>,
    pub rate_scale: f32,
    pub size_scale: f32,
    pub phase_offset_deg: f32,
}

/// Registry of [`EffectDefinition`] entries indexed by effect number.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EffectManager {
    effects: BTreeMap<u32, EffectDefinition>,
}

impl EffectManager {
    /// Create an empty effect manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace an effect definition.
    pub fn insert(&mut self, effect: EffectDefinition) -> Option<EffectDefinition> {
        self.effects.insert(effect.number, effect)
    }

    /// Retrieve an effect definition by number.
    pub fn get(&self, number: u32) -> Option<&EffectDefinition> {
        self.effects.get(&number)
    }

    /// Mutably retrieve an effect definition by number.
    pub fn get_mut(&mut self, number: u32) -> Option<&mut EffectDefinition> {
        self.effects.get_mut(&number)
    }

    /// Iterate over `(number, effect)` pairs in ascending order.
    pub fn iter(&self) -> impl Iterator<Item = (&u32, &EffectDefinition)> {
        self.effects.iter()
    }

    /// Remove an effect definition by number.
    pub fn remove(&mut self, number: u32) -> Option<EffectDefinition> {
        self.effects.remove(&number)
    }

    /// Return the number of stored effects.
    pub fn len(&self) -> usize {
        self.effects.len()
    }

    /// Return `true` if no effects are stored.
    pub fn is_empty(&self) -> bool {
        self.effects.is_empty()
    }
}

fn det_hash_unit(cycle_index: u32, channel_seed: u32) -> f32 {
    let mut x = cycle_index
        .wrapping_mul(0x9E37_79B9)
        .wrapping_add(channel_seed.wrapping_mul(0x85EB_CA6B))
        ^ 0xC2B2_AE35;
    x = (x ^ (x >> 16)).wrapping_mul(0x7FEB_352D);
    x = (x ^ (x >> 15)).wrapping_mul(0x846C_A68B);
    x ^= x >> 16;
    (x as f32) / (u32::MAX as f32)
}

/// Evaluate a bipolar waveform in `[-1.0, 1.0]` with `softness` (`0.0..=1.0`) and
/// deterministic per-channel/per-cycle `Random` flicker.
pub fn evaluate_waveform_shaped(
    waveform: WaveformType,
    phase: f32,
    duty_cycle: f32,
    softness: f32,
    cycle_index: u32,
    channel_seed: u32,
) -> f32 {
    let p = phase.rem_euclid(1.0);
    let duty = duty_cycle.clamp(0.01, 0.99);
    let soft = softness.clamp(0.0, 1.0);
    match waveform {
        WaveformType::Sine => (p * TAU).sin(),
        WaveformType::Cosine => (p * TAU).cos(),
        WaveformType::Triangle => {
            if p < 0.25 {
                p * 4.0
            } else if p < 0.75 {
                2.0 - p * 4.0
            } else {
                p * 4.0 - 4.0
            }
        }
        WaveformType::Square => {
            if p < duty {
                1.0
            } else {
                -1.0
            }
        }
        WaveformType::Pulse => {
            let u = if p >= duty {
                0.0
            } else if soft <= 1e-5 {
                1.0
            } else {
                let edge = (0.5 * soft * duty).max(1e-5);
                if p < edge {
                    0.5 - 0.5 * (PI * (p / edge)).cos()
                } else if p > duty - edge {
                    0.5 - 0.5 * (PI * ((duty - p).max(0.0) / edge)).cos()
                } else {
                    1.0
                }
            };
            2.0 * u - 1.0
        }
        WaveformType::SawUp | WaveformType::Rainbow | WaveformType::Curve => 2.0 * p - 1.0,
        WaveformType::SawDown => 1.0 - 2.0 * p,
        WaveformType::Random => {
            let v0 = det_hash_unit(cycle_index, channel_seed);
            let v1 = det_hash_unit(cycle_index.wrapping_add(1), channel_seed);
            let u = if soft <= 1e-5 {
                v0
            } else {
                let blend = 0.5 - 0.5 * (PI * p).cos();
                v0 + (v1 - v0) * (soft * blend)
            };
            (2.0 * u - 1.0).clamp(-1.0, 1.0)
        }
    }
}

/// Evaluate a bipolar waveform in `[-1.0, 1.0]` for normalized `phase` (`0.0..1.0`).
pub fn evaluate_waveform(waveform: WaveformType, phase: f32, duty_cycle: f32) -> f32 {
    evaluate_waveform_shaped(waveform, phase, duty_cycle, 0.0, 0, 1)
}

/// Evaluate an [`EffectLayer`] waveform in `[-1.0, 1.0]`, resolving [`WaveformType::Curve`]
/// against `curves` when `layer.curve_id` is set.
pub fn evaluate_layer_waveform(
    layer: &EffectLayer,
    phase: f32,
    cycle_index: u32,
    channel_seed: u32,
    curves: Option<&CurveManager>,
) -> f32 {
    if layer.waveform == WaveformType::Curve
        && let Some(cid) = layer.curve_id
        && let Some(cm) = curves
    {
        let p = phase.rem_euclid(1.0);
        return (cm.evaluate(cid, p) * 2.0 - 1.0).clamp(-1.0, 1.0);
    }
    evaluate_waveform_shaped(
        layer.waveform,
        phase,
        layer.duty_cycle,
        layer.softness,
        cycle_index,
        channel_seed,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn waveforms_stay_bounded_and_hit_expected_extrema() {
        assert!((evaluate_waveform(WaveformType::Sine, 0.25, 0.5) - 1.0).abs() < 1e-5);
        assert!((evaluate_waveform(WaveformType::Cosine, 0.0, 0.5) - 1.0).abs() < 1e-5);
        assert!((evaluate_waveform(WaveformType::Triangle, 0.25, 0.5) - 1.0).abs() < 1e-5);
        assert!((evaluate_waveform(WaveformType::Square, 0.1, 0.5) - 1.0).abs() < 1e-5);
        assert!((evaluate_waveform(WaveformType::Square, 0.8, 0.5) + 1.0).abs() < 1e-5);
        assert!((evaluate_waveform(WaveformType::SawUp, 0.0, 0.5) + 1.0).abs() < 1e-5);
    }

    #[test]
    fn random_and_soft_pulse_waveforms_behave_organically() {
        let r_ch1 = evaluate_waveform_shaped(WaveformType::Random, 0.25, 0.5, 0.8, 3, 1);
        let r_ch2 = evaluate_waveform_shaped(WaveformType::Random, 0.25, 0.5, 0.8, 3, 2);
        let r_next = evaluate_waveform_shaped(WaveformType::Random, 0.25, 0.5, 0.8, 4, 1);
        assert!((-1.0..=1.0).contains(&r_ch1));
        assert!((-1.0..=1.0).contains(&r_ch2));
        assert!((r_ch1 - r_ch2).abs() > 1e-4 || (r_ch1 - r_next).abs() > 1e-4);

        let pulse_edge = evaluate_waveform_shaped(WaveformType::Pulse, 0.05, 0.5, 0.5, 0, 1);
        assert!(pulse_edge > -1.0 && pulse_edge < 1.0);
    }

    #[test]
    fn curve_waveform_evaluates_custom_curve_from_manager() {
        use crate::curve::{Curve, CurveKind};

        let mut cm = CurveManager::with_defaults();
        let mut c = Curve::linear(1000, "HalfFlat", true);
        c.kind = CurveKind::Interpolate {
            points: vec![(0.0, 0.0), (1.0, 1.0)],
        };
        cm.insert(c);

        let layer = EffectLayer {
            parameter: "intensity".into(),
            waveform: WaveformType::Curve,
            mode: EffectMode::Absolute,
            size: 1.0,
            phase_offset_deg: 0.0,
            freq_mult: 1.0,
            duty_cycle: 0.5,
            softness: 0.0,
            low_value: None,
            high_value: None,
            curve_id: Some(1000),
        };
        assert!((evaluate_layer_waveform(&layer, 0.0, 0, 1, Some(&cm)) + 1.0).abs() < 1e-4);
        assert!((evaluate_layer_waveform(&layer, 0.5, 0, 1, Some(&cm))).abs() < 1e-4);
        assert!((evaluate_layer_waveform(&layer, 1.0 - 1e-5, 0, 1, Some(&cm)) - 1.0).abs() < 1e-3);
    }
}
