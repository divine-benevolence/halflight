use super::*;
use crate::sim::{Sim, SimDisplay, SimState};

const MS: fn(u64) -> Duration = Duration::from_millis;

fn config() -> Config {
    Config {
        settings_path: None,
        weather: Client::at("http://127.0.0.1:9"),
        probe_delays: vec![MS(0), MS(10), MS(20), MS(40)],
        settle: MS(30),
        follow_ups: vec![MS(60)],
        debounce: MS(5),
        retry: MS(400),
        tick: MS(20),
        rescue: MS(100),
    }
}

fn start(sim: &Sim) -> Engine {
    Engine::start(config(), sim.clone(), |_| {})
}

fn start_with(sim: &Sim, settings: Settings, name: &str) -> (Engine, PathBuf) {
    let path = std::env::temp_dir().join(format!("halflight-{}-{name}.json", std::process::id()));
    settings.save(&path).unwrap();
    let c = Config { settings_path: Some(path.clone()), ..config() };
    (Engine::start(c, sim.clone(), |_| {}), path)
}

#[track_caller]
fn wait_for(what: &str, mut ok: impl FnMut() -> bool) {
    let until = Instant::now() + Duration::from_secs(5);
    while !ok() {
        assert!(Instant::now() < until, "timed out waiting for: {what}");
        thread::sleep(MS(2));
    }
}

fn view(e: &Engine, key: &str) -> DisplayView {
    e.snapshot().displays.into_iter().find(|d| d.key == key).unwrap_or_else(|| panic!("{key} is not listed"))
}

fn ready(e: &Engine, key: &str) {
    wait_for("display to be ready", || e.snapshot().displays.iter().any(|d| d.key == key && d.status == Status::Ready));
}

fn one(state: SimState) -> (Sim, Arc<Mutex<SimState>>) {
    let d = SimDisplay::new("A", state);
    let s = d.state.clone();
    (Sim::new(vec![d]), s)
}

#[test]
fn lists_a_display_before_it_answers_and_adopts_its_level() {
    let (sim, _) = one(SimState { value: 40, delay: MS(150), ..Default::default() });
    let e = start(&sim);
    wait_for("listing", || !e.snapshot().displays.is_empty());
    assert_eq!(view(&e, "A").status, Status::Connecting);
    ready(&e, "A");
    assert_eq!(view(&e, "A").level, Some(40));
}

#[test]
fn keeps_asking_a_monitor_that_is_still_waking_up() {
    let (sim, _) = one(SimState { value: 40, deaf_reads: 3, ..Default::default() });
    let e = start(&sim);
    ready(&e, "A");
    assert_eq!(view(&e, "A").level, Some(40));
}

#[test]
fn a_silent_monitor_can_still_be_driven() {
    let (sim, s) = one(SimState { deaf_reads: u32::MAX, ..Default::default() });
    let e = start(&sim);
    wait_for("silence", || e.snapshot().displays.iter().any(|d| d.status == Status::Silent));
    assert!(view(&e, "A").note.is_some());
    e.set_level("A", 33);
    wait_for("write", || s.lock().unwrap().value == 33);
    assert_eq!(view(&e, "A").level, Some(33));
}

#[test]
fn a_drag_sends_the_last_position_not_a_backlog() {
    let (sim, s) = one(SimState { delay: MS(20), ..Default::default() });
    let e = start(&sim);
    ready(&e, "A");
    for level in 0..=100 {
        e.set_level("A", level);
        thread::sleep(MS(1));
    }
    wait_for("last position", || s.lock().unwrap().value == 100);
    let writes = s.lock().unwrap().writes.len();
    assert!(writes < 40, "{writes} writes for 101 positions");
}

#[test]
fn a_slow_monitor_does_not_hold_up_the_others() {
    let slow = SimDisplay::new("SLOW", SimState { delay: MS(600), ..Default::default() });
    let fast = SimDisplay::new("FAST", SimState::default());
    let fast_state = fast.state.clone();
    let e = start(&Sim::new(vec![slow, fast]));
    ready(&e, "FAST");
    let t = Instant::now();
    e.set_all(80);
    wait_for("fast display", || !fast_state.lock().unwrap().writes.is_empty());
    assert!(t.elapsed() < MS(300), "{:?}", t.elapsed());
}

#[test]
fn recovers_from_a_stale_handle_without_losing_the_level() {
    let (sim, s) = one(SimState::default());
    let e = start(&sim);
    ready(&e, "A");
    s.lock().unwrap().generation += 1;
    e.set_level("A", 77);
    wait_for("write through a new handle", || s.lock().unwrap().value == 77);
    assert_eq!(view(&e, "A").status, Status::Ready);
}

