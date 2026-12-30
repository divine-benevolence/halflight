//! macOS: the system's own brightness call for built-in and Apple displays,
//! DDC/CI for everything else on Apple silicon.
//!
//! Displays are turned off by taking them out of the desktop, like the switch
//! for it in other display tools. They then get no signal and go to sleep.
//!
//! There is no public API for any of this, so the functions are looked up at run
//! time: if Apple removes one, that kind of display reports "no control"
//! instead of the app failing to start.

use core_foundation::base::{CFType, CFTypeRef, TCFType};
use core_foundation::dictionary::{CFDictionary, CFDictionaryRef};
use core_foundation::string::{CFString, CFStringRef};
use halflight_core::ddc;
use halflight_core::edid::{display_key, vendor_letters};
use halflight_core::panel::{Backend, Bounds, Found, Kind, Panel, PanelError, Raw, Result};
use std::collections::HashSet;
use std::ffi::{c_char, c_void, CStr};
use std::sync::OnceLock;
use std::thread::sleep;
use std::time::{Duration, Instant};

type DisplayId = u32;
type ConfigRef = *mut c_void;
type IoObject = u32;

/// CGRect: origin, then size.
#[repr(C)]
struct CgRect {
    x: f64,
    y: f64,
    w: f64,
    h: f64,
}

#[link(name = "CoreGraphics", kind = "framework")]
extern "C" {
    fn CGGetOnlineDisplayList(max: u32, ids: *mut DisplayId, count: *mut u32) -> i32;
    fn CGDisplayBounds(id: DisplayId) -> CgRect;
    fn CGDisplayIsBuiltin(id: DisplayId) -> u32;
    fn CGDisplayVendorNumber(id: DisplayId) -> u32;
    fn CGDisplayModelNumber(id: DisplayId) -> u32;
    fn CGDisplaySerialNumber(id: DisplayId) -> u32;
    fn CGDisplayIsActive(id: DisplayId) -> u32;
    fn CGDisplayIsInMirrorSet(id: DisplayId) -> u32;
    fn CGDisplayMirrorsDisplay(id: DisplayId) -> DisplayId;
    fn CGBeginDisplayConfiguration(config: *mut ConfigRef) -> i32;
    fn CGConfigureDisplayMirrorOfDisplay(config: ConfigRef, id: DisplayId, master: DisplayId) -> i32;
    fn CGCancelDisplayConfiguration(config: ConfigRef) -> i32;
    fn CGCompleteDisplayConfiguration(config: ConfigRef, option: u32) -> i32;
    fn CGDisplayRegisterReconfigurationCallback(
        callback: extern "C" fn(DisplayId, u32, *mut c_void),
        user: *mut c_void,
    ) -> i32;
}

#[link(name = "IOKit", kind = "framework")]
extern "C" {
    fn IORegistryGetRootEntry(port: u32) -> IoObject;
    fn IORegistryEntryCreateIterator(entry: IoObject, plane: *const c_char, options: u32, out: *mut IoObject) -> i32;
    fn IOIteratorNext(iterator: IoObject) -> IoObject;
    fn IOObjectRelease(object: IoObject) -> i32;
    fn IORegistryEntryGetName(entry: IoObject, name: *mut c_char) -> i32;
    fn IORegistryEntryGetPath(entry: IoObject, plane: *const c_char, path: *mut c_char) -> i32;
    fn IORegistryEntryGetParentEntry(entry: IoObject, plane: *const c_char, parent: *mut IoObject) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: CFStringRef,
        allocator: *const c_void,
        options: u32,
    ) -> CFTypeRef;
}

const SERVICE_PLANE: &CStr = c"IOService";
const RECURSIVE: u32 = 1;

// ---- private functions ----------------------------------------------------

type CreateService = unsafe extern "C" fn(*const c_void, IoObject) -> CFTypeRef;
type I2c = unsafe extern "C" fn(CFTypeRef, u32, u32, *mut c_void, u32) -> i32;

struct AvService {
    create: CreateService,
    read: I2c,
    write: I2c,
}

struct DisplayServices {
    can_change: unsafe extern "C" fn(DisplayId) -> bool,
    get: unsafe extern "C" fn(DisplayId, *mut f32) -> i32,
    set: unsafe extern "C" fn(DisplayId, f32) -> i32,
}

type EnableDisplay = unsafe extern "C" fn(ConfigRef, DisplayId, bool) -> i32;

