//! The Xwayland backend of ADR-0005: window tracking, hotkey grabs, XInput2 key state and cursor
//! polling on **one thread** with one `x11rb` connection to `$DISPLAY`.
//!
//! It only *talks to* Xwayland about the game window, it never creates a window (ADR-0015). The
//! thread sleeps in `poll(2)` on the X socket and a wake socket (commands from other threads), plus a
//! deadline for the cursor poll while the game is focused. There are no busy loops.

mod hotkeys;
mod input;
mod monitors;
mod props;
mod tracker;
mod worker;

use std::io::Write as _;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use crossbeam_channel::Sender;
use eui_core::event::{Event, HotkeyId};
use eui_core::geom::ScreenPoint;
use eui_core::keys::HotkeySpec;
use eui_core::{GameVersion, PlatformEvent};
use x11rb::rust_connection::RustConnection;

use crate::error::PlatformError;
use crate::game_match::GameMatch;
use crate::grabs::GrabTable;
use crate::keyset::SharedInputState;
use crate::traits::{CursorTracker, GameWindowTracker, HotkeyBackend, TrackerSnapshot};

pub use monitors::list_monitors;

/// How the Xwayland backend identifies the game and converts coordinates.
#[derive(Debug, Clone)]
pub struct X11Config {
    /// Which windows are the game (ADR-0005 regexes by default, overridable).
    pub game_match: GameMatch,
    /// Cursor polling rate while the game is focused (AHK `MouseHover` runs every 50 ms = 20 Hz). `0` disables it.
    pub cursor_poll_hz: u32,
    /// Game pixels per X11 pixel (`1.0` unless KWin scales X11 apps; T08 refines it).
    pub game_px_per_x11_px: f64,
    /// Forces the PoE version instead of detecting it (user override from config).
    pub version_override: Option<GameVersion>,
    /// X display to connect to (`":0"`). `None` uses `$DISPLAY`.
    pub display: Option<String>,
}

impl Default for X11Config {
    fn default() -> Self {
        Self {
            game_match: GameMatch::default(),
            cursor_poll_hz: 20,
            game_px_per_x11_px: 1.0,
            version_override: None,
            display: None,
        }
    }
}

/// A closure run on the platform thread with its connection (see [`X11Platform::with_connection`]).
pub type ConnectionTask = Box<dyn FnOnce(&RustConnection) + Send + 'static>;

/// Requests to the platform thread.
pub(crate) enum Command {
    SetHotkeys(Vec<(HotkeyId, HotkeySpec)>, GrabTable),
    SetActive(bool),
    Run(ConnectionTask),
    Shutdown,
}

/// Wakes the platform thread out of `poll(2)`. Writes never block.
pub(crate) struct Waker {
    tx: UnixStream,
}

impl Waker {
    fn wake(&self) {
        // WouldBlock means the pipe already holds a wake-up. Any other error means the thread is gone.
        let _ = (&self.tx).write(&[1]);
    }
}

#[derive(Clone)]
struct Channel {
    cmd: Sender<Command>,
    waker: Arc<Waker>,
}

impl Channel {
    fn send(&self, c: Command) -> Result<(), PlatformError> {
        self.cmd.send(c).map_err(|_| PlatformError::ThreadGone)?;
        self.waker.wake();
        Ok(())
    }
}

/// [`HotkeyBackend`] handle of the platform thread.
pub struct X11Hotkeys {
    chan: Channel,
}

impl HotkeyBackend for X11Hotkeys {
    fn set_hotkeys(&self, keys: Vec<(HotkeyId, HotkeySpec)>) -> Result<(), PlatformError> {
        // Validate on the caller's thread so a bad key is a synchronous error.
        let table = GrabTable::build(&keys)?;
        self.chan.send(Command::SetHotkeys(keys, table))
    }

    fn set_active(&self, active: bool) {
        // A stopped thread has no grabs left, so ignoring the error is correct.
        let _ = self.chan.send(Command::SetActive(active));
    }
}

/// [`CursorTracker`] handle of the platform thread.
pub struct X11Cursor {
    pos: Arc<Mutex<Option<ScreenPoint>>>,
}

impl CursorTracker for X11Cursor {
    fn query(&self) -> Option<ScreenPoint> {
        *self.pos.lock().unwrap_or_else(|e| e.into_inner())
    }
}

/// [`GameWindowTracker`] handle of the platform thread.
pub struct X11Tracker {
    snapshot: Arc<Mutex<TrackerSnapshot>>,
}

