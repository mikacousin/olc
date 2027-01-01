//! `UPDATE` target resolution, preview summary, and reversible Cue/Palette updates.

use std::collections::BTreeMap;

use olc_show::{Lightshow, PaletteCategory, Sequence, Step};

use crate::app::CoreApp;
use crate::commandline::executor::CommandError;
use crate::edit_context::EditMode;
use crate::history::HistoryAction;
use crate::tracking::TrackingEngine;

/// Resolved destination of an `UPDATE` operation.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateTarget {
    Cue {
        sequence: u32,
        cue: f64,
    },
    Palette {
        category: PaletteCategory,
        number: f64,
    },
}

/// Summary of manual programmer changes ready to be merged by `UPDATE`.
#[derive(Debug, Clone, PartialEq)]
pub struct UpdatePreview {
    pub target: Option<UpdateTarget>,
    pub modified_channels: Vec<(u32, f32)>,
    pub modified_attr_channels: Vec<u32>,
    pub cue_only: bool,
}

impl UpdatePreview {
    /// Return `true` when there is a valid target and at least one manual override.
    pub fn is_ready(&self) -> bool {
        self.target.is_some()
            && (!self.modified_channels.is_empty() || !self.modified_attr_channels.is_empty())
    }

    /// Compact one-line summary for the command bar (`"Update Cue 2: 3 ch"`).
    pub fn summary_label(&self) -> Option<String> {
        if !self.is_ready() {
            return None;
        }
        let target_lbl = match &self.target {
            Some(UpdateTarget::Cue { cue, .. }) => format!("Cue {cue}"),
            Some(UpdateTarget::Palette { category, number }) => {
                let code = match category {
                    PaletteCategory::Intensity => "IP",
                    PaletteCategory::Focus => "FP",
                    PaletteCategory::Color => "CP",
                    PaletteCategory::Beam => "BP",
                    PaletteCategory::Preset => "PR",
                };
                format!("{code} {number}")
            }
            None => return None,
        };
        let count = self
            .modified_channels
            .len()
            .max(self.modified_attr_channels.len());
        let suffix = if self.cue_only { " [QOnly]" } else { "" };
        Some(format!(
            "Update {target_cue}: {count} ch{suffix}",
            target_cue = target_lbl
        ))
    }
}

/// Compute the current [`UpdatePreview`] from `app.edit_context`, active playback, and `app.live`.
pub fn compute_update_preview(app: &CoreApp) -> UpdatePreview {
    let target = match &app.edit_context.mode {
        EditMode::BlindCue { sequence, cue } => Some(UpdateTarget::Cue {
            sequence: *sequence,
            cue: *cue,
        }),
        EditMode::BlindPalette { category, number } => Some(UpdateTarget::Palette {
            category: *category,
            number: *number,
        }),
        EditMode::Live => {
            let seq_id = app.active_sequence;
            app.show.sequences.get(&seq_id).and_then(|seq| {
                app.runners
                    .get(&seq_id)
                    .and_then(|r| r.current_step_index())
                    .and_then(|idx| seq.steps.get(idx))
                    .map(|st| UpdateTarget::Cue {
                        sequence: seq_id,
                        cue: st.cue.number,
                    })
            })
        }
    };

    let modified_channels: Vec<(u32, f32)> = app
        .live
        .intensities()
        .iter()
        .map(|(&c, &v)| (c, v))
        .collect();
    let modified_attr_channels: Vec<u32> = app.live.attributes().keys().copied().collect();

    UpdatePreview {
        target,
        modified_channels,
        modified_attr_channels,
        cue_only: app.edit_context.cue_only,
    }
}

