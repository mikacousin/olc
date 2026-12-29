//! Patched lighting device model with multipatch (`PatchPart`) and DMX slot rendering.

use serde::{Deserialize, Serialize};

use crate::channel::{Channel, ChannelType, DeviceError, DmxAddress, FixtureType};
use crate::fixture::FixtureDefinition;

/// Single DMX patch assignment belonging to a [`LightingDevice`] (supports two-fer / multipatch).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct PatchPart {
    pub part_number: u16,
    pub address: DmxAddress,
    /// Proportional dimmer scaling in `[0.0, 1.0]` (default `1.0`).
    pub proportion: f32,
    /// Curve ID (`0` = linear).
    pub curve_id: u16,
}

impl PatchPart {
    /// Create a full-output linear patch part at `address`.
    pub fn new(part_number: u16, address: DmxAddress) -> Self {
        Self {
            part_number,
            address,
            proportion: 1.0,
            curve_id: 0,
        }
    }
}

/// Live patched lighting fixture instance with logical channels and 1+ [`PatchPart`]s.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LightingDevice {
    pub id: u32,
    pub name: String,
    pub manufacturer: String,
    pub model: String,
    pub mode_name: String,
    pub fixture_type: FixtureType,
    pub parts: Vec<PatchPart>,
    pub channels: Vec<Channel>,
    pub position: [f32; 3],
    pub orientation: [f32; 3],
    pub gel: String,
}

impl LightingDevice {
    /// Instantiate a [`LightingDevice`] from a [`FixtureDefinition`] and optional mode/address.
    pub fn from_definition(
        id: u32,
        name: impl Into<String>,
        def: &FixtureDefinition,
        mode_name: Option<&str>,
        primary_addr: Option<DmxAddress>,
    ) -> Result<Self, DeviceError> {
        let mode = match mode_name {
            Some(m) => def
                .mode(m)
                .ok_or_else(|| DeviceError::UnknownMode(m.to_string()))?,
            None => def
                .default_mode()
                .ok_or_else(|| DeviceError::UnknownMode("(default)".to_string()))?,
        };

        let channels = mode
            .channels
            .iter()
            .map(|cd| {
                Channel::new(
                    cd.channel_type,
                    cd.label.clone(),
                    cd.offset,
                    cd.resolution,
                    cd.default_value,
                    cd.highlight_value,
                    cd.ranges.clone(),
                )
            })
            .collect();

        let parts = primary_addr
            .map(|addr| vec![PatchPart::new(1, addr)])
            .unwrap_or_default();

        Ok(Self {
            id,
            name: name.into(),
            manufacturer: def.manufacturer.clone(),
            model: def.model.clone(),
            mode_name: mode.name.clone(),
            fixture_type: def.fixture_type,
            parts,
            channels,
            position: [0.0, 0.0, 0.0],
            orientation: [0.0, 0.0, 0.0],
            gel: String::new(),
        })
    }

    /// Return the DMX address of the primary patch part (part 1, or first part), if patched.
    pub fn primary_address(&self) -> Option<DmxAddress> {
        self.parts
            .iter()
            .find(|p| p.part_number == 1)
            .or_else(|| self.parts.first())
            .map(|p| p.address)
    }

    /// Append a [`PatchPart`] (rejecting duplicate `part_number`).
    pub fn add_part(&mut self, part: PatchPart) -> Result<(), DeviceError> {
        if self.parts.iter().any(|p| p.part_number == part.part_number) {
            return Err(DeviceError::DuplicatePart(part.part_number));
        }
        self.parts.push(part);
        self.parts.sort_by_key(|p| p.part_number);
        Ok(())
    }

    /// Remove a [`PatchPart`] by `part_number`. Returns `true` if it existed.
    pub fn remove_part(&mut self, part_number: u16) -> bool {
        let before = self.parts.len();
        self.parts.retain(|p| p.part_number != part_number);
        self.parts.len() != before
    }

    /// Return the total DMX slot footprint per patched part.
    pub fn footprint(&self) -> u16 {
        self.channels
            .iter()
            .map(|c| c.offset.saturating_add(c.resolution.byte_count() as u16))
            .max()
            .unwrap_or(0)
    }

    /// Look up the first channel matching `channel_type`.
    pub fn channel_by_type(&self, channel_type: ChannelType) -> Option<&Channel> {
        self.channels
            .iter()
            .find(|c| c.channel_type == channel_type)
    }

    /// Mutably look up the first channel matching `channel_type`.
    pub fn channel_by_type_mut(&mut self, channel_type: ChannelType) -> Option<&mut Channel> {
        self.channels
            .iter_mut()
            .find(|c| c.channel_type == channel_type)
    }