#[test]
fn admits_when_a_display_cannot_be_controlled() {
    let (sim, s) = one(SimState { refuses_writes: true, deaf_reads: u32::MAX, ..Default::default() });
    let e = start(&sim);
    wait_for("silence", || e.snapshot().displays.iter().any(|d| d.status == Status::Silent));
    e.set_level("A", 20);
    wait_for("giving up", || view(&e, "A").status == Status::Unsupported);
    let v = view(&e, "A");
    assert_eq!((v.level, v.note.as_deref()), (None, Some(UNREACHABLE)));
    // A better cable: the next scan gives it another chance.
    let mut m = s.lock().unwrap();
    m.refuses_writes = false;
    m.deaf_reads = 0;
    drop(m);
    e.displays_changed();
    ready(&e, "A");
}

#[test]
fn shows_the_real_level_when_the_display_ignores_us() {
    let (sim, s) = one(SimState { value: 60, locked: true, ..Default::default() });
    let e = start(&sim);
    ready(&e, "A");
    e.set_level("A", 10);
    wait_for("honest level", || view(&e, "A").note.as_deref() == Some(REFUSED));
    assert_eq!(view(&e, "A").level, Some(60));
    assert_eq!(s.lock().unwrap().writes, [10, 10], "one retry, then stop");
}

#[test]
fn restores_the_level_after_a_reconnect() {
    let (sim, s) = one(SimState { value: 50, ..Default::default() });
    let e = start(&sim);
    ready(&e, "A");
    e.set_level("A", 30);
    wait_for("write", || s.lock().unwrap().value == 30);

    let unplugged = std::mem::take(&mut *sim.0.lock().unwrap());
    e.displays_changed();
    wait_for("removal", || e.snapshot().displays.is_empty());
    s.lock().unwrap().value = 90;
    *sim.0.lock().unwrap() = unplugged;
    e.displays_changed();
    wait_for("restored level", || s.lock().unwrap().value == 30);
}

#[test]
fn restoring_can_be_turned_off() {
    let (sim, s) = one(SimState { value: 90, ..Default::default() });
    let mut set = Settings { restore: false, ..Default::default() };
    set.displays.insert("A".into(), Remembered { name: "A".into(), level: 30, trim: 0.0 });
    let (e, path) = start_with(&sim, set, "restore-off");
    ready(&e, "A");
    wait_for("adopting", || view(&e, "A").level == Some(90));
    assert!(s.lock().unwrap().writes.is_empty());
    let _ = std::fs::remove_file(path);
}

#[test]
fn notices_the_buttons_on_the_monitor() {
    let (sim, s) = one(SimState::default());
    let e = start(&sim);
    ready(&e, "A");
    s.lock().unwrap().value = 12;
    e.poll();
    wait_for("new reading", || view(&e, "A").level == Some(12));
    assert!(s.lock().unwrap().writes.is_empty());
}

#[test]
fn moving_all_keeps_the_differences() {
    let a = SimDisplay::new("A", SimState { value: 40, ..Default::default() });
    let b = SimDisplay::new("B", SimState { value: 80, ..Default::default() });
    let e = start(&Sim::new(vec![a, b]));
    ready(&e, "A");
    ready(&e, "B");
    e.set_all(0);
    assert_eq!((view(&e, "A").level, view(&e, "B").level), (Some(0), Some(50)));
    e.set_all(100);
    assert_eq!((view(&e, "A").level, view(&e, "B").level), (Some(67), Some(100)));
    e.set_all(60);
    assert_eq!((view(&e, "A").level, view(&e, "B").level), (Some(40), Some(80)));
}

#[test]
fn automatic_learns_a_preference_per_display() {
    let a = SimDisplay::new("A", SimState::default());
    let b = SimDisplay::new("B", SimState::default());
    let (sa, sb) = (a.state.clone(), b.state.clone());
    // Day and night equal, so the test does not depend on the clock.
    let set = Settings {
        auto: AutoSettings { on: true, use_weather: false, day: 40, night: 40 },
        place: Some(Place { name: "X".into(), lat: 0.0, lon: 0.0 }),
        ..Default::default()
    };
    let (e, path) = start_with(&Sim::new(vec![a, b]), set, "auto");
    wait_for("both at 40", || sa.lock().unwrap().value == 40 && sb.lock().unwrap().value == 40);
    e.set_level("B", 20);
    wait_for("manual level", || sb.lock().unwrap().value == 20);
    e.update(Patch { day: Some(80), night: Some(80), ..Default::default() });
    wait_for("both follow", || sa.lock().unwrap().value == 80 && sb.lock().unwrap().value == 40);
    e.stop();
    assert_eq!(Settings::load(&path).displays["B"].trim, -0.5);
    let _ = std::fs::remove_file(path);
}

