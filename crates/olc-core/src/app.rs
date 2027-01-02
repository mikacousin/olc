//! Headless core console application coordinating show state, playback, selection, and CLI.

use std::collections::{BTreeMap, BTreeSet};

use olc_show::Lightshow;

use crate::check::{CheckMode, CheckState};
use crate::commandline::executor::{CommandError, CommandOutcome, execute_command};
use crate::dmx_in::{DmxInAction, DmxInRouter};
use crate::edit_context::EditContext;
use crate::effects_engine::EffectsEngine;
use crate::history::{HistoryAction, HistoryManager};
use crate::live_state::LiveParameterState;
use crate::playback::{ArbitratedOutput, PlaybackArbitrator, SequenceRunner};
use crate::selection::SelectionManager;
use crate::sneak::SneakManager;

/// Headless lighting console runtime independent of any UI or transport layer.
pub struct CoreApp {
    pub show: Lightshow,
    pub selection: SelectionManager,
    pub live: LiveParameterState,
    pub runners: BTreeMap<u32, SequenceRunner>,
    pub effects: EffectsEngine,
    pub edit_context: EditContext,
    pub sneak: SneakManager,
    pub check: CheckState,
    pub dmx_in: DmxInRouter,
    pub highlight: bool,
    pub active_sequence: u32,
    pub blackout: bool,
    history: HistoryManager<Lightshow>,
}

impl Default for CoreApp {
    fn default() -> Self {
        Self::new(Lightshow::default())
    }
}

impl CoreApp {
    /// Create a new [`CoreApp`] around `show`, initializing a runner for sequence 1.
    pub fn new(show: Lightshow) -> Self {
        let active_sequence = show.sequences.keys().next().copied().unwrap_or(1);
        let mut runners = BTreeMap::new();
        for &seq_id in show.sequences.keys() {
            runners.insert(seq_id, SequenceRunner::new(seq_id));
        }
        runners
            .entry(active_sequence)
            .or_insert_with(|| SequenceRunner::new(active_sequence));

        Self {
            show,
            selection: SelectionManager::new(),
            live: LiveParameterState::new(),
            runners,
            effects: EffectsEngine::new(),
            edit_context: EditContext::default(),
            sneak: SneakManager::new(),
            check: CheckState::default(),
            dmx_in: DmxInRouter::new(),
            highlight: false,
            active_sequence,
            blackout: false,
            history: HistoryManager::default(),
        }
    }

    /// Parse and execute an Eos-style command string.
    pub fn execute(&mut self, input: &str) -> Result<CommandOutcome, CommandError> {
        execute_command(self, input)
    }

    /// Advance all active sequence runners, timed sneaks, and running effects by `dt` seconds.
    pub fn tick(&mut self, dt: f32) {
        let mut triggered_cues: Vec<(u32, f64)> = Vec::new();
        for (&seq_id, runner) in &mut self.runners {
            if let Some(seq) = self.show.sequences.get(&seq_id) {
                if let Some(cue) = runner.tick_with_sequence_and_curves(dt, seq, &self.show.curves)
                {
                    triggered_cues.push((seq_id, cue));
                }
            } else {
                runner.tick_with_curves(dt, &self.show.curves);
            }
        }
        for (seq_id, cue_num) in triggered_cues {
            self.sync_cue_effects(seq_id, cue_num);
        }

        // Apply FxMaster faders if present (target_id 1 = Rate, 2 = Size)
        for fader in self.show.faders.fixed_faders.values() {
            if fader.fader_type == olc_show::FaderType::FxMaster {
                match fader.target_id {
                    Some(1) => self.effects.global_rate_master = fader.level.max(0.0) * 2.0,
                    Some(2) => self.effects.global_size_master = fader.level.clamp(0.0, 1.0),
                    _ => {}
                }
            }
        }
        if let Some(page) = self.show.faders.pages.get(&self.show.faders.active_page) {
            for fader in page.values() {
                if fader.fader_type == olc_show::FaderType::FxMaster {
                    match fader.target_id {
                        Some(1) => self.effects.global_rate_master = fader.level.max(0.0) * 2.0,
                        Some(2) => self.effects.global_size_master = fader.level.clamp(0.0, 1.0),
                        _ => {}
                    }
                }
            }
        }

        self.sneak.tick(dt, &mut self.live);
        self.effects.tick(dt, &self.show.effects);
    }

