//! Cues, cue parts, channel timing, steps, and sequences.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::palette::PaletteCategory;

/// Per-channel fade and delay times in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
pub struct ChannelTime {
    pub delay_in: f32,
    pub time_in: f32,
    pub delay_out: f32,
    pub time_out: f32,
}

/// Multi-part cue timing override (supports separate Position/Color/Beam times).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct CuePart {
    pub part_number: u16,
    pub label: String,
    pub time_in: f32,
    pub time_out: f32,
    pub delay_in: f32,
    pub delay_out: f32,
    pub time_position: Option<f32>,
    pub delay_position: Option<f32>,
    pub time_color: Option<f32>,
    pub delay_color: Option<f32>,
    pub time_beam: Option<f32>,
    pub delay_beam: Option<f32>,
}

/// Recorded lighting cue inside a [`Sequence`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Cue {
    pub sequence: u32,
    pub number: f64,
    pub text: String,
    pub channels: BTreeMap<u32, f32>,
    pub device_values: BTreeMap<u32, BTreeMap<String, f32>>,
    pub palette_refs: BTreeMap<u32, Vec<(PaletteCategory, f64)>>,
    pub effect_refs: Vec<u32>,
    pub parts: Vec<CuePart>,
    pub is_block: bool,
    pub is_assert: bool,
    pub is_int_block: bool,
    pub notes: String,
    pub execute_preset: Option<u32>,
    #[serde(default)]
    pub channel_times: BTreeMap<u32, ChannelTime>,
    #[serde(default)]
    pub curve_id: Option<u32>,
    #[serde(default)]
    pub effect_channels: BTreeMap<u32, Vec<u32>>,
    #[serde(default)]
    pub effect_scales: BTreeMap<u32, (f32, f32)>,
    #[serde(default)]
    pub stopped_effects: Vec<u32>,
    #[serde(default)]
    pub effect_stop_masks: BTreeMap<u32, u32>,
}

impl Cue {
    /// Construct a new cue with empty channel/attribute maps.
    pub fn new(sequence: u32, number: f64, text: impl Into<String>) -> Self {
        Self {
            sequence,
            number,
            text: text.into(),
            channels: BTreeMap::new(),
            device_values: BTreeMap::new(),
            palette_refs: BTreeMap::new(),
            effect_refs: Vec::new(),
            parts: Vec::new(),
            is_block: false,
            is_assert: false,
            is_int_block: false,
            notes: String::new(),
            execute_preset: None,
            channel_times: BTreeMap::new(),
            curve_id: None,
            effect_channels: BTreeMap::new(),
            effect_scales: BTreeMap::new(),
            stopped_effects: Vec::new(),
            effect_stop_masks: BTreeMap::new(),
        }
    }
}

/// Playback step wrapping a [`Cue`] with step-level fade, delay, wait, follow, and link.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Step {
    pub cue: Cue,
    pub time_in: f32,
    pub time_out: f32,
    pub delay_in: f32,
    pub delay_out: f32,
    pub wait: Option<f32>,
    pub follow: Option<f32>,
    pub link: Option<f64>,
    #[serde(default)]
    pub loop_count: u32,
}

impl Step {
    /// Construct a step with uniform fade times and no follow/wait/link.
    pub fn new(cue: Cue, time_in: f32, time_out: f32) -> Self {
        Self {
            cue,
            time_in,
            time_out,
            delay_in: 0.0,
            delay_out: 0.0,
            wait: None,
            follow: None,
            link: None,
            loop_count: 0,
        }
    }
}

fn default_sequence_priority() -> u8 {
    20
}

fn default_tracking_mode() -> bool {
    true
}

/// Ordered cuelist (`Sequence`) sorted by decimal cue number.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Sequence {
    pub index: u32,
    pub text: String,
    pub steps: Vec<Step>,
    #[serde(default)]
    pub mib_enabled: bool,
    #[serde(default)]
    pub wrap_around: bool,
    #[serde(default)]
    pub release_on_end: bool,
    #[serde(default)]
    pub htp_intensity: bool,
    #[serde(default = "default_sequence_priority")]
    pub priority: u8,
    #[serde(default)]
    pub exclude_record: bool,
    #[serde(default = "default_tracking_mode")]
    pub tracking_mode: bool,
}

impl Sequence {
    /// Create an empty sequence with `index` and `text`.
    pub fn new(index: u32, text: impl Into<String>) -> Self {
        Self {
            index,
            text: text.into(),
            steps: Vec::new(),
            mib_enabled: false,
            wrap_around: false,
            release_on_end: false,
            htp_intensity: false,
            priority: default_sequence_priority(),
            exclude_record: false,
            tracking_mode: default_tracking_mode(),
        }
    }

    /// Insert or replace a step, keeping `steps` sorted by `cue.number`.
    pub fn insert_step(&mut self, step: Step) {
        if let Some(pos) = self
            .steps
            .iter()
            .position(|s| (s.cue.number - step.cue.number).abs() < 1e-6)
        {
            self.steps[pos] = step;
        } else {
            self.steps.push(step);
            self.steps
                .sort_by(|a, b| a.cue.number.total_cmp(&b.cue.number));
        }
    }

    /// Find a cue by decimal cue number.
    pub fn find_cue(&self, number: f64) -> Option<&Step> {
        self.steps
            .iter()
            .find(|s| (s.cue.number - number).abs() < 1e-6)
    }

    /// Remove a cue by decimal cue number, returning `true` if found.
    pub fn remove_cue(&mut self, number: f64) -> bool {
        let before = self.steps.len();
        self.steps.retain(|s| (s.cue.number - number).abs() >= 1e-6);
        self.steps.len() != before
    }

    /// Set or clear the `is_block` flag on a cue.
    pub fn set_block(&mut self, number: f64, blocked: bool) -> bool {
        if let Some(step) = self
            .steps
            .iter_mut()
            .find(|s| (s.cue.number - number).abs() < 1e-6)
        {
            step.cue.is_block = blocked;
            true
        } else {
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sequence_inserts_sorts_decimal_cues_and_blocks() {
        let mut seq = Sequence::new(1, "Main");
        seq.insert_step(Step::new(Cue::new(1, 2.0, "Scene 2"), 3.0, 3.0));
        seq.insert_step(Step::new(Cue::new(1, 1.0, "Preset"), 2.0, 2.0));
        seq.insert_step(Step::new(Cue::new(1, 1.5, "Point Cue"), 1.0, 1.0));

        let nums: Vec<f64> = seq.steps.iter().map(|s| s.cue.number).collect();
        assert_eq!(nums, vec![1.0, 1.5, 2.0]);
        assert!(seq.set_block(1.5, true));
        assert!(seq.find_cue(1.5).is_some_and(|s| s.cue.is_block));
        assert!(seq.remove_cue(1.5));
        assert_eq!(seq.steps.len(), 2);
    }
}
