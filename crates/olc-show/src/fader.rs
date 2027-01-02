//! Fader bank pages, fader types, flags, and pinned (`fixed`) faders.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// Functional assignment of a playback or master fader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FaderType {
    #[default]
    None,
    Preset,
    Channels,
    Sequence,
    Effect,
    FxMaster,
    Main,
}

/// Behavioral flags controlling Grand Master, Record, Solo, Swop, and Lock behavior.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FaderFlags {
    pub exempt_grand_master: bool,
    pub exclude_record: bool,
    pub inhibitive: bool,
    pub solo_mode: bool,
    pub swop_protect: bool,
    pub locked: bool,
    #[serde(default)]
    pub intensity_master: bool,
}

/// Control mode for a [`FaderType::Effect`] fader.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EffectFaderMode {
    #[default]
    Size,
    Rate,
    Both,
}

fn default_max_scale() -> f32 {
    4.0
}

fn default_one() -> f32 {
    1.0
}

fn default_one_u8() -> u8 {
    1
}

/// Single assignable fader slot.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Fader {
    pub index: u16,
    pub fader_type: FaderType,
    pub target_id: Option<u32>,
    pub text: String,
    pub level: f32,
    pub flags: FaderFlags,
    #[serde(default = "default_one_u8")]
    pub width: u8,
    #[serde(default)]
    pub base_channels: BTreeMap<u32, f32>,
    #[serde(default)]
    pub effect_mode: EffectFaderMode,
    #[serde(default)]
    pub modifier_only: bool,
    #[serde(default)]
    pub effect_channels: Vec<u32>,
    #[serde(default)]
    pub min_scale: f32,
    #[serde(default = "default_max_scale")]
    pub max_scale: f32,
    #[serde(default = "default_one")]
    pub base_size_scale: f32,
    #[serde(default = "default_one")]
    pub base_rate_scale: f32,
}

impl Default for Fader {
    fn default() -> Self {
        Self {
            index: 0,
            fader_type: FaderType::None,
            target_id: None,
            text: String::new(),
            level: 0.0,
            flags: FaderFlags::default(),
            width: 1,
            base_channels: BTreeMap::new(),
            effect_mode: EffectFaderMode::Size,
            modifier_only: false,
            effect_channels: Vec::new(),
            min_scale: 0.0,
            max_scale: 4.0,
            base_size_scale: 1.0,
            base_rate_scale: 1.0,
        }
    }
}

/// Map a centered modifier fader level (`0.5 == 1.0x`) onto `[min_scale, max_scale]`.
pub fn fader_level_to_centered_scale(level: f32, min_scale: f32, max_scale: f32) -> f32 {
    let lvl = level.clamp(0.0, 1.0);
    let min_s = min_scale.max(0.0);
    let max_s = max_scale.max(1.0);
    if lvl <= 0.5 {
        min_s + (1.0 - min_s) * (lvl / 0.5)
    } else {
        1.0 + (max_s - 1.0) * ((lvl - 0.5) / 0.5)
    }
}

/// Map a `[0.0, 1.0]` fader level to an effect rate multiplier (`0.5 == 1.0x`, `1.0 == 4.0x`).
pub fn fader_level_to_rate_scale(level: f32) -> f32 {
    fader_level_to_centered_scale(level, 0.0, 4.0)
}

/// Multi-page fader bank supporting pinned (`fixed`) faders across all pages.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FaderBank {
    pub active_page: u16,
    pub max_pages: u16,
    pub faders_per_page: u16,
    #[serde(default)]
    pub skip_empty_pages: bool,
    pub pages: BTreeMap<u16, BTreeMap<u16, Fader>>,
    pub fixed_faders: BTreeMap<u16, Fader>,
}

impl Default for FaderBank {
    fn default() -> Self {
        Self {
            active_page: 1,
            max_pages: 10,
            faders_per_page: 10,
            skip_empty_pages: false,
            pages: BTreeMap::new(),
            fixed_faders: BTreeMap::new(),
        }
    }
}

