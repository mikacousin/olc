//! Command execution against [`CoreApp`] with reversible undo/redo actions.

use std::collections::HashSet;

use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, LightingDevice};
use olc_show::{Cue, CuePart, Group, Lightshow, Sequence, Step};
use thiserror::Error;

use crate::app::CoreApp;
use crate::commandline::lexer::LexerError;
use crate::commandline::parser::{
    Command, LabelTargetKind, LevelSpec, ParseError, SelectionExpr, SelectionFilter, SelectionOp,
    SelectionTerm, parse_command,
};
use crate::history::HistoryAction;
use crate::tracking::TrackingEngine;
use crate::update_preview::apply_update;

/// Summary returned after executing a command on [`CoreApp`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandOutcome {
    pub status_message: String,
    pub changed: bool,
}

/// Error returned when lexing, parsing, or executing a command fails.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CommandError {
    #[error("{0}")]
    Lex(#[from] LexerError),
    #[error("{0}")]
    Parse(#[from] ParseError),
    #[error("{0}")]
    Execution(String),
}

/// Parse and execute `input` against `app`.
pub fn execute_command(app: &mut CoreApp, input: &str) -> Result<CommandOutcome, CommandError> {
    let cmd = parse_command(input)?;
    match cmd {
        Command::Select(expr) => {
            let channels = resolve_selection(app, &expr)?;
            app.selection.select(channels.iter().copied());
            Ok(CommandOutcome {
                status_message: format!("Selected {} channel(s)", app.selection.len()),
                changed: false,
            })
        }
        Command::SetLevel { selection, level } => {
            let targets = resolve_or_current_selection(app, selection.as_ref())?;
            if let Some(expr) = selection {
                let resolved = resolve_selection(app, &expr)?;
                app.selection.select(resolved);
            }
            for &ch in &targets {
                let current = app.live.intensity(ch).unwrap_or(0.0);
                let next = apply_level_spec(current, level);
                app.live.set_intensity(ch, next);
            }
            Ok(CommandOutcome {
                status_message: format!("Set intensity on {} channel(s)", targets.len()),
                changed: !targets.is_empty(),
            })
        }
        Command::SetAttribute {
            selection,
            attr,
            value,
        } => {
            let targets = resolve_or_current_selection(app, selection.as_ref())?;
            if let Some(expr) = selection {
                let resolved = resolve_selection(app, &expr)?;
                app.selection.select(resolved);
            }
            for &ch in &targets {
                app.live.set_attr(ch, attr.clone(), value);
            }
            Ok(CommandOutcome {
                status_message: format!("Set {attr} on {} channel(s)", targets.len()),
                changed: !targets.is_empty(),
            })
        }
        Command::RecordCue {
            sequence,
            cue,
            part,
            time_in,
            time_out,
            delay_in,
            follow,
            wait,
            link,
            cue_only: _,
            label,
        } => {
            let seq_id = sequence.unwrap_or(app.active_sequence);
            let output = app.arbitrate();
            let mut new_cue = Cue::new(seq_id, cue, label.unwrap_or_else(|| format!("Cue {cue}")));
            for (ch, lvl) in output.channels {
                if lvl > 0.0 {
                    new_cue.channels.insert(ch, lvl);
                }
            }
            for (ch, attrs) in output.attributes {
                if !attrs.is_empty() {
                    new_cue.device_values.insert(ch, attrs);
                }
            }
            let t_in = time_in.unwrap_or(3.0);
            let t_out = time_out.unwrap_or(t_in);
            if let Some(p_num) = part {
                new_cue.parts.push(CuePart {
                    part_number: p_num,
                    label: format!("Part {p_num}"),
                    time_in: t_in,
                    time_out: t_out,
                    delay_in: delay_in.unwrap_or(0.0),
                    delay_out: delay_in.unwrap_or(0.0),
                    ..Default::default()
                });
            }
            let mut step = Step::new(new_cue, t_in, t_out);
            if let Some(d) = delay_in {
                step.delay_in = d;
                step.delay_out = d;
            }
            step.follow = follow;
            step.wait = wait;
            step.link = link;
            app.record_history(Box::new(RecordCueAction {
                seq_id,
                step,
                previous: None,
            }));
            Ok(CommandOutcome {
                status_message: format!("Recorded Sequence {seq_id} Cue {cue}"),
                changed: true,
            })
        }
        Command::UpdateCue {
            sequence,
            cue,
            cue_only,
        } => {
            if sequence.is_none() && cue.is_none() {
                let msg = apply_update(app, if cue_only { Some(true) } else { None })?;
                return Ok(CommandOutcome {
                    status_message: msg,
                    changed: true,
                });
            }
            let seq_id = sequence.unwrap_or(app.active_sequence);
            let target_cue = cue.or_else(|| {
                let seq = app.show.sequences.get(&seq_id)?;
                app.runners
                    .get(&seq_id)
                    .and_then(|r| r.current_cue_number(seq))
            });
            let Some(cue_num) = target_cue else {
                return Err(CommandError::Execution(
                    "no target cue specified or active for UPDATE".into(),
                ));
            };
            let existing = app
                .show
                .sequences
                .get(&seq_id)
                .and_then(|s| s.find_cue(cue_num))
                .cloned()
                .ok_or_else(|| {
                    CommandError::Execution(format!("Cue {cue_num} not found in Sequence {seq_id}"))
                })?;

            let prev_resolved = app
                .show
                .sequences
                .get(&seq_id)
                .map(|s| TrackingEngine::resolve(s, cue_num));
            let mut updated = existing.clone();
            for (&ch, &lvl) in app.live.intensities() {
                updated.cue.channels.insert(ch, lvl);
            }
            for (&ch, attrs) in app.live.attributes() {
                let entry = updated.cue.device_values.entry(ch).or_default();
                for (k, &v) in attrs {
                    entry.insert(k.clone(), v);
                }
            }
            app.record_history(Box::new(RecordCueAction {
                seq_id,
                step: updated,
                previous: Some(existing),
            }));
            if (cue_only || app.edit_context.cue_only)
                && let (Some(seq), Some(prev_res)) =
                    (app.show.sequences.get_mut(&seq_id), prev_resolved.as_ref())
            {
                TrackingEngine::apply_cue_only(seq, cue_num, prev_res);
            }
            Ok(CommandOutcome {
                status_message: format!("Updated Sequence {seq_id} Cue {cue_num}"),
                changed: true,
            })
        }
        Command::DeleteCue { sequence, cue } => {
            let seq_id = sequence.unwrap_or(app.active_sequence);
            let exists = app
                .show
                .sequences
                .get(&seq_id)
                .and_then(|s| s.find_cue(cue))
                .is_some();
            if !exists {
                return Err(CommandError::Execution(format!(
                    "Cue {cue} not found in Sequence {seq_id}"
                )));
            }
            app.record_history(Box::new(DeleteCueAction {
                seq_id,
                cue_number: cue,
                removed: None,
            }));
            Ok(CommandOutcome {
                status_message: format!("Deleted Sequence {seq_id} Cue {cue}"),
                changed: true,
            })
        }
        Command::BlockCue {
            sequence,
            cue,
            blocked,
        } => {
            let seq_id = sequence.unwrap_or(app.active_sequence);
            let prev = app
                .show
                .sequences
                .get(&seq_id)
                .and_then(|s| s.find_cue(cue))
                .map(|s| s.cue.is_block)
                .ok_or_else(|| {
                    CommandError::Execution(format!("Cue {cue} not found in Sequence {seq_id}"))
                })?;
            app.record_history(Box::new(BlockCueAction {
                seq_id,
                cue_number: cue,
                blocked,
                prev_blocked: prev,
            }));
            let verb = if blocked { "Blocked" } else { "Unblocked" };
            Ok(CommandOutcome {
                status_message: format!("{verb} Sequence {seq_id} Cue {cue}"),
                changed: true,
            })
        }
        Command::RecordGroup { group, label } => {
            let channels = app.selection.as_slice().to_vec();
            let text = label.unwrap_or_else(|| format!("Group {group}"));
            app.record_history(Box::new(RecordGroupAction {
                group: Group {
                    index: group,
                    text,
                    channels,
                },
                previous: None,
            }));
            Ok(CommandOutcome {
                status_message: format!("Recorded Group {group}"),
                changed: true,
            })
        }
        Command::LabelTarget { target, text } => match target {
            LabelTargetKind::Cue { sequence, cue } => {
                let seq_id = sequence.unwrap_or(app.active_sequence);
                let prev = app
                    .show
                    .sequences
                    .get(&seq_id)
                    .and_then(|s| s.find_cue(cue))
                    .map(|s| s.cue.text.clone())
                    .ok_or_else(|| {
                        CommandError::Execution(format!("Cue {cue} not found in Sequence {seq_id}"))
                    })?;
                app.record_history(Box::new(LabelCueAction {
                    seq_id,
                    cue_number: cue,
                    new_text: text.clone(),
                    prev_text: prev,
                }));
                Ok(CommandOutcome {
                    status_message: format!("Labeled Cue {cue} as \"{text}\""),
                    changed: true,
                })
            }
            LabelTargetKind::Sequence(seq_id) => {
                let prev = app
                    .show
                    .sequences
                    .get(&seq_id)
                    .map(|s| s.text.clone())
                    .ok_or_else(|| {
                        CommandError::Execution(format!("Sequence {seq_id} not found"))
                    })?;
                app.record_history(Box::new(LabelSequenceAction {
                    seq_id,
                    new_text: text.clone(),
                    prev_text: prev,
                }));
                Ok(CommandOutcome {
                    status_message: format!("Labeled Sequence {seq_id} as \"{text}\""),
                    changed: true,
                })
            }
            LabelTargetKind::Group(group_id) => {
                let prev = app
                    .show
                    .groups
                    .get(group_id)
                    .map(|g| g.text.clone())
                    .ok_or_else(|| {
                        CommandError::Execution(format!("Group {group_id} not found"))
                    })?;
                app.record_history(Box::new(LabelGroupAction {
                    group_id,
                    new_text: text.clone(),
                    prev_text: prev,
                }));
                Ok(CommandOutcome {
                    status_message: format!("Labeled Group {group_id} as \"{text}\""),
                    changed: true,
                })
            }
        },
        Command::Go { sequence } => {
            let cue = app.go(sequence);
            Ok(CommandOutcome {
                status_message: match cue {
                    Some(c) => format!("Go Cue {c}"),
                    None => "No next cue".into(),
                },
                changed: cue.is_some(),
            })
        }
        Command::Back { sequence } => {
            let cue = app.back(sequence);
            Ok(CommandOutcome {
                status_message: match cue {
                    Some(c) => format!("Back to Cue {c}"),
                    None => "No previous cue".into(),
                },
                changed: cue.is_some(),
            })
        }
        Command::Pause { sequence } => {
            app.pause(sequence);
            Ok(CommandOutcome {
                status_message: "Paused playback".into(),
                changed: true,
            })
        }
        Command::Goto { sequence, cue } => {
            let reached = app
                .goto(sequence, cue)
                .ok_or_else(|| CommandError::Execution(format!("Cue {cue} not found")))?;
            Ok(CommandOutcome {
                status_message: format!("Goto Cue {reached}"),
                changed: true,
            })
        }
        Command::Park { selection, level } => {
            let targets = resolve_or_current_selection(app, selection.as_ref())?;
            let current_out = app.arbitrate();
            for &ch in &targets {
                let base = current_out.channels.get(&ch).copied().unwrap_or(0.0);
                let lvl = match level {
                    Some(spec) => apply_level_spec(base, spec),
                    None => base,
                };
                app.show.park.park_channel(ch, lvl);
            }
            Ok(CommandOutcome {
                status_message: format!("Parked {} channel(s)", targets.len()),
                changed: !targets.is_empty(),
            })
        }
        Command::Unpark { selection } => {
            let targets = resolve_or_current_selection(app, selection.as_ref())?;
            for &ch in &targets {
                app.show.park.unpark_channel(ch);
            }
            Ok(CommandOutcome {
                status_message: format!("Unparked {} channel(s)", targets.len()),
                changed: !targets.is_empty(),
            })
        }
        Command::Sneak { selection, time } => {
            let mut targets = resolve_or_current_selection(app, selection.as_ref())?;
            if targets.is_empty() {
                targets = app.live.intensities().keys().copied().collect();
            }
            if let Some(dur) = time.filter(|&d| d > 0.0) {
                let items: Vec<(u32, f32, f32)> = targets
                    .iter()
                    .map(|&ch| (ch, app.live.intensity(ch).unwrap_or(0.0), 0.0))
                    .collect();
                app.sneak.start(&items, dur);
                Ok(CommandOutcome {
                    status_message: format!("Sneaking {} channel(s) over {dur}s", targets.len()),
                    changed: !targets.is_empty(),
                })
            } else {
                for &ch in &targets {
                    app.live.clear_channel(ch);
                }
                Ok(CommandOutcome {
                    status_message: format!("Sneaked {} channel(s)", targets.len()),
                    changed: !targets.is_empty(),
                })
            }
        }
        Command::Live => {
            app.edit_context.enter_live();
            app.check.stop();
            Ok(CommandOutcome {
                status_message: "Switched to LIVE mode".into(),
                changed: false,
            })
        }
        Command::Blind { sequence, cue } => {
            let seq_id = sequence.unwrap_or(app.active_sequence);
            let target_cue = cue
                .or_else(|| {
                    app.show
                        .sequences
                        .get(&seq_id)
                        .and_then(|s| s.steps.first().map(|st| st.cue.number))
                })
                .unwrap_or(1.0);
            app.edit_context.enter_blind_cue(seq_id, target_cue);
            Ok(CommandOutcome {
                status_message: format!("Entered BLIND Seq {seq_id} Cue {target_cue}"),
                changed: false,
            })
        }
        Command::CheckChannel { channel, level } => {
            let lvl = level.unwrap_or(0.75);
            app.check.start_channel(channel, lvl);
            app.selection.select([channel]);
            Ok(CommandOutcome {
                status_message: format!("Channel Check #{channel} @ {}%", (lvl * 100.0).round()),
                changed: true,
            })
        }
        Command::CheckAddress {
            universe,
            address,
            level,
        } => {
            let lvl = level.unwrap_or(0.75);
            app.check.start_address(universe, address, lvl);
            Ok(CommandOutcome {
                status_message: format!(
                    "Address Check {universe}/{address} @ {}%",
                    (lvl * 100.0).round()
                ),
                changed: true,
            })
        }
        Command::Next => {
            if let Some(mode) = app.check.step_next() {
                return Ok(CommandOutcome {
                    status_message: format!(
                        "Check -> {}",
                        app.check.badge_label().unwrap_or_default()
                    ),
                    changed: !matches!(mode, crate::check::CheckMode::Address { .. }) || true,
                });
            }
            let avail = app.available_channels();
            app.selection.next(&avail);
            Ok(CommandOutcome {
                status_message: format!("Next -> {:?}", app.selection.as_slice()),
                changed: false,
            })
        }
        Command::Last => {
            if app.check.prev().is_some() {
                return Ok(CommandOutcome {
                    status_message: format!(
                        "Check -> {}",
                        app.check.badge_label().unwrap_or_default()
                    ),
                    changed: true,
                });
            }
            let avail = app.available_channels();
            app.selection.last(&avail);
            Ok(CommandOutcome {
                status_message: format!("Last -> {:?}", app.selection.as_slice()),
                changed: false,
            })
        }
        Command::Highlight => {
            app.highlight = !app.highlight;
            Ok(CommandOutcome {
                status_message: if app.highlight {
                    "Highlight ON".into()
                } else {
                    "Highlight OFF".into()
                },
                changed: true,
            })
        }
        Command::RemDim => {
            let selected: HashSet<u32> = app.selection.as_slice().iter().copied().collect();
            let mut count = 0usize;
            for ch in app.available_channels() {
                if !selected.contains(&ch) {
                    app.live.set_intensity(ch, 0.0);
                    count += 1;
                }
            }
            Ok(CommandOutcome {
                status_message: format!("RemDim applied to {count} channel(s)"),
                changed: count > 0,
            })
        }
        Command::SetMib { enabled } => {
            let seq = app
                .show
                .sequences
                .entry(app.active_sequence)
                .or_insert_with(|| Sequence::new(app.active_sequence, "Main"));
            let next = enabled.unwrap_or(!seq.mib_enabled);
            seq.mib_enabled = next;
            Ok(CommandOutcome {
                status_message: format!(
                    "Sequence {} MIB {}",
                    app.active_sequence,
                    if next { "ON" } else { "OFF" }
                ),
                changed: true,
            })
        }
        Command::Clear => {
            app.selection.clear();
            app.live.clear_all();
            app.check.stop();
            app.highlight = false;
            Ok(CommandOutcome {
                status_message: "Cleared selection, live programmer, check, and highlight".into(),
                changed: true,
            })
        }
        Command::Patch {
            channel,
            universe,
            address,
        } => {
            let addr = DmxAddress::new(universe, address)
                .map_err(|e| CommandError::Execution(e.to_string()))?;
            let def = dimmer_definition();
            let device = LightingDevice::from_definition(
                channel,
                format!("Dimmer {channel}"),
                &def,
                None,
                Some(addr),
            )
            .map_err(|e| CommandError::Execution(e.to_string()))?;
            let previous = app.show.patch.get(channel).cloned();
            app.show
                .patch
                .add_device(device.clone())
                .map_err(|e| CommandError::Execution(e.to_string()))?;
            app.push_executed_history(Box::new(PatchDeviceAction { device, previous }));
            Ok(CommandOutcome {
                status_message: format!("Patched channel {channel} to {universe}/{address}"),
                changed: true,
            })
        }
        Command::Unpatch { channel } => {
            if app.show.patch.get(channel).is_none() {
                return Err(CommandError::Execution(format!(
                    "Channel {channel} is not patched"
                )));
            }
            app.record_history(Box::new(UnpatchDeviceAction {
                channel,
                removed: None,
            }));
            Ok(CommandOutcome {
                status_message: format!("Unpatched channel {channel}"),
                changed: true,
            })
        }
        Command::StartEffect { selection, effect } => {
            if app.show.effects.get(effect).is_none() {
                return Err(CommandError::Execution(format!(
                    "Effect {effect} not found"
                )));
            }
            let mut targets = resolve_or_current_selection(app, selection.as_ref())?;
            if targets.is_empty() {
                targets = app.available_channels();
            }
            if targets.is_empty() {
                return Err(CommandError::Execution(
                    "Select channels before starting an effect".into(),
                ));
            }
            app.start_effect(effect, targets.clone());
            Ok(CommandOutcome {
                status_message: format!("Started Effect {effect} on {} channel(s)", targets.len()),
                changed: true,
            })
        }
        Command::StopEffect { effect } => match effect {
            Some(id) => {
                let stopped = app.stop_effect(id);
                Ok(CommandOutcome {
                    status_message: if stopped {
                        format!("Stopped Effect {id}")
                    } else {
                        format!("Effect {id} was not running")
                    },
                    changed: stopped,
                })
            }
            None => {
                let had = app.effects.has_active();
                app.stop_all_effects();
                Ok(CommandOutcome {
                    status_message: "Stopped all effects".into(),
                    changed: had,
                })
            }
        },
    }
}

fn resolve_or_current_selection(
    app: &CoreApp,
    selection: Option<&SelectionExpr>,
) -> Result<Vec<u32>, CommandError> {
    match selection {
        Some(expr) => resolve_selection(app, expr),
        None => Ok(app.selection.as_slice().to_vec()),
    }
}

fn resolve_selection(app: &CoreApp, expr: &SelectionExpr) -> Result<Vec<u32>, CommandError> {
    let mut channels = Vec::new();
    let mut seen = HashSet::new();

    for op in &expr.ops {
        match op {
            SelectionOp::Add(term) => {
                for ch in expand_term(app, term)? {
                    if seen.insert(ch) {
                        channels.push(ch);
                    }
                }
            }
            SelectionOp::Subtract(term) => {
                let to_remove: HashSet<u32> = expand_term(app, term)?.into_iter().collect();
                channels.retain(|ch| !to_remove.contains(ch));
                seen.retain(|ch| !to_remove.contains(ch));
            }
        }
    }

    if let Some(filter) = expr.filter {
        let mut idx = 0usize;
        channels.retain(|_| {
            let keep = match filter {
                SelectionFilter::Odd => idx % 2 == 0,
                SelectionFilter::Even => idx % 2 == 1,
            };
            idx += 1;
            keep
        });
    }

    Ok(channels)
}

fn expand_term(app: &CoreApp, term: &SelectionTerm) -> Result<Vec<u32>, CommandError> {
    match term {
        SelectionTerm::Single(ch) => Ok(vec![*ch]),
        SelectionTerm::Range(start, end) => {
            if start <= end {
                Ok((*start..=*end).collect())
            } else {
                Ok((*end..=*start).rev().collect())
            }
        }
        SelectionTerm::Group(group_id) => app
            .show
            .groups
            .get(*group_id)
            .map(|g| g.channels.clone())
            .ok_or_else(|| CommandError::Execution(format!("Group {group_id} not found"))),
        SelectionTerm::All => Ok(app.available_channels()),
    }
}

fn apply_level_spec(current: f32, spec: LevelSpec) -> f32 {
    match spec {
        LevelSpec::Percent(pct) => (pct / 100.0).clamp(0.0, 1.0),
        LevelSpec::Full => 1.0,
        LevelSpec::Out => 0.0,
        LevelSpec::Plus(delta) => (current + delta / 100.0).clamp(0.0, 1.0),
        LevelSpec::Minus(delta) => (current - delta / 100.0).clamp(0.0, 1.0),
    }
}

struct RecordCueAction {
    seq_id: u32,
    step: Step,
    previous: Option<Step>,
}

impl HistoryAction<Lightshow> for RecordCueAction {
    fn description(&self) -> &str {
        "Record Cue"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        let seq = state
            .sequences
            .entry(self.seq_id)
            .or_insert_with(|| Sequence::new(self.seq_id, format!("Sequence {}", self.seq_id)));
        if self.previous.is_none() {
            self.previous = seq.find_cue(self.step.cue.number).cloned();
        }
        seq.insert_step(self.step.clone());
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id) {
            if let Some(prev) = &self.previous {
                seq.insert_step(prev.clone());
            } else {
                seq.remove_cue(self.step.cue.number);
            }
        }
    }
}

