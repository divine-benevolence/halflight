//! Windows: DDC/CI through the monitor configuration API for external
//! displays, WMI for laptop panels.
//!
//! The list comes from the display configuration API, which answers at once
//! and never talks to a monitor. Capability strings are not used at all: they
//! take seconds to read and many monitors get them wrong, which is the usual
//! reason for a display to be "not detected". A monitor supports brightness if
//! it answers a question about brightness.
//!
//! Turning a display off is what Settings calls "Disconnect this display":
//! the desktop no longer reaches it, it gets no signal and goes to sleep.

use halflight_core::edid::Edid;
use halflight_core::panel::{Backend, Bounds, Found, Kind, Panel, PanelError, Raw, Result};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::{Duration, Instant};
use windows::core::{w, BOOL, PCWSTR};
use windows::Win32::Devices::Display::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR, MONITORINFO, MONITORINFOEXW};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Power::RegisterPowerSettingNotification;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_LOCAL_MACHINE, RRF_RT_REG_BINARY};
use windows::Win32::UI::WindowsAndMessaging::*;

const LUMINANCE: u8 = 0x10;

#[derive(Default)]
pub struct Native {
    /// Device paths of the displays that were turned off.
    off: HashSet<String>,
    /// How everything was arranged before the first of them was.
    home: Option<Layout>,
}

struct Target {
    /// GDI name of the desktop source showing on it, `\\.\DISPLAY1`.
    source: String,
    name: String,
    /// `\\?\DISPLAY#DEL40F4#5&2c3...#{guid}`
    path: String,
    built_in: bool,
}

impl Backend for Native {
    fn enumerate(&mut self) -> Result<Vec<Found>> {
        let targets = active_targets()?;
        let monitors = desktop_monitors();
        let mut used = HashMap::<&str, u32>::new();
        Ok(targets
            .iter()
            .map(|t| {
                // Mirrored displays share one HMONITOR and are told apart by
                // their position in it.
                let index = used.entry(&t.source).or_default();
                let monitor = monitors.get(&t.source);
                let ddc = monitor.map(|m| DdcPanel::new(m.0, *index));
                let bounds = monitor.map(|m| m.1);
                *index += 1;

                let instance = instance_id(&t.path);
                let edid = instance.as_deref().and_then(read_edid);
                let key = match (&edid, &instance) {
                    (Some(e), _) => e.key(),
                    (None, Some(i)) => i.clone(),
                    (None, None) => t.path.clone(),
                };
                let name = if t.built_in {
                    "Built-in display".to_string()
                } else if !t.name.is_empty() {
                    t.name.clone()
                } else {
                    edid.and_then(|e| e.name).unwrap_or_else(|| "Display".into())
                };
                let (method, panel): (_, std::result::Result<Box<dyn Panel>, _>) = match (t.built_in, instance, ddc) {
                    (true, Some(instance), ddc) => ("WMI", Ok(Box::new(LaptopPanel { instance, ddc }))),
                    (_, _, Some(ddc)) => ("DDC/CI", Ok(Box::new(ddc))),
                    _ => ("none", Err("Windows offers no way to control this display.".to_string())),
                };
                Found {
                    key,
                    name,
                    handle: t.path.clone(),
                    kind: if t.built_in { Kind::BuiltIn } else { Kind::External },
                    bounds,
                    method,
                    panel,
                }
            })
            .collect())
    }

    fn can_switch(&self) -> bool {
        true
    }

    fn turn_off(&mut self, handle: &str) -> Result<()> {
        let now = Layout::query(QDC_ONLY_ACTIVE_PATHS)?;
        let on = now.targets();
        if !on.contains(handle) {
            return Err(PanelError::new("it isn't on"));
        }
        if on.len() < 2 {
            return Err(PanelError::new("no other display is on"));
        }
        self.off.retain(|o| !on.contains(o)); // came back without us
        if self.off.is_empty() || !self.at_home(&on) {
            // Something was plugged in or out since: start from what is there.
            self.home = self.off.is_empty().then(|| now.clone());
        }
        let mut off = self.off.clone();
        off.insert(handle.to_string());
        self.home.as_ref().unwrap_or(&now).without(&off).apply()?;
        wait_until(|on| !on.contains(handle))?;
        self.off = off;
        Ok(())
    }

