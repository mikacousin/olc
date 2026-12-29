//! Art-Net 4 protocol encoding/decoding and multi-source merging.

pub mod merge;
pub mod protocol;

pub use merge::{ArtDmxMerger, SOURCE_TIMEOUT};
pub use protocol::{
    ARTNET_HEADER, ARTNET_PORT, ArtDmx, ArtNetDecodeError, ArtPoll, ArtPollReply, ArtSync, OpCode,
    PROTOCOL_VERSION, PacketTracker, peek_opcode,
};