struct DeleteCueAction {
    seq_id: u32,
    cue_number: f64,
    removed: Option<Step>,
}

impl HistoryAction<Lightshow> for DeleteCueAction {
    fn description(&self) -> &str {
        "Delete Cue"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id) {
            if self.removed.is_none() {
                self.removed = seq.find_cue(self.cue_number).cloned();
            }
            seq.remove_cue(self.cue_number);
        }
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(step) = &self.removed
            && let Some(seq) = state.sequences.get_mut(&self.seq_id)
        {
            seq.insert_step(step.clone());
        }
    }
}

struct BlockCueAction {
    seq_id: u32,
    cue_number: f64,
    blocked: bool,
    prev_blocked: bool,
}

impl HistoryAction<Lightshow> for BlockCueAction {
    fn description(&self) -> &str {
        "Toggle Cue Block"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id) {
            seq.set_block(self.cue_number, self.blocked);
        }
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id) {
            seq.set_block(self.cue_number, self.prev_blocked);
        }
    }
}

struct RecordGroupAction {
    group: Group,
    previous: Option<Group>,
}

impl HistoryAction<Lightshow> for RecordGroupAction {
    fn description(&self) -> &str {
        "Record Group"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        self.previous = state.groups.insert(self.group.clone());
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(prev) = &self.previous {
            state.groups.insert(prev.clone());
        } else {
            state.groups.remove(self.group.index);
        }
    }
}

