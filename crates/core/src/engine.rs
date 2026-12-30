//! Keeps the list of displays current and moves their backlights.
//!
//! Monitors are slow, and each is slow in its own way: a brightness command
//! takes 50 ms on one and half a second on another, and some do not answer at
//! all for a few seconds after waking up. So:
//!
//! * every display has its own thread, and one never waits for another;
//! * a display is listed as soon as the system knows about it, then probed;
//! * while a slider moves only the newest position is sent, never a backlog;
//! * after the last write the level is read back, so the slider shows what
//!   the display really did;
//! * a display that is turned off can always be turned on again: the last one
//!   stays on, and all come back when no other is left or Halflight stops.

use crate::auto::{self, AutoSettings, Day, Place};
use crate::panel::{assign_keys, Backend, Bounds, Found, Kind, KnownKeys, Panel, Raw};
use crate::store::{Icon, Remembered, Settings, Style};
use crate::weather::{Client, Forecast};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::sync::mpsc::{channel, Receiver, RecvTimeoutError, Sender};
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::thread;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

const NOT_ANSWERING: &str = "This display isn't answering yet. You can still try the slider.";
const UNREACHABLE: &str =
    "Brightness commands don't reach this display. Turn on DDC/CI in its own menu, or try another cable, port or dock.";
const REFUSED: &str = "The display chose this level itself. HDR, eco or dynamic contrast mode often locks brightness.";
const LAST_ONE: &str = "This is the only display that's on, so it stays on.";
const STAYED_ON: &str =
    "This display couldn't be turned off. Disconnecting it in the system's display settings may work.";
const STAYED_OFF: &str = "This display didn't come back. If it's connected, unplug its cable and plug it in again. \
                          If not, press Look for displays to take it off the list.";
/// Attempts to bring displays back when none is left.
const RESCUES: u8 = 3;

pub struct Config {
    pub settings_path: Option<PathBuf>,
    pub weather: Client,
    /// Waits before each attempt to get a first answer from a display.
    pub probe_delays: Vec<Duration>,
    /// Quiet time after the last write before reading the level back.
    pub settle: Duration,
    /// Extra scans after the system reports a change; it often does so before
    /// the display is ready.
    pub follow_ups: Vec<Duration>,
    pub debounce: Duration,
    /// How long to leave a display alone that failed or refused, before trying
    /// again in the background.
    pub retry: Duration,
    pub tick: Duration,
    /// How long no display may be left before those turned off come back.
    pub rescue: Duration,
}

