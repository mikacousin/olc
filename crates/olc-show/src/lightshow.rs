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
use crate::scene::{PlotAnnotation, ShowDrapery, ShowFocusPoint, ShowMesh, ShowTruss, StageConfig};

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
    #[serde(default)]
    pub home_preset: Option<u32>,
    #[serde(default)]
    pub universe_map: BTreeMap<u16, String>,
    #[serde(default)]
    pub plot_layers: BTreeMap<String, bool>,
    #[serde(default)]
    pub plot_annotations: Vec<PlotAnnotation>,
    #[serde(default)]
    pub gobo_library: BTreeMap<String, String>,
    #[serde(default)]
    pub controller_bindings: BTreeMap<String, serde_json::Value>,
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
            home_preset: None,
            universe_map: BTreeMap::new(),
            plot_layers: BTreeMap::new(),
            plot_annotations: Vec::new(),
            gobo_library: BTreeMap::new(),
            controller_bindings: BTreeMap::new(),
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
        show.home_preset = Some(10);
        show.universe_map.insert(1, "sACN Front".into());
        show.plot_layers.insert("Rigging".into(), true);
        show.plot_annotations.push(PlotAnnotation {
            text: "LX 1".into(),
            layer: "Rigging".into(),
            position: [0.0, 2.5],
            color: [1.0, 0.9, 0.4],
        });
        show.gobo_library
            .insert("Breakup 1".into(), "gobo_breakup_1".into());
        show.controller_bindings
            .insert("osc".into(), serde_json::json!({ "port": 8000 }));
        let json = serde_json::to_string(&show).expect("serialize lightshow");
        let back: Lightshow = serde_json::from_str(&json).expect("deserialize lightshow");
        assert_eq!(back, show);
    }

    #[test]
    fn lightshow_deserializes_without_extended_fields() {
        let mut show = Lightshow::new("Legacy Minimal");
        let mut val = serde_json::to_value(&show).expect("to_value");
        let obj = val.as_object_mut().expect("object");
        for key in [
            "home_preset",
            "universe_map",
            "plot_layers",
            "plot_annotations",
            "gobo_library",
            "controller_bindings",
        ] {
            obj.remove(key);
        }
        let back: Lightshow = serde_json::from_value(val).expect("deserialize minimal");
        show.home_preset = None;
        assert_eq!(back, show);
    }
}
