//! Patched lighting device model with multipatch (`PatchPart`) and DMX slot rendering.

use serde::{Deserialize, Serialize};

use crate::channel::{Channel, ChannelType, DeviceError, DmxAddress, FixtureType};
use crate::color::{CieXyY, EmitterProfile, FixtureColorProfile};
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
    #[serde(default = "default_beam_angle")]
    pub beam_angle: f32,
    #[serde(default = "default_beam_ratio")]
    pub beam_ratio: f32,
    #[serde(default)]
    pub beam_rotation: f32,
    #[serde(default)]
    pub static_gobo: String,
    #[serde(default)]
    pub focus_point: Option<[f32; 3]>,
    #[serde(default = "default_virtual_intensity")]
    pub virtual_intensity: f32,
    #[serde(default)]
    pub color_profile: Option<FixtureColorProfile>,
    #[serde(default)]
    pub invert_pan: bool,
    #[serde(default)]
    pub invert_tilt: bool,
    #[serde(default)]
    pub swap_pan_tilt: bool,
    #[serde(default)]
    pub notes: String,
    #[serde(default)]
    pub gdtf_id: String,
}

fn default_beam_angle() -> f32 {
    25.0
}

fn default_beam_ratio() -> f32 {
    1.0
}

fn default_virtual_intensity() -> f32 {
    1.0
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
                let mut ch = Channel::new(
                    cd.channel_type,
                    cd.label.clone(),
                    cd.offset,
                    cd.resolution,
                    cd.default_value,
                    cd.highlight_value,
                    cd.ranges.clone(),
                );
                ch.fine_offset = cd.fine_offset;
                ch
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
            beam_angle: def.default_beam_angle,
            beam_ratio: def.default_beam_ratio,
            beam_rotation: 0.0,
            static_gobo: String::new(),
            focus_point: None,
            virtual_intensity: 1.0,
            color_profile: None,
            invert_pan: false,
            invert_tilt: false,
            swap_pan_tilt: false,
            notes: String::new(),
            gdtf_id: String::new(),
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
            .map(|c| {
                c.fine_offset.map_or_else(
                    || c.offset.saturating_add(c.resolution.byte_count() as u16),
                    |f| c.offset.saturating_add(1).max(f.saturating_add(1)),
                )
            })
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

    /// Set the normalized intensity `[0.0, 1.0]` on the primary intensity channel (or virtual dimmer).
    pub fn set_intensity(&mut self, val: f32) {
        let clamped = val.clamp(0.0, 1.0);
        if let Some(ch) = self.channel_by_type_mut(ChannelType::Intensity) {
            ch.set_normalized(clamped);
        } else {
            self.virtual_intensity = clamped;
        }
    }

    /// Return the current normalized intensity `[0.0, 1.0]` (hardware or virtual dimmer).
    pub fn intensity(&self) -> f32 {
        self.channel_by_type(ChannelType::Intensity)
            .map_or(self.virtual_intensity, Channel::normalized)
    }

    /// Apply a named attribute parameter (`normalized` in `0.0..=1.0`) to matching DMX channel(s).
    pub fn apply_device_parameter(&mut self, name: &str, normalized: f32) -> bool {
        let val = normalized.clamp(0.0, 1.0);
        let lower = name.trim().to_ascii_lowercase();
        let target_type = match lower.as_str() {
            "intensity" | "intens" | "dimmer" => {
                self.set_intensity(val);
                return self.channel_by_type(ChannelType::Intensity).is_some()
                    || self.channels.iter().any(|c| c.channel_type.is_color());
            }
            "pan" => Some(ChannelType::Pan),
            "tilt" => Some(ChannelType::Tilt),
            "red" => Some(ChannelType::Red),
            "green" => Some(ChannelType::Green),
            "blue" => Some(ChannelType::Blue),
            "white" => Some(ChannelType::White),
            "amber" => Some(ChannelType::Amber),
            "lime" => Some(ChannelType::Lime),
            "cyan" => Some(ChannelType::Cyan),
            "indigo" => Some(ChannelType::Indigo),
            "magenta" => Some(ChannelType::Magenta),
            "yellow" => Some(ChannelType::Yellow),
            "color_wheel" | "color_select" => Some(ChannelType::ColorWheel),
            "gobo" | "gobo_wheel" | "gobo_select" => Some(ChannelType::GoboWheel),
            "strobe" | "shutter" | "shutter_strobe" => Some(ChannelType::Strobe),
            "strobe_duration" => Some(ChannelType::StrobeDuration),
            "zoom" => Some(ChannelType::Zoom),
            "focus" | "edge" => Some(ChannelType::Focus),
            "iris" => Some(ChannelType::Iris),
            "prism" | "beam_fx_select" => Some(ChannelType::Prism),
            "frost" | "diffusion" => Some(ChannelType::Frost),
            "macro" | "_macros" => Some(ChannelType::Macro),
            "reset" | "fixture_global_reset" => Some(ChannelType::Reset),
            "color_temp" | "color_temperature" | "cto" => Some(ChannelType::ColorTemp),
            _ => None,
        };

        if let Some(ct) = target_type
            && let Some(ch) = self.channel_by_type_mut(ct)
        {
            ch.set_normalized(val);
            return true;
        }
        if let Some(ch) = self
            .channels
            .iter_mut()
            .find(|c| c.label.eq_ignore_ascii_case(&lower))
        {
            ch.set_normalized(val);
            return true;
        }
        false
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
    /// Intensity channels are scaled by each part's `proportion` (`0.0..=1.0`), and color
    /// emitters on fixtures without a hardware dimmer are scaled by `virtual_intensity`.
    pub fn render_dmx_slots(&self) -> Vec<(DmxAddress, u8)> {
        let has_hw_dimmer = self.channel_by_type(ChannelType::Intensity).is_some();
        let virt = self.virtual_intensity.clamp(0.0, 1.0);
        let pan_val = self
            .channel_by_type(ChannelType::Pan)
            .map(Channel::normalized);
        let tilt_val = self
            .channel_by_type(ChannelType::Tilt)
            .map(Channel::normalized);
        let mut out = Vec::with_capacity(self.parts.len() * self.footprint() as usize);
        for part in &self.parts {
            let prop = part.proportion.clamp(0.0, 1.0);
            for ch in &self.channels {
                let mut norm = match ch.channel_type {
                    ChannelType::Pan if self.swap_pan_tilt => {
                        tilt_val.unwrap_or_else(|| ch.normalized())
                    }
                    ChannelType::Tilt if self.swap_pan_tilt => {
                        pan_val.unwrap_or_else(|| ch.normalized())
                    }
                    _ => ch.normalized(),
                };
                if (ch.channel_type == ChannelType::Pan && self.invert_pan)
                    || (ch.channel_type == ChannelType::Tilt && self.invert_tilt)
                {
                    norm = 1.0 - norm;
                }
                let scale = if ch.channel_type == ChannelType::Intensity {
                    prop
                } else if !has_hw_dimmer && ch.channel_type.is_color() {
                    virt * prop
                } else {
                    1.0
                };
                let effective = (norm * scale).clamp(0.0, 1.0);
                let bytes = if (effective - ch.normalized()).abs() > 1e-6 {
                    let mut scaled = ch.clone();
                    scaled.set_normalized(effective);
                    scaled.to_dmx_bytes()
                } else {
                    ch.to_dmx_bytes()
                };
                if let Some(fine_off) = ch.fine_offset
                    && bytes.len() >= 2
                {
                    if let Ok(addr) = part.address.offset(ch.offset) {
                        out.push((addr, bytes[0]));
                    }
                    if let Ok(addr) = part.address.offset(fine_off) {
                        out.push((addr, bytes[1]));
                    }
                    for (idx, &b) in bytes.iter().enumerate().skip(2) {
                        if let Ok(addr) = part.address.offset(fine_off + (idx as u16 - 1)) {
                            out.push((addr, b));
                        }
                    }
                } else {
                    for (byte_idx, byte_val) in bytes.into_iter().enumerate() {
                        if let Ok(addr) = part.address.offset(ch.offset + byte_idx as u16) {
                            out.push((addr, byte_val));
                        }
                    }
                }
            }
        }
        out
    }

    /// Reset channel `idx` to its default (home) value.
    pub fn home_channel(&mut self, idx: usize) {
        if let Some(ch) = self.channels.get_mut(idx) {
            ch.home();
        }
    }

    /// Set channel `idx` to its highlight value.
    pub fn highlight_channel(&mut self, idx: usize) {
        if let Some(ch) = self.channels.get_mut(idx) {
            let hl = ch.highlight_value;
            ch.set_normalized(hl);
        }
    }

    /// Reset all channels to their default (home) values.
    pub fn home_all(&mut self) {
        for ch in &mut self.channels {
            ch.home();
        }
    }

    /// Set all channels to their highlight values.
    pub fn highlight_all(&mut self) {
        for ch in &mut self.channels {
            let hl = ch.highlight_value;
            ch.set_normalized(hl);
        }
    }

    /// Return the explicit [`FixtureColorProfile`] or synthesize one from the device's color channels.
    pub fn effective_color_profile(&self) -> FixtureColorProfile {
        if let Some(ref prof) = self.color_profile {
            return prof.clone();
        }
        let base = FixtureColorProfile::default_rgbw();
        let mut emitters = Vec::new();
        for ch in &self.channels {
            if emitters
                .iter()
                .any(|e: &EmitterProfile| e.channel_type == ch.channel_type)
            {
                continue;
            }
            if let Some(found) = base
                .emitters
                .iter()
                .find(|e| e.channel_type == ch.channel_type)
            {
                emitters.push(found.clone());
                continue;
            }
            let extra = match ch.channel_type {
                ChannelType::Amber => Some(EmitterProfile {
                    channel_type: ChannelType::Amber,
                    xy: CieXyY {
                        x: 0.575,
                        y: 0.415,
                        big_y: 0.25,
                    },
                    relative_lumen: 0.35,
                    spectrum: None,
                }),
                ChannelType::Cyan => Some(EmitterProfile {
                    channel_type: ChannelType::Cyan,
                    xy: CieXyY {
                        x: 0.15,
                        y: 0.34,
                        big_y: 0.28,
                    },
                    relative_lumen: 0.40,
                    spectrum: None,
                }),
                ChannelType::Magenta => Some(EmitterProfile {
                    channel_type: ChannelType::Magenta,
                    xy: CieXyY {
                        x: 0.38,
                        y: 0.18,
                        big_y: 0.18,
                    },
                    relative_lumen: 0.25,
                    spectrum: None,
                }),
                ChannelType::Yellow => Some(EmitterProfile {
                    channel_type: ChannelType::Yellow,
                    xy: CieXyY {
                        x: 0.44,
                        y: 0.51,
                        big_y: 0.35,
                    },
                    relative_lumen: 0.50,
                    spectrum: None,
                }),
                _ => None,
            };
            if let Some(ep) = extra {
                emitters.push(ep);
            }
        }
        if emitters.len() >= 3 {
            FixtureColorProfile {
                emitters,
                native_white: None,
            }
        } else {
            base
        }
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

    #[test]
    fn apply_device_parameter_and_virtual_dimmer_scale_rgb() {
        use crate::channel::{ChannelRange, FixtureType};
        use crate::fixture::{ChannelDefinition, DmxModeDefinition, FixtureDefinition};

        let def = FixtureDefinition {
            manufacturer: "Test".into(),
            model: "RGB3ch".into(),
            fixture_type: FixtureType::LedPar,
            dmx_modes: vec![DmxModeDefinition {
                name: "3ch".into(),
                description: String::new(),
                channels: vec![
                    ChannelDefinition::simple(ChannelType::Red, 0, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 1, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 2, "Blue", 0, 255),
                    ChannelDefinition {
                        channel_type: ChannelType::Generic,
                        offset: 3,
                        fine_offset: None,
                        label: "PrismRot".into(),
                        resolution: crate::channel::Resolution::Bits8,
                        default_value: 0.0,
                        highlight_value: 0.0,
                        ranges: Vec::<ChannelRange>::new(),
                    },
                ],
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 30.0,
            default_beam_ratio: 1.0,
            color_profile: None,
        };
        let addr = DmxAddress::new(1, 1).unwrap();
        let mut dev = LightingDevice::from_definition(1, "LED", &def, None, Some(addr)).unwrap();
        assert!(dev.apply_device_parameter("red", 1.0));
        assert!(dev.apply_device_parameter("prismrot", 0.5));
        assert!(dev.apply_device_parameter("intensity", 0.5));
        let slots = dev.render_dmx_slots();
        // Red scaled by 0.5 virtual dimmer -> ~128
        assert_eq!(slots[0].1, 128);
        assert_eq!(slots[3].1, 128);
    }

    #[test]
    fn supports_24bit_channels_per_channel_home_highlight_and_color_profile() {
        use crate::channel::Resolution;
        use crate::fixture::{ChannelDefinition, DmxModeDefinition};

        let def = FixtureDefinition {
            manufacturer: "Test".into(),
            model: "24bit Spot".into(),
            fixture_type: FixtureType::MovingHead,
            dmx_modes: vec![DmxModeDefinition {
                name: "Std".into(),
                description: String::new(),
                channels: vec![
                    ChannelDefinition {
                        channel_type: ChannelType::Pan,
                        offset: 0,
                        fine_offset: None,
                        label: "Pan".into(),
                        resolution: Resolution::Bits24,
                        default_value: 0.5,
                        highlight_value: 0.5,
                        ranges: Vec::new(),
                    },
                    ChannelDefinition::simple(ChannelType::Red, 3, "Red", 0, 255),
                    ChannelDefinition::simple(ChannelType::Green, 4, "Green", 0, 255),
                    ChannelDefinition::simple(ChannelType::Blue, 5, "Blue", 0, 255),
                ],
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 20.0,
            default_beam_ratio: 1.0,
            color_profile: None,
        };
        let addr = DmxAddress::new(1, 1).expect("addr");
        let mut dev = LightingDevice::from_definition(2, "Spot", &def, None, Some(addr))
            .expect("create 24bit device");

        dev.channels[0].set_normalized(1.0);
        let slots = dev.render_dmx_slots();
        assert_eq!(slots[0].1, 255);
        assert_eq!(slots[1].1, 255);
        assert_eq!(slots[2].1, 255);

        dev.home_channel(0);
        assert!((dev.channels[0].normalized() - 0.5).abs() < 1e-6);

        dev.highlight_channel(1);
        assert!((dev.channels[1].normalized() - 1.0).abs() < 1e-6);

        let prof = dev.effective_color_profile();
        assert_eq!(prof.emitters.len(), 3);
    }

    #[test]
    fn renders_non_contiguous_fine_offset_and_pan_tilt_invert_swap() {
        use crate::channel::Resolution;
        use crate::fixture::{ChannelDefinition, DmxModeDefinition};

        let def = FixtureDefinition {
            manufacturer: "Test".into(),
            model: "NonContig".into(),
            fixture_type: FixtureType::MovingHead,
            dmx_modes: vec![DmxModeDefinition {
                name: "Std".into(),
                description: String::new(),
                channels: vec![
                    ChannelDefinition {
                        channel_type: ChannelType::Pan,
                        offset: 0,
                        fine_offset: Some(5),
                        label: "Pan".into(),
                        resolution: Resolution::Bits16,
                        default_value: 0.0,
                        highlight_value: 0.5,
                        ranges: Vec::new(),
                    },
                    ChannelDefinition::simple(ChannelType::Tilt, 1, "Tilt", 0, 255),
                ],
            }],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 20.0,
            default_beam_ratio: 1.0,
            color_profile: None,
        };
        let addr = DmxAddress::new(1, 1).expect("addr");
        let mut dev = LightingDevice::from_definition(1, "Spot", &def, None, Some(addr)).unwrap();
        assert_eq!(dev.footprint(), 6);
        dev.channels[0].set_normalized(1.0); // Pan = 1.0
        dev.channels[1].set_normalized(0.0); // Tilt = 0.0
        dev.swap_pan_tilt = true;
        dev.invert_tilt = true;
        let slots = dev.render_dmx_slots();
        // Swapped: Pan channel receives Tilt (0.0 -> 0x0000 at slots 0 and 5)
        // Tilt channel receives Pan (1.0), inverted (0.0 -> 0 at slot 1)
        assert!(slots.contains(&(DmxAddress::new(1, 1).unwrap(), 0)));
        assert!(slots.contains(&(DmxAddress::new(1, 6).unwrap(), 0)));
        assert!(slots.contains(&(DmxAddress::new(1, 2).unwrap(), 0)));

        dev.swap_pan_tilt = false;
        dev.invert_pan = true;
        dev.channels[0].set_normalized(0.0); // inverted -> 1.0 -> 0xFFFF at 0 and 5
        let slots2 = dev.render_dmx_slots();
        assert!(slots2.contains(&(DmxAddress::new(1, 1).unwrap(), 255)));
        assert!(slots2.contains(&(DmxAddress::new(1, 6).unwrap(), 255)));
    }
}
