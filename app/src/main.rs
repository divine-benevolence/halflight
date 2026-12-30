// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod place;

use halflight_core::engine::{Config, Engine, Patch, Snapshot};
use halflight_core::sim::Sim;
use halflight_core::store::Icon;
use halflight_core::weather::Hit;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, LogicalPosition, LogicalSize, Manager, Monitor, PhysicalPosition, PhysicalSize, Position,
    RunEvent, Size, State, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;

const WIDTH: f64 = 380.0;

/// Where the panel belongs and when it was last dismissed.
#[derive(Default)]
struct Panel {
    /// Height of the content in logical pixels, as the page last reported it.
    height: Mutex<f64>,
    /// In the units of [`place`].
    icon: Mutex<Option<place::Rect>>,
    hidden_at: Mutex<Option<Instant>>,
}

// ---- commands -------------------------------------------------------------

#[tauri::command]
fn state(engine: State<Engine>) -> Snapshot {
    engine.snapshot()
}

#[tauri::command]
fn set_level(engine: State<Engine>, key: String, level: u8) {
    engine.set_level(&key, level);
}

#[tauri::command]
fn set_all(engine: State<Engine>, level: u8) {
    engine.set_all(level);
}

#[tauri::command]
fn set_power(engine: State<Engine>, key: String, on: bool) {
    engine.set_power(&key, on);
}

#[tauri::command]
fn update(app: AppHandle, engine: State<Engine>, patch: Patch) {
    let icon = patch.icon;
    engine.update(patch);
    if let (Some(icon), Some(tray)) = (icon, app.tray_by_id("tray")) {
        if let Err(e) = tray.set_icon_templated(Some(tray_image(icon))) {
            log::error!("cannot change the icon: {e}");
        }
    }
}

#[tauri::command]
fn reset_trims(engine: State<Engine>) {
    engine.reset_trims();
}

#[tauri::command]
fn rescan(engine: State<Engine>) {
    engine.rescan();
}

#[tauri::command]
async fn search_place(engine: State<'_, Engine>, name: String) -> Result<Vec<Hit>, String> {
    let client = engine.weather();
    tauri::async_runtime::spawn_blocking(move || client.search(&name)).await.map_err(|e| e.to_string())?
}

/// Reads the login item, and changes it first if asked to.
#[tauri::command]
fn launch_at_login(app: AppHandle, on: Option<bool>) -> Result<bool, String> {
    let login = app.autolaunch();
    match on {
        Some(true) => login.enable(),
        Some(false) => login.disable(),
        None => Ok(()),
    }
    .and_then(|()| login.is_enabled())
    .map_err(|e| e.to_string())
}

#[tauri::command]
fn fit(window: WebviewWindow, panel: State<Panel>, height: f64) {
    *panel.height.lock().unwrap() = height;
    settle(&window, &panel);
}

#[tauri::command]
fn hide(window: WebviewWindow, panel: State<Panel>) {
    dismiss(&window, &panel);
}

#[tauri::command]
fn quit(app: AppHandle) {
    app.exit(0);
}

// ---- the panel window -----------------------------------------------------

/// Points, not pixels, are what all screens of a Mac have in common.
const POINTS: bool = cfg!(target_os = "macos");

fn describe(m: &Monitor) -> place::Screen {
    let scale = m.scale_factor();
    let rect = |p: &PhysicalPosition<i32>, s: &PhysicalSize<u32>| {
        let r = place::Rect { x: p.x as f64, y: p.y as f64, w: s.width as f64, h: s.height as f64 };
        if POINTS {
            r.divided(scale)
        } else {
            r
        }
    };
    let area = m.work_area();
    place::Screen { bounds: rect(m.position(), m.size()), area: rect(&area.position, &area.size), scale }
}

fn screens(window: &WebviewWindow) -> Vec<place::Screen> {
    window.available_monitors().unwrap_or_default().iter().map(describe).collect()
}

