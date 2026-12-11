//! Game window tracking (ADR-0005 "Window tracking"): finds the game among `_NET_CLIENT_LIST`,
//! follows `_NET_ACTIVE_WINDOW` for focus, and keeps the client geometry current.
//!
//! Event order for a game that is already focused: `GameAppeared`, `GeometryChanged`, `FocusChanged(true)`.
//! On close: `FocusChanged(false)` (if it was focused) then `GameClosed`.

use std::collections::HashSet;
use std::time::Instant;

use eui_core::PlatformEvent;
use eui_core::event::GameWindowInfo;
use eui_core::geom::{GameGeometry, ScreenPoint, ScreenRect};
use x11rb::protocol::xproto::{AtomEnum, ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window};

use super::monitors::read_monitors;
use super::props::{flush, property_bytes, property_u32, property_u32_list, soft};
use super::worker::Worker;
use crate::error::PlatformError;
use crate::game_match::{cmdline_to_string, detect_version, split_wm_class};
use crate::geometry::build_geometry;
use crate::traits::{MonitorInfo, TrackerSnapshot};

/// The tracked game window.
pub(super) struct Game {
    pub window: Window,
    /// The WM frame, if the window was reparented (its `ConfigureNotify` also moves the client).
    pub parent: Option<Window>,
    pub info: GameWindowInfo,
    pub geometry: Option<GameGeometry>,
    pub monitor: Option<MonitorInfo>,
    pub focused: bool,
}

#[derive(Default)]
pub(super) struct TrackState {
    pub monitors: Vec<MonitorInfo>,
    /// `_NET_ACTIVE_WINDOW` (0 = none).
    pub active: Window,
    pub game: Option<Game>,
    /// The candidate set last reported with `MultipleClients`, to report each situation once.
    pub multiple: Vec<Window>,
    /// Windows already examined and found not to be the game (cleared as they leave the client list).
    pub not_game: HashSet<Window>,
}

impl Worker {
    pub(super) fn tracker_init(&mut self) -> Result<(), PlatformError> {
        self.track.monitors = read_monitors(&self.conn, self.root)?;
        self.track.active = self.read_active()?;
        self.rescan()
    }

    fn read_active(&self) -> Result<Window, PlatformError> {
        Ok(property_u32(
            &self.conn,
            self.root,
            self.atoms._NET_ACTIVE_WINDOW,
            AtomEnum::WINDOW,
        )?
        .unwrap_or(0))
    }

    /// Stores the current state where other threads can read it.
    fn publish(&self) {
        let snap = match &self.track.game {
            Some(g) => TrackerSnapshot {
                window: Some(g.window),
                info: Some(g.info.clone()),
                focused: g.focused,
                geometry: g.geometry.clone(),
                monitor: g.monitor.clone(),
                multiple_clients: false,
            },
            None => TrackerSnapshot {
                multiple_clients: !self.track.multiple.is_empty(),
                ..TrackerSnapshot::default()
            },
        };
        *self.shared.snapshot.lock().unwrap_or_else(|e| e.into_inner()) = snap;
    }

    // ---- X event handlers ------------------------------------------------------------------------

    pub(super) fn on_property_notify(&mut self, window: Window, atom: u32) -> Result<(), PlatformError> {
        if window == self.root {
            if atom == self.atoms._NET_ACTIVE_WINDOW {
                self.track.active = self.read_active()?;
                if self.cfg.game_match.is_any_active() {
                    self.rescan()?;
                } else {
                    self.update_focus()?;
                }
            } else if atom == self.atoms._NET_CLIENT_LIST {
                self.rescan()?;
            }
        } else if self.track.game.as_ref().is_some_and(|g| g.window == window)
            && (atom == u32::from(AtomEnum::WM_CLASS) || atom == self.atoms._NET_WM_PID)
        {
            self.rescan()?;
        }
        Ok(())
    }

