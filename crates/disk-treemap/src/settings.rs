//! Persistent settings in %APPDATA%\DiskTreemap\settings.json (shared with the preview DLL).

use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Scan threads used by the app.
    pub threads: usize,
    /// Scan threads used by the Explorer preview.
    pub preview_threads: usize,
    /// The Explorer preview stops scanning after this many seconds.
    pub preview_time_limit_secs: u64,
    /// Last folder scanned.
    pub last_path: Option<String>,
    /// "system", "light" or "dark".
    pub theme: String,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threads: dtm_core::default_threads(),
            preview_threads: 4,
            preview_time_limit_secs: 8,
            last_path: None,
            theme: "system".into(),
        }
    }
}

fn path() -> Option<PathBuf> {
    std::env::var_os("APPDATA").map(|a| PathBuf::from(a).join("DiskTreemap").join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        s.threads = s.threads.clamp(1, dtm_core::max_threads());
        s.preview_threads = s.preview_threads.clamp(1, dtm_core::max_threads());
        s
    }

    pub fn save(&self) {
        let Some(p) = path() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(p, text);
        }
    }
}
