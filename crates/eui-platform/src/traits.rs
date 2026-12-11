//! The backend-neutral traits implemented by [`X11Platform`](crate::X11Platform) and by the mocks.

use eui_core::event::GameWindowInfo;
use eui_core::geom::{GameGeometry, ScreenPoint, ScreenRect};
use eui_core::keys::HotkeySpec;
use eui_core::{GameVersion, HotkeyId, PlatformEvent};

use crate::error::PlatformError;

/// Registers raw key/button grabs (ADR-0005). Implementations never block the caller.
pub trait HotkeyBackend: Send + Sync {
    /// Replaces the full set of grabs. Ids are opaque to the backend.
    ///
    /// Grabs are only installed while the backend is active (see [`HotkeyBackend::set_active`]).
    /// A key that cannot be grabbed because another client owns it is reported asynchronously as
    /// `PlatformEvent::HotkeyConflict { id }`.
    ///
    /// Every id receives both `Press` and `Release` events, `HotkeySpec::on_release` is for the
    /// hotkey engine to interpret.
    ///
    /// # Errors
    /// [`PlatformError::ThreadGone`] when the backend has stopped, [`PlatformError::InvalidHotkey`] when a
    /// key cannot be expressed as an X11 grab (the whole set is rejected, nothing is changed).
    fn set_hotkeys(&self, keys: Vec<(HotkeyId, HotkeySpec)>) -> Result<(), PlatformError>;

    /// Grabs are only active while `active == true` (game focused). The app toggles this; `false`
    /// removes every grab so other applications are never affected.
    fn set_active(&self, active: bool);
}

/// Last known global pointer position.
pub trait CursorTracker: Send + Sync {
    /// The pointer position in X11 root coordinates as of the last poll (at most `1 / cursor_poll_hz`
    /// old), or `None` while the game is not focused or before the first poll.
    ///
    /// This never talks to the X server from the caller's thread (ADR-0010): it reads the value the
    /// platform thread maintains.
    fn query(&self) -> Option<ScreenPoint>;
}

/// A RandR 1.5 monitor (`GetMonitors`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MonitorInfo {
    /// Monitor name, equal to the Wayland connector name on Xwayland (`DP-1`, `HDMI-A-1`).
    pub name: String,
    /// Rectangle in X11 root coordinates.
    pub rect: ScreenRect,
    /// Physical size in millimetres (`0` if unknown).
    pub size_mm: (u32, u32),
    /// `true` for the primary monitor.
    pub primary: bool,
}

/// Everything the tracker currently knows about the game window.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct TrackerSnapshot {
    /// The X11 window id of the game, `None` while no game is running.
    pub window: Option<u32>,
    /// Details read when the window appeared.
    pub info: Option<GameWindowInfo>,
    /// `true` while the game window is the active window.
    pub focused: bool,
    /// The current geometry.
    pub geometry: Option<GameGeometry>,
    /// The RandR monitor holding the client rectangle's center.
    pub monitor: Option<MonitorInfo>,
    /// `true` while more than one game client is open (AHK exits with an error).
    pub multiple_clients: bool,
}

impl TrackerSnapshot {
    /// The detected game version, if a game is tracked.
    pub fn version(&self) -> Option<GameVersion> {
        self.info.as_ref().map(|i| i.version)
    }

    /// Folds a tracker event into the snapshot (what the mocks and consumers that mirror the state do).
    pub fn apply(&mut self, event: &PlatformEvent) {
        match event {
            PlatformEvent::GameAppeared { info } => {
                self.info = Some(info.clone());
                self.multiple_clients = false;
            }
            PlatformEvent::GameClosed => *self = Self::default(),
            PlatformEvent::FocusChanged(f) => self.focused = *f,
            PlatformEvent::GeometryChanged(g) => self.geometry = Some(g.clone()),
            PlatformEvent::MultipleClients => {
                *self = Self {
                    multiple_clients: true,
                    ..Self::default()
                }
            }
            PlatformEvent::CursorMoved(_) | PlatformEvent::HotkeyConflict { .. } => {}
        }
    }
}

/// Read access to the tracker state (ADR-0005 `GameWindowTracker`). Changes are also announced as events.
pub trait GameWindowTracker: Send + Sync {
    /// The current state.
    fn snapshot(&self) -> TrackerSnapshot;
}
