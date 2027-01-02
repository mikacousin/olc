//! Cue tracking resolution (`TrackingEngine`, `TrackingDisplayState`).

use std::collections::{BTreeMap, BTreeSet};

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
    Mib,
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
    #[serde(default)]
    pub mib_parameters: BTreeMap<u32, BTreeSet<String>>,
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

        if !sequence.tracking_mode {
            let prev_cue = steps.len().checked_sub(2).map(|i| &steps[i].cue);
            let cue = &last_step.cue;
            let is_blocked_cue = cue.is_block || cue.is_int_block;

            for (&ch, &raw_level) in &cue.channels {
                let level = raw_level.clamp(0.0, 1.0);
                let prev = prev_cue
                    .and_then(|c| c.channels.get(&ch).copied())
                    .unwrap_or(0.0)
                    .clamp(0.0, 1.0);
                let state = classify_explicit_level(prev, level, is_blocked_cue, cue.is_assert);
                resolved.channels.insert(
                    ch,
                    ChannelTrackInfo {
                        level,
                        state,
                        source_cue: Some(cue.number),
                    },
                );
            }

            if let Some(prev_c) = prev_cue {
                for (&ch, &prev_raw) in &prev_c.channels {
                    if prev_raw > EPS && !cue.channels.contains_key(&ch) {
                        resolved.channels.insert(
                            ch,
                            ChannelTrackInfo {
                                level: 0.0,
                                state: TrackingDisplayState::MovedDown,
                                source_cue: Some(cue.number),
                            },
                        );
                    }
                }
            }

            for step in &steps {
                for (&ch, cue_attrs) in &step.cue.device_values {
                    let entry = resolved.attributes.entry(ch).or_default();
                    for (name, &val) in cue_attrs {
                        entry.insert(name.clone(), val.clamp(0.0, 1.0));
                    }
                }
            }
            return resolved;
        }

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

    /// Resolve tracked state with Move In Black (MIB) look-ahead when `sequence.mib_enabled` is true.
    pub fn resolve_with_mib(sequence: &Sequence, target_cue: f64) -> ResolvedCueState {
        let mut resolved = Self::resolve(sequence, target_cue);
        if !sequence.mib_enabled {
            return resolved;
        }
        let target_idx = sequence
            .steps
            .iter()
            .position(|s| (s.cue.number - target_cue).abs() < CUE_EPS);
        let Some(start_idx) = target_idx else {
            return resolved;
        };

        // For every dark channel (intensity <= EPS) in target_cue — including fixtures not yet
        // present in `resolved` — look ahead for the next cue where that channel turns on and
        // pre-position its non-intensity attributes.
        let mut candidate_channels: BTreeSet<u32> = resolved
            .channels
            .keys()
            .chain(resolved.attributes.keys())
            .copied()
            .collect();
        for future_step in sequence.steps.iter().skip(start_idx + 1) {
            candidate_channels.extend(future_step.cue.channels.keys().copied());
            candidate_channels.extend(future_step.cue.device_values.keys().copied());
        }

        let dark_channels: Vec<u32> = candidate_channels
            .into_iter()
            .filter(|ch| {
                resolved
                    .channels
                    .get(ch)
                    .is_none_or(|info| info.level <= EPS)
                    && resolved
                        .attributes
                        .get(ch)
                        .and_then(|m| m.get("intensity"))
                        .is_none_or(|&v| v <= EPS)
            })
            .collect();

        for ch in dark_channels {
            let mut pending_attrs: BTreeMap<String, f32> = BTreeMap::new();
            for future_step in sequence.steps.iter().skip(start_idx + 1) {
                if let Some(future_attrs) = future_step.cue.device_values.get(&ch) {
                    for (attr, &val) in future_attrs {
                        if !attr.eq_ignore_ascii_case("intensity") {
                            pending_attrs.insert(attr.clone(), val.clamp(0.0, 1.0));
                        }
                    }
                }
                let future_ch_lvl = future_step.cue.channels.get(&ch).copied().unwrap_or(0.0);
                let future_attr_lvl = future_step
                    .cue
                    .device_values
                    .get(&ch)
                    .and_then(|m| m.get("intensity").copied())
                    .unwrap_or(0.0);
                if future_ch_lvl > EPS || future_attr_lvl > EPS {
                    if !pending_attrs.is_empty() {
                        let entry = resolved.attributes.entry(ch).or_default();
                        let mib_set = resolved.mib_parameters.entry(ch).or_default();
                        for (attr, val) in pending_attrs {
                            entry.insert(attr.clone(), val);
                            mib_set.insert(attr);
                        }
                    }
                    break;
                }
            }
        }

        resolved
    }

    /// Counter-record `previous_resolved` into the step immediately following `edited_cue`
    /// so edits made in `Cue-Only` mode do not propagate into subsequent cues.
    pub fn apply_cue_only(
        sequence: &mut Sequence,
        edited_cue: f64,
        previous_resolved: &ResolvedCueState,
    ) {
        let Some(idx) = sequence
            .steps
            .iter()
            .position(|s| (s.cue.number - edited_cue).abs() < CUE_EPS)
        else {
            return;
        };
        if idx + 1 >= sequence.steps.len() {
            return;
        }
        let edited_channels: Vec<u32> = sequence.steps[idx].cue.channels.keys().copied().collect();
        let edited_attr_chs: Vec<u32> = sequence.steps[idx]
            .cue
            .device_values
            .keys()
            .copied()
            .collect();

        let next_cue = &mut sequence.steps[idx + 1].cue;
        for ch in edited_channels {
            next_cue
                .channels
                .entry(ch)
                .or_insert_with(|| previous_resolved.channels.get(&ch).map_or(0.0, |i| i.level));
        }
        for ch in edited_attr_chs {
            if let Some(prev_attrs) = previous_resolved.attributes.get(&ch) {
                let entry = next_cue.device_values.entry(ch).or_default();
                for (attr, &val) in prev_attrs {
                    entry.entry(attr.clone()).or_insert(val);
                }
            }
        }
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

    #[test]
    fn mib_prepositions_dark_fixture_and_cue_only_blocks_leakage() {
        let mut seq = Sequence::new(1, "MIB");
        seq.mib_enabled = true;
        let c1 = make_cue(1.0, &[(10, 0.0)]);
        let mut c2 = make_cue(2.0, &[(10, 1.0)]);
        c2.device_values
            .entry(10)
            .or_default()
            .insert("pan".into(), 0.9);
        seq.insert_step(Step::new(c1, 1.0, 1.0));
        seq.insert_step(Step::new(c2, 1.0, 1.0));

        let mib = TrackingEngine::resolve_with_mib(&seq, 1.0);
        assert!((mib.attributes[&10]["pan"] - 0.9).abs() < 1e-5);

        // Cue-Only preserves previous cue 2 state when cue 1 is edited
        let prev2 = TrackingEngine::resolve(&seq, 2.0);
        seq.steps[0].cue.channels.insert(5, 0.75);
        TrackingEngine::apply_cue_only(&mut seq, 1.0, &prev2);
        assert_eq!(seq.steps[1].cue.channels.get(&5), Some(&0.0));
    }

    #[test]
    fn cue_only_sequence_turns_off_omitted_channels() {
        let mut seq = Sequence::new(1, "DLight");
        seq.tracking_mode = false;
        seq.insert_step(Step::new(make_cue(1.0, &[(1, 1.0), (110, 1.0)]), 2.0, 2.0));
        seq.insert_step(Step::new(make_cue(2.0, &[(1, 1.0)]), 2.0, 2.0));

        let r2 = TrackingEngine::resolve(&seq, 2.0);
        assert_eq!(r2.channels[&1].level, 1.0);
        assert_eq!(r2.channels[&110].level, 0.0);
        assert_eq!(r2.channels[&110].state, TrackingDisplayState::MovedDown);
    }

    #[test]
    fn cue_only_preserves_ltp_attribute_tracking() {
        let mut seq = Sequence::new(1, "CueOnlyLTP");
        seq.tracking_mode = false;
        let mut c1 = make_cue(1.0, &[(10, 1.0)]);
        c1.device_values
            .entry(10)
            .or_default()
            .insert("pan".into(), 0.35);
        let mut c2 = make_cue(2.0, &[(10, 1.0)]);
        c2.device_values
            .entry(10)
            .or_default()
            .insert("tilt".into(), 0.65);
        seq.insert_step(Step::new(c1, 1.0, 1.0));
        seq.insert_step(Step::new(c2, 1.0, 1.0));

        let r2 = TrackingEngine::resolve(&seq, 2.0);
        assert_eq!(r2.attributes[&10]["pan"], 0.35);
        assert_eq!(r2.attributes[&10]["tilt"], 0.65);
    }

    #[test]
    fn mib_prepositions_unseen_fixture_before_first_appearance() {
        let mut seq = Sequence::new(1, "MIBFirstAppearance");
        seq.mib_enabled = true;
        let c1 = make_cue(1.0, &[(1, 1.0)]);
        let mut c2 = make_cue(2.0, &[(20, 1.0)]);
        c2.device_values
            .entry(20)
            .or_default()
            .insert("pan".into(), 0.8);
        seq.insert_step(Step::new(c1, 1.0, 1.0));
        seq.insert_step(Step::new(c2, 1.0, 1.0));

        let mib = TrackingEngine::resolve_with_mib(&seq, 1.0);
        assert!((mib.attributes[&20]["pan"] - 0.8).abs() < 1e-5);
        assert!(
            mib.mib_parameters
                .get(&20)
                .is_some_and(|s| s.contains("pan"))
        );
    }
}
