//! Cue playback runner (`SequenceRunner`) and HTP/LTP output arbitrator (`PlaybackArbitrator`).

use std::collections::{BTreeMap, BTreeSet};
use std::sync::atomic::{AtomicU64, Ordering};

use olc_show::{
    ChannelTime, CurveManager, Fader, FaderBank, FaderType, Lightshow, PaletteCategory,
    ParkManager, Sequence,
};
use serde::{Deserialize, Serialize};

use crate::live_state::LiveParameterState;
use crate::tracking::TrackingEngine;

static NEXT_ATTR_CHANGE_SEQ: AtomicU64 = AtomicU64::new(1);

/// Execution status of a [`SequenceRunner`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RunnerStatus {
    #[default]
    Idle,
    Running,
    Paused,
    Complete,
}

/// Active crossfade transition between two cue states.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FadeTransition {
    pub from_channels: BTreeMap<u32, f32>,
    pub to_channels: BTreeMap<u32, f32>,
    pub from_attrs: BTreeMap<u32, BTreeMap<String, f32>>,
    pub to_attrs: BTreeMap<u32, BTreeMap<String, f32>>,
    pub time_in: f32,
    pub time_out: f32,
    pub delay_in: f32,
    pub delay_out: f32,
    pub elapsed: f32,
    #[serde(default)]
    pub channel_times: BTreeMap<u32, ChannelTime>,
    #[serde(default)]
    pub time_position: Option<f32>,
    #[serde(default)]
    pub delay_position: Option<f32>,
    #[serde(default)]
    pub time_color: Option<f32>,
    #[serde(default)]
    pub delay_color: Option<f32>,
    #[serde(default)]
    pub time_beam: Option<f32>,
    #[serde(default)]
    pub delay_beam: Option<f32>,
    #[serde(default)]
    pub curve_id: Option<u32>,
}

impl FadeTransition {
    /// Return `true` when global, IFCB, and per-channel fade timelines have finished.
    pub fn is_complete(&self) -> bool {
        let mut max_total = (self.delay_in.max(0.0) + self.time_in.max(0.0))
            .max(self.delay_out.max(0.0) + self.time_out.max(0.0));
        for (t, d) in [
            (self.time_position, self.delay_position),
            (self.time_color, self.delay_color),
            (self.time_beam, self.delay_beam),
        ] {
            if let Some(dur) = t {
                max_total = max_total.max(d.unwrap_or(0.0).max(0.0) + dur.max(0.0));
            }
        }
        for ct in self.channel_times.values() {
            max_total = max_total
                .max(ct.delay_in.max(0.0) + ct.time_in.max(0.0))
                .max(ct.delay_out.max(0.0) + ct.time_out.max(0.0));
        }
        self.elapsed >= max_total
    }

    /// Sample interpolated channel intensities at `self.elapsed`.
    pub fn sample_channels(&self) -> BTreeMap<u32, f32> {
        self.sample_channels_inner(None)
    }

    /// Sample interpolated channel intensities at `self.elapsed` using `curves` when `curve_id` is set.
    pub fn sample_channels_with_curves(&self, curves: &CurveManager) -> BTreeMap<u32, f32> {
        self.sample_channels_inner(Some(curves))
    }

    fn sample_channels_inner(&self, curves: Option<&CurveManager>) -> BTreeMap<u32, f32> {
        let keys: BTreeSet<u32> = self
            .from_channels
            .keys()
            .chain(self.to_channels.keys())
            .copied()
            .collect();
        let mut out = BTreeMap::new();
        for ch in keys {
            let from = self.from_channels.get(&ch).copied().unwrap_or(0.0);
            let to = self.to_channels.get(&ch).copied().unwrap_or(0.0);
            let (delay, duration) = if let Some(ct) = self.channel_times.get(&ch) {
                if to >= from {
                    (ct.delay_in.max(0.0), ct.time_in.max(0.0))
                } else {
                    (ct.delay_out.max(0.0), ct.time_out.max(0.0))
                }
            } else if to >= from {
                (self.delay_in.max(0.0), self.time_in.max(0.0))
            } else {
                (self.delay_out.max(0.0), self.time_out.max(0.0))
            };
            let val = interpolate_value_with_curve(
                from,
                to,
                self.elapsed,
                delay,
                duration,
                self.curve_id,
                curves,
            );
            if val > 0.0 || to > 0.0 {
                out.insert(ch, val);
            }
        }
        out
    }

