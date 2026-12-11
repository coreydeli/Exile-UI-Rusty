//! The platform thread: `poll(2)` loop, command handling and event dispatch.

use std::collections::VecDeque;
use std::io::Read as _;
use std::os::unix::net::UnixStream;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender};
use eui_core::PlatformEvent;
use eui_core::event::{Event, HotkeyId, HotkeyPhase};
use eui_core::geom::ScreenPoint;
use eui_core::keys::HotkeySpec;
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use rustix::io::Errno;
use x11rb::connection::Connection;
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::xproto::{ChangeWindowAttributesAux, ConnectionExt as _, EventMask, Window};
use x11rb::rust_connection::RustConnection;

use super::hotkeys::HotkeyState;
use super::input::InputX;
use super::props::{Atoms, flush};
use super::tracker::TrackState;
use super::{Command, X11Config};
use crate::error::PlatformError;
use crate::grabs::GrabTable;
use crate::keyset::SharedInputState;
use crate::traits::TrackerSnapshot;

/// State shared with the handles given to other threads.
pub(super) struct SharedState {
    pub input: Arc<SharedInputState>,
    pub cursor: Arc<Mutex<Option<ScreenPoint>>>,
    pub snapshot: Arc<Mutex<TrackerSnapshot>>,
}

pub(super) struct Worker {
    pub conn: RustConnection,
    pub root: Window,
    pub atoms: Atoms,
    pub cfg: X11Config,
    pub shared: SharedState,
    events: Sender<Event>,
    cmds: Receiver<Command>,
    wake: UnixStream,
    /// X events read ahead of processing (lets the auto-repeat filter peek at the next event).
    pub queue: VecDeque<XEvent>,
    pub track: TrackState,
    pub hk: HotkeyState,
    pub xi: InputX,
    pub next_cursor_poll: Option<Instant>,
    pub last_cursor: Option<ScreenPoint>,
    pub stop: bool,
}

impl Worker {
    pub(super) fn new(
        conn: RustConnection,
        screen_num: usize,
        cfg: X11Config,
        events: Sender<Event>,
        cmds: Receiver<Command>,
        wake: UnixStream,
        shared: SharedState,
    ) -> Result<Self, PlatformError> {
        let root = conn.setup().roots[screen_num].root;
        let atoms = Atoms::new(&conn)
            .map_err(|e| PlatformError::x11("intern atoms", e))?
            .reply()
            .map_err(|e| PlatformError::x11("intern atoms", e))?;
        let xi = InputX::init(&conn, root)?;
        let hk = HotkeyState::new(&conn)?;
        // Root property changes: _NET_ACTIVE_WINDOW and _NET_CLIENT_LIST.
        conn.change_window_attributes(
            root,
            &ChangeWindowAttributesAux::new().event_mask(EventMask::PROPERTY_CHANGE),
        )
        .map_err(|e| PlatformError::x11("select root events", e))?;
        super::monitors::select_changes(&conn, root)?;
        flush(&conn)?;
        Ok(Self {
            conn,
            root,
            atoms,
            cfg,
            shared,
            events,
            cmds,
            wake,
            queue: VecDeque::new(),
            track: TrackState::default(),
            hk,
            xi,
            next_cursor_poll: None,
            last_cursor: None,
            stop: false,
        })
    }

    /// The thread body.
    pub(super) fn run(mut self) {
        tracing::info!("x11 platform thread started");
        if let Err(e) = self.main_loop() {
            tracing::error!(error = %e, "x11 platform thread stopped on an error");
        }
        self.cleanup();
        tracing::info!("x11 platform thread stopped");
    }

    fn main_loop(&mut self) -> Result<(), PlatformError> {
        self.tracker_init()?;
        loop {
            self.drain_commands()?;
            self.pump_events()?;
            if self.stop {
                return Ok(());
            }
            self.run_timers()?;
            if self.stop {
                return Ok(());
            }
            flush(&self.conn)?;
            self.wait()?;
        }
    }

    fn cleanup(&mut self) {
        // Best effort: the connection may already be dead.
        if let Err(e) = self.remove_grabs() {
            tracing::debug!(error = %e, "removing grabs on shutdown failed");
        }
        let _ = self.conn.flush();
    }

    // ---- sending events --------------------------------------------------------------------------

    fn send(&mut self, ev: Event) {
        if self.events.send(ev).is_err() {
            tracing::info!("event receiver dropped, stopping the x11 platform thread");
            self.stop = true;
        }
    }

    pub(super) fn emit_platform(&mut self, ev: PlatformEvent) {
        tracing::debug!(event = super::describe(&ev), "platform event");
        self.send(Event::Platform(ev));
    }

    pub(super) fn emit_hotkey(&mut self, id: HotkeyId, phase: HotkeyPhase) {
        tracing::debug!(?id, ?phase, "hotkey event");
        self.send(Event::Hotkey { id, phase });
    }

    // ---- commands --------------------------------------------------------------------------------

