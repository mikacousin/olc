//! Console edit context (`LIVE` vs `BLIND` Cue/Palette editing and `Cue-Only` flag).

use olc_show::PaletteCategory;
use serde::{Deserialize, Serialize};

/// Active console editing context.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EditMode {
    #[default]
    Live,
    BlindCue {
        sequence: u32,
        cue: f64,
    },
    BlindPalette {
        category: PaletteCategory,
        number: f64,
    },
}

/// Persistent edit mode and `Cue-Only` toggle.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct EditContext {
    pub mode: EditMode,
    pub cue_only: bool,
}

impl EditContext {
    /// Return `true` when editing in any `BLIND` mode.
    pub fn is_blind(&self) -> bool {
        !matches!(self.mode, EditMode::Live)
    }

    /// Return a short UI badge label (`"LIVE"`, `"BLIND CUE 2"`, `"BLIND CP 1"`).
    pub fn badge_label(&self) -> String {
        match &self.mode {
            EditMode::Live => "LIVE".to_string(),
            EditMode::BlindCue { cue, .. } => format!("BLIND CUE {cue}"),
            EditMode::BlindPalette { category, number } => {
                let code = match category {
                    PaletteCategory::Intensity => "IP",
                    PaletteCategory::Focus => "FP",
                    PaletteCategory::Color => "CP",
                    PaletteCategory::Beam => "BP",
                    PaletteCategory::Preset => "PR",
                };
                format!("BLIND {code} {number}")
            }
        }
    }

    /// Switch back to `LIVE` mode.
    pub fn enter_live(&mut self) {
        self.mode = EditMode::Live;
    }

    /// Enter `BLIND` cue editing for `(sequence, cue)`.
    pub fn enter_blind_cue(&mut self, sequence: u32, cue: f64) {
        self.mode = EditMode::BlindCue { sequence, cue };
    }

    /// Enter `BLIND` palette editing for `(category, number)`.
    pub fn enter_blind_palette(&mut self, category: PaletteCategory, number: f64) {
        self.mode = EditMode::BlindPalette { category, number };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_between_live_and_blind_badges() {
        let mut ctx = EditContext::default();
        assert!(!ctx.is_blind());
        assert_eq!(ctx.badge_label(), "LIVE");

        ctx.enter_blind_cue(1, 2.5);
        assert!(ctx.is_blind());
        assert_eq!(ctx.badge_label(), "BLIND CUE 2.5");

        ctx.enter_blind_palette(PaletteCategory::Color, 4.0);
        assert_eq!(ctx.badge_label(), "BLIND CP 4");

        ctx.enter_live();
        assert!(!ctx.is_blind());
    }
}