struct Private {
    enable: Option<EnableDisplay>,
    info: Option<unsafe extern "C" fn(DisplayId) -> CFDictionaryRef>,
    av: Option<AvService>,
    services: Option<DisplayServices>,
}

/// `T` must be the function pointer type of the symbol.
unsafe fn symbol<T: Copy>(name: &CStr) -> Option<T> {
    assert_eq!(size_of::<T>(), size_of::<*mut c_void>());
    let p = unsafe { libc::dlsym(libc::RTLD_DEFAULT, name.as_ptr()) };
    if p.is_null() {
        log::warn!("this macOS has no {name:?}");
        return None;
    }
    Some(unsafe { std::mem::transmute_copy(&p) })
}

fn private() -> &'static Private {
    static PRIVATE: OnceLock<Private> = OnceLock::new();
    PRIVATE.get_or_init(|| unsafe {
        for framework in [
            c"/System/Library/Frameworks/CoreDisplay.framework/CoreDisplay",
            c"/System/Library/PrivateFrameworks/DisplayServices.framework/DisplayServices",
        ] {
            libc::dlopen(framework.as_ptr(), libc::RTLD_LAZY | libc::RTLD_GLOBAL);
        }
        let av = || {
            Some(AvService {
                create: symbol(c"IOAVServiceCreateWithService")?,
                read: symbol(c"IOAVServiceReadI2C")?,
                write: symbol(c"IOAVServiceWriteI2C")?,
            })
        };
        let services = || {
            Some(DisplayServices {
                can_change: symbol(c"DisplayServicesCanChangeBrightness")?,
                get: symbol(c"DisplayServicesGetBrightness")?,
                set: symbol(c"DisplayServicesSetBrightness")?,
            })
        };
        Private {
            enable: symbol(c"CGSConfigureDisplayEnabled").or_else(|| symbol(c"SLSConfigureDisplayEnabled")),
            info: symbol(c"CoreDisplay_DisplayCreateInfoDictionary"),
            av: av(),
            services: services(),
        }
    })
}

// ---- listing --------------------------------------------------------------

#[derive(Default)]
pub struct Native {
    off: HashSet<DisplayId>,
}

struct Screen {
    id: DisplayId,
    built_in: bool,
    name: Option<String>,
    serial_text: Option<String>,
    /// Registry path of the framebuffer driving it.
    location: Option<String>,
}

fn online() -> Result<Vec<DisplayId>> {
    let mut ids = [0; 32];
    let mut count = 0;
    let status = unsafe { CGGetOnlineDisplayList(ids.len() as u32, ids.as_mut_ptr(), &mut count) };
    if status != 0 {
        return Err(PanelError::new(format!("CoreGraphics error {status}")));
    }
    Ok(ids[..count as usize].to_vec())
}

fn screens() -> Result<Vec<Screen>> {
    Ok(online()?
        .into_iter()
        .map(|id| {
            let info: Option<CFDictionary<CFString, CFType>> = private().info.and_then(|f| unsafe {
                let dict = f(id);
                (!dict.is_null()).then(|| CFDictionary::wrap_under_create_rule(dict))
            });
            let text = |key: &'static str| {
                let value = info.as_ref()?.find(CFString::from_static_string(key))?.downcast::<CFString>()?.to_string();
                (!value.is_empty()).then_some(value)
            };
            Screen {
                id,
                built_in: unsafe { CGDisplayIsBuiltin(id) } != 0,
                name: info.as_ref().and_then(product_name),
                serial_text: text("kCGDisplaySerialNumberString").or_else(|| text("DisplaySerialString")),
                location: text("IODisplayLocation"),
            }
        })
        .collect())
}

/// `DisplayProductName` maps languages to names; the first will do.
fn product_name(info: &CFDictionary<CFString, CFType>) -> Option<String> {
    let names = info.find(CFString::from_static_string("DisplayProductName"))?.downcast::<CFDictionary>()?;
    let (_, values) = names.get_keys_and_values();
    let name = unsafe { CFType::wrap_under_get_rule(*values.first()?) }.downcast::<CFString>()?.to_string();
    (!name.is_empty()).then_some(name)
}