    fn sync_cue_effects(&mut self, seq_id: u32, cue_number: f64) {
        let Some(seq) = self.show.sequences.get(&seq_id) else {
            return;
        };
        let Some(step) = seq.find_cue(cue_number) else {
            return;
        };
        let target_refs = step.cue.effect_refs.clone();
        let effect_channels = step.cue.effect_channels.clone();
        let effect_scales = step.cue.effect_scales.clone();
        let stopped_effects = step.cue.stopped_effects.clone();
        let effect_stop_masks = step.cue.effect_stop_masks.clone();
        let fade_time = step.time_in.max(0.0);
        let cue_channels: Vec<u32> = if step.cue.channels.is_empty() {
            self.available_channels()
        } else {
            step.cue.channels.keys().copied().collect()
        };

        // Explicitly stop effects listed in stopped_effects or masked by category
        if !effect_stop_masks.is_empty() {
            self.effects
                .stop_channels_by_mask(&self.show.effects, &effect_stop_masks);
        }
        for fx_num in stopped_effects {
            self.effects.stop_with_envelope(fx_num, fade_time);
        }

        // Fade out cue-started effects no longer referenced
        let active_cue_fx: Vec<u32> = self
            .effects
            .active_instances()
            .iter()
            .filter(|r| r.from_cue && !target_refs.contains(&r.instance.effect_number))
            .map(|r| r.instance.effect_number)
            .collect();
        for fx_num in active_cue_fx {
            self.effects.stop_with_envelope(fx_num, fade_time);
        }

        // Start newly referenced effects and apply per-cue channels & scales
        for fx_num in target_refs {
            let chans = effect_channels
                .get(&fx_num)
                .filter(|c| !c.is_empty())
                .cloned()
                .unwrap_or_else(|| cue_channels.clone());
            if !self.effects.is_running(fx_num) && !chans.is_empty() {
                self.effects
                    .start_with_envelope(fx_num, chans, fade_time, true);
            }
            if let Some(&(sz, rt)) = effect_scales.get(&fx_num) {
                self.effects.set_instance_scales(fx_num, rt, sz);
            }
        }
    }

    /// Compute the arbitrated console output across playback, effects, faders, live state, park, and GM.
    pub fn arbitrate(&self) -> ArbitratedOutput {
        if let Some(CheckMode::Channel { current, level }) = self.check.active {
            let mut out = ArbitratedOutput::default();
            if !self.blackout {
                out.channels
                    .insert(current, (level * self.show.grand_master).clamp(0.0, 1.0));
            }
            for (ch, lvl) in self.show.park.parked_channels() {
                out.channels.insert(ch, lvl.clamp(0.0, 1.0));
            }
            return out;
        }

        let runner_refs: Vec<&SequenceRunner> = self.runners.values().collect();
        let effective_gm = if self.blackout {
            0.0
        } else {
            self.show.grand_master
        };
        let mut out =
            PlaybackArbitrator::arbitrate_show(&runner_refs, &self.show, &self.live, effective_gm);
        if self.highlight && !self.blackout {
            for &ch in self.selection.as_slice() {
                out.channels.insert(ch, effective_gm.clamp(0.0, 1.0));
            }
        }
        if self.effects.has_active() {
            self.effects.apply_to_output_with_curves(
                &self.show.effects,
                Some(&self.show.curves),
                &mut out,
                effective_gm,
            );
            // Re-apply Park overrides so parked channels/attributes stay immune to effects.
            for (ch, level) in self.show.park.parked_channels() {
                out.channels.insert(ch, level.clamp(0.0, 1.0));
            }
            for (ch, attr, value) in self.show.park.parked_attributes() {
                out.attributes
                    .entry(ch)
                    .or_default()
                    .insert(attr.to_string(), value.clamp(0.0, 1.0));
            }
        }
        // Independents bypass sequence tracking and Grand Master/blackout, mixing HTP.
        for (_, ind) in self.show.independents.iter() {
            if ind.level <= 0.0 {
                continue;
            }
            for (&ch, &val) in &ind.channels {
                let eff = (val * ind.level).clamp(0.0, 1.0);
                if eff > 0.0 {
                    let entry = out.channels.entry(ch).or_insert(0.0);
                    *entry = entry.max(eff);
                }
            }
        }
        out
    }