    fn turn_on(&mut self, handle: &str) -> Result<()> {
        let on = Layout::query(QDC_ONLY_ACTIVE_PATHS)?.targets();
        self.off.retain(|o| !on.contains(o));
        let mut off = self.off.clone();
        off.remove(handle);
        if !on.contains(handle) {
            if !Layout::query(QDC_ALL_PATHS)?.targets().contains(handle) {
                return Err(PanelError::new("it isn't connected"));
            }
            // Everything back in its old place, or else let Windows arrange
            // all displays as it sees fit.
            let home = self.home.as_ref().filter(|_| self.at_home(&on));
            let restored = home.is_some_and(|h| h.without(&off).apply().is_ok());
            if !restored {
                display_config(unsafe { SetDisplayConfig(None, None, SDC_APPLY | SDC_TOPOLOGY_EXTEND) })?;
            }
            wait_until(|on| on.contains(handle))?;
        }
        self.off = off;
        if self.off.is_empty() {
            self.home = None;
        }
        Ok(())
    }
}

impl Native {
    /// Apart from what was turned off, are the same displays on as before?
    fn at_home(&self, on: &HashSet<String>) -> bool {
        self.home.as_ref().is_some_and(|h| &(&h.targets() - &self.off) == on)
    }
}

fn wait_until(done: impl Fn(&HashSet<String>) -> bool) -> Result<()> {
    let start = Instant::now();
    loop {
        if Layout::query(QDC_ONLY_ACTIVE_PATHS).is_ok_and(|now| done(&now.targets())) {
            return Ok(());
        }
        if start.elapsed() > Duration::from_secs(6) {
            return Err(PanelError::new("Windows accepted it, but nothing happened"));
        }
        sleep(Duration::from_millis(100));
    }
}

fn display_config(status: i32) -> Result<()> {
    WIN32_ERROR(status as u32).ok().map_err(|e| PanelError::new(format!("display configuration: {e}")))
}

/// Which displays show what, where and how, in the terms of Windows.
#[derive(Clone)]
struct Layout {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
}

impl Layout {
    fn query(which: QUERY_DISPLAY_CONFIG_FLAGS) -> Result<Self> {
        // The configuration can change between the two calls; then ask again.
        let mut status = ERROR_SUCCESS;
        for _ in 0..5 {
            let (mut np, mut nm) = (0u32, 0u32);
            display_config(unsafe { GetDisplayConfigBufferSizes(which, &mut np, &mut nm) }.0 as i32)?;
            let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
            let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
            status =
                unsafe { QueryDisplayConfig(which, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None) };
            if status == ERROR_INSUFFICIENT_BUFFER {
                continue;
            }
            display_config(status.0 as i32)?;
            paths.truncate(np as usize);
            modes.truncate(nm as usize);
            return Ok(Self { paths, modes });
        }
        Err(PanelError::new(format!("display configuration keeps changing: {status:?}")))
    }

    /// Device paths of the displays in it that are connected.
    fn targets(&self) -> HashSet<String> {
        // Asking for all paths lists each display once for every place on the
        // desktop that it could show.
        let mut seen = HashSet::new();
        self.paths
            .iter()
            .filter(|p| p.targetInfo.targetAvailable.as_bool())
            .filter(|p| {
                let t = &p.targetInfo;
                seen.insert((t.adapterId.HighPart, t.adapterId.LowPart, t.id))
            })
            .filter_map(|p| Some(wide_to_string(&target_name(p)?.monitorDevicePath)))
            .filter(|path| !path.is_empty())
            .collect()
    }