    /// Sample interpolated attribute values at `self.elapsed` using IFCB part timings when set.
    pub fn sample_attributes(&self) -> BTreeMap<u32, BTreeMap<String, f32>> {
        let default_delay = self.delay_in.max(0.0);
        let default_duration = self.time_in.max(0.0);
        let ch_keys: BTreeSet<u32> = self
            .from_attrs
            .keys()
            .chain(self.to_attrs.keys())
            .copied()
            .collect();

        let mut out = BTreeMap::new();
        for ch in ch_keys {
            let from_map = self.from_attrs.get(&ch);
            let to_map = self.to_attrs.get(&ch);
            let mut attr_keys = BTreeSet::new();
            if let Some(m) = from_map {
                attr_keys.extend(m.keys().cloned());
            }
            if let Some(m) = to_map {
                attr_keys.extend(m.keys().cloned());
            }
            let mut ch_out = BTreeMap::new();
            for attr in attr_keys {
                let (delay, duration) =
                    self.ifcb_timing_for_attr(&attr, default_delay, default_duration);
                let from = from_map.and_then(|m| m.get(&attr).copied()).unwrap_or(0.0);
                let to = to_map.and_then(|m| m.get(&attr).copied()).unwrap_or(from);
                ch_out.insert(
                    attr,
                    interpolate_value(from, to, self.elapsed, delay, duration),
                );
            }
            if !ch_out.is_empty() {
                out.insert(ch, ch_out);
            }
        }
        out
    }

    fn ifcb_timing_for_attr(&self, attr: &str, def_delay: f32, def_dur: f32) -> (f32, f32) {
        let lower = attr.to_ascii_lowercase();
        if matches!(lower.as_str(), "pan" | "tilt") {
            if let Some(t) = self.time_position {
                return (
                    self.delay_position.unwrap_or(def_delay).max(0.0),
                    t.max(0.0),
                );
            }
        } else if matches!(
            lower.as_str(),
            "red"
                | "green"
                | "blue"
                | "white"
                | "amber"
                | "lime"
                | "cyan"
                | "indigo"
                | "magenta"
                | "yellow"
                | "hue"
                | "saturation"
                | "color_wheel"
                | "color_temp"
        ) {
            if let Some(t) = self.time_color {
                return (self.delay_color.unwrap_or(def_delay).max(0.0), t.max(0.0));
            }
        } else if let Some(t) = self.time_beam {
            return (self.delay_beam.unwrap_or(def_delay).max(0.0), t.max(0.0));
        }
        (def_delay, def_dur)
    }
}

fn interpolate_value(from: f32, to: f32, elapsed: f32, delay: f32, duration: f32) -> f32 {
    if elapsed < delay {
        return from;
    }
    if duration <= 0.0 {
        return to;
    }
    let t = ((elapsed - delay) / duration).clamp(0.0, 1.0);
    (from + (to - from) * t).clamp(0.0, 1.0)
}

/// Stateful cue runner for a single [`Sequence`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SequenceRunner {
    sequence_id: u32,
    current_step_index: Option<usize>,
    status: RunnerStatus,
    master_level: f32,
    current_channels: BTreeMap<u32, f32>,
    current_attrs: BTreeMap<u32, BTreeMap<String, f32>>,
    active_transition: Option<FadeTransition>,
    last_attr_change_seq: u64,
    #[serde(default)]
    pending_auto_trigger: Option<(f32, Option<f64>)>,
}

impl SequenceRunner {
    /// Create an idle runner bound to `sequence_id` with master at `1.0`.
    pub fn new(sequence_id: u32) -> Self {
        Self {
            sequence_id,
            current_step_index: None,
            status: RunnerStatus::Idle,
            master_level: 1.0,
            current_channels: BTreeMap::new(),
            current_attrs: BTreeMap::new(),
            active_transition: None,
            last_attr_change_seq: 0,
            pending_auto_trigger: None,
        }
    }

    /// Return the current 0-based step index, if any.
    pub fn current_step_index(&self) -> Option<usize> {
        self.current_step_index
    }

    /// Advance to the next step in `sequence` (wrapping when `sequence.wrap_around` is set).
    pub fn go(&mut self, sequence: &Sequence) -> Option<f64> {
        if sequence.steps.is_empty() {
            return None;
        }
        let next_idx = match self.current_step_index {
            None => 0,
            Some(idx) if idx + 1 < sequence.steps.len() => idx + 1,
            Some(_) if sequence.wrap_around => 0,
            Some(_) => return None,
        };
        Some(self.start_step(sequence, next_idx))
    }

    /// Step backward to the previous step in `sequence` and start its fade.
    pub fn back(&mut self, sequence: &Sequence) -> Option<f64> {
        if sequence.steps.is_empty() {
            return None;
        }
        let prev_idx = match self.current_step_index {
            Some(idx) if idx > 0 => idx - 1,
            _ => return None,
        };
        Some(self.start_step(sequence, prev_idx))
    }