    /// Start effect `effect_number` on `channels`.
    pub fn start_effect(&mut self, effect_number: u32, channels: Vec<u32>) {
        self.effects.start(effect_number, channels);
    }

    /// Stop `effect_number`, returning `true` if it was running.
    pub fn stop_effect(&mut self, effect_number: u32) -> bool {
        self.effects.stop(effect_number)
    }

    /// Stop all running effects.
    pub fn stop_all_effects(&mut self) {
        self.effects.stop_all();
    }

    /// Synchronize an effect fader at `(page, slot)` (and its linked modifiers) with [`EffectsEngine`].
    pub fn sync_effect_fader(&mut self, page: u16, slot: u16) {
        let Some(fader) = self.show.faders.get_effective(page, slot).cloned() else {
            return;
        };
        if fader.fader_type != olc_show::FaderType::Effect {
            return;
        }
        let Some(eid) = fader.target_id else {
            return;
        };

        let (rate_scale, size_scale) = self
            .show
            .faders
            .resolve_linked_effect_scales(eid, &fader.effect_channels);

        if !fader.modifier_only {
            if fader.level > 0.0 {
                if !self.effects.is_running(eid) {
                    let channels = if !fader.effect_channels.is_empty() {
                        fader.effect_channels.clone()
                    } else if !self.selection.is_empty() {
                        self.selection.as_slice().to_vec()
                    } else {
                        self.available_channels()
                    };
                    self.start_effect(eid, channels);
                }
                self.effects
                    .set_instance_scales(eid, rate_scale, size_scale);
            } else if fader.effect_mode == olc_show::EffectFaderMode::Rate
                && self.effects.is_running(eid)
            {
                self.effects.set_instance_scales(eid, 0.0, size_scale);
            } else {
                self.stop_effect(eid);
            }
        } else if self.effects.is_running(eid) {
            self.effects
                .set_instance_scales(eid, rate_scale, size_scale);
        }
    }

    /// Trigger `GO` on `sequence_id` (or `self.active_sequence` when `None`).
    pub fn go(&mut self, sequence_id: Option<u32>) -> Option<f64> {
        let id = sequence_id.unwrap_or(self.active_sequence);
        let seq = self.show.sequences.get(&id)?;
        let runner = self
            .runners
            .entry(id)
            .or_insert_with(|| SequenceRunner::new(id));
        let cue = runner.go(seq);
        if let Some(c) = cue {
            self.sync_cue_effects(id, c);
        }
        cue
    }

    /// Trigger `BACK` on `sequence_id` (or `self.active_sequence` when `None`).
    pub fn back(&mut self, sequence_id: Option<u32>) -> Option<f64> {
        let id = sequence_id.unwrap_or(self.active_sequence);
        let seq = self.show.sequences.get(&id)?;
        let runner = self
            .runners
            .entry(id)
            .or_insert_with(|| SequenceRunner::new(id));
        let cue = runner.back(seq);
        if let Some(c) = cue {
            self.sync_cue_effects(id, c);
        }
        cue
    }

