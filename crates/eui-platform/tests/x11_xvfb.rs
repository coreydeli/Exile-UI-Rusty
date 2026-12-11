//! Integration tests against a real X server. They run under Xvfb:
//!
//! ```text
//! scripts/dev.sh bash -c 'EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored'
//! ```
//!
//! There is no window manager under Xvfb, so the tests play that role: they create a fake "game"
//! window (these are the only X11 windows we ever create, test-only, ADR-0015) and maintain
//! `_NET_CLIENT_LIST` / `_NET_ACTIVE_WINDOW` themselves. Key events are injected with XTEST from a
//! second connection. All tests share one display, so they are serialised by a lock.

#![cfg(target_os = "linux")]

use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, unbounded};
use eui_core::event::{Event, HotkeyId, HotkeyPhase, PlatformEvent};
use eui_core::geom::ScreenRect;
use eui_core::keys::{HotkeySpec, key};
use eui_core::{GameVersion, KeyCode};
use eui_platform::x11::list_monitors;
use eui_platform::{GameMatch, X11Config, X11Platform};
use x11rb::connection::Connection;
use x11rb::protocol::Event as XEvent;
use x11rb::protocol::xproto::{
    AtomEnum, ConnectionExt as _, CreateWindowAux, EventMask, GrabMode, InputFocus, ModMask, PropMode,
    WindowClass,
};
use x11rb::protocol::xtest::ConnectionExt as _;
use x11rb::rust_connection::RustConnection;
use x11rb::wrapper::ConnectionExt as _;
use x11rb::{COPY_DEPTH_FROM_PARENT, CURRENT_TIME};

static LOCK: Mutex<()> = Mutex::new(());

const WAIT: Duration = Duration::from_secs(3);
const QUIET: Duration = Duration::from_millis(250);

/// `Some(guard)` when the X tests are enabled (`EUI_X11_TESTS=1`), serialising the tests.
fn enabled() -> Option<MutexGuard<'static, ()>> {
    if std::env::var("EUI_X11_TESTS").as_deref() != Ok("1") {
        eprintln!("skipped: set EUI_X11_TESTS=1 and run under xvfb-run");
        return None;
    }
    Some(LOCK.lock().unwrap_or_else(|e| e.into_inner()))
}

/// The test's own connection: window manager stand-in and XTEST input source.
struct Xt {
    conn: RustConnection,
    root: u32,
    client_list: u32,
    active: u32,
    net_wm_name: u32,
    utf8: u32,
    net_wm_pid: u32,
}

impl Xt {
    fn new() -> Self {
        let (conn, screen) = RustConnection::connect(None).expect("DISPLAY must point to Xvfb");
        let root = conn.setup().roots[screen].root;
        let atom = |n: &str| {
            conn.intern_atom(false, n.as_bytes())
                .unwrap()
                .reply()
                .unwrap()
                .atom
        };
        let (client_list, active, net_wm_name, utf8, net_wm_pid) = (
            atom("_NET_CLIENT_LIST"),
            atom("_NET_ACTIVE_WINDOW"),
            atom("_NET_WM_NAME"),
            atom("UTF8_STRING"),
            atom("_NET_WM_PID"),
        );
        let xt = Self {
            conn,
            root,
            client_list,
            active,
            net_wm_name,
            utf8,
            net_wm_pid,
        };
        xt.reset();
        xt
    }

    fn reset(&self) {
        self.set_client_list(&[]);
        self.set_active(0);
        self.sync();
    }

    fn sync(&self) {
        self.conn.get_input_focus().unwrap().reply().unwrap();
    }

