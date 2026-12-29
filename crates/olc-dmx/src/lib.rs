//! Pure-Rust DMX512 engine: universe buffers, protocol configuration, mergers,
//! and binary wire framing for sACN (E1.31), Art-Net 4, and Enttec DMX USB Pro.

pub mod artnet;
pub mod config;
pub mod enttec;
pub mod mergers;
pub mod sacn;
pub mod universe;

pub use config::{
    ArtNetSettings, ConfigError, DmxUsbProSettings, Protocol, SacnSettings, UniverseConfig,
    UniverseMap,
};
pub use mergers::{HtpMerger, LtpMerger, MergeMode};
pub use universe::{DmxFrame, DmxUniverse, NUM_CHANNELS};