    /// Jump directly to `cue_number` in `sequence` and start its fade.
    pub fn goto(&mut self, sequence: &Sequence, cue_number: f64) -> Option<f64> {
        let idx = sequence
            .steps
            .iter()
            .position(|s| (s.cue.number - cue_number).abs() < 1e-6)?;
        Some(self.start_step(sequence, idx))
    }

    /// Pause the active fade transition if currently running.
    pub fn pause(&mut self) {
        if self.status == RunnerStatus::Running {
            self.status = RunnerStatus::Paused;
        }
    }

    /// Resume a paused fade transition.
    pub fn resume(&mut self) {
        if self.status == RunnerStatus::Paused {
            self.status = RunnerStatus::Running;
        }
    }

    /// Set the runner's intensity master level (`0.0..=1.0`).
    pub fn set_master(&mut self, level: f32) {
        self.master_level = level.clamp(0.0, 1.0);
    }

    /// Advance the active fade transition by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        self.tick_inner(dt, None);
    }

    /// Advance the active fade transition by `dt` seconds using `curves`.
    pub fn tick_with_curves(&mut self, dt: f32, curves: &CurveManager) {
        self.tick_inner(dt, Some(curves));
    }

    fn tick_inner(&mut self, dt: f32, curves: Option<&CurveManager>) {
        if dt <= 0.0 || self.status != RunnerStatus::Running {
            return;
        }
        let Some(transition) = self.active_transition.as_mut() else {
            self.status = RunnerStatus::Complete;
            return;
        };
        transition.elapsed += dt;
        self.current_channels = transition.sample_channels_inner(curves);
        self.current_attrs = transition.sample_attributes();

        if transition.is_complete() {
            self.current_channels = transition
                .to_channels
                .iter()
                .filter(|(_, v)| **v > 0.0)
                .map(|(&ch, &v)| (ch, v))
                .collect();
            self.current_attrs = transition.to_attrs.clone();
            self.active_transition = None;
            self.status = RunnerStatus::Complete;
        }
    }

    /// Return the currently active cue number in `sequence`, if any.
    pub fn current_cue_number(&self, sequence: &Sequence) -> Option<f64> {
        self.current_step_index
            .and_then(|idx| sequence.steps.get(idx))
            .map(|s| s.cue.number)
    }

    /// Return the sequence ID this runner is bound to.
    pub fn sequence_id(&self) -> u32 {
        self.sequence_id
    }

    /// Return the current interpolated channel intensities before master scaling.
    pub fn output_channels(&self) -> &BTreeMap<u32, f32> {
        &self.current_channels
    }

    /// Return the current interpolated channel attributes.
    pub fn output_attributes(&self) -> &BTreeMap<u32, BTreeMap<String, f32>> {
        &self.current_attrs
    }

    /// Return the current [`RunnerStatus`].
    pub fn status(&self) -> RunnerStatus {
        self.status
    }

    /// Return normalized fade progress in `0.0..=1.0` when a transition is active.
    pub fn transition_progress(&self) -> f32 {
        let Some(tr) = &self.active_transition else {
            return 0.0;
        };
        let total = (tr.delay_in.max(0.0) + tr.time_in.max(0.0))
            .max(tr.delay_out.max(0.0) + tr.time_out.max(0.0))
            .max(tr.delay_position.unwrap_or(0.0) + tr.time_position.unwrap_or(0.0))
            .max(tr.delay_color.unwrap_or(0.0) + tr.time_color.unwrap_or(0.0))
            .max(tr.delay_beam.unwrap_or(0.0) + tr.time_beam.unwrap_or(0.0));
        if total <= 0.0 {
            1.0
        } else {
            (tr.elapsed / total).clamp(0.0, 1.0)
        }
    }

    /// Return the runner's intensity master level.
    pub fn master_level(&self) -> f32 {
        self.master_level
    }

    /// Return the monotonic sequence number of the last attribute update.
    pub fn last_attr_change_seq(&self) -> u64 {
        self.last_attr_change_seq
    }

    /// Advance fade transition and `Follow`/`Wait`/`Link` auto-triggers against `sequence`.
    pub fn tick_with_sequence(&mut self, dt: f32, sequence: &Sequence) -> Option<f64> {
        self.tick_with_sequence_and_curves_inner(dt, sequence, None)
    }

    /// Advance fade transition (with `curves`), `release_on_end`, and `Follow`/`Wait`/`Link` triggers.
    pub fn tick_with_sequence_and_curves(
        &mut self,
        dt: f32,
        sequence: &Sequence,
        curves: &CurveManager,
    ) -> Option<f64> {
        self.tick_with_sequence_and_curves_inner(dt, sequence, Some(curves))
    }

    fn tick_with_sequence_and_curves_inner(
        &mut self,
        dt: f32,
        sequence: &Sequence,
        curves: Option<&CurveManager>,
    ) -> Option<f64> {
        self.tick_inner(dt, curves);
        if dt <= 0.0 || self.status == RunnerStatus::Paused {
            return None;
        }
        if sequence.release_on_end
            && self.status == RunnerStatus::Complete
            && self.pending_auto_trigger.is_none()
            && self
                .current_step_index
                .is_some_and(|idx| idx + 1 >= sequence.steps.len())
        {
            self.current_channels.clear();
            self.current_attrs.clear();
            self.current_step_index = None;
            self.status = RunnerStatus::Idle;
            return None;
        }
        if let Some((remaining, link)) = self.pending_auto_trigger.as_mut() {
            *remaining -= dt;
            if *remaining <= 0.0 {
                let target_link = *link;
                self.pending_auto_trigger = None;
                return match target_link {
                    Some(cue_num) => self.goto(sequence, cue_num),
                    None => self.go(sequence),
                };
            }
        }
        None
    }

    fn start_step(&mut self, sequence: &Sequence, step_idx: usize) -> f64 {
        let step = &sequence.steps[step_idx];
        let cue_number = step.cue.number;
        let resolved = TrackingEngine::resolve_with_mib(sequence, cue_number);
        let to_channels = resolved.channel_levels();
        let to_attrs = resolved.attributes;

        if to_attrs != self.current_attrs {
            self.last_attr_change_seq = NEXT_ATTR_CHANGE_SEQ.fetch_add(1, Ordering::Relaxed);
        }

        let part1 = step.cue.parts.iter().find(|p| p.part_number == 1);
        let transition = FadeTransition {
            from_channels: self.current_channels.clone(),
            to_channels,
            from_attrs: self.current_attrs.clone(),
            to_attrs,
            time_in: step.time_in,
            time_out: step.time_out,
            delay_in: step.delay_in,
            delay_out: step.delay_out,
            elapsed: 0.0,
            channel_times: step.cue.channel_times.clone(),
            time_position: part1.and_then(|p| p.time_position),
            delay_position: part1.and_then(|p| p.delay_position),
            time_color: part1.and_then(|p| p.time_color),
            delay_color: part1.and_then(|p| p.delay_color),
            time_beam: part1.and_then(|p| p.time_beam),
            delay_beam: part1.and_then(|p| p.delay_beam),
            curve_id: step.cue.curve_id,
        };

        let fade_total = (step.delay_in.max(0.0) + step.time_in.max(0.0))
            .max(step.delay_out.max(0.0) + step.time_out.max(0.0));
        self.pending_auto_trigger = if let Some(follow) = step.follow {
            Some((follow.max(0.0), step.link))
        } else {
            step.wait
                .map(|wait| (fade_total + wait.max(0.0), step.link))
        };

        self.current_step_index = Some(step_idx);
        if transition.is_complete() {
            self.current_channels = transition
                .to_channels
                .into_iter()
                .filter(|(_, v)| *v > 0.0)
                .collect();
            self.current_attrs = transition.to_attrs;
            self.active_transition = None;
            self.status = RunnerStatus::Complete;
        } else {
            self.active_transition = Some(transition);
            self.status = RunnerStatus::Running;
        }
        cue_number
    }
}

