use std::fs;
use std::path::PathBuf;

use serde::{Deserialize, Serialize};

use crate::ui::fonts::EditorFont;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub theme: ThemeMode,
    pub font_size: f32,
    pub editor_font: EditorFont,
    pub word_wrap: bool,
    pub show_line_numbers: bool,
    pub syntax_highlighting: bool,
    pub tab_size: u8,
    pub privacy_mode: bool,
    pub recent_files: Vec<String>,
    pub restore_open_files: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            theme: ThemeMode::System,
            font_size: 15.0,
            editor_font: EditorFont::default(),
            word_wrap: true,
            show_line_numbers: true,
            syntax_highlighting: true,
            tab_size: 4,
            privacy_mode: false,
            recent_files: Vec::new(),
            restore_open_files: false,
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

impl Config {
    pub fn config_path() -> Option<PathBuf> {
        #[cfg(target_os = "windows")]
        {
            std::env::var_os("APPDATA")
                .map(PathBuf::from)
                .map(|d| d.join("Caliber").join("config.toml"))
        }

        #[cfg(target_os = "macos")]
        {
            std::env::var_os("HOME").map(PathBuf::from).map(|d| {
                d.join("Library")
                    .join("Application Support")
                    .join("Caliber")
                    .join("config.toml")
            })
        }

        #[cfg(not(any(target_os = "windows", target_os = "macos")))]
        {
            // The XDG spec says to ignore empty or relative values.
            if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
            {
                return Some(xdg.join("caliber").join("config.toml"));
            }
            std::env::var_os("HOME")
                .map(PathBuf::from)
                .map(|d| d.join(".config").join("caliber").join("config.toml"))
        }
    }

    fn legacy_config_paths() -> Vec<PathBuf> {
        let mut paths = Vec::new();
        if let Some(appdata) = std::env::var_os("APPDATA") {
            paths.push(
                PathBuf::from(appdata)
                    .join("TextEditor")
                    .join("config.toml"),
            );
        }
        if let Some(home) = std::env::var_os("HOME") {
            let home = PathBuf::from(home);
            paths.push(home.join(".config").join("text-editor").join("config.toml"));
            paths.push(
                home.join("Library")
                    .join("Application Support")
                    .join("TextEditor")
                    .join("config.toml"),
            );
        }
        paths
    }

    pub fn load() -> Self {
        let mut candidates: Vec<PathBuf> = Vec::new();
        if let Some(path) = Self::config_path() {
            candidates.push(path);
        }
        candidates.extend(Self::legacy_config_paths());

        for path in candidates {
            if let Ok(bytes) = fs::read_to_string(&path) {
                if let Ok(cfg) = toml::from_str(&bytes) {
                    return cfg;
                }
            }
        }
        Self::default()
    }

    pub fn save(&self) -> Result<(), String> {
        let Some(path) = Self::config_path() else {
            return Ok(());
        };
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).map_err(|e| format!("Could not create config dir: {e}"))?;
        }
        let mut to_save = self.clone();
        if to_save.privacy_mode {
            to_save.recent_files.clear();
        }
        let text = toml::to_string_pretty(&to_save)
            .map_err(|e| format!("Could not serialize config: {e}"))?;
        fs::write(path, text).map_err(|e| format!("Could not write config: {e}"))
    }

    pub fn remember_recent(&mut self, path: &std::path::Path) {
        if self.privacy_mode {
            return;
        }
        let s = path.to_string_lossy().to_string();
        self.recent_files.retain(|p| p != &s);
        self.recent_files.insert(0, s);
        self.recent_files.truncate(10);
    }
}
