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
}

/// Single assignable fader slot.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Fader {
    pub index: u16,
    pub fader_type: FaderType,
    pub target_id: Option<u32>,
    pub text: String,
    pub level: f32,
    pub flags: FaderFlags,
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
            },
        );

        assert_eq!(bank.step_page(1), 2);
        bank.active_page = 1;
        bank.skip_empty_pages = true;
        assert_eq!(bank.step_page(1), 4);
        assert_eq!(bank.step_page(-1), 1);
    }
}
