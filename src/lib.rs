//! perf-mon: a process viewer and resource monitor built on GPUI Kit.
//!
//! The crate is split into a UI-free core (sampling, filtering, the process
//! tree, history, themes, settings) and the [`ui`] layer that renders it.

pub mod demo;
#[cfg(target_os = "linux")]
pub mod desktop;
pub mod filter;
pub mod format;
pub mod gpu;
pub mod history;
pub mod process;
pub mod sampler;
pub mod settings;
pub mod themes;
pub mod ui;
