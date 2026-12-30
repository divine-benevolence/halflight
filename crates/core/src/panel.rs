//! What a platform has to provide: a way to list displays, and a way to read
//! and write the brightness of each one.

use serde::Serialize;
use std::collections::{HashMap, HashSet};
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
    /// What the system calls it. Tells identical displays apart while they
    /// stay connected, and is what [`Backend::turn_off`] takes.
    pub handle: String,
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
    /// Displays that are turned off are left out.
    fn enumerate(&mut self) -> Result<Vec<Found>>;

    /// Whether displays can be turned off and on here at all.
    fn can_switch(&self) -> bool {
        false
    }

    /// Takes a display off the desktop, so that it gets no picture and goes
    /// to sleep. Returns once that has happened.
    fn turn_off(&mut self, _handle: &str) -> Result<()> {
        Err(PanelError::new("not possible on this system"))
    }

    /// Undoes [`Backend::turn_off`], also for a display that was turned off
    /// before a restart of Halflight. Fine if the display is on already.
    fn turn_on(&mut self, _handle: &str) -> Result<()> {
        Err(PanelError::new("not possible on this system"))
    }
}

/// Which key went to which display, by handle.
pub type KnownKeys = HashMap<String, String>;

/// Two identical monitors without serial numbers would share a key. Give the
/// later ones a suffix, in the order the platform reports them. A display
/// keeps the key it had, and `reserved` keys belong to displays that are
/// turned off: their twins must not inherit them.
pub fn assign_keys(found: &mut [Found], known: &mut KnownKeys, reserved: &[String]) {
    let numbered = |base: &str, n: u32| if n == 1 { base.to_string() } else { format!("{base}#{n}") };
    let mut taken: HashSet<String> = reserved.iter().cloned().collect();
    let mut open = Vec::new();
    for f in found {
        let same = |k: &&String| k.strip_prefix(&f.key).is_some_and(|rest| rest.is_empty() || rest.starts_with('#'));
        match known.get(&f.handle).filter(same).filter(|k| !taken.contains(*k)) {
            Some(key) => {
                f.key = key.clone();
                taken.insert(key.clone());
            }
            None => open.push(f),
        }
    }
    for f in open {
        f.key = (1..).map(|n| numbered(&f.key, n)).find(|k| !taken.contains(k)).unwrap();
        taken.insert(f.key.clone());
        known.insert(f.handle.clone(), f.key.clone());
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
        let mut known = KnownKeys::new();
        assert_eq!(keys(&["a", "b", "c"], &mut known, &[]), ["DEL-1", "DEL-1#2", "DEL-1#3"]);
    }

    fn keys(handles: &[&str], known: &mut KnownKeys, reserved: &[&str]) -> Vec<String> {
        let make = |handle: &&str| Found {
            key: "DEL-1".into(),
            name: String::new(),
            kind: Kind::External,
            handle: handle.to_string(),
            bounds: None,
            method: "",
            panel: Err(String::new()),
        };
        let mut all: Vec<_> = handles.iter().map(make).collect();
        let reserved: Vec<_> = reserved.iter().map(|r| r.to_string()).collect();
        assign_keys(&mut all, known, &reserved);
        all.into_iter().map(|f| f.key).collect()
    }

    #[test]
    fn a_twin_does_not_take_over_the_key_of_a_display_that_is_off() {
        let mut known = KnownKeys::new();
        keys(&["a", "b"], &mut known, &[]);
        assert_eq!(keys(&["b"], &mut known, &["DEL-1"]), ["DEL-1#2"]);
        assert_eq!(keys(&["new", "b"], &mut known, &["DEL-1"]), ["DEL-1#3", "DEL-1#2"]);
        // Back again, and listed in another order.
        assert_eq!(keys(&["b", "a"], &mut known, &[]), ["DEL-1#2", "DEL-1"]);
    }
}
