//! Universe protocol configuration and validation.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Default number of active DMX universes created for a new show.
pub const DEFAULT_UNIVERSE_COUNT: u16 = 4;

/// Errors returned when validating DMX universe protocol settings.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigError {
    #[error("ArtNet net must be 0..=127, got {0}")]
    InvalidArtNetNet(u8),
    #[error("ArtNet sub must be 0..=15, got {0}")]
    InvalidArtNetSub(u8),
    #[error("sACN priority must be 1..=200, got {0}")]
    InvalidSacnPriority(u8),
    #[error("sACN sync_address must be 0..=63999, got {0}")]
    InvalidSacnSyncAddress(u16),
    #[error("Protocol sACN is not allowed on universe 0")]
    UniverseZeroForbiddenForSacn,
}

/// Supported DMX output transport protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    ArtNet,
    Sacn,
    DmxUsbPro,
}

/// Art-Net universe addressing and synchronization settings.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ArtNetSettings {
    /// Net address (`0..=127`).
    pub net: u8,
    /// Sub-Net address (`0..=15`).
    pub sub: u8,
    /// Enable ArtSync frame synchronization.
    pub sync_active: bool,
}

impl ArtNetSettings {
    /// Validate Art-Net net and sub-net ranges.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if self.net > 127 {
            return Err(ConfigError::InvalidArtNetNet(self.net));
        }
        if self.sub > 15 {
            return Err(ConfigError::InvalidArtNetSub(self.sub));
        }
        Ok(())
    }

    /// Pack 15-bit Art-Net Port-Address (`net << 8 | sub << 4 | (universe_id & 0x0F)`).
    pub fn artnet_universe(&self, universe_id: u16) -> u16 {
        ((u16::from(self.net) & 0x7F) << 8)
            | ((u16::from(self.sub) & 0x0F) << 4)
            | (universe_id & 0x0F)
    }
}

/// sACN (E1.31) universe priority and synchronization settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SacnSettings {
    /// Packet priority (`1..=200`, default `100`).
    pub priority: u8,
    /// Optional E1.31 synchronization universe (`0..=63999`, `0` = disabled).
    pub sync_address: u16,
}

impl Default for SacnSettings {
    fn default() -> Self {
        Self {
            priority: 100,
            sync_address: 0,
        }
    }
}

impl SacnSettings {
    /// Validate sACN priority and sync universe bounds.
    pub fn validate(&self) -> Result<(), ConfigError> {
        if !(1..=200).contains(&self.priority) {
            return Err(ConfigError::InvalidSacnPriority(self.priority));
        }
        if self.sync_address > 63999 {
            return Err(ConfigError::InvalidSacnSyncAddress(self.sync_address));
        }
        Ok(())
    }
}

/// Enttec DMX USB Pro serial port and hardware model settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DmxUsbProSettings {
    /// Serial device path or `"Auto-detect"`.
    pub port: String,
    /// Output port index (`1` for V1 / Mk2 port 1, `2` for Mk2 port 2).
    pub port_index: u8,
    /// Device model selector (`"Auto-detect"`, `"Pro V1"`, `"Pro Mk2"`).
    pub model: String,
}

impl Default for DmxUsbProSettings {
    fn default() -> Self {
        Self {
            port: "Auto-detect".to_string(),
            port_index: 1,
            model: "Auto-detect".to_string(),
        }
    }
}

/// Per-universe protocol configuration.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UniverseConfig {
    id: u16,
    protocols: BTreeSet<Protocol>,
    pub artnet: ArtNetSettings,
    pub sacn: SacnSettings,
    pub dmx_usb_pro: DmxUsbProSettings,
}

impl UniverseConfig {
    /// Create a new disabled universe configuration for `universe_id`.
    pub fn new(universe_id: u16) -> Self {
        Self {
            id: universe_id,
            protocols: BTreeSet::new(),
            artnet: ArtNetSettings::default(),
            sacn: SacnSettings::default(),
            dmx_usb_pro: DmxUsbProSettings::default(),
        }
    }

    /// Return the universe number.
    pub fn universe_id(&self) -> u16 {
        self.id
    }

    /// Return the set of active protocols for this universe.
    pub fn protocols(&self) -> &BTreeSet<Protocol> {
        &self.protocols
    }

