//! Native multi-OS configuration directory and workspace profile persistence.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::config::AppMode;
use crate::workspace::WorkspaceManager;

/// Return the native per-user configuration directory for `olc` across Linux, macOS, and Windows.
pub fn olc_config_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("APPDATA").map(|dir| PathBuf::from(dir).join("olc"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library/Application Support/olc"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("olc"));
        }
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".config/olc"))
    }
}

/// Return the native per-user data directory for `olc` matching legacy `platformdirs.user_data_dir("olc")`.
pub fn olc_data_dir() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("APPDATA"))
            .map(|dir| PathBuf::from(dir).join("olc"))
    }
    #[cfg(target_os = "macos")]
    {
        std::env::var_os("HOME")
            .map(|home| PathBuf::from(home).join("Library/Application Support/olc"))
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_DATA_HOME")
            && !xdg.is_empty()
        {
            return Some(PathBuf::from(xdg).join("olc"));
        }
        std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share/olc"))
    }
}

/// Return the shared user fixtures directory (`<data_dir>/fixtures`).
pub fn user_fixtures_dir() -> Option<PathBuf> {
    olc_data_dir().map(|dir| dir.join("fixtures"))
}

/// Return the shared user GDTF directory (`<data_dir>/fixtures/gdtf`).
pub fn user_gdtf_dir() -> Option<PathBuf> {
    user_fixtures_dir().map(|dir| dir.join("gdtf"))
}

/// Return the legacy GDTF Share credentials JSON path (`<config_dir>/gdtf_share_credentials.json`).
pub fn gdtf_share_credentials_path() -> Option<PathBuf> {
    olc_config_dir().map(|dir| dir.join("gdtf_share_credentials.json"))
}

/// Build a safe filesystem stem from `manufacturer` and `model`.
pub fn sanitize_fixture_stem(manufacturer: &str, model: &str) -> String {
    let raw = format!("{manufacturer}_{model}");
    let mut out = String::with_capacity(raw.len());
    let mut prev_underscore = false;
    for ch in raw.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' {
            out.push(ch);
            prev_underscore = false;
        } else if !prev_underscore {
            out.push('_');
            prev_underscore = true;
        }
    }
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "fixture".to_string()
    } else {
        trimmed
    }
}

/// Load saved GDTF Share `(username, password)` credentials from [`gdtf_share_credentials_path`].
pub fn load_gdtf_share_credentials() -> Option<(String, String)> {
    let path = gdtf_share_credentials_path()?;
    let bytes = std::fs::read(path).ok()?;
    let val: serde_json::Value = serde_json::from_slice(&bytes).ok()?;
    let obj = val.as_object()?;
    let user = obj
        .get("username")
        .or_else(|| obj.get("user"))
        .and_then(|v| v.as_str())?
        .to_string();
    let pass = obj.get("password").and_then(|v| v.as_str())?.to_string();
    Some((user, pass))
}

/// Return the workspace profile JSON file path for `mode`.
pub fn workspace_profile_path(mode: AppMode) -> Option<PathBuf> {
    let filename = match mode {
        AppMode::Console => "workspaces_console.json",
        AppMode::Visualizer => "workspaces_viz.json",
    };
    olc_config_dir().map(|dir| dir.join(filename))
}

/// Return the shared DMX universe configuration path (`universes.json`).
pub fn universes_config_path() -> Option<PathBuf> {
    olc_config_dir().map(|dir| dir.join("universes.json"))
}

/// Load a [`WorkspaceManager`] profile from `path`, returning `None` if absent or invalid.
pub fn load_workspace_profile(path: &Path) -> Option<WorkspaceManager> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Save `mgr` to `path` as pretty-printed JSON, creating parent directories if needed.
pub fn save_workspace_profile(path: &Path, mgr: &WorkspaceManager) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(mgr).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}

