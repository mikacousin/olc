//! MIDI 1.0 wire codec, Mackie Control LCD SysEx encoder, and [`CoreApp`] router.

pub mod lcd;
pub mod learn;
pub mod message;
pub mod ports;
pub mod router;

pub use lcd::MackieLcd;
pub use learn::MidiLearnState;
pub use message::{MidiCodecError, MidiMessage, decode_midi, encode_midi};
pub use ports::{LoopbackMidiBackend, MidiPortBackend, MidiPortInfo, OsMidiBackend};
pub use router::{MidiAction, MidiRouter, MidiTrigger};
