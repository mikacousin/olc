//! MIDI 1.0 wire codec, Mackie Control LCD SysEx encoder, and [`CoreApp`] router.

pub mod lcd;
pub mod message;
pub mod router;

pub use lcd::MackieLcd;
pub use message::{MidiCodecError, MidiMessage, decode_midi, encode_midi};
pub use router::{MidiAction, MidiRouter, MidiTrigger};
