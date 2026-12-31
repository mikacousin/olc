//! Pure-Rust lighting device definitions, DMX channel primitives, multipatch,
//! colorimetry, and gobo asset registry.

pub mod builtin;
pub mod channel;
pub mod color;
pub mod device;
pub mod fixture;
pub mod gdtf_share;
pub mod gobo;

pub use builtin::builtin_library;
pub use channel::{
    Channel, ChannelRange, ChannelType, DeviceError, DmxAddress, FixtureType, MergeMode, Resolution,
};
pub use color::{
    CieXyY, CieXyz, EmitterProfile, FixtureColorProfile, Hsv, Srgb, cct_to_srgb, cie_gamut_polygon,
    solve_multi_emitter_xy,
};
pub use device::{LightingDevice, PatchPart};
pub use fixture::{ChannelDefinition, DmxModeDefinition, FixtureDefinition, FixtureLibrary};
pub use gdtf_share::{
    CurlHttpTransport, GdtfHttpTransport, GdtfShareClient, GdtfShareEntry, GdtfShareError,
};
pub use gobo::{GoboAsset, GoboFormat, GoboLibrary};
