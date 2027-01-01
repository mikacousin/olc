//! Fixture definitions, DMX mode layouts, and the searchable fixture library.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::channel::{ChannelRange, ChannelType, FixtureType, Resolution};
use crate::color::FixtureColorProfile;

/// Blueprint for a single logical channel inside a [`DmxModeDefinition`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ChannelDefinition {
    pub channel_type: ChannelType,
    pub offset: u16,
    pub fine_offset: Option<u16>,
    pub label: String,
    pub resolution: Resolution,
    pub default_value: f32,
    pub highlight_value: f32,
    pub ranges: Vec<ChannelRange>,
}

impl ChannelDefinition {
    /// Construct an 8-bit channel definition with normalized `[0.0, 1.0]` defaults.
    pub fn simple(
        channel_type: ChannelType,
        offset: u16,
        label: impl Into<String>,
        default_u8: u8,
        highlight_u8: u8,
    ) -> Self {
        Self {
            channel_type,
            offset,
            fine_offset: None,
            label: label.into(),
            resolution: Resolution::Bits8,
            default_value: f32::from(default_u8) / 255.0,
            highlight_value: f32::from(highlight_u8) / 255.0,
            ranges: Vec::new(),
        }
    }

    /// Construct a 16-bit channel definition with normalized `[0.0, 1.0]` defaults.
    pub fn fine16(
        channel_type: ChannelType,
        offset: u16,
        label: impl Into<String>,
        default_norm: f32,
        highlight_norm: f32,
    ) -> Self {
        Self {
            channel_type,
            offset,
            fine_offset: None,
            label: label.into(),
            resolution: Resolution::Bits16,
            default_value: default_norm.clamp(0.0, 1.0),
            highlight_value: highlight_norm.clamp(0.0, 1.0),
            ranges: Vec::new(),
        }
    }
}

/// Complete DMX personality mode for a fixture definition.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DmxModeDefinition {
    pub name: String,
    pub description: String,
    pub channels: Vec<ChannelDefinition>,
}

impl DmxModeDefinition {
    /// Return the total DMX channel footprint occupied by this mode.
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
}

/// Reusable fixture personality definition (built-in or imported from GDTF).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FixtureDefinition {
    pub manufacturer: String,
    pub model: String,
    pub fixture_type: FixtureType,
    pub dmx_modes: Vec<DmxModeDefinition>,
    pub notes: String,
    pub is_builtin: bool,
    pub default_beam_angle: f32,
    pub default_beam_ratio: f32,
    #[serde(default)]
    pub color_profile: Option<FixtureColorProfile>,
}

impl FixtureDefinition {
    /// Return the canonical `"Manufacturer/Model"` lookup key.
    pub fn key(&self) -> String {
        format!("{}/{}", self.manufacturer, self.model)
    }

    /// Look up a DMX mode by exact name.
    pub fn mode(&self, name: &str) -> Option<&DmxModeDefinition> {
        self.dmx_modes.iter().find(|m| m.name == name)
    }

    /// Return the first (default) DMX mode, if any.
    pub fn default_mode(&self) -> Option<&DmxModeDefinition> {
        self.dmx_modes.first()
    }
}

/// Searchable registry of [`FixtureDefinition`] entries.
#[derive(Debug, Clone, Default)]
pub struct FixtureLibrary {
    entries: BTreeMap<String, FixtureDefinition>,
}

impl FixtureLibrary {
    /// Create an empty fixture library.
    pub fn new() -> Self {
        Self::default()
    }

    /// Register or replace a fixture definition.
    pub fn register(&mut self, def: FixtureDefinition) {
        self.entries.insert(def.key(), def);
    }

    /// Retrieve a definition by exact manufacturer and model.
    pub fn get(&self, manufacturer: &str, model: &str) -> Option<&FixtureDefinition> {
        let key = format!("{manufacturer}/{model}");
        self.entries.get(&key)
    }

    /// Remove and return a definition by exact manufacturer and model.
    pub fn remove(&mut self, manufacturer: &str, model: &str) -> Option<FixtureDefinition> {
        let key = format!("{manufacturer}/{model}");
        self.entries.remove(&key)
    }

    /// Case-insensitive substring search across manufacturer and model.
    pub fn search(&self, query: &str) -> Vec<&FixtureDefinition> {
        let q = query.trim().to_ascii_lowercase();
        if q.is_empty() {
            return self.entries.values().collect();
        }
        self.entries
            .values()
            .filter(|d| {
                d.manufacturer.to_ascii_lowercase().contains(&q)
                    || d.model.to_ascii_lowercase().contains(&q)
            })
            .collect()
    }

    /// Iterate over all registered definitions.
    pub fn all(&self) -> impl Iterator<Item = &FixtureDefinition> {
        self.entries.values()
    }

    /// Return the number of registered definitions.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Return `true` if the library contains no definitions.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_footprint_and_library_search_work() {
        let mode = DmxModeDefinition {
            name: "16-bit".into(),
            description: "Pan/Tilt 16-bit + Dim".into(),
            channels: vec![
                ChannelDefinition::fine16(ChannelType::Pan, 0, "Pan", 0.5, 0.5),
                ChannelDefinition::simple(ChannelType::Intensity, 2, "Dimmer", 0, 255),
            ],
        };
        assert_eq!(mode.footprint(), 3);

        let def = FixtureDefinition {
            manufacturer: "Generic".into(),
            model: "Test Spot".into(),
            fixture_type: FixtureType::MovingHead,
            dmx_modes: vec![mode],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 20.0,
            default_beam_ratio: 0.8,
            color_profile: None,
        };
        let mut lib = FixtureLibrary::new();
        lib.register(def);
        assert_eq!(lib.len(), 1);
        assert!(lib.get("Generic", "Test Spot").is_some());
        assert_eq!(lib.search("spot").len(), 1);
        assert!(lib.search("wash").is_empty());
        assert!(lib.remove("Generic", "Test Spot").is_some());
        assert!(lib.is_empty());
    }

    #[test]
    fn json_roundtrip_handles_optional_color_profile() {
        let def = FixtureDefinition {
            manufacturer: "Acme".into(),
            model: "Profile".into(),
            fixture_type: FixtureType::LedPar,
            dmx_modes: vec![],
            notes: String::new(),
            is_builtin: false,
            default_beam_angle: 25.0,
            default_beam_ratio: 0.7,
            color_profile: Some(FixtureColorProfile::default_rgbw()),
        };
        let json = serde_json::to_string(&def).expect("serialize");
        let parsed: FixtureDefinition = serde_json::from_str(&json).expect("deserialize");
        assert_eq!(parsed, def);
    }
}