impl FaderBank {
    /// Assign `fader` on `page` at `fader.index`.
    pub fn set_fader(&mut self, page: u16, fader: Fader) {
        self.pages
            .entry(page)
            .or_default()
            .insert(fader.index, fader);
    }

    /// Pin `fader` at `slot` across every page.
    pub fn fix_fader(&mut self, slot: u16, mut fader: Fader) {
        fader.index = slot;
        self.fixed_faders.insert(slot, fader);
    }

    /// Unpin a fixed fader from `slot`.
    pub fn unfix_fader(&mut self, slot: u16) -> Option<Fader> {
        self.fixed_faders.remove(&slot)
    }

    /// Return the effective fader at `(page, slot)`, giving precedence to fixed faders.
    pub fn get_effective(&self, page: u16, slot: u16) -> Option<&Fader> {
        self.fixed_faders
            .get(&slot)
            .or_else(|| self.pages.get(&page).and_then(|p| p.get(&slot)))
    }

    /// Return `true` when `page` has at least one non-fixed assigned fader.
    pub fn page_has_content(&self, page: u16) -> bool {
        if page == 1 && self.pages.is_empty() {
            return true;
        }
        self.pages.get(&page).is_some_and(|slots| {
            slots.iter().any(|(slot, f)| {
                !self.fixed_faders.contains_key(slot) && f.fader_type != FaderType::None
            })
        })
    }

    /// Compute the target page for `step` (`+1` or `-1`), respecting `skip_empty_pages`.
    pub fn next_page(&self, step: i32) -> u16 {
        let total = i32::from(self.max_pages.max(1));
        let cur = i32::from(self.active_page.clamp(1, self.max_pages.max(1)));
        let dir = if step < 0 { -1 } else { 1 };

        if !self.skip_empty_pages {
            let next = ((cur - 1 + dir).rem_euclid(total)) + 1;
            return next as u16;
        }

        for offset in 1..=total {
            let candidate = (((cur - 1 + dir * offset).rem_euclid(total)) + 1) as u16;
            if self.page_has_content(candidate) {
                return candidate;
            }
        }
        self.active_page
    }

    /// Advance `active_page` by `step` (`+1` or `-1`), respecting `skip_empty_pages`.
    pub fn step_page(&mut self, step: i32) -> u16 {
        self.active_page = self.next_page(step);
        self.active_page
    }