    pub(super) fn on_configure_notify(&mut self, window: Window) -> Result<(), PlatformError> {
        if self
            .track
            .game
            .as_ref()
            .is_some_and(|g| g.window == window || g.parent == Some(window))
        {
            self.update_geometry()?;
        }
        Ok(())
    }

    pub(super) fn on_destroy_notify(&mut self, window: Window) -> Result<(), PlatformError> {
        if self.track.game.as_ref().is_some_and(|g| g.window == window) {
            self.close_game();
            self.track.not_game.remove(&window);
            self.rescan()?;
        }
        Ok(())
    }

    pub(super) fn on_reparent_notify(&mut self, window: Window) -> Result<(), PlatformError> {
        if self.track.game.as_ref().is_some_and(|g| g.window == window) {
            let parent = self.watch_parent(window)?;
            if let Some(g) = &mut self.track.game {
                g.parent = parent;
            }
            self.update_geometry()?;
        }
        Ok(())
    }

    pub(super) fn on_monitors_changed(&mut self) -> Result<(), PlatformError> {
        self.track.monitors = read_monitors(&self.conn, self.root)?;
        tracing::debug!(monitors = self.track.monitors.len(), "RandR monitors changed");
        self.update_geometry()
    }

    // ---- scanning --------------------------------------------------------------------------------

    /// Re-evaluates which window is the game after a client list or active window change.
    pub(super) fn rescan(&mut self) -> Result<(), PlatformError> {
        let candidates = self.find_candidates()?;
        match candidates.as_slice() {
            [] => {
                self.close_game();
                self.track.multiple.clear();
            }
            [one] => {
                self.track.multiple.clear();
                if self.track.game.as_ref().map(|g| g.window) != Some(*one) {
                    self.close_game();
                    if !self.open_game(*one)? {
                        self.track.not_game.insert(*one);
                    }
                }
            }
            many => {
                // AHK `CheckClient()` exits with an error when it sees more than one client.
                self.close_game();
                if self.track.multiple != many {
                    self.track.multiple = many.to_vec();
                    tracing::warn!(windows = ?many, "multiple game clients detected");
                    self.publish();
                    self.emit_platform(PlatformEvent::MultipleClients);
                }
            }
        }
        self.update_focus()
    }

    fn find_candidates(&mut self) -> Result<Vec<Window>, PlatformError> {
        if self.cfg.game_match.is_any_active() {
            return Ok(if self.track.active != 0 {
                vec![self.track.active]
            } else {
                Vec::new()
            });
        }
        let list = property_u32_list(
            &self.conn,
            self.root,
            self.atoms._NET_CLIENT_LIST,
            AtomEnum::WINDOW,
        )?;
        self.track.not_game.retain(|w| list.contains(w));
        let mut found = Vec::new();
        for w in list {
            if self.track.not_game.contains(&w) {
                continue;
            }
            if self.is_game(w)? {
                found.push(w);
            } else {
                self.track.not_game.insert(w);
            }
        }
        Ok(found)
    }

    /// `WM_CLASS` first (one request), then `/proc/<_NET_WM_PID>/cmdline` as the ADR's fallback.
    fn is_game(&self, window: Window) -> Result<bool, PlatformError> {
        let Some(raw) = property_bytes(&self.conn, window, AtomEnum::WM_CLASS.into(), AtomEnum::STRING)?
        else {
            return Ok(false);
        };
        let (instance, class) = split_wm_class(&raw);
        let m = &self.cfg.game_match;
        if m.matches_class(&instance, &class) {
            return Ok(true);
        }
        if !m.uses_cmdline() {
            return Ok(false);
        }
        let cmdline = property_u32(&self.conn, window, self.atoms._NET_WM_PID, AtomEnum::CARDINAL)?
            .and_then(|pid| std::fs::read(format!("/proc/{pid}/cmdline")).ok())
            .map(|raw| cmdline_to_string(&raw));
        Ok(m.matches(&instance, &class, cmdline.as_deref()))
    }