    fn check_allowed(&self, protocol: Protocol) -> Result<(), ConfigError> {
        if self.id == 0 && protocol == Protocol::Sacn {
            return Err(ConfigError::UniverseZeroForbiddenForSacn);
        }
        Ok(())
    }

    /// Enable `protocol` on this universe, rejecting forbidden combinations.
    pub fn enable(&mut self, protocol: Protocol) -> Result<(), ConfigError> {
        self.check_allowed(protocol)?;
        self.protocols.insert(protocol);
        Ok(())
    }

    /// Disable `protocol` on this universe.
    pub fn disable(&mut self, protocol: Protocol) {
        self.protocols.remove(&protocol);
    }

    /// Replace the active protocol set after validating every entry.
    pub fn set_protocols<I>(&mut self, protocols: I) -> Result<(), ConfigError>
    where
        I: IntoIterator<Item = Protocol>,
    {
        let next: BTreeSet<Protocol> = protocols.into_iter().collect();
        for &p in &next {
            self.check_allowed(p)?;
        }
        self.protocols = next;
        Ok(())
    }

    /// Disable all protocols on this universe.
    pub fn disable_all(&mut self) {
        self.protocols.clear();
    }

    /// Validate all nested protocol settings.
    pub fn validate(&self) -> Result<(), ConfigError> {
        for &p in &self.protocols {
            self.check_allowed(p)?;
        }
        self.artnet.validate()?;
        self.sacn.validate()?;
        Ok(())
    }
}

/// Ordered collection of universe configurations indexed by universe ID.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct UniverseMap {
    universes: BTreeMap<u16, UniverseConfig>,
}

impl UniverseMap {
    /// Create an empty universe map.
    pub fn new() -> Self {
        Self::default()
    }

    /// Build a default map containing universes `1..=count`.
    pub fn default_map(count: u16) -> Self {
        let mut map = Self::new();
        for id in 1..=count {
            map.insert(UniverseConfig::new(id));
        }
        map
    }

    /// Insert or replace a universe configuration.
    pub fn insert(&mut self, config: UniverseConfig) -> Option<UniverseConfig> {
        self.universes.insert(config.universe_id(), config)
    }

    /// Remove a universe configuration by ID.
    pub fn remove(&mut self, universe_id: u16) -> Option<UniverseConfig> {
        self.universes.remove(&universe_id)
    }

    /// Look up a universe configuration by ID.
    pub fn get(&self, universe_id: u16) -> Option<&UniverseConfig> {
        self.universes.get(&universe_id)
    }

    /// Look up a mutable universe configuration by ID.
    pub fn get_mut(&mut self, universe_id: u16) -> Option<&mut UniverseConfig> {
        self.universes.get_mut(&universe_id)
    }

    /// Iterate over `(universe_id, config)` pairs in ascending order.
    pub fn iter(&self) -> impl Iterator<Item = (&u16, &UniverseConfig)> {
        self.universes.iter()
    }

    /// Return the number of configured universes.
    pub fn len(&self) -> usize {
        self.universes.len()
    }

    /// Return `true` if no universes are configured.
    pub fn is_empty(&self) -> bool {
        self.universes.is_empty()
    }

    /// Ensure `universe_id` (`>= 1`) exists in the map, enabling Art-Net and sACN if newly added.
    pub fn ensure_universe(&mut self, universe_id: u16) -> bool {
        if universe_id == 0 || self.universes.contains_key(&universe_id) {
            return false;
        }
        let mut cfg = UniverseConfig::new(universe_id);
        let _ = cfg.enable(Protocol::ArtNet);
        let _ = cfg.enable(Protocol::Sacn);
        self.universes.insert(universe_id, cfg);
        true
    }
}

/// Build the default show [`UniverseMap`] (`1..=DEFAULT_UNIVERSE_COUNT`) with Art-Net and sACN enabled.
pub fn default_universe_map() -> UniverseMap {
    let mut map = UniverseMap::new();
    for id in 1..=DEFAULT_UNIVERSE_COUNT {
        map.ensure_universe(id);
    }
    map
}

/// Save a [`UniverseMap`] as pretty-printed JSON (`universes.json`).
pub fn save_universe_map(path: &std::path::Path, map: &UniverseMap) -> std::io::Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(map)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))?;
    std::fs::write(path, json)
}

