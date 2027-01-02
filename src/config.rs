//! `%APPDATA%\multi-desktop\config.json`: editable by hand; missing keys
//! take their default, so old files keep working when new settings appear.

use crate::winutil::data_dir;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// "auto" = the Windows display language; or "en", "fr", …
    pub language: String,
    pub show_tray: bool,
    /// "number" or "initial" (first letter of the desktop name).
    pub tray_style: String,
    /// Next on the last desktop goes to the first, and back.
    pub wrap: bool,
    /// Short label in the middle of the screen when the desktop changes.
    pub osd: bool,
    pub osd_ms: u32,
    /// Tray icon background, one per desktop, repeating.
    pub colors: Vec<String>,
    /// Root of the shortcut groups; empty = `Desktop\Groups`.
    pub groups_folder: String,
    /// How "Tidy the desktop" sorts.
    pub tidy: crate::tidy::TidyOptions,
    /// Icons per desktop, by desktop id: "show", "hide_all", "hide_shortcuts".
    pub desktop_icons: std::collections::BTreeMap<String, String>,
    /// Desktop items kept for some desktops: file or folder name on the
    /// desktop → desktop ids. Not listed (or no live desktop) = everywhere.
    pub desktop_items: std::collections::BTreeMap<String, Vec<String>>,
    /// More script folders for the Run tab (besides `scripts` in the data folder).
    pub run_folders: Vec<String>,
    pub hotkeys: Hotkeys,
}

/// `{n}` in a shortcut stands for 1..9 (one shortcut per desktop).
/// An empty string turns a shortcut off.
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Hotkeys {
    pub go_to: String,
    pub move_follow: String,
    pub move_to: String,
    pub next: String,
    pub prev: String,
    pub move_next: String,
    pub move_prev: String,
    pub pin: String,
    pub new_desktop: String,
    pub toggle_tray: String,
    /// Shortcut groups menu at the mouse.
    pub groups: String,
    /// Hide / show the icons on this desktop.
    pub toggle_icons: String,
    /// Search box for shortcuts.
    pub launcher: String,
    /// Search box on its Run tab (programs and scripts).
    pub run: String,
    /// Search box on its Desktops tab (desktops and their windows).
    pub desktops: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            language: "auto".into(),
            show_tray: true,
            tray_style: "number".into(),
            wrap: true,
            osd: true,
            osd_ms: 900,
            colors: ["#2563EB", "#16A34A", "#D97706", "#DC2626", "#7C3AED", "#0891B2", "#DB2777", "#4B5563"]
                .map(String::from)
                .to_vec(),
            groups_folder: String::new(),
            tidy: Default::default(),
            desktop_icons: Default::default(),
            desktop_items: Default::default(),
            run_folders: Vec::new(),
            hotkeys: Hotkeys::default(),
        }
    }
}

// Not Ctrl+Alt: on AZERTY and many other layouts Ctrl+Alt is AltGr, and
// Ctrl+Alt+3 types "#". Win+Alt+digit is taken by Windows (taskbar jump lists).
impl Default for Hotkeys {
    fn default() -> Self {
        Self {
            // Easy to remember: Alt + the desktop's number (Shift: take the window along).
            go_to: "alt+{n}".into(),
            move_follow: "alt+shift+{n}".into(),
            move_to: String::new(),
            next: "win+alt+right".into(),
            prev: "win+alt+left".into(),
            move_next: "win+alt+shift+right".into(),
            move_prev: "win+alt+shift+left".into(),
            pin: "win+alt+p".into(),
            new_desktop: "win+alt+n".into(),
            toggle_tray: "win+alt+i".into(),
            groups: "win+alt+s".into(),
            toggle_icons: "win+alt+h".into(),
            launcher: "win+alt+space".into(),
            run: "win+alt+enter".into(),
            desktops: "win+alt+down".into(),
        }
    }
}

pub fn path() -> PathBuf {
    data_dir().join("config.json")
}

impl Config {
    /// Reads the file, or writes the defaults if there is none.
    /// A broken file is reported and the defaults are used (the file is kept).
    pub fn load() -> (Config, Option<String>) {
        let p = path();
        match std::fs::read_to_string(&p) {
            // Some editors (and PowerShell) start UTF-8 files with a BOM.
            Ok(text) => match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
                Ok(c) => (c, None),
                Err(e) => (Config::default(), Some(format!("{}: {e}", p.display()))),
            },
            Err(_) => {
                let c = Config::default();
                c.save();
                (c, None)
            }
        }
    }

    pub fn save(&self) {
        if let Ok(text) = serde_json::to_string_pretty(self) {
            let _ = std::fs::write(path(), text);
        }
    }

    /// Background color for desktop `index` as 0xRRGGBB.
    pub fn color(&self, index: usize) -> u32 {
        self.colors
            .get(index % self.colors.len().max(1))
            .and_then(|c| u32::from_str_radix(c.trim_start_matches('#'), 16).ok())
            .unwrap_or(0x2563EB)
    }
}
