//! Cue tracking resolution (`TrackingEngine`, `TrackingDisplayState`).

use std::collections::BTreeMap;

use olc_show::Sequence;
use serde::{Deserialize, Serialize};

const EPS: f32 = 1e-6;
const CUE_EPS: f64 = 1e-6;

/// Visual tracking classification for a channel value in a resolved cue.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrackingDisplayState {
    Tracked,
    MovedUp,
    MovedDown,
    Blocked,
    Manual,
    Zero,
}

/// Resolved channel intensity together with its tracking classification and origin cue.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct ChannelTrackInfo {
    pub level: f32,
    pub state: TrackingDisplayState,
    pub source_cue: Option<f64>,
}

/// Full tracked output state of a [`Sequence`] at a given target cue number.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ResolvedCueState {
    pub cue_number: Option<f64>,
    pub channels: BTreeMap<u32, ChannelTrackInfo>,
    pub attributes: BTreeMap<u32, BTreeMap<String, f32>>,
}

impl ResolvedCueState {
    /// Extract plain `channel -> level` intensity map from tracked channel info.
    pub fn channel_levels(&self) -> BTreeMap<u32, f32> {
        self.channels
            .iter()
            .map(|(&ch, info)| (ch, info.level))
            .collect()
    }
}

/// Resolves cue tracking across a [`Sequence`] up to a target cue number.
#[derive(Debug, Default, Clone, Copy)]
pub struct TrackingEngine;

impl TrackingEngine {
    /// Resolve tracked intensities and attributes for `sequence` up to `target_cue`.
    pub fn resolve(sequence: &Sequence, target_cue: f64) -> ResolvedCueState {
        let mut resolved = ResolvedCueState::default();
        let mut prev_levels: BTreeMap<u32, f32> = BTreeMap::new();
        let mut sources: BTreeMap<u32, Option<f64>> = BTreeMap::new();
        let mut attrs: BTreeMap<u32, BTreeMap<String, f32>> = BTreeMap::new();

        let steps: Vec<_> = sequence
            .steps
            .iter()
            .filter(|s| s.cue.number <= target_cue + CUE_EPS)
            .collect();

        let Some(last_step) = steps.last() else {
            return resolved;
        };
        resolved.cue_number = Some(last_step.cue.number);

        for (idx, step) in steps.iter().enumerate() {
            let is_target = idx + 1 == steps.len();
            let cue = &step.cue;
            let is_blocked_cue = cue.is_block || cue.is_int_block;

            if is_target {
                for (&ch, &prev) in &prev_levels {
                    if !cue.channels.contains_key(&ch) {
                        let state = if is_blocked_cue {
                            TrackingDisplayState::Blocked
                        } else if prev <= EPS {
                            TrackingDisplayState::Zero
                        } else {
                            TrackingDisplayState::Tracked
                        };
                        let source_cue = if is_blocked_cue {
                            Some(cue.number)
                        } else {
                            sources.get(&ch).copied().flatten()
                        };
                        resolved.channels.insert(
                            ch,
                            ChannelTrackInfo {
                                level: prev,
                                state,
                                source_cue,
                            },
                        );
                    }
                }
            }

            for (&ch, &raw_level) in &cue.channels {
                let level = raw_level.clamp(0.0, 1.0);
                let prev = prev_levels.get(&ch).copied().unwrap_or(0.0);
                let state = classify_explicit_level(prev, level, is_blocked_cue, cue.is_assert);
                prev_levels.insert(ch, level);
                sources.insert(ch, Some(cue.number));

                if is_target {
                    resolved.channels.insert(
                        ch,
                        ChannelTrackInfo {
                            level,
                            state,
                            source_cue: Some(cue.number),
                        },
                    );
                }
            }

            for (&ch, cue_attrs) in &cue.device_values {
                let entry = attrs.entry(ch).or_default();
                for (name, &val) in cue_attrs {
                    entry.insert(name.clone(), val.clamp(0.0, 1.0));
                }
            }
        }

        resolved.attributes = attrs;
        resolved
    }
}