impl Backend for Native {
    fn enumerate(&mut self) -> Result<Vec<Found>> {
        let mut screens = screens()?;
        // Some versions of macOS go on listing a display that is turned off.
        screens.retain(|s| !self.off.contains(&s.id) || shows_something(s.id));
        let externals = screens.iter().filter(|s| !s.built_in).count();
        let links = if externals > 0 { external_links() } else { Vec::new() };
        Ok(screens
            .into_iter()
            .map(|s| {
                let (vendor, model, serial) =
                    unsafe { (CGDisplayVendorNumber(s.id), CGDisplayModelNumber(s.id), CGDisplaySerialNumber(s.id)) };
                let r = unsafe { CGDisplayBounds(s.id) };
                let (method, panel) = control(&s, externals, &links);
                Found {
                    key: display_key(&vendor_letters(vendor as u16), model as u16, serial, s.serial_text.as_deref()),
                    name: if s.built_in {
                        "Built-in display".into()
                    } else {
                        s.name.unwrap_or_else(|| "Display".into())
                    },
                    kind: if s.built_in { Kind::BuiltIn } else { Kind::External },
                    handle: s.id.to_string(),
                    bounds: Some(Bounds { x: r.x, y: r.y, w: r.w, h: r.h }),
                    method,
                    panel,
                }
            })
            .collect())
    }

    /// On Intel Macs the same call is known to cause trouble.
    fn can_switch(&self) -> bool {
        cfg!(target_arch = "aarch64") && private().enable.is_some()
    }

    fn turn_off(&mut self, handle: &str) -> Result<()> {
        let id = display_id(handle)?;
        let online = online()?;
        if !online.iter().any(|&d| d != id && shows_something(d)) {
            return Err(PanelError::new("no other display is on"));
        }
        configure(|config| {
            for &d in &online {
                let master = unsafe { CGDisplayMirrorsDisplay(d) };
                if master != 0 && (d == id || master == id) {
                    succeeded(unsafe { CGConfigureDisplayMirrorOfDisplay(config, d, 0) })?;
                }
            }
            enable(config, id, false)
        })?;
        wait_until(Duration::from_secs(5), || !shows_something(id))?;
        self.off.insert(id);
        Ok(())
    }

    fn turn_on(&mut self, handle: &str) -> Result<()> {
        let id = display_id(handle)?;
        if !shows_something(id) {
            configure(|config| enable(config, id, true))?;
            wait_until(Duration::from_secs(8), || shows_something(id))?;
        }
        self.off.remove(&id);
        Ok(())
    }
}

// ---- turning displays off and on ------------------------------------------

fn display_id(handle: &str) -> Result<DisplayId> {
    handle.parse().map_err(|_| PanelError::new("not a display"))
}

/// Part of the desktop, or a mirror of a display that is.
fn shows_something(id: DisplayId) -> bool {
    unsafe { CGDisplayIsActive(id) != 0 || CGDisplayIsInMirrorSet(id) != 0 }
}

fn succeeded(status: i32) -> Result<()> {
    (status == 0).then_some(()).ok_or_else(|| PanelError::new(format!("CoreGraphics error {status}")))
}

fn enable(config: ConfigRef, id: DisplayId, on: bool) -> Result<()> {
    let enable = private().enable.ok_or_else(|| PanelError::new("this version of macOS doesn't allow it"))?;
    succeeded(unsafe { enable(config, id, on) })
}

fn configure(change: impl FnOnce(ConfigRef) -> Result<()>) -> Result<()> {
    // Forgotten when the user logs out, so a restart always brings all back.
    const FOR_SESSION: u32 = 1;
    let mut config = std::ptr::null_mut();
    succeeded(unsafe { CGBeginDisplayConfiguration(&mut config) })?;
    if let Err(e) = change(config) {
        unsafe { CGCancelDisplayConfiguration(config) };
        return Err(e);
    }
    succeeded(unsafe { CGCompleteDisplayConfiguration(config, FOR_SESSION) })
}

fn wait_until(limit: Duration, done: impl Fn() -> bool) -> Result<()> {
    let start = Instant::now();
    while !done() {
        if start.elapsed() > limit {
            return Err(PanelError::new("macOS accepted it, but nothing happened"));
        }
        sleep(Duration::from_millis(50));
    }
    Ok(())
}

type Control = std::result::Result<Box<dyn Panel>, String>;

