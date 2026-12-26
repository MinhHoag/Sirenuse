//! Platform-agnostic Sirenuse core: data model, playback clock, smart island
//! policy, settings, album color engine, and daemon IPC types.

pub mod clock;
pub mod color_wave;
pub mod hotkeys;
pub mod ipc;
pub mod lrc;
pub mod formats;
pub mod match_track;
pub mod model;
pub mod players;
pub mod settings;
pub mod smart_policy;
pub mod store;

mod icon;
pub use icon::{icon_rgba, icon_tray_rgba};