/// Apply manual overrides from `app.live` onto the resolved [`UpdateTarget`] with Undo support.
pub fn apply_update(
    app: &mut CoreApp,
    cue_only_override: Option<bool>,
) -> Result<String, CommandError> {
    let preview = compute_update_preview(app);
    let Some(target) = preview.target else {
        return Err(CommandError::Execution(
            "No active cue or blind target to UPDATE".into(),
        ));
    };
    let cue_only = cue_only_override.unwrap_or(app.edit_context.cue_only);

    match target {
        UpdateTarget::Cue { sequence, cue } => {
            let Some(seq) = app.show.sequences.get(&sequence) else {
                return Err(CommandError::Execution(format!(
                    "Sequence {sequence} not found"
                )));
            };
            if seq.find_cue(cue).is_none() {
                return Err(CommandError::Execution(format!(
                    "Cue {cue} not found in Sequence {sequence}"
                )));
            }
            let prev_seq = seq.clone();
            let prev_resolved = TrackingEngine::resolve(seq, cue);
            let mut next_seq = prev_seq.clone();
            if let Some(step) = next_seq
                .steps
                .iter_mut()
                .find(|s| (s.cue.number - cue).abs() < 1e-6)
            {
                for (&ch, &lvl) in app.live.intensities() {
                    step.cue.channels.insert(ch, lvl);
                }
                for (ch, attrs) in app.live.attributes() {
                    let entry = step.cue.device_values.entry(*ch).or_default();
                    for (k, &v) in attrs {
                        entry.insert(k.clone(), v);
                    }
                }
            }
            if cue_only {
                TrackingEngine::apply_cue_only(&mut next_seq, cue, &prev_resolved);
            }
            app.record_history(Box::new(UpdateSequenceAction {
                seq_id: sequence,
                next_seq,
                prev_seq: Some(prev_seq),
            }));
            app.live.clear_all();
            let mode_tag = if cue_only { " (Cue-Only)" } else { "" };
            Ok(format!("Updated Sequence {sequence} Cue {cue}{mode_tag}"))
        }
        UpdateTarget::Palette { category, number } => {
            let Some(pal) = app.show.palettes.get(category, number) else {
                return Err(CommandError::Execution(format!(
                    "Palette {number} not found"
                )));
            };
            let prev_pal = pal.clone();
            let mut next_pal = prev_pal.clone();
            for (&ch, &lvl) in app.live.intensities() {
                next_pal.channels.insert(ch, lvl);
            }
            for (ch, attrs) in app.live.attributes() {
                let entry = next_pal.device_values.entry(*ch).or_default();
                for (k, &v) in attrs {
                    entry.insert(k.clone(), v);
                }
            }
            app.record_history(Box::new(UpdatePaletteAction {
                next_pal,
                prev_pal: Some(prev_pal),
            }));
            app.live.clear_all();
            Ok(format!("Updated Palette {number}"))
        }
    }
}

#[derive(Debug, Clone)]
struct UpdateSequenceAction {
    seq_id: u32,
    next_seq: Sequence,
    prev_seq: Option<Sequence>,
}

impl HistoryAction<Lightshow> for UpdateSequenceAction {
    fn description(&self) -> &str {
        "Update Cue"
    }

    fn execute(&mut self, target: &mut Lightshow) {
        let prev = target.sequences.insert(self.seq_id, self.next_seq.clone());
        if self.prev_seq.is_none() {
            self.prev_seq = prev;
        }
    }

    fn undo(&mut self, target: &mut Lightshow) {
        if let Some(prev) = self.prev_seq.clone() {
            target.sequences.insert(self.seq_id, prev);
        }
    }
}

#[derive(Debug, Clone)]
struct UpdatePaletteAction {
    next_pal: olc_show::Palette,
    prev_pal: Option<olc_show::Palette>,
}

impl HistoryAction<Lightshow> for UpdatePaletteAction {
    fn description(&self) -> &str {
        "Update Palette"
    }

    fn execute(&mut self, target: &mut Lightshow) {
        let prev = target.palettes.insert(self.next_pal.clone());
        if self.prev_pal.is_none() {
            self.prev_pal = prev;
        }
    }

    fn undo(&mut self, target: &mut Lightshow) {
        if let Some(prev) = self.prev_pal.clone() {
            target.palettes.insert(prev);
        }
    }
}

/// Apply `Cue-Only` counter-blocking on `sequence` after `cue` was edited.
pub fn snapshot_channels_for_cue(step: &Step) -> BTreeMap<u32, f32> {
    step.cue.channels.clone()
}
