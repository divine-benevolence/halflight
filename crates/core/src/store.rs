//! Settings and remembered displays, in one small JSON file.

use crate::auto::{AutoSettings, Place};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Remembered {
    pub name: String,
    pub level: u8,
    /// See [`crate::auto::trim_for`].
    pub trim: f64,
}

/// How the panel looks.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Style {
    #[default]
    Plain,
    Painted,
}

/// The picture in the menu bar or tray.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Icon {
    #[default]
    Halflight,
    Sun,
    Moon,
    Bulb,
    Contrast,
    Display,
}

pub const YELLOW: &str = "#ffd60a";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub style: Style,
    pub icon: Icon,
    /// Of the bars, as `#rrggbb`.
    pub color: String,
    pub auto: AutoSettings,
    pub place: Option<Place>,
    /// Put a display back to its last level when it is connected again.
    pub restore: bool,
    pub displays: BTreeMap<String, Remembered>,
    /// The risks of turning a display off were explained.
    pub off_explained: bool,
    /// Displays turned off right now, handle to name. If Halflight didn't get
    /// to turn them on when it stopped, it does so at the next start.
    pub off: BTreeMap<String, String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            style: Style::default(),
            icon: Icon::default(),
            color: YELLOW.into(),
            auto: AutoSettings::default(),
            place: None,
            restore: true,
            displays: BTreeMap::new(),
            off_explained: false,
            off: BTreeMap::new(),
        }
    }
}

impl Settings {
    /// A missing file means a first run. A damaged one is kept aside rather
    /// than overwritten.
    pub fn load(path: &Path) -> Self {
        let Ok(text) = std::fs::read_to_string(path) else { return Self::default() };
        serde_json::from_str(&text).unwrap_or_else(|e| {
            log::error!("settings are unreadable ({e}), starting fresh");
            let _ = std::fs::rename(path, path.with_extension("damaged.json"));
            Self::default()
        })
    }

    /// Writes next to the file and renames, so a crash cannot truncate it.
    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn survives_round_trip_missing_fields_and_damage() {
        let dir = std::env::temp_dir().join(format!("halflight-store-{}", std::process::id()));
        let path = dir.join("settings.json");
        assert_eq!(Settings::load(&path), Settings::default());

        let mut s = Settings { restore: false, ..Default::default() };
        s.displays.insert("DEL".into(), Remembered { name: "Dell".into(), level: 40, trim: -0.2 });
        s.save(&path).unwrap();
        assert_eq!(Settings::load(&path), s);

        std::fs::write(&path, r#"{"auto":{"on":true}}"#).unwrap();
        let partial = Settings::load(&path);
        assert!(partial.auto.on && partial.restore && partial.auto.day == 85);
        assert_eq!((partial.icon, partial.color.as_str()), (Icon::Halflight, YELLOW));

        std::fs::write(&path, "{ nope").unwrap();
        assert_eq!(Settings::load(&path), Settings::default());
        assert!(dir.join("settings.damaged.json").exists());
        std::fs::remove_dir_all(dir).unwrap();
    }
}