    fn read_info(&self, window: Window) -> Result<Option<GameWindowInfo>, PlatformError> {
        let Some(raw) = property_bytes(&self.conn, window, AtomEnum::WM_CLASS.into(), AtomEnum::STRING)?
        else {
            return Ok(None);
        };
        let (instance, class) = split_wm_class(&raw);
        let title = match property_bytes(
            &self.conn,
            window,
            self.atoms._NET_WM_NAME,
            self.atoms.UTF8_STRING,
        )? {
            Some(b) => String::from_utf8_lossy(&b).into_owned(),
            None => property_bytes(&self.conn, window, AtomEnum::WM_NAME.into(), AtomEnum::STRING)?
                .map(|b| String::from_utf8_lossy(&b).into_owned())
                .unwrap_or_default(),
        };
        let pid = property_u32(&self.conn, window, self.atoms._NET_WM_PID, AtomEnum::CARDINAL)?.unwrap_or(0);
        // Both reads may fail with a permission error or because the process is gone. That is fine.
        let exe_path = (pid != 0)
            .then(|| std::fs::read_link(format!("/proc/{pid}/exe")).ok())
            .flatten();
        let cmdline = (pid != 0)
            .then(|| std::fs::read(format!("/proc/{pid}/cmdline")).ok())
            .flatten()
            .map(|raw| cmdline_to_string(&raw));
        let version = self.cfg.version_override.unwrap_or_else(|| {
            detect_version(&instance, &class, &title, exe_path.as_deref(), cmdline.as_deref())
        });
        // `WM_CLASS` is two strings. Keep both unless they are the same (steam_app_<id>).
        let wm_class = if instance == class || class.is_empty() {
            instance
        } else {
            format!("{instance}/{class}")
        };
        Ok(Some(GameWindowInfo {
            pid,
            title,
            wm_class,
            version,
            exe_path,
        }))
    }

    /// Starts tracking `window`. `false` if it vanished before its properties could be read.
    fn open_game(&mut self, window: Window) -> Result<bool, PlatformError> {
        let Some(info) = self.read_info(window)? else {
            return Ok(false);
        };
        self.conn
            .change_window_attributes(
                window,
                &ChangeWindowAttributesAux::new()
                    .event_mask(EventMask::STRUCTURE_NOTIFY | EventMask::PROPERTY_CHANGE),
            )
            .map_err(|e| PlatformError::x11("select game window events", e))?;
        let parent = self.watch_parent(window)?;
        tracing::info!(
            window,
            pid = info.pid,
            class = %info.wm_class,
            title = %info.title,
            version = ?info.version,
            "game window found"
        );
        self.track.game = Some(Game {
            window,
            parent,
            info: info.clone(),
            geometry: None,
            monitor: None,
            focused: false,
        });
        self.publish();
        self.emit_platform(PlatformEvent::GameAppeared { info });
        self.update_geometry()?;
        Ok(true)
    }

    /// Selects `StructureNotify` on the WM frame (if any) and returns it.
    fn watch_parent(&self, window: Window) -> Result<Option<Window>, PlatformError> {
        let tree = self
            .conn
            .query_tree(window)
            .map_err(|e| PlatformError::x11("query_tree", e))?
            .reply();
        let parent = soft("query_tree", tree)?
            .map(|t| t.parent)
            .filter(|p| *p != self.root && *p != 0);
        if let Some(p) = parent {
            self.conn
                .change_window_attributes(
                    p,
                    &ChangeWindowAttributesAux::new().event_mask(EventMask::STRUCTURE_NOTIFY),
                )
                .map_err(|e| PlatformError::x11("select frame events", e))?;
            flush(&self.conn)?;
        }
        Ok(parent)
    }

    /// Stops tracking the game: `FocusChanged(false)` if it was focused, then `GameClosed`.
    fn close_game(&mut self) {
        let Some(game) = self.track.game.as_mut() else {
            return;
        };
        if game.focused {
            game.focused = false;
            self.publish();
            self.on_focus_changed(false);
            self.emit_platform(PlatformEvent::FocusChanged(false));
        }
        self.track.game = None;
        self.publish();
        tracing::info!("game window closed");
        self.emit_platform(PlatformEvent::GameClosed);
    }

