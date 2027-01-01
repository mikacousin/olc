//! Pure-Rust show data model: curves, patch, groups, park, independents,
//! palettes, cues/sequences, effects, fader bank, and [`Lightshow`].

pub mod cue;
pub mod curve;
pub mod effect;
pub mod fader;
pub mod group;
pub mod independent;
pub mod lightshow;
pub mod palette;
pub mod park;
pub mod patch;
pub mod scene;

pub use cue::{ChannelTime, Cue, CuePart, Sequence, Step};
pub use curve::{Curve, CurveKind, CurveManager};
pub use effect::{
    ActiveEffectInstance, DistributeDirection, EffectDefinition, EffectEnvelopeMode, EffectLayer,
    EffectManager, EffectMode, EffectStep, WaveformType, evaluate_layer_waveform,
    evaluate_waveform, evaluate_waveform_shaped,
};
pub use fader::{
    EffectFaderMode, Fader, FaderBank, FaderFlags, FaderType, fader_level_to_centered_scale,
    fader_level_to_rate_scale,
};
pub use group::{Group, GroupManager};
pub use independent::{Independent, IndependentManager, IndependentType};
pub use lightshow::Lightshow;
pub use palette::{Palette, PaletteCategory, PaletteManager, PaletteMode};
pub use park::ParkManager;
pub use patch::{PatchError, PatchManager};
pub use scene::{PlotAnnotation, ShowDrapery, ShowFocusPoint, ShowMesh, ShowTruss, StageConfig};
