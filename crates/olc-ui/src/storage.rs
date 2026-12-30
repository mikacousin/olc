//! Native multi-OS configuration directory and workspace profile persistence.

use std::path::{Path, PathBuf};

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

/// Return the workspace profile JSON file path for `mode`.
pub fn workspace_profile_path(mode: AppMode) -> Option<PathBuf> {
    let filename = match mode {
        AppMode::Console => "workspaces_console.json",
        AppMode::Visualizer => "workspaces_viz.json",
    };
    olc_config_dir().map(|dir| dir.join(filename))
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
}
