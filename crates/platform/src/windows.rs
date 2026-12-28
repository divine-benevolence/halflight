//! Windows: DDC/CI through the monitor configuration API for external
//! displays, WMI for laptop panels.
//!
//! The list comes from the display configuration API, which answers at once
//! and never talks to a monitor. Capability strings are not used at all: they
//! take seconds to read and many monitors get them wrong, which is the usual
//! reason for a display to be "not detected". A monitor supports brightness if
//! it answers a question about brightness.

use halflight_core::edid::Edid;
use halflight_core::panel::{Backend, Bounds, Found, Kind, Panel, PanelError, Raw, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::Duration;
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
pub struct Native;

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
                    kind: if t.built_in { Kind::BuiltIn } else { Kind::External },
                    bounds,
                    method,
                    panel,
                }
            })
            .collect())
    }
}

fn wide_to_string(w: &[u16]) -> String {
    String::from_utf16_lossy(&w[..w.iter().position(|c| *c == 0).unwrap_or(w.len())])
}

fn active_targets() -> Result<Vec<Target>> {
    let mut paths = Vec::new();
    // The configuration can change between the two calls; then ask again.
    for _ in 0..5 {
        let (mut np, mut nm) = (0u32, 0u32);
        unsafe { GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut np, &mut nm) }
            .ok()
            .map_err(|e| PanelError::new(format!("display configuration: {e}")))?;
        paths = vec![DISPLAYCONFIG_PATH_INFO::default(); np as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); nm as usize];
        let status = unsafe {
            QueryDisplayConfig(QDC_ONLY_ACTIVE_PATHS, &mut np, paths.as_mut_ptr(), &mut nm, modes.as_mut_ptr(), None)
        };
        if status == ERROR_INSUFFICIENT_BUFFER {
            continue;
        }
        status.ok().map_err(|e| PanelError::new(format!("display configuration: {e}")))?;
        paths.truncate(np as usize);
        break;
    }

    Ok(paths
        .iter()
        .filter_map(|p| {
            let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
            source.header.size = size_of_val(&source) as u32;
            source.header.adapterId = p.sourceInfo.adapterId;
            source.header.id = p.sourceInfo.id;

            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
            target.header.size = size_of_val(&target) as u32;
            target.header.adapterId = p.targetInfo.adapterId;
            target.header.id = p.targetInfo.id;

            // Both structures start with the header the call expects.
            let ok = unsafe {
                DisplayConfigGetDeviceInfo((&raw mut source).cast()) == 0
                    && DisplayConfigGetDeviceInfo((&raw mut target).cast()) == 0
            };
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
        for d in Native.enumerate().unwrap() {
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
}