    /// Trigger `BACK` on `sequence_id` (or `self.active_sequence` when `None`) with optional override time.
    pub fn back_with_time(
        &mut self,
        sequence_id: Option<u32>,
        override_time: Option<f32>,
    ) -> Option<f64> {
        let id = sequence_id.unwrap_or(self.active_sequence);
        let seq = self.show.sequences.get(&id)?;
        let runner = self
            .runners
            .entry(id)
            .or_insert_with(|| SequenceRunner::new(id));
        let cue = runner.back_with_time(seq, override_time);
        if let Some(c) = cue {
            self.sync_cue_effects(id, c);
        }
        cue
    }

    /// Toggle pause/resume playback on `sequence_id` (or `self.active_sequence` when `None`).
    pub fn pause(&mut self, sequence_id: Option<u32>) {
        self.toggle_pause(sequence_id);
    }

    /// Toggle pause/resume playback on `sequence_id` (or `self.active_sequence` when `None`).
    pub fn toggle_pause(&mut self, sequence_id: Option<u32>) {
        let id = sequence_id.unwrap_or(self.active_sequence);
        if let Some(runner) = self.runners.get_mut(&id) {
            runner.toggle_pause();
        }
    }

    /// Resume paused playback on `sequence_id` (or `self.active_sequence` when `None`).
    pub fn resume(&mut self, sequence_id: Option<u32>) {
        let id = sequence_id.unwrap_or(self.active_sequence);
        if let Some(runner) = self.runners.get_mut(&id) {
            runner.resume();
        }
    }

    /// Stop active fade and auto-triggers on `sequence_id` (or `self.active_sequence` when `None`).
    pub fn stop(&mut self, sequence_id: Option<u32>) {
        let id = sequence_id.unwrap_or(self.active_sequence);
        if let Some(runner) = self.runners.get_mut(&id) {
            runner.stop();
        }
    }

    /// Release `sequence_id` (or `self.active_sequence` when `None`) over `fade_time` seconds.
    pub fn release(&mut self, sequence_id: Option<u32>, fade_time: f32) {
        let id = sequence_id.unwrap_or(self.active_sequence);
        if let Some(runner) = self.runners.get_mut(&id) {
            runner.release(fade_time);
        }
    }

    /// Assert playback on `sequence_id` (or `self.active_sequence` when `None`).
    pub fn assert_playback(&mut self, sequence_id: Option<u32>) -> Option<f64> {
        let id = sequence_id.unwrap_or(self.active_sequence);
        let seq = self.show.sequences.get(&id)?;
        let runner = self.runners.get_mut(&id)?;
        let cue = runner.assert_playback(seq);
        if let Some(c) = cue {
            self.sync_cue_effects(id, c);
        }
        cue
    }

    /// Pause all running sequence runners.
    pub fn pause_all(&mut self) {
        for runner in self.runners.values_mut() {
            runner.pause();
        }
    }

    /// Release all sequence runners over `fade_time` seconds.
    pub fn release_all(&mut self, fade_time: f32) {
        for runner in self.runners.values_mut() {
            runner.release(fade_time);
        }
    }

    /// Jump to `cue` in `sequence_id` (or `self.active_sequence` when `None`).
    pub fn goto(&mut self, sequence_id: Option<u32>, cue: f64) -> Option<f64> {
        self.goto_with_time(sequence_id, cue, None)
    }

    /// Jump to `cue` in `sequence_id` (or `self.active_sequence` when `None`) with optional override time.
    pub fn goto_with_time(
        &mut self,
        sequence_id: Option<u32>,
        cue: f64,
        override_time: Option<f32>,
    ) -> Option<f64> {
        let id = sequence_id.unwrap_or(self.active_sequence);
        let seq = self.show.sequences.get(&id)?;
        let runner = self
            .runners
            .entry(id)
            .or_insert_with(|| SequenceRunner::new(id));
        let reached = runner.goto_with_time(seq, cue, override_time);
        if let Some(c) = reached {
            self.sync_cue_effects(id, c);
        }
        reached
    }