    /// Compose `(rate_scale, size_scale)` from all linked effect faders sharing
    /// `(effect_id, channels)` across fixed faders and all pages.
    pub fn resolve_linked_effect_scales(&self, effect_id: u32, channels: &[u32]) -> (f32, f32) {
        let mut linked: Vec<&Fader> = Vec::new();
        for f in self.fixed_faders.values() {
            if f.fader_type == FaderType::Effect
                && f.target_id == Some(effect_id)
                && f.effect_channels == channels
            {
                linked.push(f);
            }
        }
        for page_map in self.pages.values() {
            for (&slot, f) in page_map {
                if self.fixed_faders.contains_key(&slot) {
                    continue;
                }
                if f.fader_type == FaderType::Effect
                    && f.target_id == Some(effect_id)
                    && f.effect_channels == channels
                {
                    linked.push(f);
                }
            }
        }

        let (mut rate_scale, mut size_scale) =
            if let Some(master) = linked.iter().copied().find(|f| !f.modifier_only) {
                let s = if master.effect_mode == EffectFaderMode::Rate {
                    1.0
                } else {
                    master.level.clamp(0.0, 1.0)
                } * master.base_size_scale.max(0.0);
                let r = if matches!(
                    master.effect_mode,
                    EffectFaderMode::Rate | EffectFaderMode::Both
                ) {
                    fader_level_to_rate_scale(master.level)
                } else {
                    1.0
                } * master.base_rate_scale.max(0.0);
                (r, s)
            } else {
                (1.0, 1.0)
            };

        for mod_fader in linked.into_iter().filter(|f| f.modifier_only) {
            let factor = fader_level_to_centered_scale(
                mod_fader.level,
                mod_fader.min_scale,
                mod_fader.max_scale,
            );
            match mod_fader.effect_mode {
                EffectFaderMode::Rate => rate_scale *= factor,
                EffectFaderMode::Size => size_scale *= factor,
                EffectFaderMode::Both => {
                    rate_scale *= factor;
                    size_scale *= factor;
                }
            }
        }

        (rate_scale, size_scale)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fixed_fader_overrides_page_slot() {
        let mut bank = FaderBank::default();
        bank.set_fader(
            1,
            Fader {
                index: 0,
                fader_type: FaderType::Sequence,
                target_id: Some(1),
                text: "Seq 1".into(),
                level: 0.5,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );
        assert_eq!(
            bank.get_effective(1, 0).map(|f| f.text.as_str()),
            Some("Seq 1")
        );

        bank.fix_fader(
            0,
            Fader {
                index: 0,
                fader_type: FaderType::Main,
                target_id: None,
                text: "Master".into(),
                level: 1.0,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );
        assert_eq!(
            bank.get_effective(1, 0).map(|f| f.text.as_str()),
            Some("Master")
        );
        assert_eq!(
            bank.get_effective(3, 0).map(|f| f.text.as_str()),
            Some("Master")
        );
        bank.unfix_fader(0);
        assert_eq!(
            bank.get_effective(1, 0).map(|f| f.text.as_str()),
            Some("Seq 1")
        );
    }

    #[test]
    fn skip_empty_pages_jumps_to_populated_pages() {
        let mut bank = FaderBank {
            max_pages: 5,
            skip_empty_pages: false,
            ..Default::default()
        };
        bank.set_fader(
            1,
            Fader {
                index: 0,
                fader_type: FaderType::Sequence,
                target_id: Some(1),
                text: "Seq 1".into(),
                level: 1.0,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );
        bank.set_fader(
            4,
            Fader {
                index: 0,
                fader_type: FaderType::Preset,
                target_id: Some(2),
                text: "Preset 2".into(),
                level: 0.0,
                flags: FaderFlags::default(),
                ..Default::default()
            },
        );

        assert_eq!(bank.step_page(1), 2);
        bank.active_page = 1;
        bank.skip_empty_pages = true;
        assert_eq!(bank.step_page(1), 4);
        assert_eq!(bank.step_page(-1), 1);
    }

    #[test]
    fn resolves_linked_effect_faders_for_size_and_modifier_rate() {
        let mut bank = FaderBank::default();
        bank.set_fader(
            1,
            Fader {
                index: 0,
                fader_type: FaderType::Effect,
                target_id: Some(3),
                text: "FX 3 Size".into(),
                level: 0.8,
                effect_mode: EffectFaderMode::Size,
                modifier_only: false,
                effect_channels: vec![1, 2],
                ..Default::default()
            },
        );
        bank.set_fader(
            1,
            Fader {
                index: 1,
                fader_type: FaderType::Effect,
                target_id: Some(3),
                text: "FX 3 Rate".into(),
                level: 0.5,
                effect_mode: EffectFaderMode::Rate,
                modifier_only: true,
                effect_channels: vec![1, 2],
                ..Default::default()
            },
        );

        let (rate_50, size_50) = bank.resolve_linked_effect_scales(3, &[1, 2]);
        assert!((rate_50 - 1.0).abs() < 1e-5);
        assert!((size_50 - 0.8).abs() < 1e-5);

        if let Some(mod_f) = bank.pages.get_mut(&1).and_then(|p| p.get_mut(&1)) {
            mod_f.level = 1.0;
        }
        let (rate_100, size_100) = bank.resolve_linked_effect_scales(3, &[1, 2]);
        assert!((rate_100 - 4.0).abs() < 1e-5);
        assert!((size_100 - 0.8).abs() < 1e-5);
    }
}
