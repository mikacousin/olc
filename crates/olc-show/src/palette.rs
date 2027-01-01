//! IFCB palettes (`IP`, `FP`, `CP`, `BP`) and Presets (`PR`) with Selective/By-Type/Universal modes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Palette / Preset functional category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaletteCategory {
    Intensity,
    Focus,
    Color,
    Beam,
    Preset,
}

/// Resolution scope of a [`Palette`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaletteMode {
    #[default]
    Selective,
    ByType,
    Universal,
}

/// Canonical integer key (`0.0001` precision) for indexing decimal palette numbers in a `BTreeMap`.
pub fn palette_num_key(number: f64) -> u64 {
    (number.max(0.0) * 10_000.0).round() as u64
}

/// Stored palette or preset supporting Selective, By-Type, and Universal fallbacks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Palette {
    pub category: PaletteCategory,
    pub number: f64,
    pub text: String,
    pub mode: PaletteMode,
    pub locked: bool,
    pub channels: BTreeMap<u32, f32>,
    pub device_values: BTreeMap<u32, BTreeMap<String, f32>>,
    pub by_type_channels: BTreeMap<String, f32>,
    pub by_type_values: BTreeMap<String, BTreeMap<String, f32>>,
    pub universal_intensity: Option<f32>,
    pub universal_values: BTreeMap<String, f32>,
    pub palette_refs: BTreeMap<u32, (PaletteCategory, f64)>,
}

impl Palette {
    /// Construct a new empty palette in `category` at `number`.
    pub fn new(category: PaletteCategory, number: f64, text: impl Into<String>) -> Self {
        Self {
            category,
            number,
            text: text.into(),
            mode: PaletteMode::Selective,
            locked: false,
            channels: BTreeMap::new(),
            device_values: BTreeMap::new(),
            by_type_channels: BTreeMap::new(),
            by_type_values: BTreeMap::new(),
            universal_intensity: None,
            universal_values: BTreeMap::new(),
            palette_refs: BTreeMap::new(),
        }
    }

    /// Resolve intensity for `device_id` (`fixture_type_key` used for By-Type fallback).
    pub fn resolve_intensity(&self, device_id: u32, fixture_type_key: &str) -> Option<f32> {
        if let Some(&lvl) = self.channels.get(&device_id) {
            return Some(lvl);
        }
        if matches!(self.mode, PaletteMode::ByType | PaletteMode::Universal)
            && let Some(&lvl) = self.by_type_channels.get(fixture_type_key)
        {
            return Some(lvl);
        }
        if self.mode == PaletteMode::Universal {
            return self.universal_intensity;
        }
        None
    }

    /// Resolve named attribute values for `device_id` (`Selective` -> `ByType` -> `Universal`).
    pub fn resolve_values(&self, device_id: u32, fixture_type_key: &str) -> BTreeMap<String, f32> {
        let mut out = BTreeMap::new();
        if self.mode == PaletteMode::Universal {
            for (k, &v) in &self.universal_values {
                out.insert(k.clone(), v);
            }
        }
        if matches!(self.mode, PaletteMode::ByType | PaletteMode::Universal)
            && let Some(bt) = self.by_type_values.get(fixture_type_key)
        {
            for (k, &v) in bt {
                out.insert(k.clone(), v);
            }
        }
        if let Some(sel) = self.device_values.get(&device_id) {
            for (k, &v) in sel {
                out.insert(k.clone(), v);
            }
        }
        out
    }
}

/// Registry of [`Palette`] entries indexed by `(PaletteCategory, palette_num_key(number))`.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct PaletteManager {
    palettes: BTreeMap<(PaletteCategory, u64), Palette>,
}

impl PaletteManager {
    /// Create an empty palette manager.
    pub fn new() -> Self {
        Self::default()
    }

    /// Insert or replace a palette.
    pub fn insert(&mut self, palette: Palette) -> Option<Palette> {
        self.palettes
            .insert((palette.category, palette_num_key(palette.number)), palette)
    }

    /// Retrieve a palette by category and number.
    pub fn get(&self, category: PaletteCategory, number: f64) -> Option<&Palette> {
        self.palettes.get(&(category, palette_num_key(number)))
    }

    /// Mutably retrieve a palette by category and number.
    pub fn get_mut(&mut self, category: PaletteCategory, number: f64) -> Option<&mut Palette> {
        self.palettes.get_mut(&(category, palette_num_key(number)))
    }

    /// Remove a palette by category and number.
    pub fn remove(&mut self, category: PaletteCategory, number: f64) -> Option<Palette> {
        self.palettes.remove(&(category, palette_num_key(number)))
    }

    /// List all palettes in `category` ordered by number.
    pub fn list_category(&self, category: PaletteCategory) -> Vec<&Palette> {
        self.palettes
            .iter()
            .filter_map(|((cat, _), p)| if *cat == category { Some(p) } else { None })
            .collect()
    }

    /// Return total number of stored palettes.
    pub fn len(&self) -> usize {
        self.palettes.len()
    }

    /// Return `true` if no palettes are stored.
    pub fn is_empty(&self) -> bool {
        self.palettes.is_empty()
    }

    /// Iterate over all stored palettes in `(category, palette_num_key)` order.
    pub fn iter(&self) -> impl Iterator<Item = (&(PaletteCategory, u64), &Palette)> {
        self.palettes.iter()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn palette_resolves_selective_by_type_and_universal_cascade() {
        let mut p = Palette::new(PaletteCategory::Color, 1.0, "Red");
        p.mode = PaletteMode::Universal;
        p.universal_values.insert("red".into(), 0.8);
        p.universal_values.insert("blue".into(), 0.0);

        let mut bt = BTreeMap::new();
        bt.insert("red".into(), 1.0);
        p.by_type_values.insert("Generic/RGB PAR".into(), bt);

        let mut sel = BTreeMap::new();
        sel.insert("blue".into(), 0.2);
        p.device_values.insert(10, sel);

        let resolved_10 = p.resolve_values(10, "Generic/RGB PAR");
        assert_eq!(resolved_10.get("red"), Some(&1.0));
        assert_eq!(resolved_10.get("blue"), Some(&0.2));

        let resolved_99 = p.resolve_values(99, "Other/Spot");
        assert_eq!(resolved_99.get("red"), Some(&0.8));
    }

    #[test]
    fn supports_decimal_palette_numbers() {
        let mut mgr = PaletteManager::new();
        mgr.insert(Palette::new(PaletteCategory::Color, 1.0, "One"));
        mgr.insert(Palette::new(PaletteCategory::Color, 1.5, "One Point Five"));
        mgr.insert(Palette::new(PaletteCategory::Color, 2.25, "Two Two Five"));

        assert_eq!(
            mgr.get(PaletteCategory::Color, 1.5)
                .map(|p| p.text.as_str()),
            Some("One Point Five")
        );
        let list = mgr.list_category(PaletteCategory::Color);
        assert_eq!(list.len(), 3);
        assert!((list[1].number - 1.5).abs() < 1e-6);
    }
}