/// Remembers where the tray icon is, in the units of [`place`].
fn note_icon(window: &WebviewWindow, panel: &Panel, reported: place::Rect) {
    let icon = if POINTS {
        // The pointer is reported in points times the scaling of the main
        // screen, wherever it is.
        let main = window.primary_monitor().ok().flatten().map_or(1.0, |m| m.scale_factor());
        let pointer = window.cursor_position().ok().map(|p| (p.x / main, p.y / main));
        place::icon_in_points(reported, pointer, &screens(window))
    } else {
        Some(reported)
    };
    *panel.icon.lock().unwrap() = icon;
}

/// Sizes the panel and puts it next to the tray icon. With many displays on a
/// small screen it stops at the screen height and scrolls.
fn settle(window: &WebviewWindow, panel: &Panel) {
    let icon = *panel.icon.lock().unwrap();
    let on_icon = place::screen_of(icon, &screens(window));
    let icon = icon.filter(|_| on_icon.is_some());
    let Some(screen) = on_icon.or_else(|| window.primary_monitor().ok().flatten().as_ref().map(describe)) else {
        return;
    };

    let scale = if POINTS { 1.0 } else { screen.scale };
    let gap = 8.0 * scale;
    let (w, h) = place::size((WIDTH, *panel.height.lock().unwrap()), scale, screen.area, gap);
    let (x, y) = place::beside(icon, (w, h), screen.area, gap, POINTS);
    let (at, size): (Position, Size) = if POINTS {
        (LogicalPosition::new(x, y).into(), LogicalSize::new(w, h).into())
    } else {
        (PhysicalPosition::new(x, y).into(), PhysicalSize::new(w as u32, h as u32).into())
    };
    // Move first: on arrival Windows resizes the window by the difference in
    // scaling, and that must not have the last word. Then move again, because
    // that resize may have shifted it.
    let _ = window.set_position(at);
    let _ = window.set_size(size);
    let _ = window.set_position(at);
}

fn present(app: &AppHandle) {
    let Some(window) = app.get_webview_window("panel") else { return };
    app.state::<Engine>().poll();
    settle(&window, &app.state::<Panel>());
    let _ = window.show();
    let _ = window.set_focus();
    // The scene only draws while someone can see it.
    let _ = window.emit("visible", true);
}

fn dismiss(window: &WebviewWindow, panel: &Panel) {
    let _ = window.hide();
    let _ = window.emit("visible", false);
    *panel.hidden_at.lock().unwrap() = Some(Instant::now());
}

fn toggle(app: &AppHandle) {
    let Some(window) = app.get_webview_window("panel") else { return };
    let panel = app.state::<Panel>();
    // Clicking the icon takes focus from an open panel, which closes it just
    // before this click arrives. That click meant "close", not "open again".
    let just_closed = panel.hidden_at.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(300));
    if window.is_visible().unwrap_or(false) {
        dismiss(&window, &panel);
    } else if !just_closed {
        present(app);
    }
}

fn build_panel(app: &AppHandle, simulated: bool) -> tauri::Result<()> {
    let builder = WebviewWindowBuilder::new(app, "panel", WebviewUrl::default())
        .title("Halflight")
        .inner_size(WIDTH, 460.0)
        .decorations(false)
        .resizable(false)
        .skip_taskbar(true)
        .always_on_top(true)
        .visible_on_all_workspaces(true)
        .shadow(true)
        .visible(false)
        .initialization_script(format!("document.documentElement.dataset.os = '{}'", std::env::consts::OS));
    // Windows 11 rounds the corners itself; on a Mac the page draws them.
    #[cfg(target_os = "macos")]
    let builder = builder.transparent(true);
    let window = builder.build()?;

    let w = window.clone();
    window.on_window_event(move |event| match event {
        WindowEvent::Focused(false) if !simulated => dismiss(&w, &w.state::<Panel>()),
        WindowEvent::CloseRequested { api, .. } => {
            api.prevent_close();
            dismiss(&w, &w.state::<Panel>());
        }
        _ => {}
    });
    Ok(())
}