struct LabelCueAction {
    seq_id: u32,
    cue_number: f64,
    new_text: String,
    prev_text: String,
}

impl HistoryAction<Lightshow> for LabelCueAction {
    fn description(&self) -> &str {
        "Label Cue"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id)
            && let Some(step) = seq
                .steps
                .iter_mut()
                .find(|s| (s.cue.number - self.cue_number).abs() < 1e-6)
        {
            step.cue.text.clone_from(&self.new_text);
        }
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id)
            && let Some(step) = seq
                .steps
                .iter_mut()
                .find(|s| (s.cue.number - self.cue_number).abs() < 1e-6)
        {
            step.cue.text.clone_from(&self.prev_text);
        }
    }
}

struct LabelSequenceAction {
    seq_id: u32,
    new_text: String,
    prev_text: String,
}

impl HistoryAction<Lightshow> for LabelSequenceAction {
    fn description(&self) -> &str {
        "Label Sequence"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id) {
            seq.text.clone_from(&self.new_text);
        }
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(seq) = state.sequences.get_mut(&self.seq_id) {
            seq.text.clone_from(&self.prev_text);
        }
    }
}

struct LabelGroupAction {
    group_id: u32,
    new_text: String,
    prev_text: String,
}

impl HistoryAction<Lightshow> for LabelGroupAction {
    fn description(&self) -> &str {
        "Label Group"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        if let Some(group) = state.groups.get_mut(self.group_id) {
            group.text.clone_from(&self.new_text);
        }
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(group) = state.groups.get_mut(self.group_id) {
            group.text.clone_from(&self.prev_text);
        }
    }
}

