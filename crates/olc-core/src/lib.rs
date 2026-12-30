//! Core console runtime: selection, live state, cue tracking, undo/redo history, and playback.

pub mod history;
pub mod live_state;
pub mod playback;
pub mod selection;
pub mod tracking;

pub use history::{BatchAction, HistoryAction, HistoryManager};
pub use live_state::LiveParameterState;
pub use playback::{
    ArbitratedOutput, FadeTransition, PlaybackArbitrator, RunnerStatus, SequenceRunner,
};
pub use selection::SelectionManager;
pub use tracking::{ChannelTrackInfo, ResolvedCueState, TrackingDisplayState, TrackingEngine};
