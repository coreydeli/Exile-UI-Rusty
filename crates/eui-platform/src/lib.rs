//! Linux platform backends: window tracking, hotkeys, input state, injection, clipboard, opener, tray
//!
//! See docs/adr/0011-workspace-and-crate-layout.md for the layering rules.
//!
//! This crate currently provides the **Xwayland** backend of ADR-0005 (module [`x11`], Linux only):
//! game window tracking, hotkey grabs, physical key state and cursor polling, all through one
//! `x11rb` connection on one dedicated thread. The backend never creates X11 windows (ADR-0015).
//!
//! | Module | Contents |
//! |---|---|
//! | [`traits`] | [`HotkeyBackend`], [`CursorTracker`], [`GameWindowTracker`], [`MonitorInfo`], [`TrackerSnapshot`] |
//! | [`game_match`] | which windows are the game, PoE version detection (port of `CheckClient()`) |
//! | [`grabs`] | pure grab logic: keycode numbering, lock-mask permutations, event to hotkey resolution |
//! | [`autorepeat`] | filtering of synthetic release/press pairs |
//! | [`keyset`] | the shared physical key state ([`SharedInputState`]) |
//! | [`geometry`] | client rectangle + RandR monitors to [`GameGeometry`](eui_core::GameGeometry) |
//! | [`mock`] | in-memory fakes for feature and app tests |
//! | `x11` | the real backend: [`X11Platform`] |

pub mod autorepeat;
mod error;
pub mod game_match;
pub mod geometry;
pub mod grabs;
pub mod keyset;
pub mod mock;
pub mod traits;
#[cfg(target_os = "linux")]
pub mod x11;

pub use error::PlatformError;
pub use game_match::GameMatch;
pub use keyset::SharedInputState;
pub use traits::{CursorTracker, GameWindowTracker, HotkeyBackend, MonitorInfo, TrackerSnapshot};
#[cfg(target_os = "linux")]
pub use x11::{X11Config, X11Platform};
