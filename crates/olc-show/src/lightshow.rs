//! Root `Lightshow` container aggregating patch, cues, palettes, curves, effects, and faders.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::cue::Sequence;
use crate::curve::CurveManager;
use crate::effect::EffectManager;
use crate::fader::FaderBank;
use crate::group::GroupManager;
use crate::independent::IndependentManager;
use crate::palette::PaletteManager;
use crate::park::ParkManager;
use crate::patch::PatchManager;
use crate::scene::{ShowDrapery, ShowFocusPoint, ShowMesh, ShowTruss, StageConfig};

/// Complete serializable lighting show state.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Lightshow {
    pub name: String,
    pub patch: PatchManager,
    pub curves: CurveManager,
    pub groups: GroupManager,
    pub palettes: PaletteManager,
    pub sequences: BTreeMap<u32, Sequence>,
    pub effects: EffectManager,
    pub faders: FaderBank,
    pub park: ParkManager,
    pub independents: IndependentManager,
    pub grand_master: f32,
    #[serde(default)]
    pub stage: StageConfig,
    #[serde(default)]
    pub scenery: Vec<ShowMesh>,
    #[serde(default)]
    pub focus_points: Vec<ShowFocusPoint>,
    #[serde(default)]
    pub trusses: Vec<ShowTruss>,
    #[serde(default)]
    pub draperies: Vec<ShowDrapery>,
}

impl Default for Lightshow {
    fn default() -> Self {
        Self::new("Untitled Show")
    }
}

impl Lightshow {
    /// Create a new empty show with default linear/square-root curves and Grand Master at `1.0`.
    pub fn new(name: impl Into<String>) -> Self {
        let mut sequences = BTreeMap::new();
        sequences.insert(1, Sequence::new(1, "Main"));
        Self {
            name: name.into(),
            patch: PatchManager::new(),
            curves: CurveManager::with_defaults(),
            groups: GroupManager::new(),
            palettes: PaletteManager::new(),
            sequences,
            effects: EffectManager::new(),
            faders: FaderBank::default(),
            park: ParkManager::new(),
            independents: IndependentManager::new(),
            grand_master: 1.0,
            stage: StageConfig::default(),
            scenery: Vec::new(),
            focus_points: Vec::new(),
            trusses: Vec::new(),
            draperies: Vec::new(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lightshow_serializes_and_deserializes_roundtrip() {
        let mut show = Lightshow::new("Hamlet Act I");
        show.park.park_channel(1, 0.8);
        let json = serde_json::to_string(&show).expect("serialize lightshow");
        let back: Lightshow = serde_json::from_str(&json).expect("deserialize lightshow");
        assert_eq!(back, show);
    }
}
