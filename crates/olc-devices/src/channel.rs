//! DMX primitives: address, channel, channel range, resolution, and semantic definitions.

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Errors returned by device, channel, or patch operations.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum DeviceError {
    #[error("DMX address out of range: universe {universe}, address {address} (must be 1..=512)")]
    InvalidAddress { universe: u16, address: u16 },
    #[error("unknown DMX mode: {0}")]
    UnknownMode(String),
    #[error("duplicate patch part number: {0}")]
    DuplicatePart(u16),
}

/// General classification of lighting devices.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureType {
    Dimmer,
    MovingHead,
    LedPar,
    Strobe,
    Laser,
    Generic,
}

/// Semantic function of a DMX channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChannelType {
    Intensity,
    Pan,
    Tilt,
    Red,
    Green,
    Blue,
    White,
    Amber,
    Lime,
    Cyan,
    Indigo,
    Magenta,
    Yellow,
    ColorWheel,
    GoboWheel,
    Strobe,
    StrobeDuration,
    Zoom,
    Focus,
    Iris,
    Prism,
    Frost,
    Macro,
    Reset,
    ColorTemp,
    Generic,
}

impl ChannelType {
    /// Return `true` if this channel controls an additive/subtractive color emitter.
    pub fn is_color(self) -> bool {
        matches!(
            self,
            Self::Red
                | Self::Green
                | Self::Blue
                | Self::White
                | Self::Amber
                | Self::Lime
                | Self::Cyan
                | Self::Indigo
                | Self::Magenta
                | Self::Yellow
        )
    }

    /// Return `true` if this channel controls pan/tilt positioning.
    pub fn is_position(self) -> bool {
        matches!(self, Self::Pan | Self::Tilt)
    }

    /// Return `true` if this channel belongs to beam/optics/strobe shaping.
    pub fn is_beam(self) -> bool {
        matches!(
            self,
            Self::Zoom
                | Self::Focus
                | Self::Iris
                | Self::Strobe
                | Self::StrobeDuration
                | Self::Frost
                | Self::GoboWheel
                | Self::Prism
                | Self::Macro
                | Self::Reset
        )
    }

    /// Return the default merge mode (HTP for intensity, LTP for all other attributes).
    pub fn default_merge_mode(self) -> MergeMode {
        if self == Self::Intensity {
            MergeMode::Htp
        } else {
            MergeMode::Ltp
        }
    }
}

/// Semantic merge mode for a DMX channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MergeMode {
    Htp,
    Ltp,
}

/// Immutable absolute DMX address coordinate (`universe`, `address` in `1..=512`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct DmxAddress {
    pub universe: u16,
    pub address: u16,
}

impl DmxAddress {
    /// Create a validated [`DmxAddress`] (`address` must be `1..=512`).
    pub fn new(universe: u16, address: u16) -> Result<Self, DeviceError> {
        if !(1..=512).contains(&address) {
            return Err(DeviceError::InvalidAddress { universe, address });
        }
        Ok(Self { universe, address })
    }

    /// Return a new address shifted by `delta` DMX slots within the same universe.
    pub fn offset(self, delta: u16) -> Result<Self, DeviceError> {
        let next = self.address.saturating_add(delta);
        Self::new(self.universe, next)
    }

    /// Return the 0-based channel slot (`0..512`).
    pub fn zero_based_slot(self) -> usize {
        usize::from(self.address - 1)
    }
}

/// DMX channel bit resolution (8-bit, 16-bit, or 24-bit).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Resolution {
    #[default]
    Bits8 = 8,
    Bits16 = 16,
    Bits24 = 24,
}

impl Resolution {
    /// Return the number of DMX slots occupied by this resolution (`1`, `2`, or `3`).
    pub fn byte_count(self) -> usize {
        match self {
            Self::Bits8 => 1,
            Self::Bits16 => 2,
            Self::Bits24 => 3,
        }
    }

    /// Return the maximum unsigned integer value for this resolution.
    pub fn max_raw(self) -> u32 {
        match self {
            Self::Bits8 => 255,
            Self::Bits16 => 65_535,
            Self::Bits24 => 16_777_215,
        }
    }
}

/// Named DMX sub-range within a channel (e.g. Open, Strobe, Gobo slot).
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ChannelRange {
    pub dmx_from: u8,
    pub dmx_to: u8,
    pub name: String,
    pub physical_from: Option<f32>,
    pub physical_to: Option<f32>,
    #[serde(default)]
    pub wheel_slot: Option<u16>,
    #[serde(default)]
    pub color_hex: Option<String>,
    #[serde(default)]
    pub gobo_name: Option<String>,
}

