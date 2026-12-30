//! OSC 1.0 codec, non-blocking UDP transport, and [`CoreApp`] router.

pub mod codec;
pub mod router;
pub mod transport;

pub use codec::{
    OscArg, OscBundle, OscCodecError, OscMessage, OscPacket, decode_packet, encode_packet,
};
pub use router::{OscBinding, OscRouteOutcome, OscRouter};
pub use transport::{OscSubscriptionManager, OscTransportError, OscUdpEndpoint};