/// Arbitrated console output combining playback, faders, live state, park, and Grand Master.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ArbitratedOutput {
    pub channels: BTreeMap<u32, f32>,
    pub attributes: BTreeMap<u32, BTreeMap<String, f32>>,
}

/// Combines active [`SequenceRunner`]s, [`FaderBank`], [`LiveParameterState`], [`ParkManager`],
/// and Grand Master using HTP for intensities and LTP for attributes.
#[derive(Debug, Default, Clone, Copy)]
pub struct PlaybackArbitrator;

impl PlaybackArbitrator {
    /// Compute final channel intensities and attributes from all active sources.
    pub fn arbitrate(
        runners: &[&SequenceRunner],
        faders: &FaderBank,
        live: &LiveParameterState,
        park: &ParkManager,
        grand_master: f32,
    ) -> ArbitratedOutput {
        let mut out = ArbitratedOutput::default();
        let gm = grand_master.clamp(0.0, 1.0);

        // 1. HTP intensities from sequence runners (scaled by runner master and sequence fader).
        for runner in runners {
            let fader_scale = sequence_fader_scale(faders, runner.sequence_id());
            let scale = runner.master_level() * fader_scale;
            for (&ch, &level) in runner.output_channels() {
                let scaled = (level * scale).clamp(0.0, 1.0);
                let entry = out.channels.entry(ch).or_insert(0.0);
                if scaled > *entry {
                    *entry = scaled;
                }
            }
        }

        // 2. HTP intensities from live/manual state.
        for (&ch, &level) in live.intensities() {
            let clamped = level.clamp(0.0, 1.0);
            let entry = out.channels.entry(ch).or_insert(0.0);
            if clamped > *entry {
                *entry = clamped;
            }
        }

        // 3. Apply Grand Master to all non-parked intensities.
        for level in out.channels.values_mut() {
            *level = (*level * gm).clamp(0.0, 1.0);
        }

        // 4. LTP attributes from sequence runners ordered by most recent update.
        let mut ordered_runners: Vec<&SequenceRunner> = runners.to_vec();
        ordered_runners.sort_by_key(|r| r.last_attr_change_seq());
        for runner in ordered_runners {
            for (&ch, attrs) in runner.output_attributes() {
                let ch_entry = out.attributes.entry(ch).or_default();
                for (name, &val) in attrs {
                    ch_entry.insert(name.clone(), val.clamp(0.0, 1.0));
                }
            }
        }

        // 5. Live manual attributes win over playback.
        for (&ch, attrs) in live.attributes() {
            let ch_entry = out.attributes.entry(ch).or_default();
            for (name, &val) in attrs {
                ch_entry.insert(name.clone(), val.clamp(0.0, 1.0));
            }
        }

        // 6. Park overrides everything and is immune to Grand Master.
        for (ch, level) in park.parked_channels() {
            out.channels.insert(ch, level.clamp(0.0, 1.0));
        }
        for (ch, attr, value) in park.parked_attributes() {
            out.attributes
                .entry(ch)
                .or_default()
                .insert(attr.to_string(), value.clamp(0.0, 1.0));
        }

        out
    }