    /// Creates and maps a window with the given `WM_CLASS` (instance = class) and title.
    fn window(&self, class: &str, title: &str, rect: ScreenRect) -> u32 {
        let win = self.conn.generate_id().unwrap();
        self.conn
            .create_window(
                COPY_DEPTH_FROM_PARENT,
                win,
                self.root,
                rect.x as i16,
                rect.y as i16,
                rect.w as u16,
                rect.h as u16,
                0,
                WindowClass::INPUT_OUTPUT,
                0,
                &CreateWindowAux::new()
                    .event_mask(EventMask::KEY_PRESS | EventMask::KEY_RELEASE | EventMask::BUTTON_PRESS),
            )
            .unwrap();
        let wm_class = [class.as_bytes(), b"\0", class.as_bytes(), b"\0"].concat();
        self.conn
            .change_property8(
                PropMode::REPLACE,
                win,
                AtomEnum::WM_CLASS,
                AtomEnum::STRING,
                &wm_class,
            )
            .unwrap();
        self.conn
            .change_property8(
                PropMode::REPLACE,
                win,
                self.net_wm_name,
                self.utf8,
                title.as_bytes(),
            )
            .unwrap();
        self.conn
            .change_property32(
                PropMode::REPLACE,
                win,
                self.net_wm_pid,
                AtomEnum::CARDINAL,
                &[std::process::id()],
            )
            .unwrap();
        self.conn.map_window(win).unwrap();
        self.sync();
        win
    }

    fn set_client_list(&self, wins: &[u32]) {
        self.conn
            .change_property32(
                PropMode::REPLACE,
                self.root,
                self.client_list,
                AtomEnum::WINDOW,
                wins,
            )
            .unwrap();
        self.conn.flush().unwrap();
    }

    fn set_active(&self, win: u32) {
        self.conn
            .change_property32(
                PropMode::REPLACE,
                self.root,
                self.active,
                AtomEnum::WINDOW,
                &[win],
            )
            .unwrap();
        self.conn.flush().unwrap();
    }

    fn focus(&self, win: u32) {
        self.conn
            .set_input_focus(InputFocus::POINTER_ROOT, win, CURRENT_TIME)
            .unwrap();
        self.sync();
    }

    /// XTEST: type 2 = KeyPress, 3 = KeyRelease, 4 = ButtonPress, 5 = ButtonRelease, 6 = Motion.
    fn fake(&self, ty: u8, detail: u8) {
        self.conn
            .xtest_fake_input(ty, detail, 0, self.root, 0, 0, 0)
            .unwrap();
        self.conn.flush().unwrap();
    }

    fn key_down(&self, k: KeyCode) {
        self.fake(2, (k.0 + 8) as u8);
    }

    fn key_up(&self, k: KeyCode) {
        self.fake(3, (k.0 + 8) as u8);
    }

    fn tap(&self, k: KeyCode) {
        self.key_down(k);
        self.key_up(k);
    }

    fn move_pointer(&self, x: i16, y: i16) {
        self.conn.xtest_fake_input(6, 0, 0, self.root, x, y, 0).unwrap();
        self.conn.flush().unwrap();
    }

