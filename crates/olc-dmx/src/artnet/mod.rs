//! Art-Net 4 protocol encoding/decoding, merging, and UDP transport.

pub mod merge;
pub mod protocol;
pub mod transport;

pub use merge::{ArtDmxMerger, SOURCE_TIMEOUT};
pub use protocol::{
    ARTNET_HEADER, ARTNET_PORT, ArtDmx, ArtNetDecodeError, ArtPoll, ArtPollReply, ArtSync, OpCode,
    PROTOCOL_VERSION, PacketTracker, peek_opcode,
};
pub use transport::{ArtNetPacket, ArtNetReceiver, ArtNetSender};