/// Load a [`UniverseMap`] from a JSON file (`universes.json`).
pub fn load_universe_map(path: &std::path::Path) -> std::io::Result<UniverseMap> {
    let bytes = std::fs::read(path)?;
    serde_json::from_slice(&bytes)
        .map_err(|err| std::io::Error::new(std::io::ErrorKind::InvalidData, err))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn universe_zero_rejects_sacn_but_allows_artnet() {
        let mut u0 = UniverseConfig::new(0);
        assert_eq!(
            u0.enable(Protocol::Sacn),
            Err(ConfigError::UniverseZeroForbiddenForSacn)
        );
        assert!(u0.enable(Protocol::ArtNet).is_ok());
        assert!(u0.protocols().contains(&Protocol::ArtNet));

        u0.disable(Protocol::ArtNet);
        assert!(u0.protocols().is_empty());
    }

    #[test]
    fn settings_validation_enforces_protocol_bounds() {
        assert_eq!(
            ArtNetSettings {
                net: 128,
                sub: 0,
                sync_active: false
            }
            .validate(),
            Err(ConfigError::InvalidArtNetNet(128))
        );
        assert_eq!(
            ArtNetSettings {
                net: 0,
                sub: 16,
                sync_active: false
            }
            .validate(),
            Err(ConfigError::InvalidArtNetSub(16))
        );
        assert_eq!(
            SacnSettings {
                priority: 0,
                sync_address: 0
            }
            .validate(),
            Err(ConfigError::InvalidSacnPriority(0))
        );
        assert_eq!(
            SacnSettings {
                priority: 201,
                sync_address: 0
            }
            .validate(),
            Err(ConfigError::InvalidSacnPriority(201))
        );
        assert_eq!(
            SacnSettings {
                priority: 100,
                sync_address: 64000
            }
            .validate(),
            Err(ConfigError::InvalidSacnSyncAddress(64000))
        );
    }

    #[test]
    fn default_universe_map_creates_one_based_universes() {
        let mut map = UniverseMap::default_map(4);
        assert_eq!(map.len(), 4);
        assert!(map.get(1).is_some());
        assert!(map.get(4).is_some());
        assert!(map.get(0).is_none());

        if let Some(cfg) = map.get_mut(1) {
            cfg.enable(Protocol::Sacn).expect("u1 allows sACN");
        }
        assert!(
            map.get(1)
                .is_some_and(|c| c.protocols().contains(&Protocol::Sacn))
        );

        let mut def = default_universe_map();
        assert_eq!(def.len(), usize::from(DEFAULT_UNIVERSE_COUNT));
        for id in 1..=DEFAULT_UNIVERSE_COUNT {
            let cfg = def.get(id).expect("default universe exists");
            assert!(cfg.protocols().contains(&Protocol::ArtNet));
            assert!(cfg.protocols().contains(&Protocol::Sacn));
        }
        assert!(!def.ensure_universe(0));
        assert!(!def.ensure_universe(1));
        assert!(def.ensure_universe(7));
        assert!(def.get(7).is_some_and(|c| {
            c.protocols().contains(&Protocol::ArtNet) && c.protocols().contains(&Protocol::Sacn)
        }));
    }

    #[test]
    fn artnet_settings_packs_15bit_port_address() {
        let settings = ArtNetSettings {
            net: 3,
            sub: 5,
            sync_active: false,
        };
        assert_eq!(settings.artnet_universe(2), (3 << 8) | (5 << 4) | 2);
    }

    #[test]
    fn saves_and_loads_universe_map_json_roundtrip() {
        let mut map = UniverseMap::default_map(2);
        if let Some(cfg) = map.get_mut(1) {
            cfg.enable(Protocol::Sacn).expect("enable sacn");
        }
        if let Some(cfg) = map.get_mut(2) {
            cfg.enable(Protocol::ArtNet).expect("enable artnet");
        }

        let dir = std::env::temp_dir().join("olc_dmx_universes_test");
        let path = dir.join("universes.json");
        save_universe_map(&path, &map).expect("save universe map");
        let back = load_universe_map(&path).expect("load universe map");
        assert_eq!(back, map);
        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }
}