    /// Core key/button events delivered to our windows, waiting up to `d`.
    fn window_events(&self, d: Duration) -> Vec<XEvent> {
        let end = Instant::now() + d;
        let mut out = Vec::new();
        loop {
            self.sync();
            while let Some(e) = self.conn.poll_for_event().unwrap() {
                if matches!(
                    e,
                    XEvent::KeyPress(_) | XEvent::KeyRelease(_) | XEvent::ButtonPress(_)
                ) {
                    out.push(e);
                }
            }
            if Instant::now() >= end {
                return out;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
    }
}

/// Polls `rx` until `pred` accepts an event (others are skipped), failing after [`WAIT`].
fn wait_for<T>(rx: &Receiver<Event>, what: &str, mut pred: impl FnMut(&Event) -> Option<T>) -> T {
    let end = Instant::now() + WAIT;
    loop {
        let left = end.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(ev) => {
                if let Some(v) = pred(&ev) {
                    return v;
                }
            }
            Err(_) => panic!("timed out waiting for {what}"),
        }
    }
}

fn hotkey_events(rx: &Receiver<Event>, d: Duration) -> Vec<(HotkeyId, HotkeyPhase)> {
    let end = Instant::now() + d;
    let mut out = Vec::new();
    while let Ok(ev) = rx.recv_timeout(end.saturating_duration_since(Instant::now())) {
        if let Event::Hotkey { id, phase } = ev {
            out.push((id, phase));
        }
    }
    out
}

fn start(cfg: X11Config) -> (X11Platform, Receiver<Event>) {
    let (tx, rx) = unbounded();
    (
        X11Platform::start(cfg, tx).expect("platform starts under Xvfb"),
        rx,
    )
}

fn hk(s: &str) -> HotkeySpec {
    HotkeySpec::parse_ahk(s).unwrap()
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn tracks_the_game_window_through_its_life() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let (platform, rx) = start(X11Config::default());
    assert!(rx.recv_timeout(QUIET).is_err(), "no game yet, no events");
    assert_eq!(platform.tracker().snapshot().window, None);

    let rect = ScreenRect::new(40, 30, 640, 480);
    let game = xt.window("steam_app_238960", "Path of Exile", rect);
    let other = xt.window("xterm", "not the game", ScreenRect::new(0, 0, 100, 100));
    xt.set_client_list(&[other, game]);

    let info = wait_for(&rx, "GameAppeared", |e| match e {
        Event::Platform(PlatformEvent::GameAppeared { info }) => Some(info.clone()),
        _ => None,
    });
    assert_eq!(info.wm_class, "steam_app_238960");
    assert_eq!(info.title, "Path of Exile");
    assert_eq!(info.pid, std::process::id());
    assert_eq!(info.version, GameVersion::Poe1);
    assert!(info.exe_path.is_some(), "own /proc/<pid>/exe is readable");

    let geo = wait_for(&rx, "GeometryChanged", |e| match e {
        Event::Platform(PlatformEvent::GeometryChanged(g)) => Some(g.clone()),
        _ => None,
    });
    assert_eq!(geo.client, rect);
    assert_eq!((geo.width, geo.height), (640, 480));
    assert_eq!(geo.game_px_per_x11_px, 1.0);
    let monitors = list_monitors(None).unwrap();
    assert!(!monitors.is_empty());
    assert_eq!(
        geo.output_name, monitors[0].name,
        "the monitor containing the client center"
    );
    let snap = platform.tracker().snapshot();
    assert_eq!(snap.window, Some(game));
    assert!(!snap.focused);
    assert_eq!(
        snap.monitor.as_ref().map(|m| m.name.clone()),
        Some(geo.output_name.clone())
    );

    // focus
    xt.set_active(game);
    wait_for(&rx, "FocusChanged(true)", |e| {
        matches!(e, Event::Platform(PlatformEvent::FocusChanged(true))).then_some(())
    });
    assert!(platform.tracker().snapshot().focused);

    // cursor: polled only while focused, reported in game space
    xt.move_pointer(140, 130);
    let p = wait_for(&rx, "CursorMoved", |e| match e {
        Event::Platform(PlatformEvent::CursorMoved(p)) if (p.x, p.y) == (100, 100) => Some(*p),
        _ => None,
    });
    assert_eq!((p.x, p.y), (100, 100));
    assert_eq!(platform.cursor().query().map(|s| (s.x, s.y)), Some((140, 130)));
    // deduplicated: no further CursorMoved while the pointer rests
    std::thread::sleep(Duration::from_millis(150));
    while rx.try_recv().is_ok() {}
    assert!(rx.recv_timeout(Duration::from_millis(250)).is_err());

    // geometry follows ConfigureNotify
    xt.conn
        .configure_window(
            game,
            &x11rb::protocol::xproto::ConfigureWindowAux::new()
                .x(200)
                .width(800),
        )
        .unwrap();
    xt.conn.flush().unwrap();
    let moved = wait_for(&rx, "GeometryChanged after move", |e| match e {
        Event::Platform(PlatformEvent::GeometryChanged(g)) if g.client.x == 200 => Some(g.clone()),
        _ => None,
    });
    assert_eq!(moved.client, ScreenRect::new(200, 30, 800, 480));

    // focus lost
    xt.set_active(other);
    wait_for(&rx, "FocusChanged(false)", |e| {
        matches!(e, Event::Platform(PlatformEvent::FocusChanged(false))).then_some(())
    });
    assert_eq!(platform.cursor().query(), None, "no cursor while unfocused");

    // close: the window leaves the client list
    xt.set_client_list(&[other]);
    wait_for(&rx, "GameClosed", |e| {
        matches!(e, Event::Platform(PlatformEvent::GameClosed)).then_some(())
    });
    assert_eq!(platform.tracker().snapshot().window, None);

    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn already_running_focused_poe2_game_is_found_on_start() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let game = xt.window(
        "steam_app_2694490",
        "Path of Exile 2",
        ScreenRect::new(0, 0, 320, 200),
    );
    xt.set_client_list(&[game]);
    xt.set_active(game);
    xt.sync();

    let (platform, rx) = start(X11Config::default());
    let order: Vec<&str> = (0..3)
        .map(|_| {
            wait_for(&rx, "startup events", |e| match e {
                Event::Platform(PlatformEvent::GameAppeared { info }) => {
                    assert_eq!(info.version, GameVersion::Poe2);
                    Some("appeared")
                }
                Event::Platform(PlatformEvent::GeometryChanged(_)) => Some("geometry"),
                Event::Platform(PlatformEvent::FocusChanged(true)) => Some("focus"),
                _ => None,
            })
        })
        .collect();
    assert_eq!(order, ["appeared", "geometry", "focus"]);
    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn version_override_and_multiple_clients() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let a = xt.window(
        "steam_app_238960",
        "Path of Exile",
        ScreenRect::new(0, 0, 100, 100),
    );
    let b = xt.window(
        "PathOfExileSteam.exe",
        "Path of Exile",
        ScreenRect::new(0, 0, 100, 100),
    );
    xt.set_client_list(&[a, b]);

    let cfg = X11Config {
        version_override: Some(GameVersion::Poe2),
        ..X11Config::default()
    };
    let (platform, rx) = start(cfg);
    wait_for(&rx, "MultipleClients", |e| {
        matches!(e, Event::Platform(PlatformEvent::MultipleClients)).then_some(())
    });
    assert!(platform.tracker().snapshot().multiple_clients);
    assert!(
        !std::iter::from_fn(|| rx.try_recv().ok())
            .any(|e| matches!(e, Event::Platform(PlatformEvent::GameAppeared { .. }))),
        "no game is tracked while there are several"
    );

    // one goes away: the other becomes the game, with the overridden version
    xt.set_client_list(&[b]);
    let info = wait_for(&rx, "GameAppeared", |e| match e {
        Event::Platform(PlatformEvent::GameAppeared { info }) => Some(info.clone()),
        _ => None,
    });
    assert_eq!(info.version, GameVersion::Poe2);
    assert!(!platform.tracker().snapshot().multiple_clients);
    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn any_active_mode_follows_the_active_window() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let a = xt.window("alpha", "A", ScreenRect::new(0, 0, 100, 100));
    let b = xt.window("beta", "B", ScreenRect::new(10, 10, 120, 90));
    let (platform, rx) = start(X11Config {
        game_match: GameMatch::any_active(),
        ..X11Config::default()
    });
    assert!(rx.recv_timeout(QUIET).is_err());
    xt.set_active(a);
    wait_for(&rx, "alpha appears", |e| match e {
        Event::Platform(PlatformEvent::GameAppeared { info }) if info.title == "A" => Some(()),
        _ => None,
    });
    wait_for(&rx, "focus", |e| {
        matches!(e, Event::Platform(PlatformEvent::FocusChanged(true))).then_some(())
    });
    xt.set_active(b);
    wait_for(&rx, "alpha closes", |e| {
        matches!(e, Event::Platform(PlatformEvent::GameClosed)).then_some(())
    });
    wait_for(&rx, "beta appears", |e| match e {
        Event::Platform(PlatformEvent::GameAppeared { info }) if info.title == "B" => Some(()),
        _ => None,
    });
    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn blocking_and_passthrough_hotkeys() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let win = xt.window(
        "steam_app_238960",
        "Path of Exile",
        ScreenRect::new(0, 0, 200, 200),
    );
    xt.focus(win);
    let (platform, rx) = start(X11Config::default());
    let hotkeys = platform.hotkeys();

    let (block, pass, wild, ctrl) = (HotkeyId(1), HotkeyId(2), HotkeyId(3), HotkeyId(4));
    hotkeys
        .set_hotkeys(vec![
            (block, hk("f2")),
            (pass, hk("~f3")),
            (wild, hk("*f4")),
            (ctrl, hk("^f5")),
        ])
        .unwrap();

    // Not active: nothing is grabbed, the window gets the key.
    xt.tap(key::F2);
    assert!(hotkey_events(&rx, QUIET).is_empty());
    assert_eq!(
        xt.window_events(QUIET).len(),
        2,
        "KeyPress + KeyRelease reach the window"
    );

    hotkeys.set_active(true);
    xt.sync();
    std::thread::sleep(QUIET);

    // Blocking: events fire, the window sees nothing.
    xt.tap(key::F2);
    assert_eq!(
        hotkey_events(&rx, QUIET),
        vec![(block, HotkeyPhase::Press), (block, HotkeyPhase::Release)]
    );
    assert!(
        xt.window_events(QUIET).is_empty(),
        "a blocking hotkey must not reach the game"
    );

    // Pass-through: events fire AND the window receives both key events.
    xt.tap(key::F3);
    assert_eq!(
        hotkey_events(&rx, QUIET),
        vec![(pass, HotkeyPhase::Press), (pass, HotkeyPhase::Release)]
    );
    let seen = xt.window_events(QUIET);
    assert!(
        matches!(seen.as_slice(), [XEvent::KeyPress(p), XEvent::KeyRelease(r)] if p.detail == 8 + key::F3.0 as u8 && r.detail == 8 + key::F3.0 as u8),
        "the game must receive F3 press and release, got {} events",
        seen.len()
    );

    // Held key: Press now, Release only on the physical release.
    xt.key_down(key::F2);
    assert_eq!(hotkey_events(&rx, QUIET), vec![(block, HotkeyPhase::Press)]);
    assert!(platform.input_state().is_down(key::F2));
    xt.key_up(key::F2);
    assert_eq!(hotkey_events(&rx, QUIET), vec![(block, HotkeyPhase::Release)]);
    assert!(!platform.input_state().is_down(key::F2));

    // Plain f2 does not fire with Shift held (exact modifiers), `*f4` does.
    xt.key_down(key::LSHIFT);
    xt.tap(key::F2);
    assert!(hotkey_events(&rx, QUIET).is_empty());
    xt.tap(key::F4);
    assert_eq!(
        hotkey_events(&rx, QUIET),
        vec![(wild, HotkeyPhase::Press), (wild, HotkeyPhase::Release)]
    );
    xt.key_up(key::LSHIFT);
    xt.window_events(QUIET); // the unmatched F2 went to the window: drain

    // Modifier hotkey.
    xt.key_down(key::LCTRL);
    xt.tap(key::F5);
    assert_eq!(
        hotkey_events(&rx, QUIET),
        vec![(ctrl, HotkeyPhase::Press), (ctrl, HotkeyPhase::Release)]
    );
    xt.key_up(key::LCTRL);
    xt.window_events(QUIET);

    // Removing the grabs hands the keys back.
    hotkeys.set_active(false);
    xt.sync();
    std::thread::sleep(QUIET);
    xt.tap(key::F2);
    assert!(hotkey_events(&rx, QUIET).is_empty());
    assert_eq!(xt.window_events(QUIET).len(), 2);

    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn auto_repeat_does_not_produce_extra_hotkey_events() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let win = xt.window(
        "steam_app_238960",
        "Path of Exile",
        ScreenRect::new(0, 0, 200, 200),
    );
    xt.focus(win);

    // Does this server auto-repeat a held XTEST key at all? Count what an ungrabbed window sees.
    xt.key_down(key::F10);
    std::thread::sleep(Duration::from_millis(1500));
    xt.key_up(key::F10);
    let seen = xt.window_events(QUIET).len();
    eprintln!("ungrabbed window saw {seen} key events for one 1.5 s hold");

    let (platform, rx) = start(X11Config::default());
    let id = HotkeyId(1);
    platform.hotkeys().set_hotkeys(vec![(id, hk("*f10"))]).unwrap();
    platform.hotkeys().set_active(true);
    xt.sync();
    std::thread::sleep(QUIET);

    xt.key_down(key::F10);
    std::thread::sleep(Duration::from_millis(1500));
    assert_eq!(
        hotkey_events(&rx, QUIET),
        vec![(id, HotkeyPhase::Press)],
        "held key: one Press, no Release from synthetic repeats ({seen} events without grab)"
    );
    xt.key_up(key::F10);
    assert_eq!(hotkey_events(&rx, QUIET), vec![(id, HotkeyPhase::Release)]);
    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn mouse_button_hotkeys_and_key_state() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let (platform, rx) = start(X11Config::default());
    let (mid, x1) = (HotkeyId(10), HotkeyId(11));
    platform
        .hotkeys()
        .set_hotkeys(vec![(mid, hk("mbutton")), (x1, hk("~xbutton1"))])
        .unwrap();
    platform.hotkeys().set_active(true);
    xt.sync();
    std::thread::sleep(QUIET);

    xt.fake(4, 2); // middle button down
    assert_eq!(hotkey_events(&rx, QUIET), vec![(mid, HotkeyPhase::Press)]);
    assert!(platform.input_state().is_down(key::BTN_MIDDLE));
    xt.fake(5, 2);
    assert_eq!(hotkey_events(&rx, QUIET), vec![(mid, HotkeyPhase::Release)]);
    assert!(!platform.input_state().is_down(key::BTN_MIDDLE));

    // pass-through button: the release is taken from the raw events (it goes to the game)
    xt.fake(4, 8);
    assert_eq!(hotkey_events(&rx, QUIET), vec![(x1, HotkeyPhase::Press)]);
    xt.fake(5, 8);
    assert_eq!(hotkey_events(&rx, QUIET), vec![(x1, HotkeyPhase::Release)]);

    // modifiers show up in held_modifiers
    xt.key_down(key::RSHIFT);
    xt.key_down(key::LALT);
    xt.sync();
    std::thread::sleep(QUIET);
    let st = platform.input_state();
    assert_eq!(
        st.held_modifiers(),
        eui_core::ModMask::SHIFT | eui_core::ModMask::ALT
    );
    xt.key_up(key::RSHIFT);
    xt.key_up(key::LALT);
    xt.sync();
    std::thread::sleep(QUIET);
    assert_eq!(st.held_modifiers(), eui_core::ModMask::empty());

    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn grab_conflict_is_reported_per_hotkey() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    // Another client already owns F6.
    xt.conn
        .grab_key(
            false,
            xt.root,
            ModMask::ANY,
            8 + key::F6.0 as u8,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
        )
        .unwrap()
        .check()
        .unwrap();

    let (platform, rx) = start(X11Config::default());
    let (taken, free) = (HotkeyId(20), HotkeyId(21));
    platform
        .hotkeys()
        .set_hotkeys(vec![(taken, hk("*f6")), (free, hk("f7"))])
        .unwrap();
    platform.hotkeys().set_active(true);
    let id = wait_for(&rx, "HotkeyConflict", |e| match e {
        Event::Platform(PlatformEvent::HotkeyConflict { id }) => Some(*id),
        _ => None,
    });
    assert_eq!(id, taken);

    // The other hotkey still works, and nothing panicked.
    xt.tap(key::F7);
    assert_eq!(
        hotkey_events(&rx, QUIET),
        vec![(free, HotkeyPhase::Press), (free, HotkeyPhase::Release)]
    );
    // A key without X11 representation is rejected up front.
    assert!(
        platform
            .hotkeys()
            .set_hotkeys(vec![(HotkeyId(30), HotkeySpec::new(KeyCode(900)))])
            .is_err()
    );
    platform.shutdown();
    xt.conn
        .ungrab_key(8 + key::F6.0 as u8, xt.root, ModMask::ANY)
        .unwrap();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn shutdown_is_prompt_and_releases_all_grabs() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let (platform, rx) = start(X11Config::default());
    let id = HotkeyId(1);
    platform.hotkeys().set_hotkeys(vec![(id, hk("*f8"))]).unwrap();
    platform.hotkeys().set_active(true);
    xt.sync();
    std::thread::sleep(QUIET);

    // hold the key while shutting down
    xt.key_down(key::F8);
    assert_eq!(hotkey_events(&rx, QUIET), vec![(id, HotkeyPhase::Press)]);

    let t = Instant::now();
    platform.shutdown();
    let took = t.elapsed();
    assert!(took < Duration::from_millis(200), "shutdown took {took:?}");
    assert_eq!(
        hotkey_events(&rx, QUIET),
        vec![(id, HotkeyPhase::Release)],
        "a held hotkey is released when the grabs go away"
    );

    // the grab is gone: another client can take the key
    xt.key_up(key::F8);
    xt.conn
        .grab_key(
            false,
            xt.root,
            ModMask::ANY,
            8 + key::F8.0 as u8,
            GrabMode::ASYNC,
            GrabMode::ASYNC,
        )
        .unwrap()
        .check()
        .expect("F8 is free again");
    xt.conn
        .ungrab_key(8 + key::F8.0 as u8, xt.root, ModMask::ANY)
        .unwrap();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn connection_tasks_run_on_the_platform_thread() {
    let Some(_g) = enabled() else { return };
    let xt = Xt::new();
    let (platform, _rx) = start(X11Config::default());
    let (tx, done) = unbounded();
    platform
        .with_connection(move |conn| {
            // XTEST through the platform connection: the use case of T05
            let root = conn.setup().roots[0].root;
            let ok = conn
                .xtest_fake_input(2, 8 + key::F9.0 as u8, 0, root, 0, 0, 0)
                .is_ok()
                && conn
                    .xtest_fake_input(3, 8 + key::F9.0 as u8, 0, root, 0, 0, 0)
                    .is_ok();
            tx.send((ok, std::thread::current().name().map(str::to_owned)))
                .unwrap();
        })
        .unwrap();
    let (ok, name) = done.recv_timeout(WAIT).expect("task ran");
    assert!(ok);
    assert_eq!(name.as_deref(), Some("eui-x11"));
    platform.shutdown();
    xt.reset();
}

#[test]
#[ignore = "needs Xvfb: EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored"]
fn lists_randr_monitors() {
    let Some(_g) = enabled() else { return };
    let monitors = list_monitors(None).unwrap();
    assert!(!monitors.is_empty());
    let m = &monitors[0];
    assert!(!m.name.is_empty());
    assert!(m.rect.w > 0 && m.rect.h > 0);
}
