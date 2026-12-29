//! ANSI E1.31 (sACN) protocol encoding/decoding and priority/HTP/LTP merging.

pub mod merge;
pub mod protocol;

pub use merge::{SOURCE_TIMEOUT, SacnMerger};
pub use protocol::{
    DISCOVERY_UNIVERSE, PREAMBLE, SACN_PORT, SacnDataPacket, SacnDecodeError, SacnDiscoveryPacket,
    SacnSyncPacket, multicast_ipv4,
};
