//! Core console views and local UI state.

pub mod channel_time;
pub mod color_picker;
pub mod cuelist;
pub mod curves;
pub mod device_inspector;
pub mod dmx_monitor;
pub mod dmx_outputs;
pub mod effects;
pub mod faders;
pub mod fixture_library;
pub mod groups;
pub mod history;
pub mod independents;
pub mod live_channels;
pub mod palettes;
pub mod patch;
pub mod playbacks;
pub mod settings;
pub mod track_channels;
pub mod virtual_console;
pub mod viz;

/// Local UI state shared across console views (non-showfile transient controls).
pub struct ConsoleViewState {
    pub live: live_channels::LiveViewState,
    pub track_channels: track_channels::TrackChannelsState,
    pub independents: independents::IndependentsViewState,
    pub channel_time: channel_time::ChannelTimeViewState,
    pub settings: settings::SettingsViewState,
    pub fixture_library: fixture_library::FixtureLibraryState,
    pub patch_form: patch::PatchFormState,
    pub palettes: palettes::PalettesViewState,
    pub groups: groups::GroupsViewState,
    pub color_picker: color_picker::ColorPickerState,
    pub device_inspector: device_inspector::DeviceInspectorState,
    pub curves: curves::CurvesEditorState,
    pub effects: effects::EffectsEditorState,
    pub dmx_outputs: dmx_outputs::DmxOutputManager,
    pub dmx_monitor: dmx_monitor::DmxMonitorState,
    pub viz: viz::VizViewState,
    pub cue_record_time: f32,
    pub cue_record_label: String,
}

impl Default for ConsoleViewState {
    fn default() -> Self {
        Self {
            live: live_channels::LiveViewState::default(),
            track_channels: track_channels::TrackChannelsState::default(),
            independents: independents::IndependentsViewState::default(),
            channel_time: channel_time::ChannelTimeViewState::default(),
            settings: settings::SettingsViewState::default(),
            fixture_library: fixture_library::FixtureLibraryState::default(),
            patch_form: patch::PatchFormState::default(),
            palettes: palettes::PalettesViewState::default(),
            groups: groups::GroupsViewState::default(),
            color_picker: color_picker::ColorPickerState::default(),
            device_inspector: device_inspector::DeviceInspectorState::default(),
            curves: curves::CurvesEditorState::default(),
            effects: effects::EffectsEditorState::default(),
            dmx_outputs: dmx_outputs::DmxOutputManager::default(),
            dmx_monitor: dmx_monitor::DmxMonitorState::default(),
            viz: viz::VizViewState::default(),
            cue_record_time: 3.0,
            cue_record_label: String::new(),
        }
    }
}
