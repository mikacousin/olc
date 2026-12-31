//! Core console runtime: selection, live state, cue tracking, undo/redo history,
//! Eos-style command line, and playback arbitration.

pub mod app;
pub mod check;
pub mod commandline;
pub mod dmx_in;
pub mod edit_context;
pub mod effects_engine;
pub mod history;
pub mod live_state;
pub mod playback;
pub mod progress;
pub mod selection;
pub mod sneak;
pub mod tracking;
pub mod update_preview;

pub use app::CoreApp;
pub use check::{CheckMode, CheckState};
pub use commandline::{
    CommandError, CommandOutcome, ExpectedTokenKind, HighlightKind, HighlightSpan,
    complete_command, complete_command_for_show, expected_tokens_for_input,
    format_channels_for_commandline, highlight_command, parse_command,
};
pub use dmx_in::{DmxInAction, DmxInMapping, DmxInRouter};
pub use edit_context::{EditContext, EditMode};
pub use effects_engine::{BpmTapTracker, EffectsEngine, RunningEffect, compute_channel_phases};
pub use history::{BatchAction, HistoryAction, HistoryManager};
pub use live_state::LiveParameterState;
pub use playback::{
    ArbitratedOutput, FadeTransition, PlaybackArbitrator, RunnerStatus, SequenceRunner,
};
pub use progress::{ProgressSnapshot, ProgressTracker};
pub use selection::SelectionManager;
pub use sneak::SneakManager;
pub use tracking::{ChannelTrackInfo, ResolvedCueState, TrackingDisplayState, TrackingEngine};
pub use update_preview::{UpdatePreview, UpdateTarget, apply_update, compute_update_preview};