    /// Full show arbitration supporting `Preset`/`Channels` faders and `FaderFlags`
    /// (`inhibitive`, `solo_mode`, `swop_protect`, `exempt_grand_master`).
    pub fn arbitrate_show(
        runners: &[&SequenceRunner],
        show: &Lightshow,
        live: &LiveParameterState,
        grand_master: f32,
    ) -> ArbitratedOutput {
        let mut out = ArbitratedOutput::default();
        let mut gm_exempt_channels: BTreeMap<u32, f32> = BTreeMap::new();
        let gm = grand_master.clamp(0.0, 1.0);
        let active_faders = collect_effective_faders(&show.faders);
        let any_solo = active_faders
            .iter()
            .any(|f| f.flags.solo_mode && f.level > 0.0);

        // 1. Sequence runners (scaled by sequence fader level, solo/swop, and GM-exempt).
        for runner in runners {
            let seq_fader = find_sequence_fader(&active_faders, runner.sequence_id());
            let (fader_scale, suppressed, exempt_gm) = match seq_fader {
                Some(f) => (
                    f.level.clamp(0.0, 1.0),
                    any_solo && !f.flags.solo_mode && !f.flags.swop_protect,
                    f.flags.exempt_grand_master,
                ),
                None => (1.0, any_solo, false),
            };
            if suppressed {
                continue;
            }
            let scale = runner.master_level() * fader_scale;
            for (&ch, &level) in runner.output_channels() {
                let scaled = (level * scale).clamp(0.0, 1.0);
                if exempt_gm {
                    let entry = gm_exempt_channels.entry(ch).or_insert(0.0);
                    *entry = entry.max(scaled);
                } else {
                    let entry = out.channels.entry(ch).or_insert(0.0);
                    *entry = entry.max(scaled);
                }
            }
        }

        // 2. Preset & non-inhibitive Channel faders (HTP).
        for fader in &active_faders {
            if fader.level <= 0.0 || fader.flags.inhibitive {
                continue;
            }
            if any_solo && !fader.flags.solo_mode && !fader.flags.swop_protect {
                continue;
            }
            let flvl = fader.level.clamp(0.0, 1.0);
            match fader.fader_type {
                FaderType::Preset => {
                    if let Some(tid) = fader.target_id
                        && let Some(pal) =
                            show.palettes.get(PaletteCategory::Preset, f64::from(tid))
                    {
                        for (&ch, &val) in &pal.channels {
                            let scaled = (val * flvl).clamp(0.0, 1.0);
                            if fader.flags.exempt_grand_master {
                                let e = gm_exempt_channels.entry(ch).or_insert(0.0);
                                *e = e.max(scaled);
                            } else {
                                let e = out.channels.entry(ch).or_insert(0.0);
                                *e = e.max(scaled);
                            }
                        }
                    }
                }
                FaderType::Channels => {
                    if let Some(tid) = fader.target_id {
                        let targets = resolve_fader_target_channels(show, tid);
                        for ch in targets {
                            if fader.flags.exempt_grand_master {
                                let e = gm_exempt_channels.entry(ch).or_insert(0.0);
                                *e = e.max(flvl);
                            } else {
                                let e = out.channels.entry(ch).or_insert(0.0);
                                *e = e.max(flvl);
                            }
                        }
                    }
                }
                _ => {}
            }
        }

        // 3. Live/manual intensities (HTP, suppressed only if solo is active elsewhere? Keep live active!).
        for (&ch, &level) in live.intensities() {
            let clamped = level.clamp(0.0, 1.0);
            let entry = out.channels.entry(ch).or_insert(0.0);
            *entry = entry.max(clamped);
        }

        // 4. Apply Grand Master to non-exempt intensities, then merge GM-exempt fader channels.
        for level in out.channels.values_mut() {
            *level = (*level * gm).clamp(0.0, 1.0);
        }
        for (ch, level) in gm_exempt_channels {
            let entry = out.channels.entry(ch).or_insert(0.0);
            *entry = entry.max(level);
        }

        // 5. Apply inhibitive faders (proportional ceiling over target channels).
        for fader in &active_faders {
            if !fader.flags.inhibitive {
                continue;
            }
            let scale = fader.level.clamp(0.0, 1.0);
            if let Some(tid) = fader.target_id {
                for ch in resolve_fader_target_channels(show, tid) {
                    if let Some(lvl) = out.channels.get_mut(&ch) {
                        *lvl = (*lvl * scale).clamp(0.0, 1.0);
                    }
                }
            }
        }

        // 6. LTP attributes from sequence runners ordered by most recent update.
        let mut ordered_runners: Vec<&SequenceRunner> = runners.to_vec();
        ordered_runners.sort_by_key(|r| r.last_attr_change_seq());
        for runner in ordered_runners {
            for (&ch, attrs) in runner.output_attributes() {
                let ch_entry = out.attributes.entry(ch).or_default();
                for (name, &val) in attrs {
                    ch_entry.insert(name.clone(), val.clamp(0.0, 1.0));
                }
            }
        }

        // 7. Live manual attributes win over playback.
        for (&ch, attrs) in live.attributes() {
            let ch_entry = out.attributes.entry(ch).or_default();
            for (name, &val) in attrs {
                ch_entry.insert(name.clone(), val.clamp(0.0, 1.0));
            }
        }

        // 8. Park overrides everything and is immune to Grand Master and inhibitive faders.
        for (ch, level) in show.park.parked_channels() {
            out.channels.insert(ch, level.clamp(0.0, 1.0));
        }
        for (ch, attr, value) in show.park.parked_attributes() {
            out.attributes
                .entry(ch)
                .or_default()
                .insert(attr.to_string(), value.clamp(0.0, 1.0));
        }

        out
    }
}