fn control(s: &Screen, externals: usize, links: &[Link]) -> (&'static str, Control) {
    if let Some(ds) = &private().services {
        if unsafe { (ds.can_change)(s.id) } {
            return ("macOS", Ok(Box::new(SystemPanel { id: s.id })));
        }
    }
    if s.built_in {
        return ("none", Err("macOS isn't offering brightness control for this display right now.".into()));
    }
    if cfg!(not(target_arch = "aarch64")) {
        return ("none", Err("External displays need a Mac with Apple silicon.".into()));
    }
    let Some(av) = &private().av else {
        return ("none", Err("This version of macOS no longer allows access to external displays.".into()));
    };
    let link = links.iter().find(|l| s.location.is_some() && l.framebuffer == s.location).or(match links {
        // Without a location, one display and one cable still belong together.
        [only] if externals == 1 => Some(only),
        _ => None,
    });
    let Some(link) = link else {
        return (
            "none",
            Err(
                "macOS has no direct line to this display. That is normal for DisplayLink docks, AirPlay and Sidecar; \
                 a USB-C, DisplayPort or HDMI cable straight to the Mac works."
                    .into(),
            ),
        );
    };
    let service = unsafe { (av.create)(std::ptr::null(), link.entry.0) };
    if service.is_null() {
        return ("none", Err("macOS refused access to this display's cable.".into()));
    }
    ("DDC/CI", Ok(Box::new(DdcPanel { service, chip: link.chip, dialect: 0 })))
}

// ---- finding the cable of a display in the I/O registry -------------------

struct Entry(IoObject);

impl Drop for Entry {
    fn drop(&mut self) {
        unsafe { IOObjectRelease(self.0) };
    }
}

impl Entry {
    fn name(&self) -> String {
        let mut buf = [0 as c_char; 128];
        unsafe {
            IORegistryEntryGetName(self.0, buf.as_mut_ptr());
            CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned()
        }
    }

    fn path(&self) -> Option<String> {
        let mut buf = [0 as c_char; 512]; // io_string_t
        unsafe {
            (IORegistryEntryGetPath(self.0, SERVICE_PLANE.as_ptr(), buf.as_mut_ptr()) == 0)
                .then(|| CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
        }
    }

    fn text(&self, key: &'static str) -> Option<String> {
        let key = CFString::from_static_string(key);
        unsafe {
            let v = IORegistryEntryCreateCFProperty(self.0, key.as_concrete_TypeRef(), std::ptr::null(), RECURSIVE);
            if v.is_null() {
                return None;
            }
            CFType::wrap_under_create_rule(v).downcast::<CFString>().map(|s| s.to_string())
        }
    }

    fn parent(&self) -> Option<Entry> {
        let mut parent = 0;
        let ok = unsafe { IORegistryEntryGetParentEntry(self.0, SERVICE_PLANE.as_ptr(), &mut parent) } == 0;
        ok.then_some(Entry(parent))
    }
}

struct Link {
    framebuffer: Option<String>,
    entry: Entry,
    chip: u32,
}

/// Walks the registry in order: each framebuffer is followed by the service
/// that owns its cable.
fn external_links() -> Vec<Link> {
    let mut links = Vec::new();
    unsafe {
        let root = Entry(IORegistryGetRootEntry(0));
        let mut iterator = 0;
        if IORegistryEntryCreateIterator(root.0, SERVICE_PLANE.as_ptr(), RECURSIVE, &mut iterator) != 0 {
            return links;
        }
        let iterator = Entry(iterator);
        let mut framebuffer = None;
        loop {
            let entry = Entry(IOIteratorNext(iterator.0));
            if entry.0 == 0 {
                std::mem::forget(entry);
                return links;
            }
            match entry.name().as_str() {
                "AppleCLCD2" | "IOMobileFramebufferShim" => framebuffer = entry.path(),
                "DCPAVServiceProxy" if entry.text("Location").as_deref() == Some("External") => {
                    // The HDMI port of the first Apple silicon Macs sits behind
                    // a converter chip that listens on another address.
                    let converter =
                        entry.parent().and_then(|p| p.text("EPICProviderClass")).as_deref() == Some("AppleDCPMCDP29XX");
                    links.push(Link {
                        framebuffer: framebuffer.take(),
                        entry,
                        chip: if converter { 0xB7 } else { ddc::I2C_ADDRESS },
                    });
                }
                _ => {}
            }
        }
    }
}

// ---- controls -------------------------------------------------------------

struct SystemPanel {
    id: DisplayId,
}

const SYSTEM_MAX: u16 = 1000;

impl Panel for SystemPanel {
    fn read(&mut self) -> Result<Raw> {
        let ds = private().services.as_ref().unwrap();
        let mut level = 0f32;
        match unsafe { (ds.get)(self.id, &mut level) } {
            0 => Ok(Raw { value: (level.clamp(0.0, 1.0) * SYSTEM_MAX as f32).round() as u16, max: SYSTEM_MAX }),
            e => Err(PanelError::new(format!("DisplayServices error {e:#x}"))),
        }
    }

