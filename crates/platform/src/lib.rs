//! Real displays on Windows and macOS.
//!
//! `Native` lists them; `watch` reports when something about them changes.

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
pub use macos::{watch, Native};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{watch, Native};

/// Other systems build and run with simulated displays only.
#[cfg(not(any(windows, target_os = "macos")))]
mod other {
    use halflight_core::panel::{Backend, Found, Result};

    #[derive(Default)]
    pub struct Native {}

    impl Backend for Native {
        fn enumerate(&mut self) -> Result<Vec<Found>> {
            Ok(Vec::new())
        }
    }

    pub fn watch(_changed: impl Fn() + Send + Sync + 'static) {}
}
#[cfg(not(any(windows, target_os = "macos")))]
pub use other::{watch, Native};
