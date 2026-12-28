// No console window next to the app on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod place;

use halflight_core::engine::{Config, Engine, Patch, Snapshot};
use halflight_core::sim::Sim;
use halflight_core::weather::Hit;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tauri::menu::{Menu, MenuItem, PredefinedMenuItem};
use tauri::tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, RunEvent, State, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder, WindowEvent,
};
use tauri_plugin_autostart::ManagerExt;

const WIDTH: f64 = 380.0;

/// Where the panel belongs and when it was last dismissed.
#[derive(Default)]
struct Panel {
    /// Height of the content in logical pixels, as the page last reported it.
    height: Mutex<f64>,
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
fn update(engine: State<Engine>, patch: Patch) {
    engine.update(patch);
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

/// Sizes the panel and puts it next to the tray icon. With many displays on a
/// small screen it stops at the screen height and scrolls.
///
/// Screens can have different scaling, so the size is always worked out for the
/// screen the panel is going to, not for the one it was on.
fn settle(window: &WebviewWindow, panel: &Panel) {
    let icon = *panel.icon.lock().unwrap();
    let monitor = icon
        .and_then(|i| window.monitor_from_point(i.x + i.w / 2.0, i.y + i.h / 2.0).ok().flatten())
        .or_else(|| window.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else { return };
    let area = monitor.work_area();
    let area = place::Rect {
        x: area.position.x as f64,
        y: area.position.y as f64,
        w: area.size.width as f64,
        h: area.size.height as f64,
    };
    let scale = monitor.scale_factor();
    let gap = 8.0 * scale;
    let size = place::size((WIDTH, *panel.height.lock().unwrap()), scale, area, gap);
    let (x, y) = place::beside(icon, size, area, gap, cfg!(target_os = "macos"));
    // Move first: on arrival Windows resizes the window by the difference in
    // scaling, and that must not have the last word. Then move again, because
    // that resize may have shifted it.
    let _ = window.set_position(PhysicalPosition::new(x, y));
    let _ = window.set_size(PhysicalSize::new(size.0 as u32, size.1 as u32));
    let _ = window.set_position(PhysicalPosition::new(x, y));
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

fn build_tray(app: &AppHandle) -> tauri::Result<()> {
    let menu = Menu::with_items(
        app,
        &[
            &MenuItem::with_id(app, "open", "Open Halflight", true, None::<&str>)?,
            &MenuItem::with_id(app, "rescan", "Look for displays again", true, None::<&str>)?,
            &PredefinedMenuItem::separator(app)?,
            &MenuItem::with_id(app, "quit", "Quit Halflight", true, None::<&str>)?,
        ],
    )?;
    let tray = TrayIconBuilder::with_id("tray");
    // A template image follows the menu bar's colour; the taskbar has no such
    // thing, so Windows gets one that reads on both light and dark.
    #[cfg(target_os = "macos")]
    let tray = tray.icon_templated(tauri::include_image!("icons/tray-template.png"));
    #[cfg(not(target_os = "macos"))]
    let tray = tray.icon(tauri::include_image!("icons/tray-color.png"));
    tray.tooltip("Halflight")
        .menu(&menu)
        .show_menu_on_left_click(false)
        .on_menu_event(|app, event| match event.id().as_ref() {
            "open" => present(app),
            "rescan" => app.state::<Engine>().rescan(),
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
                *app.state::<Panel>().icon.lock().unwrap() =
                    Some(place::Rect { x: p.x, y: p.y, w: s.width, h: s.height });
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
                Engine::start(config, halflight_platform::Native, notify)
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
                engine.flush();
            }
        }
    });
}
