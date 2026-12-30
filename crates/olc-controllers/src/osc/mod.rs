//! OSC 1.0 codec, non-blocking UDP transport, and [`CoreApp`] router.

pub mod codec;
pub mod mdns;
pub mod oscquery;
pub mod router;
pub mod touchosc;
pub mod transport;

pub use codec::{
    OscArg, OscBundle, OscCodecError, OscMessage, OscPacket, decode_packet, encode_packet,
};
pub use mdns::{MdnsAdvertiser, build_service_announcement};
pub use oscquery::{OscQueryConfig, OscQueryServer, build_host_info_json, build_root_tree_json};
pub use router::{OscBinding, OscRouteOutcome, OscRouter};
pub use touchosc::TouchOscSync;
pub use transport::{OscSubscriptionManager, OscTransportError, OscUdpEndpoint};
