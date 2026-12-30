//! CLI launch configuration for the unified `olc` UI (`Console` vs `Visualizer` mode).

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use thiserror::Error;

/// Operating mode of the unified `olc` application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AppMode {
    #[default]
    Console,
    Visualizer,
}

/// Runtime launch configuration parsed from CLI flags.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct LaunchConfig {
    pub mode: AppMode,
    pub connect_endpoint: Option<String>,
    pub show_path: Option<PathBuf>,
    pub lang: Option<String>,
}

/// Top-level CLI outcome after parsing arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CliAction {
    Run(LaunchConfig),
    PrintVersion,
    PrintHelp,
}

/// Error returned when parsing `olc` CLI arguments fails.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigError {
    #[error("missing value for flag '{0}'")]
    MissingValue(String),
    #[error("invalid value for '{flag}': {reason}")]
    InvalidValue { flag: String, reason: String },
    #[error("unknown argument '{0}'")]
    UnknownArg(String),
}

/// Parse command-line arguments (excluding the executable name).
pub fn parse_cli_args<I, S>(args: I) -> Result<CliAction, ConfigError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut cfg = LaunchConfig::default();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        let flag = arg.as_ref();
        match flag {
            "-h" | "--help" => return Ok(CliAction::PrintHelp),
            "-V" | "--version" => return Ok(CliAction::PrintVersion),
            "--mode" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.mode = match val.as_ref().to_ascii_lowercase().as_str() {
                    "console" => AppMode::Console,
                    "viz" | "visualizer" => AppMode::Visualizer,
                    other => {
                        return Err(ConfigError::InvalidValue {
                            flag: flag.to_string(),
                            reason: format!("expected 'console' or 'viz', got '{other}'"),
                        });
                    }
                };
            }
            "--connect" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.connect_endpoint = Some(val.as_ref().to_string());
            }
            "--show" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.show_path = Some(PathBuf::from(val.as_ref()));
            }
            "--lang" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.lang = Some(val.as_ref().to_string());
            }
            other => return Err(ConfigError::UnknownArg(other.to_string())),
        }
    }

    Ok(CliAction::Run(cfg))
}

/// Formatted version string (`olc <version>`).
pub fn version_text() -> String {
    format!("olc {}", env!("OLC_VERSION"))
}

/// CLI usage help text.
pub fn help_text() -> &'static str {
    "Usage: olc [OPTIONS]\n\n\
     Options:\n  \
       --mode <console|viz>  Launch as Console or read-only Remote Visualizer\n  \
       --connect <ENDPOINT>  Remote olcd ZMQ endpoint (e.g. tcp://127.0.0.1:5555)\n  \
       --show <PATH>         Optional .olc show file to load on startup\n  \
       --lang <auto|en|fr>   Override UI language (auto, en, fr)\n  \
       -V, --version         Print version and exit\n  \
       -h, --help            Print help and exit"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_console_and_remote_viz_flags() {
        assert_eq!(
            parse_cli_args::<[&str; 0], &str>([]),
            Ok(CliAction::Run(LaunchConfig::default()))
        );
        assert_eq!(parse_cli_args(["--version"]), Ok(CliAction::PrintVersion));

        let viz = parse_cli_args([
            "--mode",
            "viz",
            "--connect",
            "tcp://192.168.1.20:5555",
            "--lang",
            "fr",
        ])
        .expect("parse viz");
        assert_eq!(
            viz,
            CliAction::Run(LaunchConfig {
                mode: AppMode::Visualizer,
                connect_endpoint: Some("tcp://192.168.1.20:5555".into()),
                show_path: None,
                lang: Some("fr".into()),
            })
        );

        assert!(parse_cli_args(["--mode", "bad"]).is_err());
        assert!(parse_cli_args(["--unknown"]).is_err());
    }
}
