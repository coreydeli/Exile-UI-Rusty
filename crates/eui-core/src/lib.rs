//! Core types: game-space geometry, paths, config store, events, Feature trait, hotkey/key-sequence models
//!
//! See docs/adr/0011-workspace-and-crate-layout.md for the layering rules. This crate is layer 0:
//! it depends on no other workspace crate and contains no platform-specific code.

pub mod config;
pub mod geom;
pub mod keys;
pub mod logging;
pub mod paths;
pub mod util;

pub use config::{ConfigError, ConfigStore, Scope, Settings, StateSection, StateStore};
pub use geom::{ClientMetrics, GameGeometry, GamePoint, GameRect, OutputInfo, Rect, ScreenPoint, ScreenRect};
pub use keys::{HotkeySpec, KeyAction, KeyCode, KeySeq, ModMask, MouseButton, key};
pub use paths::{GameVersion, Paths, PathsError};