impl ChannelRange {
    /// Return `true` if `dmx` falls within `[dmx_from, dmx_to]`.
    pub fn contains(&self, dmx: u8) -> bool {
        (self.dmx_from..=self.dmx_to).contains(&dmx)
    }
}

/// Single logical fixture attribute backed by 1, 2, or 3 DMX bytes.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Channel {
    pub channel_type: ChannelType,
    pub label: String,
    pub offset: u16,
    pub fine_offset: Option<u16>,
    pub resolution: Resolution,
    pub value: f32,
    pub default_value: f32,
    pub highlight_value: f32,
    pub merge_mode: MergeMode,
    pub ranges: Vec<ChannelRange>,
}

impl Channel {
    /// Construct a new channel initialized to `default_value`.
    pub fn new(
        channel_type: ChannelType,
        label: impl Into<String>,
        offset: u16,
        resolution: Resolution,
        default_value: f32,
        highlight_value: f32,
        ranges: Vec<ChannelRange>,
    ) -> Self {
        let clamped_default = default_value.clamp(0.0, 1.0);
        Self {
            channel_type,
            label: label.into(),
            offset,
            fine_offset: None,
            resolution,
            value: clamped_default,
            default_value: clamped_default,
            highlight_value: highlight_value.clamp(0.0, 1.0),
            merge_mode: channel_type.default_merge_mode(),
            ranges,
        }
    }

    /// Set normalized value clamped to `[0.0, 1.0]`.
    pub fn set_normalized(&mut self, val: f32) {
        self.value = if val.is_finite() {
            val.clamp(0.0, 1.0)
        } else {
            0.0
        };
    }

    /// Return current normalized value in `[0.0, 1.0]`.
    pub fn normalized(&self) -> f32 {
        self.value
    }

    /// Encode current normalized value as 1, 2, or 3 big-endian DMX bytes.
    pub fn to_dmx_bytes(&self) -> Vec<u8> {
        let max_raw = self.resolution.max_raw() as f64;
        let raw = (f64::from(self.value.clamp(0.0, 1.0)) * max_raw).round() as u32;
        match self.resolution {
            Resolution::Bits8 => vec![raw as u8],
            Resolution::Bits16 => vec![((raw >> 8) & 0xFF) as u8, (raw & 0xFF) as u8],
            Resolution::Bits24 => vec![
                ((raw >> 16) & 0xFF) as u8,
                ((raw >> 8) & 0xFF) as u8,
                (raw & 0xFF) as u8,
            ],
        }
    }

    /// Decode 1, 2, or 3 big-endian DMX bytes into `[0.0, 1.0]`.
    pub fn set_from_dmx_bytes(&mut self, bytes: &[u8]) {
        let needed = self.resolution.byte_count();
        if bytes.len() < needed {
            return;
        }
        let raw = match self.resolution {
            Resolution::Bits8 => u32::from(bytes[0]),
            Resolution::Bits16 => (u32::from(bytes[0]) << 8) | u32::from(bytes[1]),
            Resolution::Bits24 => {
                (u32::from(bytes[0]) << 16) | (u32::from(bytes[1]) << 8) | u32::from(bytes[2])
            }
        };
        self.value = (raw as f32) / (self.resolution.max_raw() as f32);
    }

    /// Reset channel to its `default_value`.
    pub fn home(&mut self) {
        self.value = self.default_value;
    }

    /// Set channel to its `highlight_value`.
    pub fn locate(&mut self) {
        self.value = self.highlight_value;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dmx_address_validates_bounds_and_offsets() {
        assert!(DmxAddress::new(1, 0).is_err());
        assert!(DmxAddress::new(1, 513).is_err());
        let a = DmxAddress::new(2, 10).expect("valid addr");
        assert_eq!(a.zero_based_slot(), 9);
        assert_eq!(
            a.offset(5),
            Ok(DmxAddress {
                universe: 2,
                address: 15
            })
        );
        assert!(a.offset(503).is_err());
    }

    #[test]
    fn channel_8_16_24_bit_roundtrips() {
        for res in [Resolution::Bits8, Resolution::Bits16, Resolution::Bits24] {
            let mut ch = Channel::new(ChannelType::Pan, "Pan", 0, res, 0.5, 0.5, Vec::new());
            ch.set_normalized(0.75);
            let bytes = ch.to_dmx_bytes();
            assert_eq!(bytes.len(), res.byte_count());

            let mut decoded = Channel::new(ChannelType::Pan, "Pan", 0, res, 0.0, 0.0, Vec::new());
            decoded.set_from_dmx_bytes(&bytes);
            assert!((decoded.normalized() - 0.75).abs() < 0.005);
        }
    }
}