    fn without(&self, off: &HashSet<String>) -> Self {
        let gone = |p: &DISPLAYCONFIG_PATH_INFO| {
            target_name(p).is_some_and(|t| off.contains(&wide_to_string(&t.monitorDevicePath)))
        };
        self.only(|p| !gone(p))
    }

    /// A part of the layout, complete in itself.
    fn only(&self, keep: impl Fn(&DISPLAYCONFIG_PATH_INFO) -> bool) -> Self {
        let mut part = Self { paths: self.paths.iter().filter(|p| keep(p)).copied().collect(), modes: Vec::new() };
        let mut moved = HashMap::<u32, u32>::new();
        for p in &mut part.paths {
            // Not asked for with virtual modes, so these are plain indexes.
            for index in unsafe { [&mut p.sourceInfo.Anonymous.modeInfoIdx, &mut p.targetInfo.Anonymous.modeInfoIdx] } {
                let Some(mode) = self.modes.get(*index as usize) else { continue }; // "none"
                *index = *moved.entry(*index).or_insert_with(|| {
                    part.modes.push(*mode);
                    part.modes.len() as u32 - 1
                });
            }
        }
        // The main display is the one at 0, 0, and there has to be one.
        let is_source = |m: &&mut DISPLAYCONFIG_MODE_INFO| m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE;
        let sources = part.modes.iter_mut().filter(is_source);
        let mut positions: Vec<&mut POINTL> =
            sources.map(|m| unsafe { &mut m.Anonymous.sourceMode.position }).collect();
        if let Some(first) = positions.first().map(|p| **p) {
            if !positions.iter().any(|p| (p.x, p.y) == (0, 0)) {
                for p in &mut positions {
                    p.x -= first.x;
                    p.y -= first.y;
                }
            }
        }
        part
    }

    /// Saved, because a monitor that falls asleep can look unplugged for a
    /// moment, after which Windows goes back to what was saved last.
    fn apply(&self) -> Result<()> {
        self.set(SDC_APPLY | SDC_SAVE_TO_DATABASE)
    }

    fn set(&self, how: SET_DISPLAY_CONFIG_FLAGS) -> Result<()> {
        let flags = how | SDC_USE_SUPPLIED_DISPLAY_CONFIG | SDC_ALLOW_CHANGES;
        display_config(unsafe { SetDisplayConfig(Some(&self.paths), Some(&self.modes), flags) })
    }
}

fn target_name(p: &DISPLAYCONFIG_PATH_INFO) -> Option<DISPLAYCONFIG_TARGET_DEVICE_NAME> {
    let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
    target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
    target.header.size = size_of_val(&target) as u32;
    target.header.adapterId = p.targetInfo.adapterId;
    target.header.id = p.targetInfo.id;
    // The structure starts with the header the call expects.
    (unsafe { DisplayConfigGetDeviceInfo((&raw mut target).cast()) } == 0).then_some(target)
}

fn wide_to_string(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())])
}

fn active_targets() -> Result<Vec<Target>> {
    Ok(Layout::query(QDC_ONLY_ACTIVE_PATHS)?
        .paths
        .iter()
        .filter_map(|p| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of_val(&source) as u32;
            source.header.adapterId = p.sourceInfo.adapterId;
            source.header.id = p.sourceInfo.id;

            // The structure starts with the header the call expects.
            let ok = unsafe { DisplayConfigGetDeviceInfo((&raw mut source).cast()) } == 0;
            let target = target_name(p)?;
            ok.then(|| Target {
                source: wide_to_string(&source.viewGdiDeviceName),
                name: wide_to_string(&target.monitorFriendlyDeviceName).trim().to_string(),
                path: wide_to_string(&target.monitorDevicePath),
                built_in: matches!(
                    target.outputTechnology,
                    DISPLAYCONFIG_OUTPUT_TECHNOLOGY_INTERNAL
                        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_LVDS
                        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_DISPLAYPORT_EMBEDDED
                        | DISPLAYCONFIG_OUTPUT_TECHNOLOGY_UDI_EMBEDDED
                ),
            })
        })
        .collect())
}

