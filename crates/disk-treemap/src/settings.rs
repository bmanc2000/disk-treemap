//! Persistent settings in %APPDATA%\DiskTreemap\settings.json (shared with the preview DLL), or
//! on Linux in $XDG_CONFIG_HOME/DiskTreemap (normally ~/.config/DiskTreemap).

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
    /// The floating Explorer (folder tree) panel is shown.
    pub show_tree: bool,
    /// The floating details panel is shown.
    pub show_details: bool,
    /// Width of the Explorer panel, in points.
    pub tree_width: f32,
    /// Opacity of the floating panels, 0.5 to 1.0.
    pub panel_opacity: f32,
    /// Blur radius behind the floating panels, in points; 0 turns it off.
    pub panel_blur: f32,
    /// Tile colour scheme: "vivid", "classic", "deep" or "colorblind".
    pub tile_colors: String,
    /// How far each floating panel has been dragged from its default place, in points.
    pub panel_offsets: PanelOffsets,
    /// Panels moved out of the main window into windows of their own.
    pub floating: FloatingPanels,
    /// The window lets the desktop show through.
    pub see_through: bool,
    /// How opaque the window is while it lets the desktop show through, 0.3 to 1.0.
    pub window_opacity: f32,
    /// Panels sit along the window's edges, beside the treemap, instead of floating over it.
    pub dock_panels: bool,
}

/// The screen rectangle ([x, y, width, height], points) of each panel that has a window of its
/// own; `None` for a panel shown over the treemap.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct FloatingPanels {
    pub command_bar: Option<[f32; 4]>,
    pub explorer: Option<[f32; 4]>,
    pub details: Option<[f32; 4]>,
    pub status: Option<[f32; 4]>,
}

/// Offsets of the floating panels from their default places.
#[derive(Debug, Clone, Copy, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PanelOffsets {
    pub command_bar: [f32; 2],
    pub explorer: [f32; 2],
    pub details: [f32; 2],
    pub status: [f32; 2],
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            threads: dtm_core::default_threads(),
            preview_threads: 4,
            preview_time_limit_secs: 8,
            last_path: None,
            theme: "system".into(),
            show_tree: true,
            show_details: true,
            tree_width: 320.0,
            panel_opacity: 0.72,
            panel_blur: 16.0,
            tile_colors: "vivid".into(),
            panel_offsets: PanelOffsets::default(),
            floating: FloatingPanels::default(),
            see_through: false,
            window_opacity: 0.8,
            dock_panels: false,
        }
    }
}

/// Where the settings are saved.
pub fn path() -> Option<PathBuf> {
    #[cfg(windows)]
    let dir = std::env::var_os("APPDATA").map(PathBuf::from);
    #[cfg(not(windows))]
    let dir = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")));
    dir.map(|d| d.join("DiskTreemap").join("settings.json"))
}

impl Settings {
    pub fn load() -> Self {
        let mut s: Settings = path()
            .and_then(|p| std::fs::read_to_string(p).ok())
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default();
        s.threads = s.threads.clamp(1, dtm_core::max_threads());
        s.preview_threads = s.preview_threads.clamp(1, dtm_core::max_threads());
        s.panel_opacity = s.panel_opacity.clamp(0.5, 1.0);
        s.panel_blur = s.panel_blur.clamp(0.0, 40.0);
        s.window_opacity = s.window_opacity.clamp(0.3, 1.0);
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
