//! Pretend monitors, for tests and for working on the interface without
//! hardware (`HALFLIGHT_SIM=1`).

use crate::panel::{Backend, Bounds, Found, Kind, Panel, PanelError, Raw, Result};
use std::sync::{Arc, Mutex};
use std::time::Duration;

#[derive(Debug, Clone)]
pub struct SimState {
    pub value: u16,
    pub max: u16,
    /// Time one transaction takes.
    pub delay: Duration,
    /// Number of reads that fail before the monitor starts answering.
    pub deaf_reads: u32,
    /// Accepts writes and does nothing, like a monitor in HDR mode.
    pub locked: bool,
    pub refuses_writes: bool,
    /// Handles older than this generation fail, as they do on Windows.
    pub generation: u32,
    pub writes: Vec<u16>,
    /// Turned off by Halflight.
    pub off: bool,
    /// Ignores being turned off or on.
    pub stuck: bool,
}

impl Default for SimState {
    fn default() -> Self {
        Self {
            value: 50,
            max: 100,
            delay: Duration::ZERO,
            deaf_reads: 0,
            locked: false,
            refuses_writes: false,
            generation: 0,
            writes: Vec::new(),
            off: false,
            stuck: false,
        }
    }
}

#[derive(Clone)]
pub struct SimDisplay {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub bounds: Option<Bounds>,
    pub state: Arc<Mutex<SimState>>,
    pub blocked: Option<String>,
}

impl SimDisplay {
    pub fn new(key: &str, state: SimState) -> Self {
        Self {
            key: key.into(),
            name: key.into(),
            kind: Kind::External,
            bounds: None,
            state: Arc::new(Mutex::new(state)),
            blocked: None,
        }
    }

    pub fn handle(&self) -> String {
        format!("{:p}", Arc::as_ptr(&self.state))
    }
}

struct SimPanel {
    state: Arc<Mutex<SimState>>,
    generation: u32,
}

impl SimPanel {
    fn begin(&self) -> Result<std::sync::MutexGuard<'_, SimState>> {
        let delay = self.state.lock().unwrap().delay;
        std::thread::sleep(delay);
        let s = self.state.lock().unwrap();
        if self.generation < s.generation {
            return Err(PanelError::new("stale handle"));
        }
        Ok(s)
    }
}

impl Panel for SimPanel {
    fn read(&mut self) -> Result<Raw> {
        let mut s = self.begin()?;
        if s.deaf_reads > 0 {
            s.deaf_reads -= 1;
            return Err(PanelError::new("no reply"));
        }
        Ok(Raw { value: s.value, max: s.max })
    }

    fn write(&mut self, value: u16) -> Result<()> {
        let mut s = self.begin()?;
        if s.refuses_writes {
            return Err(PanelError::new("not acknowledged"));
        }
        s.writes.push(value);
        if !s.locked {
            s.value = value;
        }
        Ok(())
    }
}

/// The list can be changed while the engine runs, to plug and unplug.
#[derive(Clone, Default)]
pub struct Sim(pub Arc<Mutex<Vec<SimDisplay>>>);

impl Sim {
    pub fn new(displays: Vec<SimDisplay>) -> Self {
        Self(Arc::new(Mutex::new(displays)))
    }

    fn switch(&self, handle: &str, off: bool) -> Result<()> {
        let all = self.0.lock().unwrap();
        let d = all.iter().find(|d| d.handle() == handle).ok_or_else(|| PanelError::new("not connected"))?;
        let mut s = d.state.lock().unwrap();
        if s.stuck {
            return Err(PanelError::new("stuck"));
        }
        s.off = off;
        Ok(())
    }

    pub fn demo() -> Self {
        let make = |key: &str, name: &str, kind, value, delay, (x, w, h)| {
            let mut d =
                SimDisplay::new(key, SimState { value, delay: Duration::from_millis(delay), ..Default::default() });
            d.name = name.into();
            d.kind = kind;
            d.bounds = Some(Bounds { x, y: 0.0, w, h });
            d
        };
        let mut projector = make("SIM-4", "Meeting room projector", Kind::External, 50, 0, (7200.0, 1280.0, 800.0));
        projector.blocked =
            Some("This adapter draws its own picture and has no way to pass on brightness commands.".into());
        Self::new(vec![
            make("SIM-1", "Built-in display", Kind::BuiltIn, 62, 5, (0.0, 1512.0, 982.0)),
            make("SIM-2", "DELL U2720Q", Kind::External, 45, 60, (1512.0, 2560.0, 1440.0)),
            make("SIM-3", "LG ULTRAGEAR", Kind::External, 70, 250, (4072.0, 1440.0, 2560.0)),
            projector,
        ])
    }
}

impl Backend for Sim {
    fn enumerate(&mut self) -> Result<Vec<Found>> {
        Ok(self
            .0
            .lock()
            .unwrap()
            .iter()
            .filter(|d| !d.state.lock().unwrap().off)
            .map(|d| Found {
                key: d.key.clone(),
                name: d.name.clone(),
                kind: d.kind,
                handle: d.handle(),
                bounds: d.bounds,
                method: "Simulated",
                panel: match &d.blocked {
                    Some(why) => Err(why.clone()),
                    None => {
                        let generation = d.state.lock().unwrap().generation;
                        Ok(Box::new(SimPanel { state: d.state.clone(), generation }))
                    }
                },
            })
            .collect())
    }

    fn can_switch(&self) -> bool {
        true
    }

    fn turn_off(&mut self, handle: &str) -> Result<()> {
        self.switch(handle, true)
    }

    fn turn_on(&mut self, handle: &str) -> Result<()> {
        self.switch(handle, false)
    }
}