fn classify_explicit_level(
    prev: f32,
    level: f32,
    is_blocked_cue: bool,
    is_assert: bool,
) -> TrackingDisplayState {
    if is_blocked_cue && (level - prev).abs() < EPS {
        TrackingDisplayState::Blocked
    } else if level > prev + EPS {
        TrackingDisplayState::MovedUp
    } else if level < prev - EPS {
        TrackingDisplayState::MovedDown
    } else if is_assert {
        TrackingDisplayState::Blocked
    } else if level <= EPS {
        TrackingDisplayState::Zero
    } else {
        TrackingDisplayState::Blocked
    }
}

#[cfg(test)]
mod tests {
    use olc_show::{Cue, Step};

    use super::*;

    fn make_cue(number: f64, channels: &[(u32, f32)]) -> Cue {
        let mut cue = Cue::new(1, number, format!("Cue {number}"));
        for &(ch, lvl) in channels {
            cue.channels.insert(ch, lvl);
        }
        cue
    }

    #[test]
    fn resolves_move_up_track_move_down_and_zero() {
        let mut seq = Sequence::new(1, "Main");
        seq.insert_step(Step::new(make_cue(1.0, &[(1, 0.5), (2, 1.0)]), 2.0, 2.0));
        seq.insert_step(Step::new(make_cue(2.0, &[(1, 0.8), (3, 0.4)]), 2.0, 2.0));
        seq.insert_step(Step::new(make_cue(3.0, &[(2, 0.0)]), 2.0, 2.0));

        let c1 = TrackingEngine::resolve(&seq, 1.0);
        assert_eq!(c1.channels[&1].state, TrackingDisplayState::MovedUp);
        assert_eq!(c1.channels[&2].level, 1.0);

        let c2 = TrackingEngine::resolve(&seq, 2.0);
        assert_eq!(c2.channels[&1].state, TrackingDisplayState::MovedUp);
        assert_eq!(c2.channels[&2].state, TrackingDisplayState::Tracked);
        assert_eq!(c2.channels[&2].source_cue, Some(1.0));
        assert_eq!(c2.channels[&3].state, TrackingDisplayState::MovedUp);

        let c3 = TrackingEngine::resolve(&seq, 3.0);
        assert_eq!(c3.channels[&1].state, TrackingDisplayState::Tracked);
        assert_eq!(c3.channels[&2].state, TrackingDisplayState::MovedDown);
        assert_eq!(c3.channels[&2].level, 0.0);
    }

    #[test]
    fn block_and_assert_flags_classify_blocked_channels() {
        let mut seq = Sequence::new(1, "Main");
        seq.insert_step(Step::new(make_cue(1.0, &[(1, 0.6)]), 1.0, 1.0));

        let mut cue2 = make_cue(1.5, &[(1, 0.6)]);
        cue2.is_int_block = true;
        seq.insert_step(Step::new(cue2, 1.0, 1.0));

        let mut cue3 = make_cue(2.0, &[(1, 0.6)]);
        cue3.is_assert = true;
        seq.insert_step(Step::new(cue3, 1.0, 1.0));

        let r2 = TrackingEngine::resolve(&seq, 1.5);
        assert_eq!(r2.channels[&1].state, TrackingDisplayState::Blocked);

        let r3 = TrackingEngine::resolve(&seq, 2.0);
        assert_eq!(r3.channels[&1].state, TrackingDisplayState::Blocked);
    }

    #[test]
    fn tracks_device_attributes_forward() {
        let mut seq = Sequence::new(1, "Main");
        let mut c1 = make_cue(1.0, &[(10, 1.0)]);
        c1.device_values
            .entry(10)
            .or_default()
            .insert("pan".into(), 0.25);
        let mut c2 = make_cue(2.0, &[]);
        c2.device_values
            .entry(10)
            .or_default()
            .insert("tilt".into(), 0.75);
        seq.insert_step(Step::new(c1, 1.0, 1.0));
        seq.insert_step(Step::new(c2, 1.0, 1.0));

        let r2 = TrackingEngine::resolve(&seq, 2.0);
        assert_eq!(r2.attributes[&10]["pan"], 0.25);
        assert_eq!(r2.attributes[&10]["tilt"], 0.75);
    }
}