impl Default for Config {
    fn default() -> Self {
        let ms = Duration::from_millis;
        Self {
            settings_path: None,
            weather: Client::default(),
            probe_delays: vec![ms(0), ms(120), ms(300), ms(700), ms(1500), ms(3000), ms(5000)],
            settle: ms(400),
            follow_ups: vec![ms(1500), ms(4000)],
            debounce: ms(120),
            retry: ms(120_000),
            tick: ms(10_000),
            rescue: ms(1500),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Status {
    /// Listed, first answer pending.
    Connecting,
    Ready,
    /// Does not answer reads; writes may still work.
    Silent,
    /// No hardware control. Halflight says so instead of faking it.
    Unsupported,
    /// Connected, and turned off by Halflight.
    Off,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct DisplayView {
    pub key: String,
    pub name: String,
    pub kind: Kind,
    pub bounds: Option<Bounds>,
    pub method: &'static str,
    pub status: Status,
    pub level: Option<u8>,
    pub note: Option<String>,
    /// Learned difference from the automatic level.
    pub trim: f64,
    /// Being turned off or on at this moment.
    pub switching: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct AutoView {
    #[serde(flatten)]
    pub settings: AutoSettings,
    pub place: Option<String>,
    pub level: Option<u8>,
    pub today: Option<Day>,
    pub sky: Option<&'static str>,
    pub sky_failed: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Snapshot {
    pub displays: Vec<DisplayView>,
    pub scanned: bool,
    pub style: Style,
    pub icon: Icon,
    pub color: String,
    /// Displays can be turned off on this system.
    pub can_switch: bool,
    pub off_explained: bool,
    pub restore: bool,
    pub auto: AutoView,
}

/// A change to the settings; absent fields stay as they are.
#[derive(Debug, Default, Deserialize)]
#[serde(default)]
pub struct Patch {
    pub on: Option<bool>,
    pub use_weather: Option<bool>,
    pub day: Option<u8>,
    pub night: Option<u8>,
    pub place: Option<Place>,
    pub restore: Option<bool>,
    pub style: Option<Style>,
    pub icon: Option<Icon>,
    /// `#rrggbb`; anything else is ignored.
    pub color: Option<String>,
    pub off_explained: Option<bool>,
}

struct Display {
    key: String,
    handle: String,
    name: String,
    kind: Kind,
    bounds: Option<Bounds>,
    method: &'static str,
    status: Status,
    level: Option<u8>,
    note: Option<String>,
    /// A level was requested and has not reached the display yet.
    pending: bool,
    /// Just connected, or back after a failure: the next reading decides
    /// whether to restore a level.
    fresh: bool,
    /// Refused a level; automatic mode waits until then.
    rest_until: Option<Instant>,
    worker: Arc<Mailbox>,
}

#[derive(Default)]
struct Mail {
    panel: Option<Box<dyn Panel>>,
    target: Option<u8>,
    probe: bool,
    quit: bool,
}

#[derive(Default)]
struct Mailbox {
    mail: Mutex<Mail>,
    bell: Condvar,
}

impl Mailbox {
    fn post(&self, f: impl FnOnce(&mut Mail)) {
        f(&mut self.mail.lock().unwrap());
        self.bell.notify_one();
    }
}

/// Moving "all displays" keeps the differences between them. They are taken
/// when the gesture starts, so passing through 0 or 100 does not flatten them.
struct Group {
    last: Instant,
    trims: Vec<(String, f64)>,
}

#[derive(Default)]
struct Sky {
    forecast: Option<Forecast>,
    place: Option<Place>,
    fetched: i64,
    tried: i64,
    busy: bool,
    failed: bool,
}

/// A display that Halflight turned off.
struct Off {
    key: String,
    handle: String,
    name: String,
    kind: Kind,
    bounds: Option<Bounds>,
    method: &'static str,
    note: Option<String>,
    /// Listed by the system again since then, for whatever reason. Changing
    /// the configuration makes displays come and go for a moment, so only one
    /// that stays counts as turned on.
    back: Option<Instant>,
}

struct State {
    settings: Settings,
    displays: Vec<Display>,
    off: Vec<Off>,
    known: KnownKeys,
    /// Keys of displays being turned off or on.
    switching: Vec<String>,
    can_switch: bool,
    scanned: bool,
    group: Option<Group>,
    sky: Sky,
    auto_level: Option<u8>,
    today: Option<Day>,
}

enum Scan {
    Now,
    WithFollowUps,
    Switch {
        key: String,
        on: bool,
    },
    /// Turns everything on, and says when that is done.
    AllOn(Option<Sender<()>>),
}

enum Tick {
    /// Settings changed: go to the new level at once.
    Snap,
    Recompute,
}

type OnChange = Box<dyn Fn(Snapshot) + Send + Sync>;

struct Inner {
    config: Config,
    state: Mutex<State>,
    on_change: OnChange,
    scans: Sender<Scan>,
    ticks: Sender<Tick>,
    saves: Sender<()>,
}

#[derive(Clone)]
pub struct Engine(Arc<Inner>);

fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

impl Engine {
    pub fn start(config: Config, backend: impl Backend, on_change: impl Fn(Snapshot) + Send + Sync + 'static) -> Self {
        let settings = config.settings_path.as_deref().map(Settings::load).unwrap_or_default();
        let (scans, scan_rx) = channel();
        let (ticks, tick_rx) = channel();
        let (saves, save_rx) = channel();
        let inner = Arc::new(Inner {
            config,
            state: Mutex::new(State {
                settings,
                displays: Vec::new(),
                off: Vec::new(),
                known: KnownKeys::new(),
                switching: Vec::new(),
                can_switch: backend.can_switch(),
                scanned: false,
                group: None,
                sky: Sky::default(),
                auto_level: None,
                today: None,
            }),
            on_change: Box::new(on_change),
            scans,
            ticks,
            saves,
        });
        inner.recompute();
        let _ = inner.scans.send(Scan::Now);
        let i = inner.clone();
        spawn("scan", move || i.scan_loop(backend, scan_rx));
        let i = inner.clone();
        spawn("tick", move || i.tick_loop(tick_rx));
        let i = inner.clone();
        spawn("save", move || {
            while save_rx.recv().is_ok() {
                while save_rx.recv_timeout(Duration::from_millis(500)).is_ok() {}
                i.save();
            }
        });
        Self(inner)
    }

    pub fn snapshot(&self) -> Snapshot {
        self.0.lock().snapshot()
    }

    /// The system said something about displays changed, or it woke up.
    pub fn displays_changed(&self) {
        let _ = self.0.scans.send(Scan::WithFollowUps);
    }

    /// Full rescan on request. Also forgets displays that were turned off and
    /// didn't come back.
    pub fn rescan(&self) {
        {
            let mut s = self.0.lock();
            let State { off, settings, .. } = &mut *s;
            off.retain(|o| {
                if o.note.is_some() {
                    settings.off.remove(&o.handle);
                }
                o.note.is_none()
            });
        }
        self.0.save_soon();
        let _ = self.0.scans.send(Scan::Now);
    }

    /// Re-read levels, for when someone used the monitor's own buttons.
    pub fn poll(&self) {
        for d in &self.0.lock().displays {
            d.worker.post(|m| m.probe = true);
        }
    }

    pub fn set_level(&self, key: &str, level: u8) {
        self.0.lock().set_by_user(key, level.min(100));
        self.0.changed();
        self.0.save_soon();
    }

    /// Turns a display off, or on again. Takes a second or more; the snapshots
    /// tell how it went.
    pub fn set_power(&self, key: &str, on: bool) {
        {
            let mut s = self.0.lock();
            if !s.can_switch || s.switching.iter().any(|k| k == key) {
                return;
            }
            s.switching.push(key.into());
        }
        self.0.changed();
        let _ = self.0.scans.send(Scan::Switch { key: key.into(), on });
    }

    /// Turns on every display that was turned off.
    pub fn all_on(&self) {
        let _ = self.0.scans.send(Scan::AllOn(None));
    }

    pub fn set_all(&self, level: u8) {
        let level = level.min(100);
        {
            let mut s = self.0.lock();
            let fresh = s.group.as_ref().is_none_or(|g| g.last.elapsed() > Duration::from_millis(1500));
            if fresh {
                let levels: Vec<(String, u8)> = s
                    .displays
                    .iter()
                    .filter(|d| d.controllable())
                    .filter_map(|d| Some((d.key.clone(), d.level?)))
                    .collect();
                let mean = average(levels.iter().map(|l| l.1)).unwrap_or(level);
                let trims = levels.into_iter().map(|(k, l)| (k, auto::trim_for(mean, l))).collect();
                s.group = Some(Group { last: Instant::now(), trims });
            }
            let keys: Vec<String> = s.displays.iter().filter(|d| d.controllable()).map(|d| d.key.clone()).collect();
            let mut group = s.group.take().unwrap();
            group.last = Instant::now();
            for key in keys {
                let trim = group.trims.iter().find(|(k, _)| *k == key).map_or(0.0, |t| t.1);
                s.set_by_user(&key, auto::apply_trim(level, trim));
            }
            s.group = Some(group);
        }
        self.0.changed();
        self.0.save_soon();
    }

    pub fn update(&self, p: Patch) {
        {
            let mut s = self.0.lock();
            let set = &mut s.settings;
            let was_on = set.auto.on;
            if let Some(v) = p.on {
                set.auto.on = v;
            }
            if let Some(v) = p.use_weather {
                set.auto.use_weather = v;
            }
            if let Some(v) = p.day {
                set.auto.day = v.min(100);
            }
            if let Some(v) = p.night {
                set.auto.night = v.min(100);
            }
            if let Some(v) = p.style {
                set.style = v;
            }
            if let Some(v) = p.icon {
                set.icon = v;
            }
            if let Some(v) = p.color.filter(|c| is_color(c)) {
                set.color = v;
            }
            if let Some(v) = p.off_explained {
                set.off_explained = v;
            }
            if let Some(v) = p.restore {
                set.restore = v;
            }
            if let Some(v) = p.place {
                set.place = Some(v);
            }
            if was_on && !set.auto.on {
                // Stay where automatic left off, also after a reconnect.
                let levels: Vec<_> =
                    s.displays.iter().filter_map(|d| Some((d.key.clone(), d.name.clone(), d.level?))).collect();
                for (key, name, level) in levels {
                    let r = s.settings.displays.entry(key).or_default();
                    r.name = name;
                    r.level = level;
                }
            }
        }
        self.0.recompute();
        self.0.changed();
        self.0.save_soon();
        let _ = self.0.ticks.send(Tick::Snap);
    }

    /// Forget learned per-display differences, so all follow the same curve.
    pub fn reset_trims(&self) {
        for r in self.0.lock().settings.displays.values_mut() {
            r.trim = 0.0;
        }
        self.0.save_soon();
        let _ = self.0.ticks.send(Tick::Snap);
    }

    pub fn weather(&self) -> Client {
        self.0.config.weather.clone()
    }

    /// Turn on what was turned off and write the settings, before quitting.
    pub fn stop(&self) {
        if !self.0.lock().off.is_empty() {
            let (done, wait) = channel();
            let _ = self.0.scans.send(Scan::AllOn(Some(done)));
            // What isn't back by then gets another chance at the next start.
            let _ = wait.recv_timeout(Duration::from_secs(12));
        }
        self.0.save();
    }
}

fn is_color(c: &str) -> bool {
    c.strip_prefix('#').is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit()))
}

fn spawn(name: &str, f: impl FnOnce() + Send + 'static) {
    thread::Builder::new().name(name.into()).spawn(f).expect("cannot start a thread");
}

fn average(levels: impl Iterator<Item = u8>) -> Option<u8> {
    let (sum, n) = levels.fold((0u32, 0u32), |(s, n), l| (s + l as u32, n + 1));
    (n > 0).then(|| ((sum + n / 2) / n) as u8)
}

impl Display {
    fn controllable(&self) -> bool {
        self.status != Status::Unsupported
    }

    fn request(&mut self, level: u8) {
        self.level = Some(level);
        self.pending = true;
        self.note = None;
        self.rest_until = None;
        self.worker.post(|m| m.target = Some(level));
    }
}

impl State {
    fn display(&mut self, key: &str) -> Option<&mut Display> {
        self.displays.iter_mut().find(|d| d.key == key)
    }

    fn forget_off(&mut self, handle: &str) {
        self.off.retain(|o| o.handle != handle);
        self.settings.off.remove(handle);
    }

    fn remember(&mut self, key: &str, level: u8) {
        let auto = self.auto_level;
        let Some(name) = self.display(key).map(|d| d.name.clone()) else { return };
        let r = self.settings.displays.entry(key.to_string()).or_default();
        r.name = name;
        r.level = level;
        if let Some(a) = auto {
            r.trim = auto::trim_for(a, level);
        }
    }

    fn set_by_user(&mut self, key: &str, level: u8) {
        let Some(d) = self.display(key).filter(|d| d.controllable()) else { return };
        d.request(level);
        d.fresh = false;
        self.remember(key, level);
    }

    /// The level automatic mode wants for a display, if it is on.
    fn auto_target(&self, key: &str) -> Option<u8> {
        let trim = self.settings.displays.get(key).map_or(0.0, |r| r.trim);
        self.auto_level.map(|a| auto::apply_trim(a, trim))
    }

    fn snapshot(&self) -> Snapshot {
        let set = &self.settings;
        let sky_wanted = set.auto.on && set.auto.use_weather;
        let switching = |key: &String| self.switching.contains(key);
        let off = self.off.iter().filter(|o| o.back.is_none()).map(|o| DisplayView {
            key: o.key.clone(),
            name: o.name.clone(),
            kind: o.kind,
            bounds: o.bounds,
            method: o.method,
            status: Status::Off,
            level: None,
            note: o.note.clone(),
            trim: 0.0,
            switching: switching(&o.key),
        });
        Snapshot {
            displays: self
                .displays
                .iter()
                .map(|d| DisplayView {
                    key: d.key.clone(),
                    name: d.name.clone(),
                    kind: d.kind,
                    bounds: d.bounds,
                    method: d.method,
                    status: d.status,
                    level: d.level,
                    note: d.note.clone(),
                    trim: set.displays.get(&d.key).map_or(0.0, |r| r.trim),
                    switching: switching(&d.key),
                })
                .chain(off)
                .collect(),
            scanned: self.scanned,
            style: set.style,
            icon: set.icon,
            color: set.color.clone(),
            can_switch: self.can_switch,
            off_explained: set.off_explained,
            restore: set.restore,
            auto: AutoView {
                settings: set.auto.clone(),
                place: set.place.as_ref().map(|p| p.name.clone()),
                level: self.auto_level,
                today: self.today.clone(),
                sky: self
                    .sky
                    .forecast
                    .as_ref()
                    .filter(|_| sky_wanted && self.sky.place == set.place)
                    .and_then(|f| f.at(unix_now()))
                    .map(|h| h.label()),
                sky_failed: sky_wanted && self.sky.failed,
            },
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap()
    }

    fn changed(&self) {
        let snapshot = self.lock().snapshot();
        (self.on_change)(snapshot);
    }

    fn save_soon(&self) {
        let _ = self.saves.send(());
    }

    fn save(&self) {
        let settings = self.lock().settings.clone();
        if let Some(path) = &self.config.settings_path {
            if let Err(e) = settings.save(path) {
                log::error!("cannot save settings: {e}");
            }
        }
    }

    // ---- finding displays -------------------------------------------------

    fn scan_loop(self: Arc<Self>, mut backend: impl Backend, requests: Receiver<Scan>) {
        let mut due: Vec<Instant> = Vec::new();
        let mut failures = 0u32;
        // Since when no display is left, and what was done about it.
        let mut dark: Option<(Instant, u8)> = None;
        self.turn_on_leftovers(&mut backend);
        loop {
            let next = due.iter().min().copied();
            let request = match next {
                Some(at) => requests.recv_timeout(at.saturating_duration_since(Instant::now())),
                None => requests.recv().map_err(|_| RecvTimeoutError::Disconnected),
            };
            let now = Instant::now();
            match request {
                Ok(Scan::Now) => {
                    due.push(now);
                    continue;
                }
                Ok(Scan::WithFollowUps) => {
                    // Changes come in bursts; only the last one counts.
                    due = vec![now + self.config.debounce];
                    due.extend(self.config.follow_ups.iter().map(|d| now + *d));
                    continue;
                }
                Ok(Scan::Switch { key, on }) => {
                    if on {
                        self.turn_on(&mut backend, &key);
                    } else {
                        self.turn_off(&mut backend, &key);
                    }
                    self.lock().switching.retain(|k| *k != key);
                    due.push(Instant::now());
                    due.extend(self.config.follow_ups.iter().map(|d| Instant::now() + *d));
                    continue;
                }
                Ok(Scan::AllOn(done)) => {
                    self.turn_all_on(&mut backend);
                    if let Some(done) = done {
                        let _ = done.send(());
                    }
                    due.push(Instant::now());
                    continue;
                }
                Err(RecvTimeoutError::Disconnected) => return,
                Err(RecvTimeoutError::Timeout) => due.retain(|t| *t > now),
            }
            let started = Instant::now();
            match backend.enumerate() {
                Ok(mut found) => {
                    failures = 0;
                    self.name_keys(&mut found);
                    log::info!("found {} display(s) in {:?}", found.len(), started.elapsed());
                    let none = found.is_empty();
                    self.adopt(found);
                    if !none || self.lock().off.is_empty() {
                        dark = None;
                        continue;
                    }
                    // The others were unplugged, or the lid was closed.
                    let (since, tries) = dark.get_or_insert((Instant::now(), 0));
                    if since.elapsed() >= self.config.rescue && *tries < RESCUES {
                        log::warn!("no display is left, turning on the others");
                        *tries += 1;
                        *since = Instant::now();
                        self.turn_all_on(&mut backend);
                        due.push(Instant::now());
                    }
                    if *tries < RESCUES {
                        due.push(Instant::now() + self.config.rescue);
                    }
                }
                Err(e) => {
                    failures += 1;
                    log::warn!("cannot list displays: {e}");
                    due.push(Instant::now() + Duration::from_secs(1 << failures.min(5)));
                }
            }
        }
    }

    fn name_keys(&self, found: &mut [Found]) {
        let mut s = self.lock();
        let State { off, known, .. } = &mut *s;
        let absent = |o: &&Off| !found.iter().any(|f| f.handle == o.handle);
        let reserved: Vec<String> = off.iter().filter(absent).map(|o| o.key.clone()).collect();
        assign_keys(found, known, &reserved);
    }

    // ---- turning displays off and on --------------------------------------

    fn turn_off(&self, backend: &mut impl Backend, key: &str) {
        let handle = {
            let mut s = self.lock();
            // The list may still hold one that was turned off a moment ago.
            let dark = |d: &&Display| s.off.iter().any(|o| o.handle == d.handle && o.back.is_none());
            let alone = s.displays.iter().filter(|d| !dark(d)).count() < 2;
            let Some(d) = s.display(key) else { return };
            if alone {
                d.note = Some(LAST_ONE.into());
                return;
            }
            let off = Off {
                key: d.key.clone(),
                handle: d.handle.clone(),
                name: d.name.clone(),
                kind: d.kind,
                bounds: d.bounds,
                method: d.method,
                note: None,
                back: Some(Instant::now()),
            };
            let handle = off.handle.clone();
            s.settings.off.insert(handle.clone(), off.name.clone());
            s.off.retain(|o| o.handle != handle);
            s.off.push(off);
            handle
        };
        // On disk before it happens, in case Halflight doesn't live to undo it.
        self.save();
        let result = backend.turn_off(&handle);
        // Perhaps it did go off, only too late. Don't leave it at that.
        let undone = result.is_err() && backend.turn_on(&handle).is_ok();
        let mut s = self.lock();
        match result {
            Ok(()) => {
                if let Some(o) = s.off.iter_mut().find(|o| o.handle == handle) {
                    o.back = None;
                }
            }
            Err(e) => {
                log::warn!("{key}: cannot turn it off: {e}");
                if undone {
                    s.forget_off(&handle);
                }
                if let Some(d) = s.display(key) {
                    d.note = Some(STAYED_ON.into());
                }
                drop(s);
                self.save_soon();
            }
        }
    }

    fn turn_on(&self, backend: &mut impl Backend, key: &str) {
        let Some(handle) = self.lock().off.iter().find(|o| o.key == key).map(|o| o.handle.clone()) else { return };
        let result = backend.turn_on(&handle);
        let mut s = self.lock();
        match result {
            Ok(()) => s.forget_off(&handle),
            Err(e) => {
                log::warn!("{key}: cannot turn it on: {e}");
                if let Some(o) = s.off.iter_mut().find(|o| o.handle == handle) {
                    o.note = Some(STAYED_OFF.into());
                }
            }
        }
        drop(s);
        self.save_soon();
    }

    fn turn_all_on(&self, backend: &mut impl Backend) {
        let keys: Vec<String> = self.lock().off.iter().map(|o| o.key.clone()).collect();
        for key in keys {
            self.turn_on(backend, &key);
        }
    }

    /// Displays that were off when Halflight last stopped without a goodbye.
    fn turn_on_leftovers(&self, backend: &mut impl Backend) {
        let left = std::mem::take(&mut self.lock().settings.off);
        if left.is_empty() {
            return;
        }
        for (handle, name) in left {
            // It may be long gone, or the system turned it on by itself.
            let result = backend.turn_on(&handle);
            log::info!("{name} was left off, turning it on: {result:?}");
        }
        self.save_soon();
    }

    fn adopt(self: &Arc<Self>, found: Vec<Found>) {
        let mut started = Vec::new();
        {
            let mut s = self.lock();
            let settled = self.config.rescue * 4;
            let mut returned = Vec::new();
            for o in &mut s.off {
                if found.iter().any(|f| f.handle == o.handle) {
                    o.back.get_or_insert_with(Instant::now);
                } else if o.back.take().is_some_and(|since| since.elapsed() > settled) {
                    returned.push(o.handle.clone()); // was on for a while, and is now unplugged
                }
            }
            for handle in returned {
                s.forget_off(&handle);
            }
            let mut old = std::mem::take(&mut s.displays);
            for f in found {
                let known = old.iter().position(|d| d.key == f.key).map(|i| old.remove(i));
                let is_new = known.is_none();
                let mut d = known.unwrap_or_else(|| Display {
                    key: f.key.clone(),
                    handle: String::new(),
                    name: String::new(),
                    kind: f.kind,
                    bounds: None,
                    method: f.method,
                    status: Status::Connecting,
                    level: s.settings.displays.get(&f.key).map(|r| r.level),
                    note: None,
                    pending: false,
                    fresh: true,
                    rest_until: None,
                    worker: Arc::default(),
                });
                d.handle = f.handle;
                d.name = f.name;
                d.bounds = f.bounds;
                d.method = f.method;
                match f.panel {
                    Ok(panel) => {
                        if d.status == Status::Unsupported {
                            d.status = Status::Connecting;
                            d.note = None;
                            d.fresh = true;
                        }
                        // A new handle also restarts probing: the old one may
                        // have gone stale without telling anyone.
                        d.worker.post(|m| m.panel = Some(panel));
                    }
                    Err(reason) => {
                        d.status = Status::Unsupported;
                        d.level = None;
                        d.note = Some(reason);
                    }
                }
                if is_new {
                    started.push((d.key.clone(), d.worker.clone()));
                }
                s.displays.push(d);
            }
            for gone in old {
                gone.worker.post(|m| m.quit = true);
            }
            s.scanned = true;
        }
        for (key, mailbox) in started {
            let inner = self.clone();
            spawn("display", move || Worker::new(inner, key, mailbox).run());
        }
        self.changed();
    }

    // ---- what the display threads report ----------------------------------

    /// `mailbox` identifies the reporting thread: a display that was unplugged
    /// and came back has a new one, and the old one's news no longer counts.
    fn report(&self, key: &str, mailbox: &Arc<Mailbox>, f: impl FnOnce(&mut State)) {
        {
            let mut s = self.lock();
            if !s.displays.iter().any(|d| d.key == key && Arc::ptr_eq(&d.worker, mailbox)) {
                return;
            }
            f(&mut s);
        }
        self.changed();
    }

    // ---- automatic brightness ---------------------------------------------

    fn recompute(&self) {
        let now = unix_now();
        let mut guard = self.lock();
        let s = &mut *guard;
        let set = &s.settings;
        match &set.place {
            Some(place) => {
                let sky = s.sky.forecast.as_ref().filter(|_| s.sky.place == set.place);
                s.auto_level = set.auto.on.then(|| auto::level_at(&set.auto, place, sky, now));
                s.today = Some(auto::day(&set.auto, place, sky, now));
            }
            None => {
                s.auto_level = None;
                s.today = None;
            }
        }
    }

    fn follow_sun(&self, snap: bool) {
        let mut s = self.lock();
        let keys: Vec<String> = s
            .displays
            .iter()
            .filter(|d| matches!(d.status, Status::Ready | Status::Silent))
            .map(|d| d.key.clone())
            .collect();
        for key in keys {
            let Some(target) = s.auto_target(&key) else { return };
            let d = s.display(&key).unwrap();
            let now = d.level.unwrap_or(target);
            let gap = target as i16 - now as i16;
            if !snap && d.rest_until.is_some_and(|t| t > Instant::now()) {
                continue;
            }
            // Small steps: nobody should notice the change, and monitors
            // should not be written to more often than needed.
            if snap && gap != 0 || gap.abs() >= 2 {
                let step = if snap { gap } else { gap.clamp(-3, 3) };
                d.request((now as i16 + step) as u8);
            }
        }
    }

    fn tick_loop(self: Arc<Self>, requests: Receiver<Tick>) {
        let tick = self.config.tick;
        let mut last = SystemTime::now();
        let mut retried = Instant::now();
        loop {
            let snap = match requests.recv_timeout(tick) {
                Ok(first) => {
                    let mut snap = matches!(first, Tick::Snap);
                    while let Ok(more) = requests.try_recv() {
                        snap |= matches!(more, Tick::Snap);
                    }
                    snap
                }
                Err(RecvTimeoutError::Timeout) => false,
                Err(RecvTimeoutError::Disconnected) => return,
            };
            let elapsed = last.elapsed().unwrap_or_default();
            last = SystemTime::now();
            let woke = elapsed > tick + Duration::from_secs(15);
            if woke {
                log::info!("the computer slept for about {elapsed:?}");
                let _ = self.scans.send(Scan::WithFollowUps);
            }
            if retried.elapsed() >= self.config.retry {
                // A monitor switched off with its own button comes back without
                // the system noticing.
                retried = Instant::now();
                for d in &self.lock().displays {
                    if matches!(d.status, Status::Silent | Status::Unsupported) {
                        d.worker.post(|m| m.probe = true);
                    }
                }
            }
            self.refresh_sky();
            self.recompute();
            self.follow_sun(snap || woke);
            self.changed();
        }
    }

    fn refresh_sky(self: &Arc<Self>) {
        let now = unix_now();
        let mut s = self.lock();
        let auto = &s.settings.auto;
        let Some(place) = s.settings.place.clone().filter(|_| auto.on && auto.use_weather) else { return };
        let moved = s.sky.place.as_ref() != Some(&place);
        // After a failure `fetched` is old, so `tried` sets the retry pace.
        if s.sky.busy || !(moved || now - s.sky.fetched > 3600 && now - s.sky.tried > 120) {
            return;
        }
        if moved {
            s.sky = Sky { place: Some(place.clone()), ..Default::default() };
        }
        s.sky.busy = true;
        s.sky.tried = now;
        drop(s);
        let inner = self.clone();
        spawn("weather", move || {
            let result = inner.config.weather.forecast(&place);
            {
                let mut s = inner.lock();
                s.sky.busy = false;
                s.sky.failed = result.is_err();
                match result {
                    Ok(f) => {
                        s.sky.forecast = Some(f);
                        s.sky.fetched = now;
                    }
                    Err(e) => log::warn!("no weather: {e}"),
                }
            }
            let _ = inner.ticks.send(Tick::Recompute);
        });
    }
}

// ---- one display ----------------------------------------------------------

struct Check {
    level: u8,
    at: Instant,
    rewritten: bool,
}

struct Worker {
    inner: Arc<Inner>,
    key: String,
    mailbox: Arc<Mailbox>,
    panel: Option<Box<dyn Panel>>,
    max: Option<u16>,
    /// Attempt number and when to make it.
    probe: Option<(usize, Instant)>,
    check: Option<Check>,
    /// A level that failed to write; tried once more on a new handle.
    owed: Option<u8>,
}

enum Job {
    Panel(Box<dyn Panel>),
    Write(u8),
    Probe(usize),
    Check(Check),
    Quit,
}

impl Worker {
    fn new(inner: Arc<Inner>, key: String, mailbox: Arc<Mailbox>) -> Self {
        Self { inner, key, mailbox, panel: None, max: None, probe: None, check: None, owed: None }
    }

    fn run(mut self) {
        loop {
            match self.next_job() {
                Job::Quit => return,
                Job::Panel(p) => {
                    self.panel = Some(p);
                    self.probe = Some((0, Instant::now() + self.inner.config.probe_delays[0]));
                    if let Some(level) = self.owed {
                        self.write(level);
                    }
                }
                Job::Write(level) => {
                    self.owed = None;
                    self.write(level);
                }
                Job::Probe(attempt) => self.do_probe(attempt),
                Job::Check(c) => self.do_check(c),
            }
        }
    }

    fn next_job(&mut self) -> Job {
        let mailbox = self.mailbox.clone();
        let mut mail = mailbox.mail.lock().unwrap();
        loop {
            if mail.quit {
                return Job::Quit;
            }
            if let Some(p) = mail.panel.take() {
                return Job::Panel(p);
            }
            if self.panel.is_some() {
                if let Some(level) = mail.target.take() {
                    return Job::Write(level);
                }
                if std::mem::take(&mut mail.probe) && self.probe.is_none() {
                    self.probe = Some((0, Instant::now()));
                }
            }
            let now = Instant::now();
            if let Some((n, _)) = self.probe.filter(|p| p.1 <= now) {
                self.probe = None;
                return Job::Probe(n);
            }
            if self.check.as_ref().is_some_and(|c| c.at <= now) {
                return Job::Check(self.check.take().unwrap());
            }
            let next = [self.probe.map(|p| p.1), self.check.as_ref().map(|c| c.at)].into_iter().flatten().min();
            mail = match next {
                Some(at) => mailbox.bell.wait_timeout(mail, at - now).unwrap().0,
                None => mailbox.bell.wait(mail).unwrap(),
            };
        }
    }

    fn superseded(&self) -> bool {
        let m = self.mailbox.mail.lock().unwrap();
        m.target.is_some() || m.panel.is_some() || m.quit
    }

    fn report(&self, f: impl FnOnce(&mut State)) {
        self.inner.report(&self.key, &self.mailbox, f);
    }

    fn write(&mut self, level: u8) {
        let Some(panel) = self.panel.as_mut() else { return };
        if self.max.is_none() {
            // The slider moved before the first answer. Ask for the range
            // once; practically every monitor counts to 100.
            self.max = panel.read().ok().map(|r| r.max);
        }
        let raw = Raw::from_percent(level, self.max.unwrap_or(100));
        let mut result = panel.write(raw);
        for _ in 0..2 {
            if result.is_ok() || self.superseded() {
                break;
            }
            thread::sleep(Duration::from_millis(50));
            result = self.panel.as_mut().unwrap().write(raw);
        }
        let key = self.key.clone();
        match result {
            Ok(()) => {
                self.owed = None;
                self.check = Some(Check { level, at: Instant::now() + self.inner.config.settle, rewritten: false });
                self.report(|s| {
                    let d = s.display(&key).unwrap();
                    d.pending &= d.level != Some(level);
                });
            }
            Err(_) if self.superseded() => {}
            Err(e) if self.owed.is_none() => {
                // Most likely a stale handle: get a new one and try again.
                log::info!("{key}: write failed ({e}), looking for the display again");
                self.owed = Some(level);
                let _ = self.inner.scans.send(Scan::Now);
            }
            Err(e) => {
                log::warn!("{key}: write failed on a new handle too: {e}");
                self.owed = None;
                self.report(|s| {
                    let d = s.display(&key).unwrap();
                    d.pending = false;
                    d.status = Status::Unsupported;
                    d.level = None;
                    d.fresh = true;
                    d.note = Some(UNREACHABLE.into());
                });
            }
        }
    }

    fn do_probe(&mut self, attempt: usize) {
        let Some(panel) = self.panel.as_mut() else { return };
        let key = self.key.clone();
        match panel.read() {
            Ok(raw) => {
                self.max = Some(raw.max);
                let actual = raw.percent();
                let step = step_of(raw.max);
                self.report(|s| s.heard_from(&key, actual, step));
            }
            Err(e) => {
                log::info!("{key}: no answer, attempt {}: {e}", attempt + 1);
                if let Some(delay) = self.inner.config.probe_delays.get(attempt + 1) {
                    self.probe = Some((attempt + 1, Instant::now() + *delay));
                    return;
                }
                self.report(|s| {
                    let d = s.display(&key).unwrap();
                    if d.status == Status::Connecting {
                        d.status = Status::Silent;
                        d.level = d.level.or(Some(50));
                        d.note = Some(NOT_ANSWERING.into());
                    }
                });
            }
        }
    }

    fn do_check(&mut self, c: Check) {
        let Some(panel) = self.panel.as_mut() else { return };
        // No answer here proves nothing; the write itself was accepted.
        let Ok(raw) = panel.read() else { return };
        self.max = Some(raw.max);
        let actual = raw.percent();
        let step = step_of(raw.max);
        let key = self.key.clone();
        if actual.abs_diff(c.level) <= step {
            self.report(|s| {
                let d = s.display(&key).unwrap();
                d.status = Status::Ready;
            });
        } else if !c.rewritten {
            if panel.write(Raw::from_percent(c.level, raw.max)).is_ok() {
                let at = Instant::now() + self.inner.config.settle;
                self.check = Some(Check { rewritten: true, at, ..c });
            }
        } else {
            log::info!("{key}: asked for {}, display stays at {actual}", c.level);
            let rest = self.inner.config.retry;
            self.report(|s| {
                let d = s.display(&key).unwrap();
                if !d.pending {
                    d.status = Status::Ready;
                    d.level = Some(actual);
                    d.note = Some(REFUSED.into());
                    d.rest_until = Some(Instant::now() + rest);
                }
            });
        }
    }
}

/// Percent between two neighbouring levels: some monitors have only a few, so
/// a reading this far off still means "as requested".
fn step_of(max: u16) -> u8 {
    (100 / max.clamp(1, 100)) as u8
}

impl State {
    fn heard_from(&mut self, key: &str, actual: u8, step: u8) {
        let auto = self.auto_target(key);
        let restore = self.settings.restore;
        let remembered = self.settings.displays.get(key).map(|r: &Remembered| r.level);
        let d = self.display(key).unwrap();
        let fresh = std::mem::take(&mut d.fresh);
        if d.status != Status::Ready {
            d.status = Status::Ready;
            d.note = None;
        }
        if d.pending {
            return; // a newer level is on its way
        }
        if fresh {
            let wanted = auto.or(remembered.filter(|_| restore)).unwrap_or(actual);
            if wanted != actual {
                d.request(wanted);
            } else {
                d.level = Some(actual);
            }
            return;
        }
        // Someone used the buttons on the monitor: that counts as their wish.
        let moved = d.level.is_none_or(|l| l.abs_diff(actual) > step.max(2));
        if moved {
            d.level = Some(actual);
            d.note = None;
            self.remember(key, actual);
        }
    }
}

#[cfg(test)]
#[path = "engine_tests.rs"]
mod tests;