fn desktop_monitors() -> HashMap<String, (HMONITOR, Bounds)> {
    unsafe extern "system" fn collect(m: HMONITOR, _: HDC, _: *mut RECT, out: LPARAM) -> BOOL {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        unsafe {
            if GetMonitorInfoW(m, (&raw mut info).cast::<MONITORINFO>()).as_bool() {
                let r = info.monitorInfo.rcMonitor;
                let bounds = Bounds {
                    x: r.left as f64,
                    y: r.top as f64,
                    w: (r.right - r.left) as f64,
                    h: (r.bottom - r.top) as f64,
                };
                (*(out.0 as *mut HashMap<String, (HMONITOR, Bounds)>))
                    .insert(wide_to_string(&info.szDevice), (m, bounds));
            }
        }
        true.into()
    }
    let mut map = HashMap::new();
    unsafe {
        let _ = EnumDisplayMonitors(None, None, Some(collect), LPARAM(&raw mut map as isize));
    }
    map
}

/// `\\?\DISPLAY#DEL40F4#5&2c3&0&UID1#{guid}` -> `DISPLAY\DEL40F4\5&2c3&0&UID1`
fn instance_id(path: &str) -> Option<String> {
    let mut parts = path.strip_prefix(r"\\?\")?.split('#');
    Some([parts.next()?, parts.next()?, parts.next()?].join("\\"))
}

fn read_edid(instance: &str) -> Option<Edid> {
    let key: Vec<u16> =
        format!("SYSTEM\\CurrentControlSet\\Enum\\{instance}\\Device Parameters\0").encode_utf16().collect();
    let mut data = [0u8; 1024];
    let mut len = data.len() as u32;
    unsafe {
        RegGetValueW(
            HKEY_LOCAL_MACHINE,
            PCWSTR(key.as_ptr()),
            w!("EDID"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut len),
        )
    }
    .ok()
    .ok()?;
    Edid::parse(&data[..len as usize])
}

// ---- external displays ----------------------------------------------------

/// Opening the physical monitor can itself be slow, so it happens on first
/// use, on the display's own thread, and again whenever the handle goes bad.
struct DdcPanel {
    monitor: isize,
    index: u32,
    handle: Option<isize>,
}

impl DdcPanel {
    fn new(monitor: HMONITOR, index: u32) -> Self {
        Self { monitor: monitor.0 as isize, index, handle: None }
    }

    fn open(&mut self) -> Result<HANDLE> {
        if let Some(h) = self.handle {
            return Ok(HANDLE(h as *mut _));
        }
        let monitor = HMONITOR(self.monitor as *mut _);
        let fail = |e| PanelError::new(format!("cannot open the monitor: {e}"));
        unsafe {
            let mut count = 0;
            GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count).map_err(fail)?;
            let mut all = vec![PHYSICAL_MONITOR::default(); count as usize];
            GetPhysicalMonitorsFromHMONITOR(monitor, &mut all).map_err(fail)?;
            let mut mine = None;
            for (i, m) in all.iter().enumerate() {
                let h = m.hPhysicalMonitor; // the structure is packed
                if i as u32 == self.index {
                    mine = Some(h);
                } else {
                    let _ = DestroyPhysicalMonitor(h);
                }
            }
            let h = mine.ok_or_else(|| PanelError::new("Windows has no handle for this monitor"))?;
            self.handle = Some(h.0 as isize);
            Ok(h)
        }
    }

    fn close(&mut self) {
        if let Some(h) = self.handle.take() {
            unsafe {
                let _ = DestroyPhysicalMonitor(HANDLE(h as *mut _));
            }
        }
    }

    /// The I2C line is noisy: one failure means little. Two tries on the
    /// current handle, then two on a new one.
    fn attempt<T>(&mut self, call: impl Fn(HANDLE) -> Option<T>) -> Result<T> {
        let mut error = PanelError::new("no reply");
        for round in 0..2 {
            if round > 0 {
                self.close();
            }
            let handle = self.open()?;
            for _ in 0..2 {
                if let Some(v) = call(handle) {
                    return Ok(v);
                }
                error = PanelError::new(windows::core::Error::from_thread().to_string());
                sleep(Duration::from_millis(50));
            }
        }
        self.close();
        Err(error)
    }
}