#[test]
fn turning_automatic_off_leaves_the_level_alone() {
    let (sim, s) = one(SimState::default());
    let set = Settings {
        auto: AutoSettings { on: true, use_weather: false, day: 40, night: 40 },
        place: Some(Place { name: "X".into(), lat: 0.0, lon: 0.0 }),
        ..Default::default()
    };
    let (e, path) = start_with(&sim, set, "auto-off");
    wait_for("automatic level", || s.lock().unwrap().value == 40);
    e.update(Patch { on: Some(false), day: Some(90), night: Some(90), ..Default::default() });
    thread::sleep(MS(120));
    assert_eq!(s.lock().unwrap().value, 40);
    assert_eq!(e.snapshot().auto.level, None);
    let _ = std::fs::remove_file(path);
}

fn auto_at(level: u8) -> Settings {
    // Day and night equal, so tests do not depend on the clock.
    Settings {
        auto: AutoSettings { on: true, use_weather: false, day: level, night: level },
        place: Some(Place { name: "X".into(), lat: 0.0, lon: 0.0 }),
        ..Default::default()
    }
}

#[test]
fn coarse_monitors_do_not_look_like_a_changed_preference() {
    // Eight steps: 40 % becomes 3 of 8, which reads back as 38 %.
    let (sim, s) = one(SimState { value: 8, max: 8, ..Default::default() });
    let (e, path) = start_with(&sim, auto_at(45), "coarse");
    wait_for("nearest step", || s.lock().unwrap().value == 4);
    thread::sleep(MS(60));
    for _ in 0..5 {
        e.poll();
        thread::sleep(MS(20));
    }
    e.stop();
    assert!(Settings::load(&path).displays.is_empty(), "learned a preference nobody expressed");
    let _ = std::fs::remove_file(path);
}