    /// Set the show Grand Master level (`0.0..=1.0`).
    pub fn set_grand_master(&mut self, level: f32) {
        self.show.grand_master = level.clamp(0.0, 1.0);
    }

    /// Enable or disable global blackout (forces Grand Master to `0.0`, Park stays immune).
    pub fn set_blackout(&mut self, active: bool) {
        self.blackout = active;
    }

    /// Execute a reversible [`HistoryAction`] on `self.show` and record it for undo.
    pub fn record_history(&mut self, action: Box<dyn HistoryAction<Lightshow>>) {
        self.history.execute(action, &mut self.show);
    }

    /// Record an already-executed [`HistoryAction`] on the undo stack.
    pub fn push_executed_history(&mut self, action: Box<dyn HistoryAction<Lightshow>>) {
        self.history.push_executed(action);
    }

    /// Undo the most recent show mutation, returning its description if any.
    pub fn undo(&mut self) -> Option<&str> {
        self.history.undo(&mut self.show)
    }

    /// Redo the most recently undone show mutation, returning its description if any.
    pub fn redo(&mut self) -> Option<&str> {
        self.history.redo(&mut self.show)
    }

    /// Return `true` if at least one show mutation can be undone.
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    /// Return `true` if at least one show mutation can be redone.
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Descriptions of undoable steps ordered newest-first.
    pub fn history_undo_descriptions(&self) -> Vec<&str> {
        self.history.undo_descriptions()
    }

    /// Descriptions of redoable steps ordered next-to-redo first.
    pub fn history_redo_descriptions(&self) -> Vec<&str> {
        self.history.redo_descriptions()
    }

    /// Return all known channel numbers sorted in ascending order.
    pub fn available_channels(&self) -> Vec<u32> {
        let mut set = BTreeSet::new();
        for (&id, _) in self.show.patch.iter() {
            set.insert(id);
        }
        for &ch in self.live.intensities().keys() {
            set.insert(ch);
        }
        for &ch in self.live.attributes().keys() {
            set.insert(ch);
        }
        for seq in self.show.sequences.values() {
            for step in &seq.steps {
                set.extend(step.cue.channels.keys().copied());
            }
        }
        set.into_iter().collect()
    }

