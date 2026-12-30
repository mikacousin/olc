//! Manual programmer / live parameter state (`LiveParameterState`).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Stores manual (programmer) intensity and named attribute overrides per channel.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct LiveParameterState {
    intensities: BTreeMap<u32, f32>,
    attributes: BTreeMap<u32, BTreeMap<String, f32>>,
    attribute_timestamps: BTreeMap<(u32, String), u64>,
    clock: u64,
}

impl LiveParameterState {
    /// Create an empty live parameter state.
    pub fn new() -> Self {
        Self::default()
    }

    /// Set a manual intensity override for `channel`, clamped to `0.0..=1.0`.
    pub fn set_intensity(&mut self, channel: u32, level: f32) {
        self.intensities.insert(channel, level.clamp(0.0, 1.0));
    }

    /// Set a manual named attribute override for `channel`, clamped to `0.0..=1.0`.
    pub fn set_attr(&mut self, channel: u32, attr: impl Into<String>, value: f32) {
        let attr_name = attr.into();
        self.clock += 1;
        let ts = self.clock;
        self.attributes
            .entry(channel)
            .or_default()
            .insert(attr_name.clone(), value.clamp(0.0, 1.0));
        self.attribute_timestamps.insert((channel, attr_name), ts);
    }

    /// Return the manual intensity for `channel`, if present.
    pub fn intensity(&self, channel: u32) -> Option<f32> {
        self.intensities.get(&channel).copied()
    }

    /// Return the manual value for `(channel, attr)`, if present.
    pub fn attr(&self, channel: u32, attr: &str) -> Option<f32> {
        self.attributes
            .get(&channel)
            .and_then(|map| map.get(attr).copied())
    }

    /// Clear manual intensity for `channel`, returning the previous value if any.
    pub fn clear_intensity(&mut self, channel: u32) -> Option<f32> {
        self.intensities.remove(&channel)
    }

    /// Clear manual named attribute for `channel`, returning the previous value if any.
    pub fn clear_attr(&mut self, channel: u32, attr: &str) -> Option<f32> {
        self.attribute_timestamps
            .remove(&(channel, attr.to_string()));
        let removed = self
            .attributes
            .get_mut(&channel)
            .and_then(|map| map.remove(attr));
        if self
            .attributes
            .get(&channel)
            .is_some_and(BTreeMap::is_empty)
        {
            self.attributes.remove(&channel);
        }
        removed
    }

    /// Clear both manual intensity and all manual attributes for `channel`.
    pub fn clear_channel(&mut self, channel: u32) {
        self.intensities.remove(&channel);
        self.attributes.remove(&channel);
        self.attribute_timestamps
            .retain(|(ch, _), _| *ch != channel);
    }

    /// Clear all manual intensities and attributes across all channels.
    pub fn clear_all(&mut self) {
        self.intensities.clear();
        self.attributes.clear();
        self.attribute_timestamps.clear();
    }

    /// Return `true` if `channel` has any manual intensity or attribute override.
    pub fn has_manual(&self, channel: u32) -> bool {
        self.intensities.contains_key(&channel)
            || self
                .attributes
                .get(&channel)
                .is_some_and(|map| !map.is_empty())
    }

    /// Return `true` if there are no manual overrides on any channel.
    pub fn is_empty(&self) -> bool {
        self.intensities.is_empty() && self.attributes.is_empty()
    }

    /// Read-only view of manual channel intensities.
    pub fn intensities(&self) -> &BTreeMap<u32, f32> {
        &self.intensities
    }

    /// Read-only view of manual channel attributes.
    pub fn attributes(&self) -> &BTreeMap<u32, BTreeMap<String, f32>> {
        &self.attributes
    }

    /// Return the monotonic timestamp at which `(channel, attr)` was last set.
    pub fn attr_timestamp(&self, channel: u32, attr: &str) -> Option<u64> {
        self.attribute_timestamps
            .get(&(channel, attr.to_string()))
            .copied()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_state_clamps_and_clears_channels() {
        let mut live = LiveParameterState::new();
        assert!(live.is_empty());

        live.set_intensity(1, 1.5);
        live.set_attr(1, "pan", -0.2);
        live.set_attr(1, "tilt", 0.6);

        assert_eq!(live.intensity(1), Some(1.0));
        assert_eq!(live.attr(1, "pan"), Some(0.0));
        assert_eq!(live.attr(1, "tilt"), Some(0.6));
        assert!(live.has_manual(1));
        assert!(live.attr_timestamp(1, "tilt") > live.attr_timestamp(1, "pan"));

        live.clear_attr(1, "pan");
        assert_eq!(live.attr(1, "pan"), None);
        assert!(live.has_manual(1));

        live.clear_channel(1);
        assert!(!live.has_manual(1));
        assert!(live.is_empty());
    }
}
