//! What a platform has to provide: a way to list displays, and a way to read
//! and write the brightness of each one.

use serde::Serialize;
use std::fmt;

/// A brightness reading in the display's own units, `0..=max`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Raw {
    pub value: u16,
    pub max: u16,
}

impl Raw {
    pub fn percent(self) -> u8 {
        let max = self.max.max(1) as u32;
        (((self.value as u32) * 100 + max / 2) / max).min(100) as u8
    }

    pub fn from_percent(percent: u8, max: u16) -> u16 {
        ((percent.min(100) as u32 * max as u32 + 50) / 100) as u16
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PanelError(pub String);

impl PanelError {
    pub fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for PanelError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for PanelError {}

pub type Result<T> = std::result::Result<T, PanelError>;

/// The real backlight control of one display. Calls may block for as long as
/// the hardware takes; each panel is only ever used from its own thread.
pub trait Panel: Send {
    fn read(&mut self) -> Result<Raw>;
    fn write(&mut self, value: u16) -> Result<()>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    BuiltIn,
    External,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize)]
pub struct Bounds {
    pub x: f64,
    pub y: f64,
    pub w: f64,
    pub h: f64,
}

/// A display that is connected right now.
pub struct Found {
    /// Identifies the same physical display across reconnects and restarts.
    pub key: String,
    pub name: String,
    pub kind: Kind,
    /// Place on the desktop, in whatever unit the system uses.
    pub bounds: Option<Bounds>,
    /// How brightness is controlled, for diagnostics ("DDC/CI", "WMI", ...).
    pub method: &'static str,
    /// `Err` carries the reason there is no hardware control.
    pub panel: std::result::Result<Box<dyn Panel>, String>,
}

pub trait Backend: Send + 'static {
    /// Must return quickly and must not talk to the monitors themselves:
    /// a display shows up in the UI before it has answered anything.
    fn enumerate(&mut self) -> Result<Vec<Found>>;
}

/// Two identical monitors without serial numbers would share a key. Give the
/// later ones a suffix, in the (stable) order the platform reports them.
pub fn dedupe_keys(found: &mut [Found]) {
    let mut seen = std::collections::HashMap::<String, u32>::new();
    for f in found {
        let n = seen.entry(f.key.clone()).or_default();
        *n += 1;
        if *n > 1 {
            f.key = format!("{}#{}", f.key, n);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn percent_round_trips_on_common_scales() {
        for max in [100u16, 255, 1023, 65535] {
            for p in 0..=100u8 {
                let value = Raw::from_percent(p, max);
                assert_eq!(Raw { value, max }.percent(), p, "max {max}");
            }
        }
    }

    #[test]
    fn broken_maximum_does_not_panic() {
        assert_eq!(Raw { value: 0, max: 0 }.percent(), 0);
        assert_eq!(Raw { value: 9, max: 0 }.percent(), 100);
        assert_eq!(Raw::from_percent(200, 100), 100);
    }

    #[test]
    fn identical_displays_get_distinct_keys() {
        let make = || Found {
            key: "DEL-1".into(),
            name: String::new(),
            kind: Kind::External,
            bounds: None,
            method: "",
            panel: Err(String::new()),
        };
        let mut all = vec![make(), make(), make()];
        dedupe_keys(&mut all);
        let keys: Vec<_> = all.iter().map(|f| f.key.as_str()).collect();
        assert_eq!(keys, ["DEL-1", "DEL-1#2", "DEL-1#3"]);
    }
}
