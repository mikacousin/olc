//! Command execution against [`CoreApp`] with reversible undo/redo actions.

use std::collections::HashSet;

use olc_devices::builtin::dimmer_definition;
use olc_devices::{DmxAddress, LightingDevice};
use olc_show::{
    Cue, CuePart, Fader, FaderFlags, FaderType, Group, Lightshow, Palette, PaletteCategory,
    Sequence, Step,
};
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
        Command::StartEffect {
            selection,
            effect,
            rate,
            size,
            groups,
            blocks,
            wings,
        } => {
            if let Some(def) = app.show.effects.get_mut(effect) {
                if let Some(g) = groups {
                    def.groups = g.max(1);
                }
                if let Some(b) = blocks {
                    def.blocks = b.max(1);
                }
                if let Some(w) = wings {
                    def.wings = w.max(1);
                }
                if let Some(r) = rate
                    && r > 0.0
                {
                    def.cycle_time = (4.0 / r).max(0.05);
                }
                if let Some(s) = size {
                    let norm_s = if s > 1.0 { s / 100.0 } else { s }.clamp(0.0, 2.0);
                    for layer in &mut def.layers {
                        layer.size = norm_s;
                    }
                }
            } else {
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
        Command::RecordOnlyCue {
            sequence,
            cue,
            time_in,
            time_out,
            label,
        } => {
            let seq_id = sequence.unwrap_or(app.active_sequence);
            let mut recorded_cue = Cue::new(
                seq_id,
                cue,
                label.clone().unwrap_or_else(|| format!("Cue {cue}")),
            );
            for (&ch, &lvl) in app.live.intensities() {
                recorded_cue.channels.insert(ch, lvl);
            }
            for (ch, attrs) in app.live.attributes() {
                if !attrs.is_empty() {
                    recorded_cue.device_values.insert(*ch, attrs.clone());
                }
            }
            let prev_seq = app.show.sequences.get(&seq_id).cloned();
            let mut next_seq = prev_seq
                .clone()
                .unwrap_or_else(|| Sequence::new(seq_id, "Main"));
            let step = Step::new(
                recorded_cue,
                time_in.unwrap_or(3.0),
                time_out.unwrap_or(time_in.unwrap_or(3.0)),
            );
            next_seq.insert_step(step);
            app.record_history(Box::new(ReplaceSequenceAction {
                label: format!("Record Only Cue {cue}"),
                seq_id,
                next_seq,
                prev_seq,
            }));
            Ok(CommandOutcome {
                status_message: format!("Recorded Only Cue {cue} (manual values)"),
                changed: true,
            })
        }
        Command::CopyCue { from, to } => {
            let seq_id = app.active_sequence;
            let Some(prev_seq) = app.show.sequences.get(&seq_id).cloned() else {
                return Err(CommandError::Execution(format!(
                    "Sequence {seq_id} not found"
                )));
            };
            let Some(src_step) = prev_seq.find_cue(from).cloned() else {
                return Err(CommandError::Execution(format!("Cue {from} not found")));
            };
            let mut next_seq = prev_seq.clone();
            let mut copied = src_step;
            copied.cue.number = to;
            next_seq.insert_step(copied);
            app.record_history(Box::new(ReplaceSequenceAction {
                label: format!("Copy Cue {from} to {to}"),
                seq_id,
                next_seq,
                prev_seq: Some(prev_seq),
            }));
            Ok(CommandOutcome {
                status_message: format!("Copied Cue {from} to {to}"),
                changed: true,
            })
        }
        Command::MoveCue { from, to } => {
            let seq_id = app.active_sequence;
            let Some(prev_seq) = app.show.sequences.get(&seq_id).cloned() else {
                return Err(CommandError::Execution(format!(
                    "Sequence {seq_id} not found"
                )));
            };
            let Some(src_step) = prev_seq.find_cue(from).cloned() else {
                return Err(CommandError::Execution(format!("Cue {from} not found")));
            };
            let mut next_seq = prev_seq.clone();
            next_seq.remove_cue(from);
            let mut moved = src_step;
            moved.cue.number = to;
            next_seq.insert_step(moved);
            app.record_history(Box::new(ReplaceSequenceAction {
                label: format!("Move Cue {from} to {to}"),
                seq_id,
                next_seq,
                prev_seq: Some(prev_seq),
            }));
            Ok(CommandOutcome {
                status_message: format!("Moved Cue {from} to {to}"),
                changed: true,
            })
        }
        Command::CopyGroup { from, to } => {
            let Some(src) = app.show.groups.get(from).cloned() else {
                return Err(CommandError::Execution(format!("Group {from} not found")));
            };
            let mut copied = src;
            copied.index = to;
            let prev = app.show.groups.get(to).cloned();
            app.record_history(Box::new(UpsertGroupAction { next: copied, prev }));
            Ok(CommandOutcome {
                status_message: format!("Copied Group {from} to {to}"),
                changed: true,
            })
        }
        Command::MoveGroup { from, to } => {
            let Some(src) = app.show.groups.get(from).cloned() else {
                return Err(CommandError::Execution(format!("Group {from} not found")));
            };
            let mut moved = src.clone();
            moved.index = to;
            let prev_to = app.show.groups.get(to).cloned();
            app.record_history(Box::new(MoveGroupAction {
                from_group: src,
                next_to: moved,
                prev_to,
            }));
            Ok(CommandOutcome {
                status_message: format!("Moved Group {from} to {to}"),
                changed: true,
            })
        }
        Command::CopyPalette { category, from, to } => {
            let Some(src) = app.show.palettes.get(category, from).cloned() else {
                return Err(CommandError::Execution(format!(
                    "{category:?} Palette {from} not found"
                )));
            };
            let mut copied = src;
            copied.number = to;
            let prev = app.show.palettes.get(category, to).cloned();
            app.record_history(Box::new(UpsertPaletteAction { next: copied, prev }));
            Ok(CommandOutcome {
                status_message: format!("Copied {category:?} {from} to {to}"),
                changed: true,
            })
        }
        Command::MovePalette { category, from, to } => {
            let Some(src) = app.show.palettes.get(category, from).cloned() else {
                return Err(CommandError::Execution(format!(
                    "{category:?} Palette {from} not found"
                )));
            };
            let mut moved = src.clone();
            moved.number = to;
            let prev_to = app.show.palettes.get(category, to).cloned();
            app.record_history(Box::new(MovePaletteAction {
                from_pal: src,
                next_to: moved,
                prev_to,
            }));
            Ok(CommandOutcome {
                status_message: format!("Moved {category:?} {from} to {to}"),
                changed: true,
            })
        }
        Command::FullFull { selection } => {
            let targets = resolve_or_current_selection(app, selection.as_ref())?;
            if let Some(expr) = selection {
                let resolved = resolve_selection(app, &expr)?;
                app.selection.select(resolved);
            }
            for &ch in &targets {
                app.live.set_intensity(ch, 1.0);
            }
            Ok(CommandOutcome {
                status_message: format!("Full Full -> {} channel(s) at 100%", targets.len()),
                changed: !targets.is_empty(),
            })
        }
        Command::OutOut { selection } => {
            let targets = resolve_or_current_selection(app, selection.as_ref())?;
            if let Some(expr) = selection {
                let resolved = resolve_selection(app, &expr)?;
                app.selection.select(resolved);
            }
            for &ch in &targets {
                app.live.clear_channel(ch);
            }
            Ok(CommandOutcome {
                status_message: format!("Out Out -> released {} channel(s)", targets.len()),
                changed: !targets.is_empty(),
            })
        }
        Command::RecordPalette {
            category,
            number,
            mode,
            label,
        } => {
            let mut pal = Palette::new(
                category,
                number,
                label.unwrap_or_else(|| format!("{category:?} {number}")),
            );
            pal.mode = mode;
            let targets: Vec<u32> = if app.selection.is_empty() {
                app.live.intensities().keys().copied().collect()
            } else {
                app.selection.as_slice().to_vec()
            };
            for ch in targets {
                if let Some(lvl) = app.live.intensity(ch)
                    && matches!(
                        category,
                        PaletteCategory::Intensity | PaletteCategory::Preset
                    )
                {
                    pal.channels.insert(ch, lvl);
                }
                if let Some(attrs) = app.live.attributes().get(&ch) {
                    pal.device_values.insert(ch, attrs.clone());
                }
            }
            let prev = app.show.palettes.get(category, number).cloned();
            app.record_history(Box::new(UpsertPaletteAction { next: pal, prev }));
            Ok(CommandOutcome {
                status_message: format!("Recorded {category:?} {number}"),
                changed: true,
            })
        }
        Command::RecallPalette {
            selection,
            category,
            number,
        } => {
            let Some(pal) = app.show.palettes.get(category, number).cloned() else {
                return Err(CommandError::Execution(format!(
                    "{category:?} {number} not found"
                )));
            };
            let targets = if let Some(expr) = selection {
                let resolved = resolve_selection(app, &expr)?;
                app.selection.select(resolved.clone());
                resolved
            } else if !app.selection.is_empty() {
                app.selection.as_slice().to_vec()
            } else {
                pal.channels
                    .keys()
                    .chain(pal.device_values.keys())
                    .copied()
                    .collect()
            };
            for ch in &targets {
                if let Some(&lvl) = pal.channels.get(ch) {
                    app.live.set_intensity(*ch, lvl);
                }
                if let Some(attrs) = pal.device_values.get(ch) {
                    for (k, &v) in attrs {
                        app.live.set_attr(*ch, k, v);
                    }
                }
            }
            Ok(CommandOutcome {
                status_message: format!(
                    "Recalled {category:?} {number} on {} channel(s)",
                    targets.len()
                ),
                changed: !targets.is_empty(),
            })
        }
        Command::SubLevel { number, level } => {
            let slot = number.saturating_sub(1);
            let page = app.show.faders.active_page;
            let current = app
                .show
                .faders
                .get_effective(page, slot)
                .map_or(0.0, |f| f.level);
            let next = apply_level_spec(current, level);
            if let Some(fixed) = app.show.faders.fixed_faders.get_mut(&slot) {
                fixed.level = next;
            } else {
                let map = app.show.faders.pages.entry(page).or_default();
                if let Some(f) = map.get_mut(&slot) {
                    f.level = next;
                } else {
                    map.insert(
                        slot,
                        Fader {
                            index: slot,
                            fader_type: FaderType::None,
                            target_id: None,
                            text: format!("Sub {number}"),
                            level: next,
                            flags: FaderFlags::default(),
                            ..Default::default()
                        },
                    );
                }
            }
            Ok(CommandOutcome {
                status_message: format!("Sub {number} -> {:.0}%", next * 100.0),
                changed: true,
            })
        }
        Command::AssignCurve {
            selection,
            curve_id,
        } => {
            let targets = resolve_or_current_selection(app, selection.as_ref())?;
            let mut count = 0usize;
            for ch in targets {
                if let Some(dev) = app.show.patch.get_mut(ch) {
                    for part in &mut dev.parts {
                        part.curve_id = curve_id as u16;
                    }
                    count += 1;
                }
            }
            Ok(CommandOutcome {
                status_message: format!("Assigned Curve {curve_id} to {count} patched channel(s)"),
                changed: count > 0,
            })
        }
        Command::IndependentLevel { index, level } => {
            let Some(ind) = app.show.independents.get_mut(index) else {
                return Err(CommandError::Execution(format!(
                    "Independent {index} not found"
                )));
            };
            let next = apply_level_spec(ind.level, level);
            ind.level = next;
            Ok(CommandOutcome {
                status_message: format!("Independent {index} -> {:.0}%", next * 100.0),
                changed: true,
            })
        }
        Command::DeletePalette { category, number } => {
            let Some(prev) = app.show.palettes.get(category, number).cloned() else {
                return Err(CommandError::Execution(format!(
                    "{category:?} {number} not found"
                )));
            };
            app.record_history(Box::new(DeletePaletteAction { removed: prev }));
            Ok(CommandOutcome {
                status_message: format!("Deleted {category:?} {number}"),
                changed: true,
            })
        }
        Command::DeleteCuePart {
            sequence,
            cue,
            part,
        } => {
            let seq_id = sequence.unwrap_or(app.active_sequence);
            let Some(prev_seq) = app.show.sequences.get(&seq_id).cloned() else {
                return Err(CommandError::Execution(format!(
                    "Sequence {seq_id} not found"
                )));
            };
            let mut next_seq = prev_seq.clone();
            let Some(step) = next_seq
                .steps
                .iter_mut()
                .find(|s| (s.cue.number - cue).abs() < 1e-6)
            else {
                return Err(CommandError::Execution(format!("Cue {cue} not found")));
            };
            let before = step.cue.parts.len();
            step.cue.parts.retain(|p| p.part_number != part);
            if step.cue.parts.len() == before {
                return Err(CommandError::Execution(format!(
                    "Cue {cue} Part {part} not found"
                )));
            }
            app.record_history(Box::new(ReplaceSequenceAction {
                label: format!("Delete Cue {cue} Part {part}"),
                seq_id,
                next_seq,
                prev_seq: Some(prev_seq),
            }));
            Ok(CommandOutcome {
                status_message: format!("Deleted Cue {cue} Part {part}"),
                changed: true,
            })
        }
        Command::AddressLevel {
            universe,
            address,
            level,
        } => {
            let chs = channels_at_address(app, universe, address);
            if chs.is_empty() {
                return Err(CommandError::Execution(format!(
                    "No channel patched at {universe}/{address}"
                )));
            }
            for &ch in &chs {
                let cur = app.live.intensity(ch).unwrap_or(0.0);
                app.live.set_intensity(ch, apply_level_spec(cur, level));
            }
            Ok(CommandOutcome {
                status_message: format!("Address {universe}/{address} -> {} ch", chs.len()),
                changed: true,
            })
        }
        Command::AddressPark {
            universe,
            address,
            level,
        } => {
            let chs = channels_at_address(app, universe, address);
            if chs.is_empty() {
                return Err(CommandError::Execution(format!(
                    "No channel patched at {universe}/{address}"
                )));
            }
            for &ch in &chs {
                let val = level.map_or_else(
                    || app.arbitrate().channels.get(&ch).copied().unwrap_or(0.0),
                    |spec| apply_level_spec(0.0, spec),
                );
                app.show.park.park_channel(ch, val);
            }
            Ok(CommandOutcome {
                status_message: format!("Parked address {universe}/{address}"),
                changed: true,
            })
        }
        Command::AddressUnpark { universe, address } => {
            let chs = channels_at_address(app, universe, address);
            for ch in chs {
                app.show.park.unpark_channel(ch);
            }
            Ok(CommandOutcome {
                status_message: format!("Unparked address {universe}/{address}"),
                changed: true,
            })
        }
        Command::ParkAll => {
            let arb = app.arbitrate();
            let mut count = 0usize;
            for ch in app.available_channels() {
                let val = arb.channels.get(&ch).copied().unwrap_or(0.0);
                if val > 0.0 || app.live.has_manual(ch) {
                    app.show.park.park_channel(ch, val);
                    count += 1;
                }
            }
            Ok(CommandOutcome {
                status_message: format!("Parked {count} active channel(s)"),
                changed: count > 0,
            })
        }
        Command::UnparkAll => {
            for ch in app.available_channels() {
                app.show.park.unpark_channel(ch);
            }
            Ok(CommandOutcome {
                status_message: "Unparked all channels".into(),
                changed: true,
            })
        }
    }
}