impl Drop for DdcPanel {
    fn drop(&mut self) {
        self.close();
    }
}

impl Panel for DdcPanel {
    fn read(&mut self) -> Result<Raw> {
        self.attempt(|h| {
            let (mut value, mut max) = (0u32, 0u32);
            let ok = unsafe { GetVCPFeatureAndVCPFeatureReply(h, LUMINANCE, None, &mut value, Some(&mut max)) };
            (ok != 0 && max > 0).then_some(Raw { value: value as u16, max: max as u16 })
        })
    }

    fn write(&mut self, value: u16) -> Result<()> {
        self.attempt(|h| (unsafe { SetVCPFeature(h, LUMINANCE, value as u32) } != 0).then_some(()))
    }
}

// ---- laptop panels --------------------------------------------------------

struct LaptopPanel {
    instance: String,
    /// Some all-in-ones call their panel internal but only speak DDC/CI.
    ddc: Option<DdcPanel>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct WmiMonitorBrightness {
    instance_name: String,
    current_brightness: u8,
}

#[derive(Deserialize)]
struct MethodsInstance {
    #[serde(rename = "__Path")]
    path: String,
    #[serde(rename = "InstanceName")]
    instance_name: String,
}

#[derive(Serialize)]
#[serde(rename_all = "PascalCase")]
struct SetBrightness {
    timeout: u32,
    brightness: u8,
}

fn wmi_error(e: impl std::fmt::Display) -> PanelError {
    PanelError::new(format!("WMI: {e}"))
}

impl LaptopPanel {
    /// WMI names the instance like the device, plus `_0`.
    fn is_me(&self, name: &str) -> bool {
        name.to_ascii_uppercase().starts_with(&self.instance.to_ascii_uppercase())
    }

    fn wmi_read(&self) -> Result<Raw> {
        let all: Vec<WmiMonitorBrightness> = with_wmi(|c| {
            c.raw_query("SELECT InstanceName, CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE")
        })?;
        let me = all.iter().find(|b| self.is_me(&b.instance_name)).or(all.first());
        me.map(|b| Raw { value: b.current_brightness as u16, max: 100 }).ok_or_else(|| wmi_error("no such panel"))
    }

    fn wmi_write(&self, value: u8) -> Result<()> {
        with_wmi(|c| {
            let all: Vec<MethodsInstance> =
                c.raw_query("SELECT __Path, InstanceName FROM WmiMonitorBrightnessMethods WHERE Active = TRUE")?;
            let me = all.iter().find(|m| self.is_me(&m.instance_name)).or(all.first());
            let Some(me) = me else { return Ok(false) };
            c.exec_instance_method::<WmiMonitorBrightnessMethods, ()>(
                &me.path,
                "WmiSetBrightness",
                SetBrightness { timeout: 0, brightness: value },
            )?;
            Ok(true)
        })?
        .then_some(())
        .ok_or_else(|| wmi_error("no such panel"))
    }
}

#[derive(Deserialize)]
struct WmiMonitorBrightnessMethods;

/// Connecting takes a while, so each display thread keeps its connection.
fn with_wmi<T>(f: impl FnOnce(&wmi::WMIConnection) -> wmi::WMIResult<T>) -> Result<T> {
    thread_local! {
        static CONNECTION: std::cell::RefCell<Option<wmi::WMIConnection>> = const { std::cell::RefCell::new(None) };
    }
    CONNECTION.with_borrow_mut(|slot| {
        if slot.is_none() {
            *slot = Some(wmi::WMIConnection::with_namespace_path("ROOT\\WMI").map_err(wmi_error)?);
        }
        let result = f(slot.as_ref().unwrap());
        if result.is_err() {
            *slot = None; // may have died with a WMI service restart
        }
        result.map_err(wmi_error)
    })
}

impl Panel for LaptopPanel {
    fn read(&mut self) -> Result<Raw> {
        self.wmi_read().or_else(|e| self.ddc.as_mut().ok_or(e)?.read())
    }

