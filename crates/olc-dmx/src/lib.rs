//! Pure-Rust DMX512 engine: universe buffers, protocol configuration, mergers,
//! wire framing, multi-OS UDP transports, and real-time 44 Hz output loop.

pub mod artnet;
pub mod config;
pub mod dmx_loop;
pub mod engine;
pub mod enttec;
pub mod mergers;
pub mod outputs;
pub mod sacn;
pub mod transport_error;
pub mod universe;

pub use config::{
    ArtNetSettings, ConfigError, DmxUsbProSettings, Protocol, SacnSettings, UniverseConfig,
    UniverseMap, load_universe_map, save_universe_map,
};
pub use dmx_loop::{DmxLoop, DmxLoopStats};
pub use engine::{DmxEngine, DmxOutput};
pub use enttec::{EnttecOutput, EnttecPortInfo, discover_enttec_ports, resolve_port_name};
pub use mergers::{HtpMerger, LtpMerger, MergeMode};
pub use outputs::{UdpArtNetOutput, UdpSacnOutput};
pub use transport_error::TransportError;
pub use universe::{DmxFrame, DmxUniverse, NUM_CHANNELS};
