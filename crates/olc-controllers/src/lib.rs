//! Hardware surface and protocol controllers (OSC 1.0 and MIDI 1.0 / Mackie LCD)
//! driving [`olc_core::CoreApp`].

pub mod midi;
pub mod osc;

pub use midi::{
    MackieLcd, MidiAction, MidiCodecError, MidiMessage, MidiRouter, MidiTrigger, decode_midi,
    encode_midi,
};
pub use osc::{
    OscArg, OscBinding, OscBundle, OscCodecError, OscMessage, OscPacket, OscRouteOutcome,
    OscRouter, OscSubscriptionManager, OscTransportError, OscUdpEndpoint, decode_packet,
    encode_packet,
};