/// A template image follows the menu bar's colour. The taskbar has no such
/// thing, so Windows gets pictures that read on both light and dark.
fn tray_image(icon: Icon) -> Image<'static> {
    macro_rules! either {
        ($mac:literal, $windows:literal) => {
            if cfg!(target_os = "macos") {
                tauri::include_image!($mac)
            } else {
                tauri::include_image!($windows)
            }
        };
    }
    match icon {
        Icon::Halflight => either!("icons/tray/halflight-template.png", "icons/tray/halflight-color.png"),
        Icon::Sun => either!("icons/tray/sun-template.png", "icons/tray/sun-color.png"),
        Icon::Moon => either!("icons/tray/moon-template.png", "icons/tray/moon-color.png"),
        Icon::Bulb => either!("icons/tray/bulb-template.png", "icons/tray/bulb-color.png"),
        Icon::Contrast => either!("icons/tray/contrast-template.png", "icons/tray/contrast-color.png"),
        Icon::Display => either!("icons/tray/display-template.png", "icons/tray/display-color.png"),
    }
}

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Halflight", true, None::<&str>)?,
            &MenuItem::with_id(app, "rescan", "Look for displays again", true, None::<&str>)?,
            &MenuItem::with_id(app, "all-on", "Turn all displays on", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit Halflight", true, None::<&str>)?,
        ],
    )?;
    TrayIconBuilder::with_id("tray")
        .icon_templated(tray_image(app.state::<Engine>().snapshot().icon))
        .tooltip("Halflight")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => present(app),
            "rescan" => app.state::<Engine>().rescan(),
            "all-on" => app.state::<Engine>().all_on(),
            "quit" => app.exit(0),
            _ => {}
        })
        .on_tray_icon_event(|tray, event| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left, button_state: MouseButtonState::Up, rect, ..
            } = event
            {
                let app = tray.app_handle();
                let p = rect.position.to_physical::<f64>(1.0);
                let s = rect.size.to_physical::<f64>(1.0);
                if let Some(window) = app.get_webview_window("panel") {
                    let reported = place::Rect { x: p.x, y: p.y, w: s.width, h: s.height };
                    note_icon(&window, &app.state::<Panel>(), reported);
                }
                toggle(app);
            }
        })
        .build(app)?;
    Ok(())
}

fn main() {
    let simulated = std::env::var_os("HALFLIGHT_SIM").is_some();

    let app = tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| present(app)))
        .plugin(
            tauri_plugin_log::Builder::new()
                .level(log::LevelFilter::Warn)
                .level_for("halflight_core", log::LevelFilter::Info)
                .build(),
        )
        .plugin(tauri_plugin_autostart::Builder::new().build())
        .manage(Panel { height: Mutex::new(460.0), ..Default::default() })
        .invoke_handler(tauri::generate_handler![
            state,
            set_level,
            set_all,
            set_power,
            update,
            reset_trims,
            rescan,
            search_place,
            launch_at_login,
            fit,
            hide,
            quit
        ])
        .setup(move |app| {
            #[cfg(target_os = "macos")]
            app.set_activation_policy(tauri::ActivationPolicy::Accessory);

            let handle = app.handle().clone();
            let settings = app.path().app_config_dir()?.join("settings.json");
            let first_run = !settings.exists();
            let emitter = handle.clone();
            let notify = move |s: Snapshot| drop(emitter.emit_to("panel", "state", s));
            let config = Config { settings_path: (!simulated).then_some(settings), ..Default::default() };
            let engine = if simulated {
                Engine::start(config, Sim::demo(), notify)
            } else {
                Engine::start(config, halflight_platform::Native::default(), notify)
            };
            app.manage(engine.clone());
            halflight_platform::watch(move || engine.displays_changed());

            build_panel(&handle, simulated)?;
            build_tray(&handle)?;
            if first_run || simulated {
                present(&handle); // otherwise nothing seems to happen
            }
            Ok(())
        })
        .build(tauri::generate_context!())
        .expect("Halflight could not start");

    app.run(|app, event| {
        if let RunEvent::Exit = event {
            if let Some(engine) = app.try_state::<Engine>() {
                engine.stop();
            }
        }
    });
}