struct PatchDeviceAction {
    device: LightingDevice,
    previous: Option<LightingDevice>,
}

impl HistoryAction<Lightshow> for PatchDeviceAction {
    fn description(&self) -> &str {
        "Patch Channel"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        let _ = state.patch.add_device(self.device.clone());
    }

    fn undo(&mut self, state: &mut Lightshow) {
        state.patch.remove_device(self.device.id);
        if let Some(prev) = &self.previous {
            let _ = state.patch.add_device(prev.clone());
        }
    }
}

struct UnpatchDeviceAction {
    channel: u32,
    removed: Option<LightingDevice>,
}

impl HistoryAction<Lightshow> for UnpatchDeviceAction {
    fn description(&self) -> &str {
        "Unpatch Channel"
    }

    fn execute(&mut self, state: &mut Lightshow) {
        self.removed = state.patch.remove_device(self.channel);
    }

    fn undo(&mut self, state: &mut Lightshow) {
        if let Some(dev) = &self.removed {
            let _ = state.patch.add_device(dev.clone());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn executes_selection_groups_patch_and_attributes() {
        let mut app = CoreApp::default();

        app.execute("1 PATCH 1 / 1").expect("patch 1");
        app.execute("2 PATCH 1 / 2").expect("patch 2");
        assert!(app.execute("3 PATCH 1 / 1").is_err());

        app.execute("ALL AT 50").expect("all at 50");
        assert_eq!(app.selection.as_slice(), &[1, 2]);
        assert!((app.live.intensity(1).unwrap_or(0.0) - 0.5).abs() < 1e-5);

        app.execute("AT + 25").expect("relative plus");
        assert!((app.live.intensity(2).unwrap_or(0.0) - 0.75).abs() < 1e-5);

        app.execute("RECORD GROUP 1 LABEL Wash")
            .expect("record group");
        app.execute("CLEAR").expect("clear");
        app.execute("GROUP 1 FULL").expect("group full");
        assert_eq!(app.live.intensity(1), Some(1.0));
        assert_eq!(app.live.intensity(2), Some(1.0));

        app.execute("1 PAN 50").expect("set pan");
        assert_eq!(app.live.attr(1, "pan"), Some(0.5));

        app.execute("1 SNEAK").expect("sneak ch 1");
        assert!(!app.live.has_manual(1));
        assert!(app.live.has_manual(2));

        app.execute("1 UNPATCH").expect("unpatch 1");
        assert!(app.show.patch.get(1).is_none());
        app.undo();
        assert!(app.show.patch.get(1).is_some());

        app.show.effects.insert(olc_show::EffectDefinition {
            number: 1,
            label: "Pulse".into(),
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
        app.execute("1 THRU 2 EFFECT 1").expect("start fx 1");
        assert!(app.effects.is_running(1));
        app.execute("STOP EFFECT 1").expect("stop fx 1");
        assert!(!app.effects.is_running(1));
    }
}
