//! Dynamic Island: platform-independent state, services and software renderer.
pub mod activity;
pub mod app;
pub mod config;
pub mod lyrics;
pub mod motion;
pub mod obs;
pub mod palette;
pub mod spectrum;
pub mod ui;
pub mod update;
pub mod weather;
#[cfg(windows)]
pub mod windows;
