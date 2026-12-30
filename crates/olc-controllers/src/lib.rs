//! Hardware surface and protocol controllers (OSC 1.0 and MIDI 1.0 / Mackie LCD)
//! driving [`olc_core::CoreApp`].

pub mod midi;
pub mod osc;

pub use midi::{
    LoopbackMidiBackend, MackieLcd, MidiAction, MidiCodecError, MidiLearnState, MidiMessage,
    MidiPortBackend, MidiPortInfo, MidiRouter, MidiTrigger, OsMidiBackend, decode_midi,
    encode_midi,
};
pub use osc::{
    MdnsAdvertiser, OscArg, OscBinding, OscBundle, OscCodecError, OscMessage, OscPacket,
    OscQueryConfig, OscQueryServer, OscRouteOutcome, OscRouter, OscSubscriptionManager,
    OscTransportError, OscUdpEndpoint, TouchOscSync, build_host_info_json, build_root_tree_json,
    build_service_announcement, decode_packet, encode_packet,
};
