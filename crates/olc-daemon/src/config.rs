//! CLI argument parsing and runtime configuration for `olcd`.

use std::net::SocketAddr;
use std::path::PathBuf;

use thiserror::Error;

/// Default ZeroMQ PUB endpoint for DMX universe frames.
pub const DEFAULT_PUB_ENDPOINT: &str = "tcp://127.0.0.1:5555";
/// Default ZeroMQ REP endpoint for patch snapshots and control commands.
pub const DEFAULT_REP_ENDPOINT: &str = "tcp://127.0.0.1:5556";
/// Default DMX/playback tick rate in Hz.
pub const DEFAULT_FPS: f32 = 44.0;

/// Runtime configuration for the headless `olcd` daemon.
#[derive(Debug, Clone, PartialEq)]
pub struct DaemonConfig {
    pub pub_endpoint: String,
    pub rep_endpoint: String,
    pub osc_bind: Option<SocketAddr>,
    pub show_path: Option<PathBuf>,
    pub fps: f32,
    pub enable_sacn: bool,
    pub artnet_target: Option<SocketAddr>,
    pub enttec_port: Option<String>,
    pub enttec_universe: u16,
    pub universes_config: Option<PathBuf>,
}

impl Default for DaemonConfig {
    fn default() -> Self {
        Self {
            pub_endpoint: DEFAULT_PUB_ENDPOINT.to_string(),
            rep_endpoint: DEFAULT_REP_ENDPOINT.to_string(),
            osc_bind: None,
            show_path: None,
            fps: DEFAULT_FPS,
            enable_sacn: false,
            artnet_target: None,
            enttec_port: None,
            enttec_universe: 1,
            universes_config: None,
        }
    }
}

/// Top-level CLI outcome after parsing `olcd` arguments.
#[derive(Debug, Clone, PartialEq)]
pub enum CliAction {
    Run(Box<DaemonConfig>),
    PrintVersion,
    PrintHelp,
}

/// Error returned while parsing `olcd` CLI arguments.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum ConfigError {
    #[error("missing value for flag '{0}'")]
    MissingValue(String),
    #[error("invalid value for '{flag}': {reason}")]
    InvalidValue { flag: String, reason: String },
    #[error("unknown argument '{0}'")]
    UnknownArg(String),
}

/// Parse command-line arguments (excluding the program name).
pub fn parse_cli_args<I, S>(args: I) -> Result<CliAction, ConfigError>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let mut cfg = DaemonConfig::default();
    let mut iter = args.into_iter();

    while let Some(arg) = iter.next() {
        let flag = arg.as_ref();
        match flag {
            "-h" | "--help" => return Ok(CliAction::PrintHelp),
            "-V" | "--version" => return Ok(CliAction::PrintVersion),
            "--pub" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.pub_endpoint = val.as_ref().to_string();
            }
            "--rep" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.rep_endpoint = val.as_ref().to_string();
            }
            "--osc" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                let addr: SocketAddr =
                    val.as_ref()
                        .parse()
                        .map_err(|err| ConfigError::InvalidValue {
                            flag: flag.to_string(),
                            reason: format!("{err}"),
                        })?;
                cfg.osc_bind = Some(addr);
            }
            "--show" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.show_path = Some(PathBuf::from(val.as_ref()));
            }
            "--fps" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                let fps: f32 = val
                    .as_ref()
                    .parse()
                    .map_err(|err| ConfigError::InvalidValue {
                        flag: flag.to_string(),
                        reason: format!("{err}"),
                    })?;
                if !fps.is_finite() || fps <= 0.0 || fps > 240.0 {
                    return Err(ConfigError::InvalidValue {
                        flag: flag.to_string(),
                        reason: "fps must be in (0, 240]".into(),
                    });
                }
                cfg.fps = fps;
            }
            "--sacn" => {
                cfg.enable_sacn = true;
            }
            "--artnet" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                let addr: SocketAddr =
                    val.as_ref()
                        .parse()
                        .map_err(|err| ConfigError::InvalidValue {
                            flag: flag.to_string(),
                            reason: format!("{err}"),
                        })?;
                cfg.artnet_target = Some(addr);
            }
            "--enttec" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.enttec_port = Some(val.as_ref().to_string());
            }
            "--enttec-universe" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                let uni: u16 = val
                    .as_ref()
                    .parse()
                    .map_err(|err| ConfigError::InvalidValue {
                        flag: flag.to_string(),
                        reason: format!("{err}"),
                    })?;
                cfg.enttec_universe = uni;
            }
            "--universes" => {
                let val = iter
                    .next()
                    .ok_or_else(|| ConfigError::MissingValue(flag.to_string()))?;
                cfg.universes_config = Some(PathBuf::from(val.as_ref()));
            }
            other => return Err(ConfigError::UnknownArg(other.to_string())),
        }
    }

    Ok(CliAction::Run(Box::new(cfg)))
}

/// Formatted version string (`olcd <version>`).
pub fn version_text() -> String {
    format!("olcd {}", env!("OLC_VERSION"))
}

/// CLI usage help text.
pub fn help_text() -> &'static str {
    "Usage: olcd [OPTIONS]\n\n\
     Options:\n  \
       --pub <ENDPOINT>   ZeroMQ PUB endpoint (default: tcp://127.0.0.1:5555)\n  \
       --rep <ENDPOINT>   ZeroMQ REP endpoint (default: tcp://127.0.0.1:5556)\n  \
       --osc <ADDR:PORT>  Optional UDP bind address for OSC 1.0 input\n  \
       --show <PATH>      Optional .olc show file to load on startup\n  \
       --fps <HZ>         Playback/DMX tick rate in Hz (default: 44)\n  \
       --sacn                 Enable UDP sACN (E1.31) multicast DMX output\n  \
       --artnet <IP:PORT>     Enable UDP Art-Net DMX output (e.g. 255.255.255.255:6454)\n  \
       --enttec <auto|PATH>   Enable Enttec DMX USB Pro serial output\n  \
       --enttec-universe <U>  DMX universe sent to Enttec port (default: 1)\n  \
       --universes <PATH>     Optional universes.json config shared with olc\n  \
       -V, --version          Print version and exit\n  \
       -h, --help         Print help and exit"
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_defaults_flags_and_version() {
        assert_eq!(
            parse_cli_args::<[&str; 0], &str>([]),
            Ok(CliAction::Run(Box::default()))
        );
        assert_eq!(parse_cli_args(["--version"]), Ok(CliAction::PrintVersion));

        let parsed = parse_cli_args([
            "--pub",
            "tcp://127.0.0.1:6000",
            "--rep",
            "tcp://127.0.0.1:6001",
            "--osc",
            "127.0.0.1:7000",
            "--fps",
            "50",
        ])
        .expect("parse flags");

        if let CliAction::Run(cfg) = parsed {
            assert_eq!(cfg.pub_endpoint, "tcp://127.0.0.1:6000");
            assert_eq!(cfg.rep_endpoint, "tcp://127.0.0.1:6001");
            assert_eq!(cfg.osc_bind, Some("127.0.0.1:7000".parse().expect("addr")));
            assert!((cfg.fps - 50.0).abs() < 1e-5);
        } else {
            panic!("expected Run");
        }

        assert!(parse_cli_args(["--fps", "0"]).is_err());
        assert!(parse_cli_args(["--unknown"]).is_err());
    }
}
