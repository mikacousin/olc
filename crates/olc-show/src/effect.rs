//! Parametric and step-based lighting effects with pure waveform evaluation.

use std::collections::BTreeMap;
use std::f32::consts::TAU;

use serde::{Deserialize, Serialize};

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

/// Evaluate a bipolar waveform in `[-1.0, 1.0]` for normalized `phase` (`0.0..1.0`).
pub fn evaluate_waveform(waveform: WaveformType, phase: f32, duty_cycle: f32) -> f32 {
    let p = phase.rem_euclid(1.0);
    let duty = duty_cycle.clamp(0.01, 0.99);
    match waveform {
        WaveformType::Sine | WaveformType::Rainbow => (p * TAU).sin(),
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
        WaveformType::Square | WaveformType::Pulse => {
            if p < duty {
                1.0
            } else {
                -1.0
            }
        }
        WaveformType::SawUp => 2.0 * p - 1.0,
        WaveformType::SawDown => 1.0 - 2.0 * p,
        WaveformType::Random | WaveformType::Curve => (p * TAU).sin(),
    }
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
}