fn collect_effective_faders(faders: &FaderBank) -> Vec<&Fader> {
    let mut out: Vec<&Fader> = faders.fixed_faders.values().collect();
    if let Some(page) = faders.pages.get(&faders.active_page) {
        for (&slot, fader) in page {
            if !faders.fixed_faders.contains_key(&slot) {
                out.push(fader);
            }
        }
    }
    out
}

fn find_sequence_fader<'a>(faders: &[&'a Fader], sequence_id: u32) -> Option<&'a Fader> {
    faders
        .iter()
        .copied()
        .filter(|f| f.fader_type == FaderType::Sequence && f.target_id == Some(sequence_id))
        .max_by(|a, b| a.level.total_cmp(&b.level))
}

fn resolve_fader_target_channels(show: &Lightshow, target_id: u32) -> Vec<u32> {
    if let Some(group) = show.groups.get(target_id) {
        return group.channels.clone();
    }
    vec![target_id]
}

fn interpolate_value_with_curve(
    from: f32,
    to: f32,
    elapsed: f32,
    delay: f32,
    duration: f32,
    curve_id: Option<u32>,
    curves: Option<&CurveManager>,
) -> f32 {
    if elapsed < delay {
        return from;
    }
    if duration <= 0.0 {
        return to;
    }
    let linear_t = ((elapsed - delay) / duration).clamp(0.0, 1.0);
    let t = match (curve_id, curves) {
        (Some(cid), Some(mgr)) => mgr.evaluate(cid as u16, linear_t).clamp(0.0, 1.0),
        _ => linear_t,
    };
    from + (to - from) * t
}

