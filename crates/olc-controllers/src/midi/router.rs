//! MIDI trigger bindings and feedback generation for [`CoreApp`].

use std::collections::BTreeMap;
use std::path::Path;

use olc_core::CoreApp;
use serde::{Deserialize, Serialize};

use crate::midi::message::MidiMessage;
use crate::osc::router::set_effective_fader_level;

/// Physical MIDI input trigger key.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum MidiTrigger {
    Note { channel: u8, note: u8 },
    ControlChange { channel: u8, control: u8 },
    PitchBend { channel: u8 },
}

/// Console action invoked by a [`MidiTrigger`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum MidiAction {
    Command(String),
    Go,
    Back,
    Pause,
    GrandMaster,
    BlackoutToggle,
    Crossfade,
    FaderSlot(u16),
}

/// Maps incoming [`MidiMessage`]s to [`CoreApp`] mutations and returns LED/fader feedback.
#[derive(Debug, Default, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MidiRouter {
    bindings: BTreeMap<MidiTrigger, MidiAction>,
}

impl MidiRouter {
    /// Create an empty MIDI router.
    pub fn new() -> Self {
        Self::default()
    }

    /// Bind `trigger` to `action`.
    pub fn bind(&mut self, trigger: MidiTrigger, action: MidiAction) {
        self.bindings.insert(trigger, action);
    }

    /// Remove any binding for `trigger`.
    pub fn unbind(&mut self, trigger: &MidiTrigger) -> Option<MidiAction> {
        self.bindings.remove(trigger)
    }

    /// Read-only view of registered MIDI bindings.
    pub fn bindings(&self) -> &BTreeMap<MidiTrigger, MidiAction> {
        &self.bindings
    }

