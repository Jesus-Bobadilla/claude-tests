//! Preferences of the user, kept in the configuration folder.
use crate::shortcuts::Keymap;
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

/// What is remembered between sessions.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// Projects opened lately, newest first.
    pub recent: Vec<PathBuf>,
    /// Keys changed by the user.
    pub shortcuts: BTreeMap<String, Vec<String>>,
    /// Sizes the user gave to the panels, by name and size of the window.
    pub panels: BTreeMap<String, f32>,
    /// Stick to edges while dragging.
    pub snapping: bool,
    /// Keep a recovery copy every minute.
    pub autosave: bool,
    /// Repeat the in/out range, or everything.
    pub looping: bool,
    /// Guides for titles over the picture.
    pub safe_area: bool,
    /// Decode videos with the graphics chip for the preview.
    pub chip_decoding: bool,
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            recent: vec![],
            shortcuts: BTreeMap::new(),
            panels: BTreeMap::new(),
            snapping: true,
            autosave: true,
            looping: false,
            safe_area: false,
            chip_decoding: false,
        }
    }
}

/// Folder for settings and recovery copies. `MONTAJE_CONFIG_DIR` replaces it.
pub fn config_dir() -> PathBuf {
    if let Some(d) = std::env::var_os("MONTAJE_CONFIG_DIR") {
        return d.into();
    }
    let home = std::env::home_dir().unwrap_or_else(std::env::temp_dir);
    if cfg!(target_os = "macos") {
        return home.join("Library/Application Support/Montaje");
    }
    std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| home.join(".config"))
        .join("montaje")
}

impl Settings {
    /// Reads them. A missing or damaged file gives the defaults.
    pub fn load(dir: &Path) -> Self {
        let f = dir.join("ajustes.json");
        match std::fs::read_to_string(&f) {
            Ok(s) => serde_json::from_str(&s).unwrap_or_else(|e| {
                log::warn!("{}: {e}", f.display());
                Self::default()
            }),
            Err(_) => Self::default(),
        }
    }
    /// Writes them.
    pub fn save(&self, dir: &Path) -> anyhow::Result<()> {
        std::fs::create_dir_all(dir)?;
        let tmp = dir.join("ajustes.json.tmp");
        std::fs::write(&tmp, serde_json::to_string_pretty(self)?)?;
        std::fs::rename(tmp, dir.join("ajustes.json"))?;
        Ok(())
    }
    /// Keys with the user's changes.
    pub fn keymap(&self) -> Keymap {
        Keymap::with_overrides(&self.shortcuts)
    }
    /// Puts a project first in the recent list.
    pub fn remember(&mut self, p: &Path) {
        self.recent.retain(|x| x != p);
        self.recent.insert(0, p.into());
        self.recent.truncate(12);
    }
}