fn sequence_fader_scale(faders: &FaderBank, sequence_id: u32) -> f32 {
    let mut found = false;
    let mut max_level = 0.0f32;

    for fader in faders.fixed_faders.values() {
        if fader.fader_type == FaderType::Sequence && fader.target_id == Some(sequence_id) {
            found = true;
            max_level = max_level.max(fader.level.clamp(0.0, 1.0));
        }
    }

    if let Some(page) = faders.pages.get(&faders.active_page) {
        for (&slot, fader) in page {
            if faders.fixed_faders.contains_key(&slot) {
                continue;
            }
            if fader.fader_type == FaderType::Sequence && fader.target_id == Some(sequence_id) {
                found = true;
                max_level = max_level.max(fader.level.clamp(0.0, 1.0));
            }
        }
    }

    if found { max_level } else { 1.0 }
}

#[cfg(test)]
mod tests {
    use olc_show::{Cue, Fader, FaderFlags, Step};

    use super::*;

    fn make_step(seq_id: u32, num: f64, channels: &[(u32, f32)], t_in: f32, t_out: f32) -> Step {
        let mut cue = Cue::new(seq_id, num, format!("Cue {num}"));
        for &(ch, lvl) in channels {
            cue.channels.insert(ch, lvl);
        }
        Step::new(cue, t_in, t_out)
    }

    #[test]
    fn runner_fades_with_separate_in_out_and_delays() {
        let mut seq = Sequence::new(1, "Main");
        let mut s1 = make_step(1, 1.0, &[(1, 1.0), (2, 1.0)], 0.0, 0.0);
        s1.cue
            .device_values
            .entry(1)
            .or_default()
            .insert("pan".into(), 0.0);
        seq.insert_step(s1);

        let mut s2 = make_step(1, 2.0, &[(1, 0.0), (3, 1.0)], 2.0, 4.0);
        s2.delay_in = 1.0;
        s2.delay_out = 0.0;
        seq.insert_step(s2);

        let mut runner = SequenceRunner::new(1);
        assert_eq!(runner.go(&seq), Some(1.0));
        assert_eq!(runner.status(), RunnerStatus::Complete);
        assert_eq!(runner.output_channels()[&1], 1.0);

        assert_eq!(runner.go(&seq), Some(2.0));
        assert_eq!(runner.status(), RunnerStatus::Running);

        runner.tick(1.0);
        // Channel 1 fades out over 4s -> 0.75; channel 3 has 1s delay -> still 0.0.
        assert!((runner.output_channels()[&1] - 0.75).abs() < 1e-4);
        assert_eq!(
            runner.output_channels().get(&3).copied().unwrap_or(0.0),
            0.0
        );

        runner.tick(1.0);
        // At t=2.0: channel 1 is 0.5, channel 3 is 1s into 2s fade-in -> 0.5.
        assert!((runner.output_channels()[&1] - 0.5).abs() < 1e-4);
        assert!((runner.output_channels()[&3] - 0.5).abs() < 1e-4);

        runner.pause();
        runner.tick(10.0);
        assert_eq!(runner.status(), RunnerStatus::Paused);
        assert!((runner.output_channels()[&1] - 0.5).abs() < 1e-4);

        runner.resume();
        runner.tick(2.0);
        assert_eq!(runner.status(), RunnerStatus::Complete);
        assert_eq!(runner.output_channels()[&3], 1.0);
        assert_eq!(runner.output_channels().get(&1), None);
    }

    #[test]
    fn runner_back_and_goto_navigate_steps() {
        let mut seq = Sequence::new(1, "Main");
        seq.insert_step(make_step(1, 1.0, &[(1, 0.2)], 0.0, 0.0));
        seq.insert_step(make_step(1, 2.0, &[(1, 0.5)], 0.0, 0.0));
        seq.insert_step(make_step(1, 3.0, &[(1, 0.9)], 0.0, 0.0));

        let mut runner = SequenceRunner::new(1);
        assert_eq!(runner.goto(&seq, 3.0), Some(3.0));
        assert_eq!(runner.current_cue_number(&seq), Some(3.0));
        assert_eq!(runner.back(&seq), Some(2.0));
        assert_eq!(runner.output_channels()[&1], 0.5);
    }