    fn write(&mut self, value: u16) -> Result<()> {
        let ds = private().services.as_ref().unwrap();
        // Zero turns the backlight off entirely; stop just above it.
        let level = (value as f32 / SYSTEM_MAX as f32).max(0.005);
        match unsafe { (ds.set)(self.id, level) } {
            0 => Ok(()),
            e => Err(PanelError::new(format!("DisplayServices error {e:#x}"))),
        }
    }
}

struct DdcPanel {
    service: CFTypeRef,
    chip: u32,
    /// Which way of asking this monitor answers to, once known.
    dialect: usize,
}

// The service is only used from the thread that owns the panel.
unsafe impl Send for DdcPanel {}

impl Drop for DdcPanel {
    fn drop(&mut self) {
        drop(unsafe { CFType::wrap_under_create_rule(self.service) });
    }
}

/// (checksum without host address, sub-address of the reply)
const DIALECTS: [(bool, u32); 2] = [(true, ddc::HOST_ADDRESS), (false, 0)];

impl DdcPanel {
    fn send(&self, packet: &mut [u8]) -> Result<()> {
        let av = private().av.as_ref().unwrap();
        sleep(Duration::from_millis(10));
        let (p, n) = (packet.as_mut_ptr().cast(), packet.len() as u32);
        match unsafe { (av.write)(self.service, self.chip, ddc::HOST_ADDRESS, p, n) } {
            0 => Ok(()),
            e => Err(PanelError::new(format!("I2C write error {e:#x}"))),
        }
    }

    fn ask(&self, (legacy, offset): (bool, u32)) -> Result<Raw> {
        let av = private().av.as_ref().unwrap();
        self.send(&mut ddc::get_request(ddc::LUMINANCE, legacy))?;
        sleep(Duration::from_millis(50));
        let mut reply = [0u8; ddc::REPLY_LEN];
        let (p, n) = (reply.as_mut_ptr().cast(), reply.len() as u32);
        match unsafe { (av.read)(self.service, self.chip, offset, p, n) } {
            0 => ddc::parse_reply(ddc::LUMINANCE, &reply),
            e => Err(PanelError::new(format!("I2C read error {e:#x}"))),
        }
    }
}

impl Panel for DdcPanel {
    fn read(&mut self) -> Result<Raw> {
        let mut last = PanelError::new("no reply");
        for n in 0..4 {
            let dialect = (self.dialect + n) % DIALECTS.len();
            match self.ask(DIALECTS[dialect]) {
                Ok(raw) => {
                    self.dialect = dialect;
                    return Ok(raw);
                }
                Err(e) => last = e,
            }
            sleep(Duration::from_millis(20));
        }
        Err(last)
    }

    fn write(&mut self, value: u16) -> Result<()> {
        // Sent twice, because a lost packet is not always reported.
        let mut packet = ddc::set_request(ddc::LUMINANCE, value);
        let first = self.send(&mut packet);
        self.send(&mut packet).or(first)
    }
}

// ---- change notifications -------------------------------------------------

/// Call on the main thread; its run loop delivers the notifications.
pub fn watch(changed: impl Fn() + Send + Sync + 'static) {
    static CHANGED: OnceLock<Box<dyn Fn() + Send + Sync>> = OnceLock::new();
    extern "C" fn callback(_: DisplayId, flags: u32, _: *mut c_void) {
        const BEGIN: u32 = 1; // announced before the change, too early to scan
        if flags & BEGIN == 0 {
            CHANGED.get().unwrap()();
        }
    }
    if CHANGED.set(Box::new(changed)).is_ok() {
        let status = unsafe { CGDisplayRegisterReconfigurationCallback(callback, std::ptr::null_mut()) };
        if status != 0 {
            log::error!("cannot watch for display changes: {status}");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Fails on the CI runner the day Apple removes one of these.
    #[test]
    fn this_macos_has_the_private_functions() {
        let p = private();
        assert!(p.info.is_some(), "CoreDisplay info");
        assert!(p.av.is_some(), "IOAVService");
        assert!(p.services.is_some(), "DisplayServices");
        assert!(p.enable.is_some(), "turning displays off");
    }

    #[test]
    fn listing_works_on_this_machine() {
        for d in Native::default().enumerate().unwrap() {
            println!("{} | {} | {} | {:?}", d.key, d.name, d.method, d.panel.as_ref().err());
            assert!(!d.key.is_empty());
        }
        println!("external links: {}", external_links().len());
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
