//! Channel and attribute parking manager (`ParkManager`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Stores parked intensity levels and named attribute overrides per channel.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct ParkManager {
    channels: BTreeMap<u32, f32>,
    attributes: BTreeMap<(u32, String), f32>,
}

impl ParkManager {
    /// Create an empty park manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Park `channel` intensity at normalized `level` (`0.0..=1.0`).
    pub fn park_channel(&mut self, channel: u32, level: f32) {
        self.channels.insert(channel, level.clamp(0.0, 1.0));
    }

    /// Unpark `channel` intensity.
    pub fn unpark_channel(&mut self, channel: u32) -> Option<f32> {
        self.channels.remove(&channel)
    }

    /// Park a named attribute on `channel` at normalized `value` (`0.0..=1.0`).
    pub fn park_attr(&mut self, channel: u32, attr: impl Into<String>, value: f32) {
        self.attributes
            .insert((channel, attr.into()), value.clamp(0.0, 1.0));
    }

    /// Unpark a named attribute on `channel`.
    pub fn unpark_attr(&mut self, channel: u32, attr: &str) -> Option<f32> {
        self.attributes.remove(&(channel, attr.to_string()))
    }

    /// Return parked intensity for `channel`, if parked.
    pub fn channel_level(&self, channel: u32) -> Option<f32> {
        self.channels.get(&channel).copied()
    }

    /// Return parked value for `(channel, attr)`, if parked.
    pub fn attr_level(&self, channel: u32, attr: &str) -> Option<f32> {
        self.attributes.get(&(channel, attr.to_string())).copied()
    }

    /// Return `true` if `channel` has any parked intensity or attribute.
    pub fn is_parked(&self, channel: u32) -> bool {
        self.channels.contains_key(&channel) || self.attributes.keys().any(|(ch, _)| *ch == channel)
    }

    /// Iterate over all parked channel intensities as `(channel, level)`.
    pub fn parked_channels(&self) -> impl Iterator<Item = (u32, f32)> + '_ {
        self.channels.iter().map(|(&ch, &level)| (ch, level))
    }

    /// Iterate over all parked channel attributes as `(channel, attr_name, value)`.
    pub fn parked_attributes(&self) -> impl Iterator<Item = (u32, &str, f32)> + '_ {
        self.attributes
            .iter()
            .map(|((ch, attr), &value)| (*ch, attr.as_str(), value))
    }

    /// Clear all parked channels and attributes.
    pub fn clear(&mut self) {
        self.channels.clear();
        self.attributes.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn park_and_unpark_channel_and_attributes() {
        let mut park = ParkManager::new();
        park.park_channel(5, 0.75);
        park.park_attr(5, "pan", 0.5);
        assert!(park.is_parked(5));
        assert_eq!(park.channel_level(5), Some(0.75));
        assert_eq!(park.attr_level(5, "pan"), Some(0.5));
        park.unpark_channel(5);
        assert!(park.is_parked(5));
        park.unpark_attr(5, "pan");
        assert!(!park.is_parked(5));
    }
}
