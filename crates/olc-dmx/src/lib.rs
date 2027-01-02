//! Pure-Rust DMX512 engine: universe buffers, protocol configuration, mergers,
//! wire framing, multi-OS UDP transports, and real-time 44 Hz output loop.

pub mod artnet;
pub mod config;
pub mod dmx_in;
pub mod dmx_loop;
pub mod engine;
pub mod enttec;
pub mod mergers;
pub mod outputs;
pub mod sacn;
pub mod transport_error;
pub mod universe;

pub use artnet::{
    ARTNET_PORT, ArtNetDeviceInfo, ArtNetDeviceKind, ArtNetDiscovery, ArtNetNodeLookup,
};
pub use config::{
    ArtNetSettings, ConfigError, DEFAULT_UNIVERSE_COUNT, DmxUsbProSettings, Protocol, SacnSettings,
    UniverseConfig, UniverseMap, default_universe_map, load_universe_map, save_universe_map,
};
pub use dmx_in::DmxInReceiver;
pub use dmx_loop::{DmxLoop, DmxLoopStats};
pub use engine::{DmxEngine, DmxOutput};
pub use enttec::{
    EnttecEvent, EnttecOutput, EnttecPortInfo, EnttecPortManager, EnttecPortStatus,
    ManagedEnttecOutput, SharedSerialWriter, discover_enttec_ports, encode_mk2_api2_init,
    open_enttec_serial, resolve_port_name,
};
pub use mergers::{HtpMerger, LtpMerger, MergeMode};
pub use outputs::{UdpArtNetOutput, UdpSacnOutput};
pub use sacn::{SACN_PORT, SacnDiscovery, SacnSourceInfo};
pub use transport_error::TransportError;
pub use universe::{DmxFrame, DmxUniverse, NUM_CHANNELS};