/// Persistent user preferences and recent files history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPreferences {
    pub language: String,
    pub default_fade_time: f32,
    pub readout_dmx: bool,
    pub autosave_enabled: bool,
    pub osc_enabled: bool,
    pub osc_rx_port: u16,
    pub osc_tx_host: String,
    pub osc_tx_port: u16,
    pub midi_enabled: bool,
    pub midi_in_port: String,
    pub midi_out_port: String,
    pub recent_files: Vec<PathBuf>,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            default_fade_time: 3.0,
            readout_dmx: false,
            autosave_enabled: false,
            osc_enabled: false,
            osc_rx_port: 8000,
            osc_tx_host: "127.0.0.1".into(),
            osc_tx_port: 9000,
            midi_enabled: false,
            midi_in_port: String::new(),
            midi_out_port: String::new(),
            recent_files: Vec::new(),
        }
    }
}

impl AppPreferences {
    /// Maximum number of recent files kept in history.
    pub const MAX_RECENT_FILES: usize = 10;

    /// Prepend `path` to `recent_files`, deduplicating and capping at [`Self::MAX_RECENT_FILES`].
    pub fn push_recent(&mut self, path: PathBuf) {
        self.recent_files.retain(|p| p != &path);
        self.recent_files.insert(0, path);
        self.recent_files.truncate(Self::MAX_RECENT_FILES);
    }

    /// Clear all recorded recent files.
    pub fn clear_recent(&mut self) {
        self.recent_files.clear();
    }
}

/// Return the user preferences JSON file path (`preferences.json` in [`olc_config_dir`]).
pub fn preferences_path() -> Option<PathBuf> {
    olc_config_dir().map(|dir| dir.join("preferences.json"))
}

/// Load [`AppPreferences`] from `path`, returning `None` if absent or invalid.
pub fn load_preferences(path: &Path) -> Option<AppPreferences> {
    let bytes = std::fs::read(path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

/// Save `prefs` to `path` as pretty-printed JSON, creating parent directories if needed.
pub fn save_preferences(path: &Path, prefs: &AppPreferences) -> Result<(), std::io::Error> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let json = serde_json::to_vec_pretty(prefs).map_err(std::io::Error::other)?;
    std::fs::write(path, json)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_and_loads_workspace_profile_roundtrip() {
        let dir = std::env::temp_dir().join("olc_ui_storage_test");
        let path = dir.join("workspaces_console.json");
        let mut mgr = WorkspaceManager::new(AppMode::Console);
        mgr.toggle_lock();

        save_workspace_profile(&path, &mgr).expect("save profile");
        let loaded = load_workspace_profile(&path).expect("load profile");
        assert_eq!(loaded, mgr);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn preferences_roundtrip_and_recent_files_dedup_cap() {
        let dir = std::env::temp_dir().join("olc_ui_prefs_test");
        let path = dir.join("preferences.json");
        let mut prefs = AppPreferences {
            language: "fr".into(),
            default_fade_time: 2.5,
            readout_dmx: true,
            ..Default::default()
        };
        for i in 0..12 {
            prefs.push_recent(PathBuf::from(format!("/tmp/show_{i}.olc")));
        }
        prefs.push_recent(PathBuf::from("/tmp/show_5.olc"));

        assert_eq!(prefs.recent_files.len(), AppPreferences::MAX_RECENT_FILES);
        assert_eq!(prefs.recent_files[0], PathBuf::from("/tmp/show_5.olc"));

        save_preferences(&path, &prefs).expect("save prefs");
        let loaded = load_preferences(&path).expect("load prefs");
        assert_eq!(loaded, prefs);

        let _ = std::fs::remove_file(&path);
        let _ = std::fs::remove_dir(&dir);
    }

    #[test]
    fn sanitize_stem_and_data_dir_work() {
        assert_eq!(
            sanitize_fixture_stem("Robe / Lighting", "Robin Pointe (2024)"),
            "Robe_Lighting_Robin_Pointe_2024"
        );
        assert_eq!(sanitize_fixture_stem("", "   "), "fixture");
        if let Some(dir) = user_fixtures_dir() {
            assert!(dir.ends_with("fixtures"));
        }
        if let Some(gdtf_dir) = user_gdtf_dir() {
            assert!(gdtf_dir.ends_with("fixtures/gdtf"));
        }
    }
}