    // ---- focus -----------------------------------------------------------------------------------

    pub(super) fn update_focus(&mut self) -> Result<(), PlatformError> {
        let active = self.track.active;
        let Some(game) = self.track.game.as_mut() else {
            return Ok(());
        };
        let focused = game.window == active;
        if game.focused == focused {
            return Ok(());
        }
        game.focused = focused;
        self.publish();
        // Bookkeeping first, so a consumer reacting to the event sees the resynced key state.
        self.on_focus_changed(focused);
        self.emit_platform(PlatformEvent::FocusChanged(focused));
        Ok(())
    }

    fn on_focus_changed(&mut self, focused: bool) {
        if let Err(e) = self.resync_input() {
            tracing::warn!(error = %e, "resyncing the key state failed");
        }
        self.last_cursor = None;
        if focused {
            self.next_cursor_poll = self.cursor_period().map(|_| Instant::now());
        } else {
            self.next_cursor_poll = None;
            *self.shared.cursor.lock().unwrap_or_else(|e| e.into_inner()) = None;
        }
    }

    // ---- geometry --------------------------------------------------------------------------------

    /// Re-reads the client rectangle and the monitor; emits `GeometryChanged` if anything changed.
    pub(super) fn update_geometry(&mut self) -> Result<(), PlatformError> {
        let Some(window) = self.track.game.as_ref().map(|g| g.window) else {
            return Ok(());
        };
        let tc = self
            .conn
            .translate_coordinates(window, self.root, 0, 0)
            .map_err(|e| PlatformError::x11("translate_coordinates", e))?;
        let geo = self
            .conn
            .get_geometry(window)
            .map_err(|e| PlatformError::x11("get_geometry", e))?;
        let (Some(tc), Some(geo)) = (
            soft("translate_coordinates", tc.reply())?,
            soft("get_geometry", geo.reply())?,
        ) else {
            return Ok(()); // the window is gone, the client list update will follow
        };
        let client = ScreenRect::new(
            i32::from(tc.dst_x),
            i32::from(tc.dst_y),
            i32::from(geo.width),
            i32::from(geo.height),
        );
        let (geometry, monitor) = build_geometry(client, &self.track.monitors, self.cfg.game_px_per_x11_px);
        let Some(game) = self.track.game.as_mut() else {
            return Ok(());
        };
        if game.geometry.as_ref() == Some(&geometry) && game.monitor == monitor {
            return Ok(());
        }
        game.geometry = Some(geometry.clone());
        game.monitor = monitor;
        tracing::debug!(?client, output = %geometry.output_name, "game geometry");
        self.publish();
        self.emit_platform(PlatformEvent::GeometryChanged(geometry));
        Ok(())
    }

    // ---- cursor ----------------------------------------------------------------------------------

    /// Port of AHK `MouseHover()` (Exile UI.ahk): reads the pointer, converts it to game space.
    pub(super) fn poll_cursor(&mut self) -> Result<(), PlatformError> {
        let Some(game) = self.track.game.as_ref().filter(|g| g.focused) else {
            self.next_cursor_poll = None;
            return Ok(());
        };
        let geometry = game.geometry.clone();
        let reply = self
            .conn
            .query_pointer(self.root)
            .map_err(|e| PlatformError::x11("query_pointer", e))?
            .reply()
            .map_err(|e| PlatformError::x11("query_pointer", e))?;
        let p = ScreenPoint::new(i32::from(reply.root_x), i32::from(reply.root_y));
        *self.shared.cursor.lock().unwrap_or_else(|e| e.into_inner()) = Some(p);
        if self.last_cursor != Some(p)
            && let Some(g) = geometry
        {
            self.last_cursor = Some(p);
            self.emit_platform(PlatformEvent::CursorMoved(g.x11_to_game(p)));
        }
        Ok(())
    }
}