    #[test]
    fn arbitrator_applies_htp_ltp_grand_master_and_park() {
        let mut seq1 = Sequence::new(1, "Seq 1");
        let mut c1 = Cue::new(1, 1.0, "One");
        c1.channels.insert(1, 0.4);
        c1.channels.insert(2, 0.8);
        c1.device_values
            .entry(10)
            .or_default()
            .insert("pan".into(), 0.2);
        seq1.insert_step(Step::new(c1, 0.0, 0.0));

        let mut seq2 = Sequence::new(2, "Seq 2");
        let mut c2 = Cue::new(2, 1.0, "Two");
        c2.channels.insert(1, 0.7);
        c2.device_values
            .entry(10)
            .or_default()
            .insert("pan".into(), 0.9);
        seq2.insert_step(Step::new(c2, 0.0, 0.0));

        let mut r1 = SequenceRunner::new(1);
        let mut r2 = SequenceRunner::new(2);
        r1.go(&seq1);
        r2.go(&seq2);

        let mut faders = FaderBank::default();
        faders.set_fader(
            1,
            Fader {
                index: 0,
                fader_type: FaderType::Sequence,
                target_id: Some(2),
                text: "Seq 2".into(),
                level: 0.5,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );

        let mut live = LiveParameterState::new();
        live.set_intensity(1, 0.6);
        live.set_attr(10, "tilt", 0.33);

        let mut park = ParkManager::new();
        park.park_channel(2, 0.95);
        park.park_attr(10, "pan", 0.11);

        let out = PlaybackArbitrator::arbitrate(&[&r1, &r2], &faders, &live, &park, 0.5);
        // Channel 1: max(r1=0.4, r2=0.7*0.5=0.35, live=0.6) = 0.6, * GM 0.5 = 0.3.
        assert!((out.channels[&1] - 0.3).abs() < 1e-5);
        // Channel 2 is parked at 0.95, immune to GM 0.5.
        assert!((out.channels[&2] - 0.95).abs() < 1e-5);
        // Attribute pan is parked at 0.11 (overrides r2's 0.9); tilt comes from live (0.33).
        assert!((out.attributes[&10]["pan"] - 0.11).abs() < 1e-5);
        assert!((out.attributes[&10]["tilt"] - 0.33).abs() < 1e-5);
    }

    #[test]
    fn lot_p7_fade_curves_release_on_end_and_fader_flags_arbitration() {
        use olc_show::{Curve, CurveKind, Palette};

        let mut show = Lightshow::default();
        // Steep curve: at x=0.5, y=0.8
        show.curves.insert(Curve {
            id: 2,
            name: "Fast".into(),
            editable: true,
            kind: CurveKind::Segments {
                points: vec![(0.0, 0.0), (0.5, 0.8), (1.0, 1.0)],
            },
        });

        let mut seq = Sequence::new(1, "Main");
        seq.release_on_end = true;
        let mut s1 = make_step(1, 1.0, &[(1, 1.0), (2, 1.0), (3, 1.0)], 2.0, 2.0);
        s1.cue.curve_id = Some(2);
        seq.insert_step(s1);
        show.sequences.insert(1, seq);

        let mut runner = SequenceRunner::new(1);
        runner.go(&show.sequences[&1]);
        runner.tick_with_sequence_and_curves(1.0, &show.sequences[&1], &show.curves);
        assert!((runner.output_channels()[&1] - 0.8).abs() < 1e-4);

        // Complete transition -> release_on_end clears playback
        runner.tick_with_sequence_and_curves(1.1, &show.sequences[&1], &show.curves);
        assert!(runner.output_channels().is_empty());
        assert_eq!(runner.status(), RunnerStatus::Idle);

        // Test FaderFlags: inhibitive, solo_mode, swop_protect, exempt_grand_master
        let mut pal = Palette::new(PaletteCategory::Preset, 1.0, "Sub1");
        pal.channels.insert(1, 1.0);
        pal.channels.insert(2, 1.0);
        show.palettes.insert(pal);

        let mut pal2 = Palette::new(PaletteCategory::Preset, 2.0, "Sub2");
        pal2.channels.insert(3, 1.0);
        show.palettes.insert(pal2);

        show.faders.set_fader(
            1,
            Fader {
                index: 0,
                fader_type: FaderType::Preset,
                target_id: Some(1),
                text: "SoloSub".into(),
                level: 1.0,
                flags: FaderFlags {
                    solo_mode: true,
                    exempt_grand_master: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        show.faders.set_fader(
            1,
            Fader {
                index: 1,
                fader_type: FaderType::Preset,
                target_id: Some(2),
                text: "SwopProtected".into(),
                level: 0.8,
                flags: FaderFlags {
                    swop_protect: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        );
        show.faders.set_fader(
            1,
            Fader {
                index: 2,
                fader_type: FaderType::Channels,
                target_id: Some(2),
                text: "InhibCh2".into(),
                level: 0.5,
                flags: FaderFlags {
                    inhibitive: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        );

        let live = LiveParameterState::new();
        let out = PlaybackArbitrator::arbitrate_show(&[], &show, &live, 0.25);
        // Ch 1: exempt from GM (0.25) -> 1.0
        assert!((out.channels[&1] - 1.0).abs() < 1e-5);
        // Ch 2: inhibited by fader 3 (0.5) -> 0.5
        assert!((out.channels[&2] - 0.5).abs() < 1e-5);
        // Ch 3: swop_protect survives solo, scaled by GM 0.25 -> 0.8 * 0.25 = 0.2
        assert!((out.channels[&3] - 0.2).abs() < 1e-5);
    }
}
