//! Everything in Halflight that is not tied to an operating system: the
//! brightness engine, the DDC/CI packet format, the daylight model, the
//! weather client and the settings file.

pub mod auto;
pub mod ddc;
pub mod edid;
pub mod engine;
pub mod panel;
pub mod sim;
pub mod store;
pub mod weather;
