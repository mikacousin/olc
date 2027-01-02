//! Chaser sequence detection and conversion to Step-Based [`EffectDefinition`]s.

use std::collections::BTreeSet;

use olc_show::{
    DistributeDirection, EffectDefinition, EffectEnvelopeMode, EffectStep, Lightshow, Sequence,
};

const MAX_HEURISTIC_STEPS: usize = 32;
const MAX_HEURISTIC_STEP_SEC: f32 = 10.0;

/// Summary of a looping chaser sequence detected in a parsed ASCII [`Lightshow`].
#[derive(Debug, Clone, PartialEq)]
pub struct DetectedChaser {
    pub seq_id: u32,
    pub label: String,
    pub is_explicit: bool,
    pub step_count: usize,
    pub bpm: Option<f32>,
    pub direction: DistributeDirection,
    pub single_shot: bool,
    pub channels: Vec<u32>,
}

fn is_heuristic_chaser(seq: &Sequence) -> bool {
    let steps = &seq.steps;
    if steps.len() < 2 || steps.len() > MAX_HEURISTIC_STEPS {
        return false;
    }

    let Some(first_cue) = steps.first().map(|s| s.cue.number) else {
        return false;
    };
    let last_links_to_first = steps
        .last()
        .and_then(|s| s.link)
        .is_some_and(|l| (l - first_cue).abs() < 1e-4);

    let all_short_auto = steps.iter().all(|s| {
        let timing = s.follow.or(s.wait);
        timing.is_some_and(|t| t > 0.0 && t <= MAX_HEURISTIC_STEP_SEC)
    });

    let label_lower = seq.text.to_ascii_lowercase();
    let named_chaser = label_lower.contains("chase");

    (last_links_to_first && all_short_auto)
        || (named_chaser && steps.iter().all(|s| s.time_in <= MAX_HEURISTIC_STEP_SEC))
}

/// Scan `show.sequences` and return all detected chasers (explicit Congo mode or loop heuristic).
pub fn detect_ascii_chasers(
    show: &Lightshow,
    explicit_chaser_seqs: &BTreeSet<u32>,
) -> Vec<DetectedChaser> {
    let mut out = Vec::new();
    for (&seq_id, seq) in &show.sequences {
        if seq.steps.is_empty() {
            continue;
        }
        let is_explicit = explicit_chaser_seqs.contains(&seq_id);
        if !is_explicit && !is_heuristic_chaser(seq) {
            continue;
        }
        let mut ch_set = BTreeSet::new();
        let mut total_step_sec = 0.0_f32;
        for st in &seq.steps {
            for (&ch, &lvl) in &st.cue.channels {
                if lvl > 0.0 {
                    ch_set.insert(ch);
                }
            }
            let dwell = st.follow.or(st.wait).unwrap_or(0.5).max(0.05);
            total_step_sec += st.time_in.max(0.0) + dwell;
        }
        let avg_step_sec = (total_step_sec / seq.steps.len() as f32).max(0.05);
        let bpm = Some((60.0 / avg_step_sec).clamp(1.0, 600.0));
        let single_shot = seq.steps.last().and_then(|s| s.link).is_none() && !is_explicit;

        out.push(DetectedChaser {
            seq_id,
            label: if seq.text.is_empty() {
                format!("Chase {seq_id}")
            } else {
                seq.text.clone()
            },
            is_explicit,
            step_count: seq.steps.len(),
            bpm,
            direction: DistributeDirection::Forward,
            single_shot,
            channels: ch_set.into_iter().collect(),
        });
    }
    out
}

/// Convert all detected chaser sequences in `show` into Step-Based [`EffectDefinition`]s.
pub fn convert_chasers_to_effects(
    show: &mut Lightshow,
    explicit_chaser_seqs: &BTreeSet<u32>,
) -> Vec<DetectedChaser> {
    let detected = detect_ascii_chasers(show, explicit_chaser_seqs);
    if detected.is_empty() {
        return detected;
    }

    let mut next_eff_id = show.effects.iter().map(|(&id, _)| id).max().unwrap_or(0) + 1;

    for chaser in &detected {
        let Some(seq) = show.sequences.get(&chaser.seq_id) else {
            continue;
        };
        let steps: Vec<EffectStep> = seq
            .steps
            .iter()
            .map(|st| EffectStep {
                channels: st
                    .cue
                    .channels
                    .iter()
                    .filter(|&(_, &lvl)| lvl > 0.0)
                    .map(|(&ch, &lvl)| (ch, lvl))
                    .collect(),
                device_values: std::collections::BTreeMap::new(),
                palette_refs: std::collections::BTreeMap::new(),
                in_time: st.time_in,
                dwell_time: st.follow.or(st.wait).unwrap_or(0.5),
                out_time: st.time_out,
                label: st.cue.text.clone(),
            })
            .collect();

        let cycle_time: f32 = steps
            .iter()
            .map(|s| s.in_time + s.dwell_time + s.out_time)
            .sum::<f32>()
            .max(0.2);

        show.effects.insert(EffectDefinition {
            number: next_eff_id,
            label: chaser.label.clone(),
            layers: Vec::new(),
            steps,
            single_shot: chaser.single_shot,
            background_level: None,
            cycle_time,
            bpm: chaser.bpm,
            direction: chaser.direction,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: EffectEnvelopeMode::Immediate,
        });
        next_eff_id += 1;
    }

    detected
}