fn channels_at_address(app: &CoreApp, universe: u16, address: u16) -> Vec<u32> {
    let mut out = Vec::new();
    for (&ch, dev) in app.show.patch.iter() {
        let fp = dev.footprint().max(1);
        for part in &dev.parts {
            if part.address.universe == universe
                && address >= part.address.address
                && address < part.address.address + fp
            {
                out.push(ch);
                break;
            }
        }
    }
    out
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

struct ReplaceSequenceAction {
    label: String,
    seq_id: u32,
    next_seq: Sequence,
    prev_seq: Option<Sequence>,
}

impl HistoryAction<Lightshow> for ReplaceSequenceAction {
    fn description(&self) -> &str {
        &self.label
    }

    fn execute(&mut self, target: &mut Lightshow) {
        target.sequences.insert(self.seq_id, self.next_seq.clone());
    }

    fn undo(&mut self, target: &mut Lightshow) {
        if let Some(prev) = &self.prev_seq {
            target.sequences.insert(self.seq_id, prev.clone());
        } else {
            target.sequences.remove(&self.seq_id);
        }
    }
}

struct UpsertGroupAction {
    next: Group,
    prev: Option<Group>,
}

impl HistoryAction<Lightshow> for UpsertGroupAction {
    fn description(&self) -> &str {
        "Copy Group"
    }

    fn execute(&mut self, target: &mut Lightshow) {
        target.groups.insert(self.next.clone());
    }

    fn undo(&mut self, target: &mut Lightshow) {
        if let Some(prev) = &self.prev {
            target.groups.insert(prev.clone());
        } else {
            target.groups.remove(self.next.index);
        }
    }
}

struct MoveGroupAction {
    from_group: Group,
    next_to: Group,
    prev_to: Option<Group>,
}

impl HistoryAction<Lightshow> for MoveGroupAction {
    fn description(&self) -> &str {
        "Move Group"
    }

    fn execute(&mut self, target: &mut Lightshow) {
        target.groups.remove(self.from_group.index);
        target.groups.insert(self.next_to.clone());
    }

    fn undo(&mut self, target: &mut Lightshow) {
        if let Some(prev) = &self.prev_to {
            target.groups.insert(prev.clone());
        } else {
            target.groups.remove(self.next_to.index);
        }
        target.groups.insert(self.from_group.clone());
    }
}

struct UpsertPaletteAction {
    next: Palette,
    prev: Option<Palette>,
}

impl HistoryAction<Lightshow> for UpsertPaletteAction {
    fn description(&self) -> &str {
        "Update Palette"
    }

    fn execute(&mut self, target: &mut Lightshow) {
        target.palettes.insert(self.next.clone());
    }

    fn undo(&mut self, target: &mut Lightshow) {
        if let Some(prev) = &self.prev {
            target.palettes.insert(prev.clone());
        } else {
            target.palettes.remove(self.next.category, self.next.number);
        }
    }
}

struct MovePaletteAction {
    from_pal: Palette,
    next_to: Palette,
    prev_to: Option<Palette>,
}

impl HistoryAction<Lightshow> for MovePaletteAction {
    fn description(&self) -> &str {
        "Move Palette"
    }

    fn execute(&mut self, target: &mut Lightshow) {
        target
            .palettes
            .remove(self.from_pal.category, self.from_pal.number);
        target.palettes.insert(self.next_to.clone());
    }

    fn undo(&mut self, target: &mut Lightshow) {
        if let Some(prev) = &self.prev_to {
            target.palettes.insert(prev.clone());
        } else {
            target
                .palettes
                .remove(self.next_to.category, self.next_to.number);
        }
        target.palettes.insert(self.from_pal.clone());
    }
}

struct DeletePaletteAction {
    removed: Palette,
}

impl HistoryAction<Lightshow> for DeletePaletteAction {
    fn description(&self) -> &str {
        "Delete Palette"
    }

    fn execute(&mut self, target: &mut Lightshow) {
        target
            .palettes
            .remove(self.removed.category, self.removed.number);
    }

    fn undo(&mut self, target: &mut Lightshow) {
        target.palettes.insert(self.removed.clone());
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

    #[test]
    fn lot_p7_advanced_cli_commands_and_undo() {
        let mut app = CoreApp::default();
        app.execute("1 PATCH 1 / 1").expect("patch 1");
        app.execute("2 PATCH 1 / 2").expect("patch 2");

        // FULL FULL & OUT OUT
        app.execute("1 FULL FULL").expect("full full");
        assert_eq!(app.live.intensity(1), Some(1.0));
        app.execute("1 OUT OUT").expect("out out");
        assert!(!app.live.has_manual(1));

        // RECORD ONLY CUE & COPY/MOVE CUE
        app.execute("1 AT 60").expect("1 at 60");
        app.execute("RECORD ONLY CUE 1 LABEL Look1")
            .expect("rec only");
        app.execute("CUE 1 COPY TO 2").expect("copy cue");
        assert!(app.show.sequences[&1].find_cue(2.0).is_some());
        app.execute("CUE 2 MOVE TO 3").expect("move cue");
        assert!(app.show.sequences[&1].find_cue(2.0).is_none());
        assert!(app.show.sequences[&1].find_cue(3.0).is_some());

        // GROUP COPY/MOVE
        app.execute("1 THRU 2").expect("sel 1..2");
        app.execute("RECORD GROUP 1").expect("rec grp 1");
        app.execute("GROUP 1 COPY TO 2").expect("copy grp");
        assert!(app.show.groups.get(2).is_some());
        app.execute("GROUP 2 MOVE TO 3").expect("move grp");
        assert!(app.show.groups.get(2).is_none());
        assert!(app.show.groups.get(3).is_some());

        // PALETTE RECORD / RECALL / COPY / MOVE
        app.execute("1 PAN 80").expect("1 pan 80");
        app.execute("RECORD FP 1 LABEL Center").expect("rec fp 1");
        app.execute("FP 1 COPY TO 2").expect("copy fp");
        app.execute("FP 2 MOVE TO 3").expect("move fp");
        app.execute("CLEAR").expect("clear");
        app.execute("1 FP 3").expect("recall fp 3");
        assert_eq!(app.live.attr(1, "pan"), Some(0.8));

        // CURVE, SUB, INDEPENDENT
        app.execute("1 CURVE 4").expect("assign curve 4");
        assert_eq!(app.show.patch.get(1).unwrap().parts[0].curve_id, 4);
        app.execute("SUB 1 AT 50").expect("sub 1 at 50");
        assert!((app.show.faders.get_effective(1, 0).unwrap().level - 0.5).abs() < 1e-5);
        app.show.independents.insert(olc_show::Independent {
            index: 1,
            kind: olc_show::IndependentType::Knob,
            text: "Work".into(),
            level: 0.0,
            channels: std::collections::BTreeMap::from([(2, 1.0)]),
        });
        app.execute("INDEP 1 AT 75").expect("indep 1 at 75");
        assert!((app.show.independents.get(1).unwrap().level - 0.75).abs() < 1e-5);

        // BY TYPE palette, DELETE palette, EFFECT modifiers, CCT/PRISM, ADDRESS PARK, DELETE CUE PART
        app.execute("1 CCT 50").expect("cct");
        assert_eq!(app.live.attr(1, "cct"), Some(0.5));
        app.execute("1 PRISM 80").expect("prism");
        assert_eq!(app.live.attr(1, "prism"), Some(0.8));

        app.execute("RECORD CP 5 BY TYPE LABEL Warm")
            .expect("rec cp by type");
        assert_eq!(
            app.show
                .palettes
                .get(PaletteCategory::Color, 5.0)
                .unwrap()
                .mode,
            olc_show::PaletteMode::ByType
        );
        app.execute("DELETE CP 5").expect("del cp 5");
        assert!(app.show.palettes.get(PaletteCategory::Color, 5.0).is_none());
        app.undo();
        assert!(app.show.palettes.get(PaletteCategory::Color, 5.0).is_some());

        app.execute("RECORD CUE 1 PART 1").expect("rec part 1");
        assert_eq!(
            app.show.sequences[&1]
                .find_cue(1.0)
                .unwrap()
                .cue
                .parts
                .len(),
            1
        );
        app.execute("DELETE CUE 1 PART 1").expect("del part 1");
        assert!(
            app.show.sequences[&1]
                .find_cue(1.0)
                .unwrap()
                .cue
                .parts
                .is_empty()
        );

        app.execute("ADDRESS 1/1 PARK AT 40").expect("addr park");
        assert!(app.show.park.is_parked(1));
        app.execute("UNPARK ALL").expect("unpark all");
        assert!(!app.show.park.is_parked(1));

        app.show.effects.insert(olc_show::EffectDefinition {
            number: 2,
            label: "Mod".into(),
            layers: Vec::new(),
            steps: Vec::new(),
            single_shot: false,
            background_level: None,
            cycle_time: 4.0,
            bpm: None,
            direction: olc_show::DistributeDirection::Forward,
            groups: 1,
            blocks: 1,
            wings: 1,
            envelope_mode: olc_show::EffectEnvelopeMode::Immediate,
        });
        app.execute("1 EFFECT 2 RATE 2 GROUPS 2 BLOCKS 2 WINGS 2")
            .expect("fx modifiers");
        let fx2 = app.show.effects.get(2).unwrap();
        assert_eq!(fx2.groups, 2);
        assert_eq!(fx2.blocks, 2);
        assert_eq!(fx2.wings, 2);
        assert!((fx2.cycle_time - 2.0).abs() < 1e-5);
    }
}