impl GameWindowTracker for X11Tracker {
    fn snapshot(&self) -> TrackerSnapshot {
        self.snapshot.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

/// The running Xwayland backend: owns the thread and the channel to it.
///
/// Events go to the `Sender<Event>` given to [`X11Platform::start`]: `Event::Platform(...)` for tracking and
/// cursor, `Event::Hotkey { id, phase }` for grabs.
pub struct X11Platform {
    chan: Channel,
    hotkeys: X11Hotkeys,
    cursor: X11Cursor,
    tracker: X11Tracker,
    input: Arc<SharedInputState>,
    join: Option<JoinHandle<()>>,
}

impl X11Platform {
    /// Connects to the X server, verifies XInput 2 and starts the thread.
    ///
    /// The first scan for the game happens on the new thread, so `GameAppeared` (if the game is
    /// already running) arrives shortly after this returns.
    ///
    /// # Errors
    /// [`PlatformError::Connect`] (no X server / Xwayland), [`PlatformError::Unsupported`] (no XInput 2).
    pub fn start(cfg: X11Config, events: Sender<Event>) -> Result<Self, PlatformError> {
        let (conn, screen) = RustConnection::connect(cfg.display.as_deref())
            .map_err(|e| PlatformError::Connect(e.to_string()))?;
        let (cmd_tx, cmd_rx) = crossbeam_channel::unbounded();
        let (wake_tx, wake_rx) = UnixStream::pair()?;
        wake_tx.set_nonblocking(true)?;
        wake_rx.set_nonblocking(true)?;

        let input = Arc::new(SharedInputState::new());
        let cursor = Arc::new(Mutex::new(None));
        let snapshot = Arc::new(Mutex::new(TrackerSnapshot::default()));
        let worker = worker::Worker::new(
            conn,
            screen,
            cfg,
            events,
            cmd_rx,
            wake_rx,
            worker::SharedState {
                input: Arc::clone(&input),
                cursor: Arc::clone(&cursor),
                snapshot: Arc::clone(&snapshot),
            },
        )?;
        let join = std::thread::Builder::new()
            .name("eui-x11".into())
            .spawn(move || worker.run())?;

        let chan = Channel {
            cmd: cmd_tx,
            waker: Arc::new(Waker { tx: wake_tx }),
        };
        Ok(Self {
            hotkeys: X11Hotkeys { chan: chan.clone() },
            cursor: X11Cursor { pos: cursor },
            tracker: X11Tracker { snapshot },
            chan,
            input,
            join: Some(join),
        })
    }

    /// Hotkey grabs (ADR-0005). Pass-through (`~`) grabs replay the key to the game.
    pub fn hotkeys(&self) -> &dyn HotkeyBackend {
        &self.hotkeys
    }

    /// Physical key and button state (XInput2 raw events). Cheap to clone, readable from any thread.
    pub fn input_state(&self) -> Arc<dyn eui_core::platform_api::InputStateApi> {
        self.input.clone()
    }

    /// The last polled cursor position (see [`CursorTracker::query`]).
    pub fn cursor(&self) -> &dyn CursorTracker {
        &self.cursor
    }

    /// The tracker state (also announced through events).
    pub fn tracker(&self) -> &dyn GameWindowTracker {
        &self.tracker
    }

    /// Runs `task` on the platform thread with its X connection and returns immediately.
    ///
    /// This is how other backends reuse the connection without opening a second one, e.g.
    /// `XtestInjector` (T05) calls `x11rb::protocol::xtest::fake_input` inside the closure. The closure must
    /// not block for long: it delays event handling.
    ///
    /// # Errors
    /// [`PlatformError::ThreadGone`] after shutdown.
    pub fn with_connection(
        &self,
        task: impl FnOnce(&RustConnection) + Send + 'static,
    ) -> Result<(), PlatformError> {
        self.chan.send(Command::Run(Box::new(task)))
    }

    /// A clonable handle for [`X11Platform::with_connection`] that does not borrow the platform.
    pub fn connection_runner(&self) -> ConnectionRunner {
        ConnectionRunner {
            chan: self.chan.clone(),
        }
    }

    /// Stops the thread: removes every grab and joins. Returns within about 200 ms.
    pub fn shutdown(mut self) {
        self.stop();
    }

    fn stop(&mut self) {
        let Some(join) = self.join.take() else { return };
        // A dead thread already cleaned up.
        let _ = self.chan.send(Command::Shutdown);
        if join.join().is_err() {
            tracing::warn!("x11 platform thread panicked");
        }
    }
}

impl Drop for X11Platform {
    fn drop(&mut self) {
        self.stop();
    }
}

/// Posts closures to the platform thread (see [`X11Platform::with_connection`]).
#[derive(Clone)]
pub struct ConnectionRunner {
    chan: Channel,
}

impl ConnectionRunner {
    /// Runs `task` on the platform thread.
    ///
    /// # Errors
    /// [`PlatformError::ThreadGone`] after shutdown.
    pub fn run(&self, task: impl FnOnce(&RustConnection) + Send + 'static) -> Result<(), PlatformError> {
        self.chan.send(Command::Run(Box::new(task)))
    }
}

// Used by the worker to name events in logs.
pub(crate) fn describe(ev: &PlatformEvent) -> &'static str {
    match ev {
        PlatformEvent::GameAppeared { .. } => "GameAppeared",
        PlatformEvent::GameClosed => "GameClosed",
        PlatformEvent::FocusChanged(_) => "FocusChanged",
        PlatformEvent::GeometryChanged(_) => "GeometryChanged",
        PlatformEvent::MultipleClients => "MultipleClients",
        PlatformEvent::CursorMoved(_) => "CursorMoved",
        PlatformEvent::HotkeyConflict { .. } => "HotkeyConflict",
    }
}