    /// Set the normalized intensity `[0.0, 1.0]` on the primary intensity channel.
    pub fn set_intensity(&mut self, val: f32) {
        if let Some(ch) = self.channel_by_type_mut(ChannelType::Intensity) {
            ch.set_normalized(val);
        }
    }

    /// Return the current normalized intensity `[0.0, 1.0]`, or `0.0` if absent.
    pub fn intensity(&self) -> f32 {
        self.channel_by_type(ChannelType::Intensity)
            .map_or(0.0, Channel::normalized)
    }

    /// Set normalized RGB channels if present on this fixture.
    pub fn set_rgb(&mut self, r: f32, g: f32, b: f32) {
        if let Some(ch) = self.channel_by_type_mut(ChannelType::Red) {
            ch.set_normalized(r);
        }
        if let Some(ch) = self.channel_by_type_mut(ChannelType::Green) {
            ch.set_normalized(g);
        }
        if let Some(ch) = self.channel_by_type_mut(ChannelType::Blue) {
            ch.set_normalized(b);
        }
    }

    /// Return `[r, g, b]` if all three RGB channels exist on this fixture.
    pub fn rgb(&self) -> Option<[f32; 3]> {
        Some([
            self.channel_by_type(ChannelType::Red)?.normalized(),
            self.channel_by_type(ChannelType::Green)?.normalized(),
            self.channel_by_type(ChannelType::Blue)?.normalized(),
        ])
    }

    /// Reset every channel to its default (`home`) value.
    pub fn home(&mut self) {
        for ch in &mut self.channels {
            ch.home();
        }
    }

    /// Set every channel to its `locate` (`highlight`) value.
    pub fn locate(&mut self) {
        for ch in &mut self.channels {
            ch.locate();
        }
    }

    /// Render `(DmxAddress, byte)` slot writes across all [`PatchPart`]s.
    ///
    /// Intensity channels are scaled by each part's `proportion` (`0.0..=1.0`).
    pub fn render_dmx_slots(&self) -> Vec<(DmxAddress, u8)> {
        let mut out = Vec::with_capacity(self.parts.len() * self.footprint() as usize);
        for part in &self.parts {
            let prop = part.proportion.clamp(0.0, 1.0);
            for ch in &self.channels {
                let bytes =
                    if ch.channel_type == ChannelType::Intensity && (prop - 1.0).abs() > 1e-6 {
                        let mut scaled = ch.clone();
                        scaled.set_normalized(ch.normalized() * prop);
                        scaled.to_dmx_bytes()
                    } else {
                        ch.to_dmx_bytes()
                    };
                for (byte_idx, byte_val) in bytes.into_iter().enumerate() {
                    if let Ok(addr) = part.address.offset(ch.offset + byte_idx as u16) {
                        out.push((addr, byte_val));
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::builtin::{dimmer_definition, rgb_par_definition};

    #[test]
    fn multipatch_proportion_and_home_locate_work() {
        let dim = dimmer_definition();
        let addr1 = DmxAddress::new(1, 10).expect("addr1");
        let addr2 = DmxAddress::new(1, 20).expect("addr2");

        let mut dev = LightingDevice::from_definition(1, "Front 1", &dim, None, Some(addr1))
            .expect("create dimmer");
        dev.add_part(PatchPart {
            part_number: 2,
            address: addr2,
            proportion: 0.5,
            curve_id: 0,
        })
        .expect("add part 2");
        assert!(dev.add_part(PatchPart::new(2, addr2)).is_err());

        dev.locate();
        assert!((dev.intensity() - 1.0).abs() < 1e-6);
        let slots = dev.render_dmx_slots();
        assert_eq!(slots, vec![(addr1, 255), (addr2, 128)]);

        dev.home();
        assert!((dev.intensity() - 0.0).abs() < 1e-6);
        assert!(dev.remove_part(2));
        assert_eq!(dev.parts.len(), 1);
    }

    #[test]
    fn rgb_device_sets_and_reads_channels() {
        let rgb = rgb_par_definition();
        let addr = DmxAddress::new(1, 1).expect("addr");
        let mut dev =
            LightingDevice::from_definition(2, "PAR 1", &rgb, Some("4-ch (Dim+RGB)"), Some(addr))
                .expect("create rgb par");
        assert_eq!(dev.footprint(), 4);
        dev.set_intensity(1.0);
        dev.set_rgb(1.0, 0.5, 0.0);
        let got = dev.rgb().expect("rgb present");
        assert!((got[0] - 1.0).abs() < 1e-5);
        assert!((got[1] - 0.5).abs() < 1e-5);
        assert!((got[2] - 0.0).abs() < 1e-5);
    }
}