    /// Process an incoming 512-byte DMX-In frame for `universe` and apply mapped actions.
    pub fn apply_dmx_in_frame(&mut self, universe: u16, frame: &[u8; 512]) -> usize {
        let events = self.dmx_in.process_frame(universe, frame);
        let mut applied = 0usize;
        for (action, raw, rising) in events {
            let norm = f32::from(raw) / 255.0;
            match action {
                DmxInAction::Channel(ch) => {
                    self.live.set_intensity(ch, norm);
                    applied += 1;
                }
                DmxInAction::Fader { page, slot } => {
                    let mut fader = self
                        .show
                        .faders
                        .pages
                        .get(&page)
                        .and_then(|p| p.get(&slot))
                        .cloned()
                        .unwrap_or_default();
                    fader.index = slot;
                    fader.level = norm;
                    self.show.faders.set_fader(page, fader);
                    applied += 1;
                }
                DmxInAction::GrandMaster => {
                    self.show.grand_master = norm.clamp(0.0, 1.0);
                    applied += 1;
                }
                DmxInAction::GoSequence(seq_id) => {
                    if rising {
                        self.go(Some(seq_id));
                        applied += 1;
                    }
                }
            }
        }
        applied
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn end_to_end_live_record_playback_blackout_park_and_undo() {
        let mut app = CoreApp::default();

        app.execute("1 THRU 4 AT 80").expect("set level");
        assert_eq!(app.selection.as_slice(), &[1, 2, 3, 4]);
        assert!((app.arbitrate().channels[&2] - 0.8).abs() < 1e-5);

        app.execute("RECORD CUE 1 TIME 2 LABEL Opening")
            .expect("record cue");
        assert!(app.can_undo());

        app.execute("CLEAR").expect("clear");
        assert!(app.selection.is_empty());
        assert!(app.arbitrate().channels.is_empty());

        app.execute("GO").expect("go cue 1");
        app.tick(1.0);
        assert!((app.arbitrate().channels[&1] - 0.4).abs() < 1e-4);
        app.tick(1.0);
        assert!((app.arbitrate().channels[&1] - 0.8).abs() < 1e-4);

        app.execute("1 PARK AT 50").expect("park ch 1");
        app.set_blackout(true);
        let bo = app.arbitrate();
        assert!((bo.channels[&1] - 0.5).abs() < 1e-5);
        assert_eq!(bo.channels.get(&2).copied().unwrap_or(0.0), 0.0);

        app.set_blackout(false);
        assert!(app.undo().is_some());
        assert!(app.show.sequences[&1].find_cue(1.0).is_none());
        assert!(app.redo().is_some());
        assert!(app.show.sequences[&1].find_cue(1.0).is_some());
    }

    #[test]
    fn lot_p1_live_blind_sneak_time_update_check_highlight_and_follow() {
        let mut app = CoreApp::default();
        app.execute("1 AT 80").expect("ch 1 at 80");
        app.execute("RECORD CUE 1 TIME 1 FOLLOW 1.5")
            .expect("rec cue 1");
        app.execute("2 AT 60").expect("ch 2 at 60");
        app.execute("RECORD CUE 2 TIME 1").expect("rec cue 2");
        app.execute("CLEAR").expect("clear");

        // Follow auto-trigger from Cue 1 -> Cue 2
        app.execute("GO").expect("go cue 1");
        assert_eq!(
            app.runners[&1].current_cue_number(&app.show.sequences[&1]),
            Some(1.0)
        );
        app.tick(1.6);
        assert_eq!(
            app.runners[&1].current_cue_number(&app.show.sequences[&1]),
            Some(2.0)
        );

        // Update preview & UPDATE QONLY
        app.execute("3 AT 50").expect("ch 3 at 50");
        app.execute("UPDATE QONLY").expect("update qonly");
        assert!(
            (app.show.sequences[&1].find_cue(2.0).unwrap().cue.channels[&3] - 0.5).abs() < 1e-5
        );
        assert!(app.live.is_empty());

        // Timed SNEAK
        app.execute("1 AT 100").expect("1 at full");
        app.execute("1 SNEAK TIME 2").expect("sneak time 2");
        app.tick(1.0);
        assert!((app.live.intensity(1).unwrap_or(0.0) - 0.5).abs() < 1e-4);
        app.tick(1.0);
        assert!(!app.live.has_manual(1));

        // BLIND & LIVE
        app.execute("BLIND CUE 1").expect("blind cue 1");
        assert!(app.edit_context.is_blind());
        app.execute("LIVE").expect("live");
        assert!(!app.edit_context.is_blind());

        // CHECK & NEXT / LAST
        app.execute("CHECK 4 AT 50").expect("check 4");
        assert!((app.arbitrate().channels[&4] - 0.5).abs() < 1e-5);
        app.execute("NEXT").expect("next check");
        assert!((app.arbitrate().channels[&5] - 0.5).abs() < 1e-5);
        app.execute("LAST").expect("last check");
        assert!((app.arbitrate().channels[&4] - 0.5).abs() < 1e-5);
        app.execute("CLEAR").expect("clear check");

        // HIGHLIGHT & REMDIM
        app.execute("1").expect("select 1");
        app.execute("HIGHLIGHT").expect("hl");
        assert!((app.arbitrate().channels[&1] - 1.0).abs() < 1e-5);
        app.execute("REMDIM").expect("remdim");
        assert_eq!(app.live.intensity(2), Some(0.0));
    }

    #[test]
    fn independent_htp_arbitration_bypasses_blackout_and_gm() {
        use olc_show::{Independent, IndependentType};
        use std::collections::BTreeMap;

        let mut app = CoreApp::default();
        let mut channels = BTreeMap::new();
        channels.insert(10, 0.8);
        app.show.independents.insert(Independent {
            index: 1,
            kind: IndependentType::Knob,
            text: "Worklight".into(),
            level: 0.5,
            channels,
        });
        app.set_blackout(true);
        let out = app.arbitrate();
        assert!((out.channels[&10] - 0.4).abs() < 1e-5);
    }

    #[test]
    fn linked_effect_faders_start_and_modulate_running_effect() {
        use olc_show::{
            DistributeDirection, EffectEnvelopeMode, EffectFaderMode, Fader, FaderType,
        };

        let mut app = CoreApp::default();
        app.show.effects.insert(olc_show::EffectDefinition {
            number: 1,
            label: "Pulse".into(),
            layers: Vec::new(),
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 2.0,
            bpm: None,
            direction: DistributeDirection::Forward,
            groups: 0,
            blocks: 0,
            wings: 0,
            envelope_mode: EffectEnvelopeMode::default(),
        });
        app.show.faders.set_fader(
            1,
            Fader {
                index: 0,
                fader_type: FaderType::Effect,
                target_id: Some(1),
                text: "FX 1 Size".into(),
                level: 0.8,
                effect_mode: EffectFaderMode::Size,
                modifier_only: false,
                effect_channels: vec![1, 2],
                ..Default::default()
            },
        );
        app.show.faders.set_fader(
            1,
            Fader {
                index: 1,
                fader_type: FaderType::Effect,
                target_id: Some(1),
                text: "FX 1 Rate".into(),
                level: 1.0,
                effect_mode: EffectFaderMode::Rate,
                modifier_only: true,
                effect_channels: vec![1, 2],
                ..Default::default()
            },
        );

        // Moving modifier alone does not start the effect
        app.sync_effect_fader(1, 1);
        assert!(!app.effects.is_running(1));

        // Moving primary starts effect with composed (rate_scale = 4.0, size_scale = 0.8)
        app.sync_effect_fader(1, 0);
        assert!(app.effects.is_running(1));
        let inst = &app.effects.active_instances()[0].instance;
        assert!((inst.rate_scale - 4.0).abs() < 1e-5);
        assert!((inst.size_scale - 0.8).abs() < 1e-5);

        // Dropping primary to 0 stops the effect
        if let Some(f) = app
            .show
            .faders
            .pages
            .get_mut(&1)
            .and_then(|p| p.get_mut(&0))
        {
            f.level = 0.0;
        }
        app.sync_effect_fader(1, 0);
        assert!(!app.effects.is_running(1));
    }

    #[test]
    fn sync_cue_effects_applies_channels_scales_and_stopped_effects() {
        use olc_show::{Cue, Sequence, Step};

        let mut app = CoreApp::default();
        app.show.effects.insert(olc_show::EffectDefinition {
            number: 1,
            label: "Fx 1".into(),
            layers: Vec::new(),
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 2.0,
            bpm: None,
            direction: olc_show::DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: olc_show::EffectEnvelopeMode::Immediate,
        });
        app.effects.start_with_envelope(2, vec![1], 0.0, false);
        assert!(app.effects.is_running(2));

        let mut cue = Cue::new(1, 1.0, "Cue 1");
        cue.effect_refs.push(1);
        cue.effect_channels.insert(1, vec![10, 11]);
        cue.effect_scales.insert(1, (1.5, 2.0));
        cue.stopped_effects.push(2);

        let mut seq = Sequence::new(1, "Seq 1");
        seq.insert_step(Step::new(cue, 0.0, 0.0));
        app.show.sequences.insert(1, seq);

        app.sync_cue_effects(1, 1.0);
        app.tick(0.05);

        assert!(!app.effects.is_running(2));
        assert!(app.effects.is_running(1));
        let inst = &app.effects.active_instances()[0].instance;
        assert_eq!(inst.channels, vec![10, 11]);
        assert!((inst.size_scale - 1.5).abs() < 1e-5);
        assert!((inst.rate_scale - 2.0).abs() < 1e-5);
    }

    #[test]
    fn effect_fader_in_rate_mode_freezes_at_zero_instead_of_stopping() {
        let mut app = CoreApp::default();
        app.show.effects.insert(olc_show::EffectDefinition {
            number: 1,
            label: "Sin".into(),
            layers: Vec::new(),
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 2.0,
            bpm: None,
            direction: olc_show::DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: olc_show::EffectEnvelopeMode::Immediate,
        });
        app.start_effect(1, vec![1]);
        app.show.faders.set_fader(
            1,
            olc_show::Fader {
                index: 1,
                fader_type: olc_show::FaderType::Effect,
                target_id: Some(1),
                effect_mode: olc_show::EffectFaderMode::Rate,
                level: 0.0,
                ..Default::default()
            },
        );
        app.sync_effect_fader(1, 1);
        assert!(
            app.effects.is_running(1),
            "rate fader at 0 must freeze, not stop"
        );
        assert!((app.effects.active_instances()[0].instance.rate_scale - 0.0).abs() < 1e-5);
    }

    #[test]
    fn core_app_pause_toggles_and_tick_syncs_multiple_sequences() {
        let mut app = CoreApp::default();
        app.show.effects.insert(olc_show::EffectDefinition {
            number: 1,
            label: "Fx1".into(),
            layers: Vec::new(),
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 1.0,
            bpm: None,
            direction: olc_show::DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: olc_show::EffectEnvelopeMode::Immediate,
        });
        app.show.effects.insert(olc_show::EffectDefinition {
            number: 2,
            label: "Fx2".into(),
            layers: Vec::new(),
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 1.0,
            bpm: None,
            direction: olc_show::DistributeDirection::Forward,
            groups: 0,
            blocks: 1,
            wings: 1,
            envelope_mode: olc_show::EffectEnvelopeMode::Immediate,
        });

        let mut seq1 = olc_show::Sequence::new(1, "Seq 1");
        let mut s1_1 = olc_show::Step::new(olc_show::Cue::new(1, 1.0, "Q1"), 4.0, 4.0);
        s1_1.cue.channels.insert(1, 1.0);
        s1_1.follow = Some(0.1);
        let mut s1_2 = olc_show::Step::new(olc_show::Cue::new(1, 2.0, "Q2"), 0.0, 0.0);
        s1_2.cue.channels.insert(1, 1.0);
        s1_2.cue.effect_refs.push(1);
        seq1.insert_step(s1_1);
        seq1.insert_step(s1_2);

        let mut seq2 = olc_show::Sequence::new(2, "Seq 2");
        let mut s2_1 = olc_show::Step::new(olc_show::Cue::new(2, 1.0, "Q1"), 4.0, 4.0);
        s2_1.cue.channels.insert(2, 1.0);
        s2_1.follow = Some(0.1);
        let mut s2_2 = olc_show::Step::new(olc_show::Cue::new(2, 2.0, "Q2"), 1.0, 1.0);
        s2_2.cue.channels.insert(2, 1.0);
        s2_2.cue.effect_refs.push(2);
        seq2.insert_step(s2_1);
        seq2.insert_step(s2_2);

        app.show.sequences.insert(1, seq1);
        app.show.sequences.insert(2, seq2);

        app.go(Some(1));
        app.go(Some(2));
        app.pause(Some(1));
        assert_eq!(
            app.runners[&1].status(),
            crate::playback::RunnerStatus::Paused
        );
        app.pause(Some(1));
        assert_eq!(
            app.runners[&1].status(),
            crate::playback::RunnerStatus::Running
        );

        app.tick(0.15);
        assert!(app.effects.is_running(1), "seq 1 effect must sync");
        assert!(app.effects.is_running(2), "seq 2 effect must sync");
    }
}