    fn write(&mut self, value: u16) -> Result<()> {
        self.wmi_write(value.min(100) as u8).or_else(|e| self.ddc.as_mut().ok_or(e)?.write(value))
    }
}

// ---- change notifications -------------------------------------------------

static CHANGED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();

/// GUID_CONSOLE_DISPLAY_STATE: screens going off and on without sleep.
const DISPLAY_STATE: windows::core::GUID = windows::core::GUID::from_u128(0x6fe69556_704a_47a0_8f24_c28d936fda47);
/// GUID_DEVINTERFACE_MONITOR
const MONITOR_INTERFACE: windows::core::GUID = windows::core::GUID::from_u128(0xe6f07b5f_ee97_4a90_b076_33f57bf4eaa7);

pub fn watch(changed: impl Fn() + Send + Sync + 'static) {
    if CHANGED.set(Box::new(changed)).is_err() {
        return;
    }
    std::thread::spawn(|| {
        if let Err(e) = message_loop() {
            log::error!("cannot watch for display changes: {e}");
        }
    });
}

fn message_loop() -> windows::core::Result<()> {
    unsafe {
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: GetModuleHandleW(None)?.into(),
            lpszClassName: w!("HalflightWatcher"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // An ordinary window that is never shown. Message-only windows do not
        // receive broadcasts such as WM_DISPLAYCHANGE.
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            class.lpszClassName,
            w!("Halflight"),
            WS_OVERLAPPED,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(class.hInstance),
            None,
        )?;
        let filter = DEV_BROADCAST_DEVICEINTERFACE_W {
            dbcc_size: size_of::<DEV_BROADCAST_DEVICEINTERFACE_W>() as u32,
            dbcc_devicetype: DBT_DEVTYP_DEVICEINTERFACE.0,
            dbcc_classguid: MONITOR_INTERFACE,
            ..Default::default()
        };
        // Either may fail on odd systems; WM_DISPLAYCHANGE alone still works.
        let _ = RegisterDeviceNotificationW(window.into(), (&raw const filter).cast(), DEVICE_NOTIFY_WINDOW_HANDLE);
        let _ = RegisterPowerSettingNotification(window.into(), &DISPLAY_STATE, DEVICE_NOTIFY_WINDOW_HANDLE);

        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            DispatchMessageW(&msg);
        }
    }
    Ok(())
}

