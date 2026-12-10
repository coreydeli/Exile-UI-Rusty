//! Core types: game-space geometry, paths, config store, events, Feature trait, hotkey/key-sequence models
//!
//! See docs/adr/0011-workspace-and-crate-layout.md for the layering rules. This crate is layer 0:
//! it depends on no other workspace crate and contains no platform-specific code.
//!
//! | Module | Contents |
//! |---|---|
//! | [`geom`] | game / X11 / output coordinate types, [`GameGeometry`], [`ClientMetrics`] |
//! | [`paths`] | XDG directories, asset lookup, [`GameVersion`] |
//! | [`config`] | [`ConfigStore`] (settings TOML) and [`StateStore`] (`state.toml`) |
//! | [`logging`] | `init_logging` |
//! | [`keys`] | [`KeyCode`], [`HotkeySpec`], [`KeySeq`] with AHK syntax parsers |
//! | [`event`], [`feature`], [`timer`], [`job`], [`coreloop`] | the runtime architecture of ADR-0010 |
//! | [`platform_api`] | small traits `eui-platform` implements |
//! | [`testing`] | a harness to unit-test features with fakes |
//! | [`util`] | ported AHK helpers |

pub mod config;
pub mod coreloop;
pub mod event;
pub mod feature;
pub mod geom;
pub mod job;
pub mod keys;
pub mod logging;
pub mod paths;
pub mod platform_api;
pub mod state;
pub mod testing;
pub mod timer;
pub mod util;

pub use config::{ConfigError, ConfigStore, Scope, Settings, StateSection, StateStore};
pub use coreloop::{CoreDeps, CoreLoop, UiSink};
pub use event::{
    Event, FeatureId, GameWindowInfo, Handled, HotkeyId, HotkeyPhase, JobId, JobResult, LogLine, ModuleId,
    PlatformEvent, TimerId, UiAction,
};
pub use feature::{
    Cx, Feature, InitCx, PanelId, SettingsPage, Subscriptions, UiCx, UiFrame, UiInvalidation, UiPanel,
};
pub use geom::{ClientMetrics, GameGeometry, GamePoint, GameRect, OutputInfo, Rect, ScreenPoint, ScreenRect};
pub use job::{JobRuntime, JobSpawner};
pub use keys::{HotkeySpec, KeyAction, KeyCode, KeySeq, ModMask, MouseButton, key};
pub use paths::{GameVersion, Paths, PathsError};
pub use state::{AppState, AreaState, CharacterState};
pub use timer::{Repeat, Timers};
