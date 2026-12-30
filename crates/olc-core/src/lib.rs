//! Core console runtime: selection, live state, cue tracking, undo/redo history,
//! Eos-style command line, and playback arbitration.

pub mod app;
pub mod commandline;
pub mod effects_engine;
pub mod history;
pub mod live_state;
pub mod playback;
pub mod selection;
pub mod tracking;

pub use app::CoreApp;
pub use commandline::{CommandError, CommandOutcome, parse_command};
pub use effects_engine::{EffectsEngine, RunningEffect, compute_channel_phases};
pub use history::{BatchAction, HistoryAction, HistoryManager};
pub use live_state::LiveParameterState;
pub use playback::{
    ArbitratedOutput, FadeTransition, PlaybackArbitrator, RunnerStatus, SequenceRunner,
};
pub use selection::SelectionManager;
pub use tracking::{ChannelTrackInfo, ResolvedCueState, TrackingDisplayState, TrackingEngine};