extern "system" fn on_message(window: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    let relevant = match msg {
        WM_DISPLAYCHANGE => true,
        WM_DEVICECHANGE => matches!(wp.0 as u32, DBT_DEVICEARRIVAL | DBT_DEVICEREMOVECOMPLETE),
        WM_POWERBROADCAST => matches!(wp.0 as u32, PBT_APMRESUMEAUTOMATIC | PBT_POWERSETTINGCHANGE),
        _ => false,
    };
    if relevant {
        if let Some(changed) = CHANGED.get() {
            changed();
        }
    }
    unsafe { DefWindowProcW(window, msg, wp, lp) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn device_path_becomes_instance_id() {
        assert_eq!(
            instance_id(r"\\?\DISPLAY#DEL40F4#5&2c3d&0&UID4352#{e6f07b5f-ee97-4a90-b076-33f57bf4eaa7}").as_deref(),
            Some(r"DISPLAY\DEL40F4\5&2c3d&0&UID4352")
        );
        assert_eq!(instance_id(""), None);
    }

    /// Runs against whatever the machine has, a CI runner included.
    #[test]
    fn listing_works_on_this_machine() {
        for d in Native::default().enumerate().unwrap() {
            println!("{} | {} | {}", d.key, d.name, d.method);
            assert!(!d.key.is_empty() && !d.name.is_empty());
        }
    }

    #[test]
    fn watcher_window_receives_messages() {
        let (tx, rx) = std::sync::mpsc::channel();
        watch(move || {
            let _ = tx.send(());
        });
        let mut window = None;
        for _ in 0..100 {
            window = unsafe { FindWindowW(w!("HalflightWatcher"), None) }.ok();
            if window.is_some() {
                break;
            }
            sleep(Duration::from_millis(20));
        }
        unsafe { PostMessageW(window, WM_DISPLAYCHANGE, WPARAM(32), LPARAM(0)) }.unwrap();
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
    }

    /// Two displays side by side, the main one on the right.
    fn two() -> Layout {
        let mode = |kind, x| {
            let mut m = DISPLAYCONFIG_MODE_INFO { infoType: kind, ..Default::default() };
            if kind == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE {
                m.Anonymous.sourceMode.position = POINTL { x, y: 0 };
            }
            m
        };
        let path = |id, source, target| {
            let mut p = DISPLAYCONFIG_PATH_INFO::default();
            p.targetInfo.id = id;
            p.sourceInfo.Anonymous.modeInfoIdx = source;
            p.targetInfo.Anonymous.modeInfoIdx = target;
            p
        };
        let (source, target) = (DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE, DISPLAYCONFIG_MODE_INFO_TYPE_TARGET);
        Layout {
            paths: vec![path(1, 1, 0), path(2, 3, 2)],
            modes: vec![mode(target, 0), mode(source, 0), mode(target, 0), mode(source, -1920)],
        }
    }

    #[test]
    fn what_remains_of_a_layout_is_complete_and_has_a_main_display() {
        let part = two().only(|p| p.targetInfo.id == 2);
        assert_eq!((part.paths.len(), part.modes.len()), (1, 2));
        unsafe {
            let source = part.paths[0].sourceInfo.Anonymous.modeInfoIdx as usize;
            assert_eq!(part.modes[source].Anonymous.sourceMode.position.x, 0);
        }
        // With the main display still there, nothing moves.
        let part = two().only(|_| true);
        unsafe {
            let source = part.paths[1].sourceInfo.Anonymous.modeInfoIdx as usize;
            assert_eq!(part.modes[source].Anonymous.sourceMode.position.x, -1920);
        }
    }

    /// Only asks whether Windows would accept it; nothing changes.
    #[test]
    fn windows_understands_our_layouts() {
        let now = Layout::query(QDC_ONLY_ACTIVE_PATHS).unwrap().only(|_| true);
        if now.paths.is_empty() {
            return println!("no displays");
        }
        let status = unsafe {
            SetDisplayConfig(Some(&now.paths), Some(&now.modes), SDC_VALIDATE | SDC_USE_SUPPLIED_DISPLAY_CONFIG)
        };
        println!("validated with {status}");
        // Machines without a real screen may say it isn't allowed or supported.
        assert!([ERROR_SUCCESS, ERROR_ACCESS_DENIED, ERROR_NOT_SUPPORTED].contains(&WIN32_ERROR(status as u32)));
    }

    #[test]
    fn what_is_on_can_be_turned_on_and_the_only_one_not_off() {
        let mut native = Native::default();
        let all = native.enumerate().unwrap();
        for d in &all {
            native.turn_on(&d.handle).unwrap();
        }
        if let [only] = &all[..] {
            assert!(native.turn_off(&only.handle).is_err());
        }
    }
}