    /// Persist MIDI bindings to `path` as pretty JSON.
    pub fn save_json(&self, path: &Path) -> Result<(), std::io::Error> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let entries: Vec<(&MidiTrigger, &MidiAction)> = self.bindings.iter().collect();
        let data = serde_json::to_vec_pretty(&entries).map_err(std::io::Error::other)?;
        std::fs::write(path, data)
    }

    /// Load MIDI bindings from `path`.
    pub fn load_json(path: &Path) -> Result<Self, std::io::Error> {
        let bytes = std::fs::read(path)?;
        let entries: Vec<(MidiTrigger, MidiAction)> =
            serde_json::from_slice(&bytes).map_err(std::io::Error::other)?;
        Ok(Self {
            bindings: entries.into_iter().collect(),
        })
    }

    /// Dispatch `msg` onto `app`, returning any MIDI feedback messages (LEDs, faders).
    pub fn handle_message(&self, msg: &MidiMessage, app: &mut CoreApp) -> Vec<MidiMessage> {
        match *msg {
            MidiMessage::NoteOn {
                channel,
                note,
                velocity,
            } if velocity > 0 => {
                let trigger = MidiTrigger::Note { channel, note };
                let Some(action) = self.bindings.get(&trigger) else {
                    return Vec::new();
                };
                self.run_discrete_action(action, channel, note, app)
            }
            MidiMessage::ControlChange {
                channel,
                control,
                value,
            } => {
                let trigger = MidiTrigger::ControlChange { channel, control };
                let Some(action) = self.bindings.get(&trigger) else {
                    return Vec::new();
                };
                let normalized = f32::from(value & 0x7F) / 127.0;
                self.run_continuous_action(action, normalized, app);
                Vec::new()
            }
            MidiMessage::PitchBend { channel, value } => {
                let trigger = MidiTrigger::PitchBend { channel };
                let Some(action) = self.bindings.get(&trigger) else {
                    return Vec::new();
                };
                let normalized = f32::from(value.min(16383)) / 16383.0;
                self.run_continuous_action(action, normalized, app);
                Vec::new()
            }
            MidiMessage::NoteOn { .. } | MidiMessage::NoteOff { .. } | MidiMessage::SysEx(_) => {
                Vec::new()
            }
        }
    }

    fn run_discrete_action(
        &self,
        action: &MidiAction,
        channel: u8,
        note: u8,
        app: &mut CoreApp,
    ) -> Vec<MidiMessage> {
        match action {
            MidiAction::Go => {
                app.go(None);
                vec![MidiMessage::NoteOn {
                    channel,
                    note,
                    velocity: 127,
                }]
            }
            MidiAction::Back => {
                app.back(None);
                vec![MidiMessage::NoteOn {
                    channel,
                    note,
                    velocity: 127,
                }]
            }
            MidiAction::Pause => {
                app.pause(None);
                vec![MidiMessage::NoteOn {
                    channel,
                    note,
                    velocity: 127,
                }]
            }
            MidiAction::BlackoutToggle => {
                let next = !app.blackout;
                app.set_blackout(next);
                vec![MidiMessage::NoteOn {
                    channel,
                    note,
                    velocity: if next { 127 } else { 0 },
                }]
            }
            MidiAction::Command(cmd) => {
                let _ = app.execute(cmd);
                vec![MidiMessage::NoteOn {
                    channel,
                    note,
                    velocity: 127,
                }]
            }
            MidiAction::GrandMaster | MidiAction::Crossfade | MidiAction::FaderSlot(_) => {
                Vec::new()
            }
        }
    }

    fn run_continuous_action(&self, action: &MidiAction, normalized: f32, app: &mut CoreApp) {
        match action {
            MidiAction::GrandMaster => app.set_grand_master(normalized),
            MidiAction::Crossfade => {
                let seq_id = app.active_sequence;
                if let Some(runner) = app.runners.get_mut(&seq_id) {
                    runner.set_master(normalized);
                }
            }
            MidiAction::FaderSlot(slot) => set_effective_fader_level(app, *slot, normalized),
            MidiAction::Command(cmd) => {
                let _ = app.execute(cmd);
            }
            MidiAction::Go | MidiAction::Back | MidiAction::Pause | MidiAction::BlackoutToggle => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn routes_note_cc_and_pitchbend_with_led_feedback() {
        let mut app = CoreApp::default();
        let mut router = MidiRouter::new();
        router.bind(
            MidiTrigger::Note {
                channel: 0,
                note: 94,
            },
            MidiAction::BlackoutToggle,
        );
        router.bind(
            MidiTrigger::ControlChange {
                channel: 0,
                control: 7,
            },
            MidiAction::GrandMaster,
        );
        router.bind(
            MidiTrigger::PitchBend { channel: 0 },
            MidiAction::FaderSlot(0),
        );
        router.bind(
            MidiTrigger::Note {
                channel: 0,
                note: 50,
            },
            MidiAction::Command("1 AT FULL".into()),
        );

        let fb1 = router.handle_message(
            &MidiMessage::NoteOn {
                channel: 0,
                note: 94,
                velocity: 127,
            },
            &mut app,
        );
        assert!(app.blackout);
        assert_eq!(
            fb1,
            vec![MidiMessage::NoteOn {
                channel: 0,
                note: 94,
                velocity: 127
            }]
        );

        router.handle_message(
            &MidiMessage::ControlChange {
                channel: 0,
                control: 7,
                value: 127,
            },
            &mut app,
        );
        assert!((app.show.grand_master - 1.0).abs() < 1e-5);

        router.handle_message(
            &MidiMessage::PitchBend {
                channel: 0,
                value: 8192,
            },
            &mut app,
        );
        let fader_lvl = app
            .show
            .faders
            .get_effective(app.show.faders.active_page, 0)
            .map_or(0.0, |f| f.level);
        assert!((fader_lvl - 0.5).abs() < 1e-3);

        router.handle_message(
            &MidiMessage::NoteOn {
                channel: 0,
                note: 50,
                velocity: 100,
            },
            &mut app,
        );
        assert_eq!(app.live.intensity(1), Some(1.0));
    }
}