#[test]
fn automatic_does_not_hammer_a_locked_display() {
    let (sim, s) = one(SimState { value: 90, locked: true, ..Default::default() });
    let (e, path) = start_with(&sim, auto_at(40), "locked");
    wait_for("refusal", || e.snapshot().displays.iter().any(|d| d.note.as_deref() == Some(REFUSED)));
    let before = s.lock().unwrap().writes.len();
    thread::sleep(MS(90)); // several ticks, still inside the rest period
    assert_eq!(s.lock().unwrap().writes.len(), before);
    s.lock().unwrap().locked = false;
    wait_for("another try later", || s.lock().unwrap().value == 40);
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_display_that_was_switched_off_comes_back_by_itself() {
    let (sim, s) = one(SimState::default());
    let e = start(&sim);
    ready(&e, "A");
    e.set_level("A", 30);
    wait_for("write", || s.lock().unwrap().value == 30);
    {
        let mut off = s.lock().unwrap();
        off.refuses_writes = true;
        off.deaf_reads = u32::MAX;
    }
    e.set_level("A", 35);
    wait_for("giving up", || view(&e, "A").status == Status::Unsupported);
    {
        let mut on = s.lock().unwrap();
        on.refuses_writes = false;
        on.deaf_reads = 0;
        on.value = 100;
    }
    wait_for("last wish, without any event", || s.lock().unwrap().value == 35);
    assert_eq!(view(&e, "A").status, Status::Ready);
}

#[test]
fn a_late_answer_is_not_taken_for_a_wish() {
    let (sim, s) = one(SimState { value: 90, deaf_reads: 4, ..Default::default() });
    let mut set = Settings::default();
    set.displays.insert("A".into(), Remembered { name: "A".into(), level: 30, trim: 0.0 });
    let (e, path) = start_with(&sim, set, "late");
    wait_for("restored level", || s.lock().unwrap().value == 30);
    e.stop();
    assert_eq!(Settings::load(&path).displays["A"].level, 30);
    let _ = std::fs::remove_file(path);
}

// ---- turning displays off and on ------------------------------------------

fn pair() -> (Sim, Arc<Mutex<SimState>>, Arc<Mutex<SimState>>) {
    let a = SimDisplay::new("A", SimState::default());
    let b = SimDisplay::new("B", SimState::default());
    let (sa, sb) = (a.state.clone(), b.state.clone());
    (Sim::new(vec![a, b]), sa, sb)
}

fn status(e: &Engine, key: &str) -> Status {
    view(e, key).status
}

#[test]
fn a_display_goes_off_stays_listed_and_returns_at_its_level() {
    let (sim, _, sb) = pair();
    let e = start(&sim);
    ready(&e, "A");
    ready(&e, "B");
    e.set_level("B", 30);
    wait_for("write", || sb.lock().unwrap().value == 30);
    e.set_power("B", false);
    assert!(view(&e, "B").switching);
    wait_for("off", || status(&e, "B") == Status::Off && !view(&e, "B").switching);
    assert!(sb.lock().unwrap().off);
    assert_eq!((view(&e, "B").level, e.snapshot().displays.len()), (None, 2));
    e.set_all(80); // must not reach it, nor change what is remembered
    sb.lock().unwrap().value = 100; // forgot its level meanwhile
    e.set_power("B", true);
    ready(&e, "B");
    wait_for("old level", || sb.lock().unwrap().value == 30);
}

#[test]
fn the_last_display_stays_on() {
    let (sim, sa, _) = pair();
    let e = start(&sim);
    ready(&e, "A");
    ready(&e, "B");
    e.set_power("B", false);
    e.set_power("A", false);
    wait_for("refusal", || view(&e, "A").note.as_deref() == Some(LAST_ONE));
    assert!(!sa.lock().unwrap().off);
    assert_eq!(status(&e, "B"), Status::Off);
}

#[test]
fn unplugging_the_last_lit_display_brings_the_others_back() {
    let (sim, _, sb) = pair();
    let e = start(&sim);
    ready(&e, "B");
    e.set_power("B", false);
    wait_for("off", || status(&e, "B") == Status::Off);
    sim.0.lock().unwrap().remove(0);
    e.displays_changed();
    wait_for("rescue", || !sb.lock().unwrap().off);
    ready(&e, "B");
}

#[test]
fn says_so_when_a_display_does_not_go_off_or_come_back() {
    let (sim, _, sb) = pair();
    let e = start(&sim);
    ready(&e, "B");
    sb.lock().unwrap().stuck = true;
    e.set_power("B", false);
    wait_for("note", || view(&e, "B").note.as_deref() == Some(STAYED_ON));
    assert_eq!(status(&e, "B"), Status::Ready);

    sb.lock().unwrap().stuck = false;
    e.set_power("B", false);
    wait_for("off", || status(&e, "B") == Status::Off);
    sb.lock().unwrap().stuck = true;
    e.set_power("B", true);
    wait_for("note", || view(&e, "B").note.as_deref() == Some(STAYED_OFF));
    // Plugged in again, which works without our help.
    sb.lock().unwrap().off = false;
    e.displays_changed();
    ready(&e, "B");
}

#[test]
fn a_display_that_is_gone_for_good_can_be_cleared() {
    let (sim, _, _) = pair();
    let e = start(&sim);
    ready(&e, "B");
    e.set_power("B", false);
    wait_for("off", || status(&e, "B") == Status::Off);
    sim.0.lock().unwrap().remove(1);
    e.set_power("B", true);
    wait_for("note", || view(&e, "B").note.is_some());
    e.rescan();
    wait_for("cleared", || e.snapshot().displays.len() == 1);
}

#[test]
fn stopping_turns_everything_on() {
    let (sim, _, sb) = pair();
    let (e, path) = start_with(&sim, Settings::default(), "stop");
    ready(&e, "B");
    e.set_power("B", false);
    wait_for("off", || status(&e, "B") == Status::Off);
    assert_eq!(Settings::load(&path).off.len(), 1, "written before it happens");
    e.stop();
    assert!(!sb.lock().unwrap().off);
    assert!(Settings::load(&path).off.is_empty());
    let _ = std::fs::remove_file(path);
}

#[test]
fn a_crash_leaves_no_display_off() {
    let (sim, _, sb) = pair();
    sb.lock().unwrap().off = true;
    let handle = sim.0.lock().unwrap()[1].handle();
    let set = Settings { off: [(handle, "B".to_string())].into(), ..Default::default() };
    let (e, path) = start_with(&sim, set, "crash");
    ready(&e, "B");
    assert!(!sb.lock().unwrap().off);
    let _ = std::fs::remove_file(path);
}

#[test]
fn only_real_colours_are_kept() {
    let (sim, _) = one(SimState::default());
    let e = start(&sim);
    let paint = |c: &str| e.update(Patch { color: Some(c.into()), ..Default::default() });
    paint("#30a46c");
    paint("red; }");
    paint("#12345é");
    assert_eq!(e.snapshot().color, "#30a46c");
}