    fn drain_commands(&mut self) -> Result<(), PlatformError> {
        while let Ok(cmd) = self.cmds.try_recv() {
            match cmd {
                Command::SetHotkeys(keys, table) => self.set_hotkeys(keys, table)?,
                Command::SetActive(active) => self.set_active(active)?,
                Command::Run(task) => {
                    task(&self.conn);
                    flush(&self.conn)?;
                }
                Command::Shutdown => self.stop = true,
            }
            if self.stop {
                break;
            }
        }
        Ok(())
    }

    fn set_hotkeys(
        &mut self,
        keys: Vec<(HotkeyId, HotkeySpec)>,
        table: GrabTable,
    ) -> Result<(), PlatformError> {
        tracing::info!(count = keys.len(), "hotkeys replaced");
        self.hk.set_table(keys, table);
        if self.hk.active {
            self.install_grabs()?;
        }
        Ok(())
    }

    fn set_active(&mut self, active: bool) -> Result<(), PlatformError> {
        if self.hk.active == active {
            return Ok(());
        }
        tracing::info!(
            active,
            "hotkey grabs {}",
            if active { "installed" } else { "removed" }
        );
        self.hk.active = active;
        if active {
            self.install_grabs()
        } else {
            self.remove_grabs()
        }
    }

    // ---- X events --------------------------------------------------------------------------------

    /// Reads and handles every pending X event. Returns when the socket is drained.
    fn pump_events(&mut self) -> Result<(), PlatformError> {
        loop {
            while let Some(ev) = self
                .conn
                .poll_for_event()
                .map_err(|e| PlatformError::x11("poll_for_event", e))?
            {
                self.queue.push_back(ev);
            }
            let Some(ev) = self.queue.pop_front() else {
                return Ok(());
            };
            self.dispatch(ev)?;
            if self.stop {
                return Ok(());
            }
        }
    }

    fn dispatch(&mut self, ev: XEvent) -> Result<(), PlatformError> {
        match ev {
            XEvent::PropertyNotify(e) => self.on_property_notify(e.window, e.atom)?,
            XEvent::ConfigureNotify(e) => self.on_configure_notify(e.window)?,
            XEvent::DestroyNotify(e) => self.on_destroy_notify(e.window)?,
            XEvent::ReparentNotify(e) => self.on_reparent_notify(e.window)?,
            XEvent::RandrScreenChangeNotify(_) | XEvent::RandrNotify(_) => self.on_monitors_changed()?,
            XEvent::MappingNotify(_) => self.on_mapping_notify()?,
            XEvent::KeyPress(e) => self.on_key_press(e.detail, u16::from(e.state), e.time)?,
            XEvent::KeyRelease(e) => self.on_key_release(e.detail, e.time)?,
            XEvent::ButtonPress(e) => self.on_button_press(e.detail, u16::from(e.state), e.time)?,
            XEvent::ButtonRelease(e) => self.on_button_release(e.detail),
            XEvent::XinputRawKeyPress(e) => self.on_raw_key(e.detail, true),
            XEvent::XinputRawKeyRelease(e) => self.on_raw_key(e.detail, false),
            XEvent::XinputRawButtonPress(e) => self.on_raw_button(e.detail, true),
            XEvent::XinputRawButtonRelease(e) => self.on_raw_button(e.detail, false),
            XEvent::Error(e) => {
                tracing::debug!(error = ?e.error_kind, sequence = e.sequence, "asynchronous X error");
            }
            _ => {}
        }
        Ok(())
    }

    // ---- timers and waiting ----------------------------------------------------------------------

    fn run_timers(&mut self) -> Result<(), PlatformError> {
        let now = Instant::now();
        if let Some(due) = self.next_cursor_poll
            && now >= due
        {
            self.poll_cursor()?;
            self.next_cursor_poll = self.cursor_period().map(|p| now + p);
        }
        Ok(())
    }

    pub(super) fn cursor_period(&self) -> Option<Duration> {
        (self.cfg.cursor_poll_hz > 0)
            .then(|| Duration::from_secs_f64(1.0 / f64::from(self.cfg.cursor_poll_hz)))
    }

    /// Sleeps until the X socket or the wake socket is readable, or the cursor poll is due.
    fn wait(&mut self) -> Result<(), PlatformError> {
        let timeout = self.next_cursor_poll.map(|t| {
            let d = t.saturating_duration_since(Instant::now());
            Timespec {
                tv_sec: d.as_secs() as _,
                tv_nsec: d.subsec_nanos().into(),
            }
        });
        let mut fds = [
            PollFd::new(self.conn.stream(), PollFlags::IN),
            PollFd::new(&self.wake, PollFlags::IN),
        ];
        match poll(&mut fds, timeout.as_ref()) {
            Ok(_) | Err(Errno::INTR) => {}
            Err(e) => return Err(PlatformError::Io(e.into())),
        }
        let (x_ready, wake_ready) = (fds[0].revents(), fds[1].revents());
        if x_ready.intersects(PollFlags::ERR | PollFlags::HUP | PollFlags::NVAL) {
            return Err(PlatformError::x11("poll", "the X connection was closed"));
        }
        if wake_ready.contains(PollFlags::IN) {
            let mut buf = [0u8; 64];
            while matches!((&self.wake).read(&mut buf), Ok(n) if n > 0) {}
        }
        Ok(())
    }
}
