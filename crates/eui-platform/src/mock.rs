//! In-memory fakes of the platform traits (ADR-0011: "every platform crate provides a `mock` module").
//!
//! Feature and app tests construct these with the sender of the bus they test against and drive them
//! by hand: `MockHotkeys::press`, `MockTracker::play`, ...

use std::sync::Mutex;

use crossbeam_channel::Sender;
use eui_core::event::{Event, GameWindowInfo, HotkeyId, HotkeyPhase, PlatformEvent};
use eui_core::geom::ScreenPoint;
use eui_core::keys::{HotkeySpec, KeyCode, ModMask};
use eui_core::platform_api::InputStateApi;
use eui_core::{GameGeometry, GameVersion};

use crate::error::PlatformError;
use crate::keyset::SharedInputState;
use crate::traits::{CursorTracker, GameWindowTracker, HotkeyBackend, TrackerSnapshot};

fn lock<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

#[derive(Default)]
struct HotkeyLog {
    sets: Vec<Vec<(HotkeyId, HotkeySpec)>>,
    active: bool,
    active_history: Vec<bool>,
}

/// A [`HotkeyBackend`] that records what was registered and lets tests fire presses and releases.
pub struct MockHotkeys {
    tx: Sender<Event>,
    log: Mutex<HotkeyLog>,
}

impl MockHotkeys {
    /// A mock that posts `Event::Hotkey` to `tx`.
    pub fn new(tx: Sender<Event>) -> Self {
        Self {
            tx,
            log: Mutex::default(),
        }
    }

    /// Every `set_hotkeys` call so far, oldest first.
    pub fn sets(&self) -> Vec<Vec<(HotkeyId, HotkeySpec)>> {
        lock(&self.log).sets.clone()
    }

    /// The hotkeys of the last `set_hotkeys` call.
    pub fn current(&self) -> Vec<(HotkeyId, HotkeySpec)> {
        lock(&self.log).sets.last().cloned().unwrap_or_default()
    }

    /// The registered spec of `id`.
    pub fn spec_of(&self, id: HotkeyId) -> Option<HotkeySpec> {
        self.current().into_iter().find(|(i, _)| *i == id).map(|(_, s)| s)
    }

    /// Whether the grabs are currently "installed".
    pub fn is_active(&self) -> bool {
        lock(&self.log).active
    }

    /// Every `set_active` value in call order.
    pub fn active_history(&self) -> Vec<bool> {
        lock(&self.log).active_history.clone()
    }

    /// Sends a hotkey event like the real backend would. Returns `false` (and sends nothing) if the
    /// backend is inactive or `id` is not registered, because a real grab would not fire either.
    pub fn fire(&self, id: HotkeyId, phase: HotkeyPhase) -> bool {
        let ok = {
            let log = lock(&self.log);
            log.active && log.sets.last().is_some_and(|s| s.iter().any(|(i, _)| *i == id))
        };
        ok && self.tx.send(Event::Hotkey { id, phase }).is_ok()
    }

    /// `fire(id, Press)`.
    pub fn press(&self, id: HotkeyId) -> bool {
        self.fire(id, HotkeyPhase::Press)
    }

    /// `fire(id, Release)`.
    pub fn release(&self, id: HotkeyId) -> bool {
        self.fire(id, HotkeyPhase::Release)
    }

    /// A press immediately followed by a release.
    pub fn tap(&self, id: HotkeyId) -> bool {
        self.press(id) && self.release(id)
    }

    /// Reports a grab conflict for `id`, as the real backend does when another client owns the key.
    pub fn conflict(&self, id: HotkeyId) {
        let _ = self
            .tx
            .send(Event::Platform(PlatformEvent::HotkeyConflict { id }));
    }
}

impl HotkeyBackend for MockHotkeys {
    fn set_hotkeys(&self, keys: Vec<(HotkeyId, HotkeySpec)>) -> Result<(), PlatformError> {
        lock(&self.log).sets.push(keys);
        Ok(())
    }

    fn set_active(&self, active: bool) {
        let mut log = lock(&self.log);
        log.active = active;
        log.active_history.push(active);
    }
}

/// An [`InputStateApi`] tests can set key by key.
#[derive(Default)]
pub struct MockInputState {
    inner: SharedInputState,
}

impl MockInputState {
    /// Nothing held.
    pub fn new() -> Self {
        Self::default()
    }

    /// Marks `key` as held or released.
    pub fn set_down(&self, key: KeyCode, down: bool) {
        self.inner.set(key, down);
    }

    /// Releases everything.
    pub fn release_all(&self) {
        self.inner.replace(Default::default());
    }
}

impl InputStateApi for MockInputState {
    fn is_down(&self, key: KeyCode) -> bool {
        self.inner.is_down(key)
    }

    fn held_modifiers(&self) -> ModMask {
        self.inner.held_modifiers()
    }
}

/// A [`CursorTracker`] with a settable position.
#[derive(Default)]
pub struct MockCursor {
    pos: Mutex<Option<ScreenPoint>>,
}

impl MockCursor {
    /// No position yet.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets what [`CursorTracker::query`] returns.
    pub fn set(&self, p: Option<ScreenPoint>) {
        *lock(&self.pos) = p;
    }
}

impl CursorTracker for MockCursor {
    fn query(&self) -> Option<ScreenPoint> {
        *lock(&self.pos)
    }
}

/// A [`GameWindowTracker`] driven by a script of [`PlatformEvent`]s.
pub struct MockTracker {
    tx: Sender<Event>,
    snapshot: Mutex<TrackerSnapshot>,
    script: Mutex<std::collections::VecDeque<PlatformEvent>>,
}

