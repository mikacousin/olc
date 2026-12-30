//! Interactive MIDI Learn state machine.

use crate::midi::message::MidiMessage;
use crate::midi::router::{MidiAction, MidiRouter, MidiTrigger};

/// Tracks an armed MIDI Learn target and binds the next incoming MIDI trigger.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MidiLearnState {
    pub armed_action: Option<MidiAction>,
    pub last_learned: Option<(MidiTrigger, MidiAction)>,
}

impl MidiLearnState {
    /// Create an idle [`MidiLearnState`].
    pub fn new() -> Self {
        Self::default()
    }

    /// Arm MIDI Learn for `action` (replaces any previously armed action).
    pub fn arm(&mut self, action: MidiAction) {
        self.armed_action = Some(action);
    }

    /// Cancel MIDI Learn without binding.
    pub fn cancel(&mut self) {
        self.armed_action = None;
    }

    /// Return `true` when waiting for an incoming MIDI message to bind.
    pub fn is_armed(&self) -> bool {
        self.armed_action.is_some()
    }

    /// If armed and `msg` represents a learnable trigger (NoteOn/CC/PitchBend),
    /// bind it in `router`, disarm, and return the captured [`MidiTrigger`].
    pub fn try_capture(
        &mut self,
        msg: &MidiMessage,
        router: &mut MidiRouter,
    ) -> Option<MidiTrigger> {
        let action = self.armed_action.as_ref()?;
        let trigger = match *msg {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } if velocity > 0 => MidiTrigger::Note { channel, note },
            MidiMessage::ControlChange {
                channel, control, ..
            } => MidiTrigger::ControlChange { channel, control },
            MidiMessage::PitchBend { channel, .. } => MidiTrigger::PitchBend { channel },
            MidiMessage::NoteOn { .. } | MidiMessage::NoteOff { .. } | MidiMessage::SysEx(_) => {
                return None;
            }
        };
        let bound_action = action.clone();
        router.bind(trigger, bound_action.clone());
        self.last_learned = Some((trigger, bound_action));
        self.armed_action = None;
        Some(trigger)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn midi_learn_captures_note_cc_pitchbend_and_persists() {
        let mut learn = MidiLearnState::new();
        let mut router = MidiRouter::new();

        learn.arm(MidiAction::Go);
        assert!(learn.is_armed());
        let trig = learn.try_capture(
            &MidiMessage::NoteOn {
                channel: 0,
                note: 60,
                velocity: 100,
            },
            &mut router,
        );
        assert_eq!(
            trig,
            Some(MidiTrigger::Note {
                channel: 0,
                note: 60
            })
        );
        assert!(!learn.is_armed());

        learn.arm(MidiAction::Crossfade);
        let trig2 = learn.try_capture(
            &MidiMessage::PitchBend {
                channel: 1,
                value: 8192,
            },
            &mut router,
        );
        assert_eq!(trig2, Some(MidiTrigger::PitchBend { channel: 1 }));
        assert_eq!(router.bindings().len(), 2);

        let path = std::env::temp_dir().join("olc_midi_learn_test.json");
        router.save_json(&path).expect("save midi mappings");
        let loaded = MidiRouter::load_json(&path).expect("load midi mappings");
        assert_eq!(loaded, router);
        let _ = std::fs::remove_file(&path);
    }
}
