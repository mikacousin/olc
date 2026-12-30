//! Unified `egui` / `wgpu` professional lighting console & remote visualizer UI.

pub mod app;
pub mod command_bar;
pub mod config;
pub mod storage;
pub mod theme;
pub mod views;
pub mod workspace;

pub use app::OlcApp;
pub use command_bar::{CommandBarState, CommandStatus};
pub use config::{
    AppMode, CliAction, ConfigError, LaunchConfig, help_text, parse_cli_args, version_text,
};
pub use storage::{
    load_workspace_profile, olc_config_dir, save_workspace_profile, workspace_profile_path,
};
pub use theme::{ConsoleTheme, DARK, apply_theme};
pub use views::ConsoleViewState;
pub use workspace::{
    PaneInstance, PaneKind, SnapshotScope, SplitAxis, SplitNode, ViewportLayout, WorkspaceManager,
    WorkspaceSnapshot,
};