impl MockTracker {
    /// A tracker that posts `Event::Platform` to `tx`.
    pub fn new(tx: Sender<Event>) -> Self {
        Self {
            tx,
            snapshot: Mutex::default(),
            script: Mutex::default(),
        }
    }

    /// A plausible PoE window description.
    pub fn sample_info(version: GameVersion) -> GameWindowInfo {
        GameWindowInfo {
            pid: 4242,
            title: match version {
                GameVersion::Poe1 => "Path of Exile".to_owned(),
                GameVersion::Poe2 => "Path of Exile 2".to_owned(),
            },
            wm_class: match version {
                GameVersion::Poe1 => "steam_app_238960".to_owned(),
                GameVersion::Poe2 => "steam_app_2694490".to_owned(),
            },
            version,
            exe_path: None,
        }
    }

    /// Queues events for [`MockTracker::step`] / [`MockTracker::play_all`].
    pub fn script(&self, events: impl IntoIterator<Item = PlatformEvent>) {
        lock(&self.script).extend(events);
    }

    /// Sends one event now, updating the snapshot.
    pub fn emit(&self, event: PlatformEvent) {
        lock(&self.snapshot).apply(&event);
        let _ = self.tx.send(Event::Platform(event));
    }

    /// Emits the next scripted event. Returns `false` when the script is exhausted.
    pub fn step(&self) -> bool {
        let next = lock(&self.script).pop_front();
        next.map(|e| self.emit(e)).is_some()
    }

    /// Emits the rest of the script.
    pub fn play_all(&self) {
        while self.step() {}
    }

    /// Emits `GameAppeared`, `GeometryChanged(geometry)` and `FocusChanged(true)`, the sequence the real tracker
    /// produces for a game that is already focused.
    pub fn appear_focused(&self, info: GameWindowInfo, geometry: GameGeometry) {
        self.emit(PlatformEvent::GameAppeared { info });
        self.emit(PlatformEvent::GeometryChanged(geometry));
        self.emit(PlatformEvent::FocusChanged(true));
    }
}

impl GameWindowTracker for MockTracker {
    fn snapshot(&self) -> TrackerSnapshot {
        lock(&self.snapshot).clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui_core::geom::ScreenRect;
    use eui_core::keys::key;

    fn geometry() -> GameGeometry {
        GameGeometry {
            client: ScreenRect::new(0, 0, 1920, 1080),
            output_name: "DP-1".into(),
            game_px_per_x11_px: 1.0,
            physical_offset_in_output: (0, 0),
            width: 1920,
            height: 1080,
        }
    }

    #[test]
    fn hotkeys_record_and_fire_only_when_active() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let m = MockHotkeys::new(tx);
        let id = HotkeyId(7);
        m.set_hotkeys(vec![(id, HotkeySpec::new(key::F2))]).unwrap();
        assert!(!m.press(id), "inactive: nothing fires");
        m.set_active(true);
        assert!(m.is_active());
        assert!(!m.press(HotkeyId(8)), "unregistered id");
        assert!(m.tap(id));
        m.set_active(false);
        assert!(!m.release(id));
        let events: Vec<_> = rx.try_iter().collect();
        assert_eq!(events.len(), 2);
        assert!(matches!(
            events[0],
            Event::Hotkey {
                id: HotkeyId(7),
                phase: HotkeyPhase::Press
            }
        ));
        assert_eq!(m.active_history(), vec![true, false]);
        assert_eq!(m.sets().len(), 1);
        assert_eq!(m.spec_of(id), Some(HotkeySpec::new(key::F2)));
        m.conflict(id);
        assert!(matches!(
            rx.try_recv().unwrap(),
            Event::Platform(PlatformEvent::HotkeyConflict { id: HotkeyId(7) })
        ));
    }

    #[test]
    fn input_and_cursor_mocks() {
        let s = MockInputState::new();
        s.set_down(key::LCTRL, true);
        assert!(s.is_down(key::LCTRL));
        assert_eq!(s.held_modifiers(), ModMask::CTRL);
        s.release_all();
        assert!(!s.is_down(key::LCTRL));

        let c = MockCursor::new();
        assert_eq!(c.query(), None);
        c.set(Some(ScreenPoint::new(3, 4)));
        assert_eq!(c.query(), Some(ScreenPoint::new(3, 4)));
    }

    #[test]
    fn tracker_script_updates_snapshot() {
        let (tx, rx) = crossbeam_channel::unbounded();
        let t = MockTracker::new(tx);
        t.script([
            PlatformEvent::GameAppeared {
                info: MockTracker::sample_info(GameVersion::Poe2),
            },
            PlatformEvent::GeometryChanged(geometry()),
            PlatformEvent::FocusChanged(true),
            PlatformEvent::CursorMoved(eui_core::GamePoint::new(1, 2)),
        ]);
        assert_eq!(t.snapshot(), TrackerSnapshot::default());
        assert!(t.step());
        assert_eq!(t.snapshot().version(), Some(GameVersion::Poe2));
        t.play_all();
        assert!(!t.step());
        let s = t.snapshot();
        assert!(s.focused);
        assert_eq!(s.geometry, Some(geometry()));
        assert_eq!(rx.try_iter().count(), 4);
        t.emit(PlatformEvent::GameClosed);
        assert_eq!(t.snapshot(), TrackerSnapshot::default());
        t.emit(PlatformEvent::MultipleClients);
        assert!(t.snapshot().multiple_clients);
        t.appear_focused(MockTracker::sample_info(GameVersion::Poe1), geometry());
        let s = t.snapshot();
        assert!(s.focused && !s.multiple_clients && s.version() == Some(GameVersion::Poe1));
    }
}
