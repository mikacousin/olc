//! Headless OpenLightingConsole daemon (`olcd`) library modules.

pub mod bridge;
pub mod config;
pub mod ipc;
pub mod server;

pub use bridge::{build_patch_snapshot, render_app_dmx_frames};
pub use config::{CliAction, ConfigError, DaemonConfig, help_text, parse_cli_args, version_text};
pub use ipc::{
    DaemonRequest, DaemonResponse, PubMeta, encode_pub_frame, encode_shutdown_frame, parse_request,
};
pub use server::{BoundDaemon, DaemonError, DaemonState};
