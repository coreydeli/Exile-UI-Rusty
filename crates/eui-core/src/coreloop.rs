//! The core loop: single-threaded owner of `AppState` and all features (ADR-0010).
//!
//! `select!` over the event bus and a 50 ms ticker. Each wake-up processes one event or one tick;
//! nothing in here ever blocks on feature work.

use std::sync::Arc;
use std::time::{Duration, Instant};

use crossbeam_channel::{Receiver, Sender, select, tick};
use tracing::{debug, error, info, warn};

use crate::config::{ConfigStore, StateStore};
use crate::event::{Event, FeatureId, TimerId};
use crate::feature::{Cx, Feature, InitCx, Subscriptions, UiCx, UiFrame, UiInvalidation, UiPanel};
use crate::job::JobSpawner;
use crate::platform_api::PlatformHandles;
use crate::state::AppState;
use crate::timer::Timers;

/// Receives the panels features publish. Implemented by the app glue that feeds the overlay's `UiRegistry`.
pub trait UiSink: Send {
    /// Replaces all panels of `feature` (a panel missing from `panels` should be removed).
    fn publish(&mut self, feature: FeatureId, panels: Vec<UiPanel>);
}

/// Everything the core loop owns or borrows from the application.
pub struct CoreDeps {
    /// Settings store.
    pub config: Arc<ConfigStore>,
    /// Runtime-state store.
    pub persist: Arc<StateStore>,
    /// Platform services.
    pub platform: Arc<dyn PlatformHandles>,
    /// Job spawner (posts to `bus`).
    pub jobs: JobSpawner,
    /// Sender side of the event bus, handed to features.
    pub bus: Sender<Event>,
    /// Receiver side of the event bus.
    pub rx: Receiver<Event>,
    /// Initial application state (poe version, ...).
    pub state: AppState,
}

/// Default 50 ms tick, replaces AHK `Loop_main`.
pub const TICK_50: Duration = Duration::from_millis(50);
/// Default 1 s tick, replaces AHK `Loop`.
pub const TICK_1S: Duration = Duration::from_secs(1);

/// The core loop. Build it with [`CoreLoop::new`] and call [`CoreLoop::run`] on the core thread.
pub struct CoreLoop {
    deps: CoreDeps,
    tick: Duration,
    tick_1s: Duration,
    sink: Option<Box<dyn UiSink>>,
}

struct Slot {
    feature: Box<dyn Feature>,
    id: FeatureId,
    subs: Subscriptions,
    enabled: bool,
}

/// Everything except the features, so that `Cx` can borrow it while a feature is borrowed.
struct Parts {
    config: Arc<ConfigStore>,
    persist: Arc<StateStore>,
    platform: Arc<dyn PlatformHandles>,
    jobs: JobSpawner,
    bus: Sender<Event>,
    state: AppState,
    timers: Timers,
    ui: UiInvalidation,
}

impl Parts {
    fn cx(&mut self, feature: FeatureId) -> Cx<'_> {
        Cx {
            config: &self.config,
            persist: &self.persist,
            state: &mut self.state,
            timers: &mut self.timers,
            jobs: &self.jobs,
            bus: &self.bus,
            ui: &mut self.ui,
            platform: &*self.platform,
            feature,
        }
    }
}

impl CoreLoop {
    /// Creates a loop with the standard 50 ms / 1 s ticks.
    pub fn new(deps: CoreDeps) -> Self {
        Self {
            deps,
            tick: TICK_50,
            tick_1s: TICK_1S,
            sink: None,
        }
    }

    /// Overrides the tick intervals (tests use short ones).
    #[must_use]
    pub fn with_tick_intervals(mut self, tick50: Duration, tick1s: Duration) -> Self {
        self.tick = tick50;
        self.tick_1s = tick1s;
        self
    }

    /// Sets the receiver of feature UI panels.
    #[must_use]
    pub fn with_ui_sink(mut self, sink: Box<dyn UiSink>) -> Self {
        self.sink = Some(sink);
        self
    }

    /// Runs until `Event::Shutdown` arrives (or every sender is gone). Returns the final state.
    ///
    /// 1. `init` on each feature in order. A failing feature is disabled and logged.
    /// 2. Event/tick loop. Timers are polled on every tick.
    /// 3. `shutdown` on every enabled feature in reverse order, then the config and state stores are flushed.
    pub fn run(self, features: Vec<Box<dyn Feature>>) -> AppState {
        let CoreLoop {
            deps,
            tick: tick_interval,
            tick_1s: tick_1s_interval,
            mut sink,
        } = self;
        let CoreDeps {
            config,
            persist,
            platform,
            jobs,
            bus,
            rx,
            state,
        } = deps;
        let mut parts = Parts {
            config,
            persist,
            platform,
            jobs,
            bus,
            state,
            timers: Timers::new(),
            ui: UiInvalidation::default(),
        };

        let mut slots: Vec<Slot> = features
            .into_iter()
            .map(|feature| Slot {
                id: feature.id(),
                feature,
                subs: Subscriptions::default(),
                enabled: true,
            })
            .collect();

        for slot in &mut slots {
            let mut subs = Subscriptions::default();
            let result = {
                let mut icx = InitCx::new(parts.cx(slot.id), &mut subs);
                slot.feature.init(&mut icx)
            };
            match result {
                Ok(()) => {
                    slot.subs = subs;
                    parts.ui.invalidate(slot.id);
                    debug!(feature = %slot.id, ?subs, "feature initialised");
                }
                Err(e) => {
                    error!(feature = %slot.id, error = %e, "feature init failed, feature disabled");
                    slot.enabled = false;
                    // drop timers it may have registered before failing
                    parts.timers.cancel_all_of(slot.id);
                }
            }
        }
        info!(
            features = slots.iter().filter(|s| s.enabled).count(),
            "core loop started"
        );
        publish_ui(&mut slots, &mut parts, &mut sink);

        let ticker = tick(tick_interval);
        let mut last_1s = Instant::now();
        loop {
            select! {
                recv(rx) -> msg => match msg {
                    Ok(Event::Shutdown) => break,
                    Ok(ev) => dispatch(&mut slots, &mut parts, &ev),
                    Err(_) => {
                        warn!("event bus closed, stopping core loop");
                        break;
                    }
                },
                recv(ticker) -> _ => {
                    let now = Instant::now();
                    on_tick(&mut slots, &mut parts, now, &mut last_1s, tick_1s_interval);
                }
            }
            publish_ui(&mut slots, &mut parts, &mut sink);
        }

        info!("core loop stopping");
        for slot in slots.iter_mut().rev().filter(|s| s.enabled) {
            let mut cx = parts.cx(slot.id);
            slot.feature.shutdown(&mut cx);
        }
        if let Err(e) = parts.config.flush() {
            error!(error = %e, "flushing settings on shutdown failed");
        }
        if let Err(e) = parts.persist.flush() {
            error!(error = %e, "flushing state on shutdown failed");
        }
        parts.state
    }
}

fn dispatch(slots: &mut [Slot], parts: &mut Parts, ev: &Event) {
    if let Event::Platform(pe) = ev {
        parts.state.apply_platform_event(pe);
    }
    match ev {
        Event::Ui(action) => {
            if let Some(slot) = slots.iter_mut().find(|s| s.enabled && s.id == action.feature) {
                deliver(slot, parts, ev);
            } else {
                debug!(feature = %action.feature, "UI action for unknown or disabled feature dropped");
            }
        }
        Event::Timer(id) if id.is_tick() => {
            for slot in slots.iter_mut().filter(|s| s.enabled && subscribed(s, *id)) {
                deliver(slot, parts, ev);
            }
        }
        Event::Timer(id) => {
            if let Some(slot) = slots.iter_mut().find(|s| s.enabled && s.id == id.owner) {
                deliver(slot, parts, ev);
            }
        }
        Event::Hotkey { .. } => {
            for slot in slots.iter_mut().filter(|s| s.enabled) {
                if deliver(slot, parts, ev) {
                    break;
                }
            }
        }
        _ => {
            for slot in slots.iter_mut().filter(|s| s.enabled) {
                deliver(slot, parts, ev);
            }
        }
    }
}

/// Returns `true` if the feature handled the event.
fn deliver(slot: &mut Slot, parts: &mut Parts, ev: &Event) -> bool {
    let mut cx = parts.cx(slot.id);
    slot.feature.on_event(ev, &mut cx).is_yes()
}

fn subscribed(slot: &Slot, tick: TimerId) -> bool {
    (tick == TimerId::TICK_50 && slot.subs.tick50) || (tick == TimerId::TICK_1S && slot.subs.tick1s)
}

fn on_tick(slots: &mut [Slot], parts: &mut Parts, now: Instant, last_1s: &mut Instant, tick_1s: Duration) {
    for id in parts.timers.poll(now) {
        dispatch(slots, parts, &Event::Timer(id));
    }
    dispatch(slots, parts, &Event::Timer(TimerId::TICK_50));
    if now.duration_since(*last_1s) >= tick_1s {
        *last_1s = now;
        dispatch(slots, parts, &Event::Timer(TimerId::TICK_1S));
    }
    parts.ui.mark_continuous_dirty();
}

fn publish_ui(slots: &mut [Slot], parts: &mut Parts, sink: &mut Option<Box<dyn UiSink>>) {
    if !parts.ui.any_dirty() {
        return;
    }
    for id in parts.ui.take_dirty() {
        let Some(slot) = slots.iter().find(|s| s.enabled && s.id == id) else {
            continue;
        };
        let Some(sink) = sink.as_mut() else { continue };
        let mut frame = UiFrame::new(id);
        let cx = UiCx {
            state: &parts.state,
            config: &parts.config,
            feature: id,
        };
        slot.feature.ui(&cx, &mut frame);
        sink.publish(id, frame.into_panels());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::Scope;
    use crate::event::{GameWindowInfo, Handled, HotkeyId, HotkeyPhase, LogLine, PlatformEvent, UiAction};
    use crate::feature::PanelId;
    use crate::job::JobRuntime;
    use crate::paths::{GameVersion, Paths};
    use crate::platform_api::NullPlatform;
    use serde::{Deserialize, Serialize};
    use std::sync::Mutex;

    #[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq)]
    #[serde(default)]
    struct Counter {
        shutdowns: u32,
    }
    impl crate::config::Settings for Counter {
        const MODULE: &'static str = "counter";
        const SCOPE: Scope = Scope::Common;
    }

    /// What a [`Probe`] feature saw.
    #[derive(Debug, Default)]
    struct Seen {
        order: Vec<String>,
        events: Vec<String>,
        ticks50: u32,
        ticks1s: u32,
        timers: Vec<TimerId>,
        focus_state_at_event: Vec<bool>,
        job_results: Vec<i32>,
    }

    struct Probe {
        id: FeatureId,
        seen: Arc<Mutex<Seen>>,
        handles_hotkeys: bool,
        subscribe: (bool, bool),
        init_error: bool,
        stop_after_timer: bool,
    }

    impl Probe {
        fn new(id: &'static str, seen: &Arc<Mutex<Seen>>) -> Self {
            Self {
                id: FeatureId(id),
                seen: Arc::clone(seen),
                handles_hotkeys: false,
                subscribe: (false, false),
                init_error: false,
                stop_after_timer: false,
            }
        }
        fn note(&self, what: &str) {
            self.seen
                .lock()
                .unwrap()
                .order
                .push(format!("{}:{what}", self.id));
        }
    }

    impl Feature for Probe {
        fn id(&self) -> FeatureId {
            self.id
        }
        fn init(&mut self, cx: &mut InitCx<'_>) -> anyhow::Result<()> {
            self.note("init");
            if self.subscribe.0 {
                cx.subscribe_tick50();
            }
            if self.subscribe.1 {
                cx.subscribe_tick1s();
            }
            if self.stop_after_timer {
                cx.once_ms(1, 30);
            }
            if self.init_error {
                anyhow::bail!("boom");
            }
            Ok(())
        }
        fn on_event(&mut self, ev: &Event, cx: &mut Cx<'_>) -> Handled {
            let mut seen = self.seen.lock().unwrap();
            match ev {
                Event::Timer(id) if *id == TimerId::TICK_50 => seen.ticks50 += 1,
                Event::Timer(id) if *id == TimerId::TICK_1S => seen.ticks1s += 1,
                Event::Timer(id) => {
                    seen.timers.push(*id);
                    if self.stop_after_timer {
                        cx.send(Event::Shutdown);
                    }
                }
                Event::JobDone(_, r) => {
                    if let Some(v) = r.downcast_ref::<i32>() {
                        seen.job_results.push(*v);
                    }
                }
                Event::Hotkey { id, phase } => {
                    seen.events
                        .push(format!("{}:hotkey {} {:?}", self.id, id.0, phase));
                    if self.handles_hotkeys {
                        return Handled::Yes;
                    }
                }
                Event::Platform(_) => {
                    seen.focus_state_at_event.push(cx.state.game_focused);
                    seen.events.push(format!("{}:platform", self.id));
                }
                Event::Log(l) => seen.events.push(format!("{}:log {}", self.id, l.raw)),
                Event::Ui(a) => seen
                    .events
                    .push(format!("{}:ui {:?}", self.id, a.downcast_ref::<u8>())),
                Event::ConfigChanged(m) => seen.events.push(format!("{}:config {m}", self.id)),
                Event::Shutdown => {}
            }
            Handled::No
        }
        fn shutdown(&mut self, cx: &mut Cx<'_>) {
            self.note("shutdown");
            cx.config.update::<Counter, _>(|c| c.shutdowns += 1);
        }
    }

    struct Harness {
        tx: Sender<Event>,
        deps: CoreDeps,
        _rt: JobRuntime,
        _dir: tempfile::TempDir,
    }

    fn harness() -> Harness {
        let dir = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(dir.path(), dir.path().join("assets"));
        let (tx, rx) = crossbeam_channel::unbounded();
        let rt = JobRuntime::new(1).unwrap();
        let deps = CoreDeps {
            config: Arc::new(ConfigStore::with_debounce(
                paths.clone(),
                GameVersion::Poe1,
                Duration::from_secs(60),
            )),
            persist: Arc::new(StateStore::with_debounce(
                &paths,
                GameVersion::Poe1,
                Duration::from_secs(60),
            )),
            platform: Arc::new(NullPlatform),
            jobs: rt.spawner(tx.clone()),
            bus: tx.clone(),
            rx,
            state: AppState::new(GameVersion::Poe1),
        };
        Harness {
            tx,
            deps,
            _rt: rt,
            _dir: dir,
        }
    }

    fn run_with(
        h: Harness,
        features: Vec<Box<dyn Feature>>,
    ) -> (AppState, Arc<ConfigStore>, tempfile::TempDir, JobRuntime) {
        let config = Arc::clone(&h.deps.config);
        let state = CoreLoop::new(h.deps)
            .with_tick_intervals(Duration::from_millis(10), Duration::from_millis(60))
            .run(features);
        (state, config, h._dir, h._rt)
    }

    fn info() -> GameWindowInfo {
        GameWindowInfo {
            pid: 1,
            title: "t".into(),
            wm_class: "c".into(),
            version: GameVersion::Poe2,
            exe_path: None,
        }
    }

    #[test]
    fn fake_feature_counts_events_and_shutdown_flushes_config() {
        let h = harness();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let a = Probe::new("a", &seen);
        let b = Probe::new("b", &seen);

        h.tx.send(Event::Log(LogLine::new("hello"))).unwrap();
        h.tx.send(Event::ConfigChanged("hotkeys")).unwrap();
        h.tx.send(Event::Platform(PlatformEvent::FocusChanged(true)))
            .unwrap();
        h.tx.send(Event::Shutdown).unwrap();
        // events after Shutdown are never delivered
        h.tx.send(Event::Log(LogLine::new("too late"))).unwrap();

        let (state, config, _dir, _rt) = run_with(h, vec![Box::new(a), Box::new(b)]);
        let seen = seen.lock().unwrap();

        // every feature saw every broadcast event, in order
        for f in ["a", "b"] {
            let mine: Vec<_> = seen
                .events
                .iter()
                .filter(|e| e.starts_with(&format!("{f}:")))
                .cloned()
                .collect();
            assert_eq!(
                mine,
                vec![
                    format!("{f}:log hello"),
                    format!("{f}:config hotkeys"),
                    format!("{f}:platform")
                ]
            );
        }
        // core mirrored the platform event into AppState *before* features ran
        assert_eq!(seen.focus_state_at_event, vec![true, true]);
        assert!(state.game_focused);

        // init in order, shutdown in reverse order, after all events
        let lifecycle: Vec<_> = seen.order.iter().map(String::as_str).collect();
        assert_eq!(lifecycle, vec!["a:init", "b:init", "b:shutdown", "a:shutdown"]);

        // config was flushed after the shutdown hooks (both increments landed on disk)
        let file = config.file_of::<Counter>();
        assert!(file.is_file(), "{file:?} should exist");
        assert!(std::fs::read_to_string(file).unwrap().contains("shutdowns = 2"));
    }

    #[test]
    fn game_events_update_app_state() {
        let h = harness();
        h.tx.send(Event::Platform(PlatformEvent::GameAppeared { info: info() }))
            .unwrap();
        h.tx.send(Event::Shutdown).unwrap();
        let (state, ..) = run_with(h, vec![]);
        assert_eq!(state.poe_version, GameVersion::Poe2);
        assert!(state.game.is_some());
    }

    #[test]
    fn hotkeys_stop_at_the_first_handler() {
        let h = harness();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let mut first = Probe::new("first", &seen);
        first.handles_hotkeys = true;
        let second = Probe::new("second", &seen);
        h.tx.send(Event::Hotkey {
            id: HotkeyId(7),
            phase: HotkeyPhase::Press,
        })
        .unwrap();
        h.tx.send(Event::Shutdown).unwrap();
        run_with(h, vec![Box::new(first), Box::new(second)]);
        let events = &seen.lock().unwrap().events;
        assert_eq!(events, &vec!["first:hotkey 7 Press".to_string()]);
    }

    #[test]
    fn ui_actions_go_only_to_the_addressed_feature() {
        let h = harness();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let a = Probe::new("a", &seen);
        let b = Probe::new("b", &seen);
        h.tx.send(Event::Ui(UiAction::new(FeatureId("b"), 9u8))).unwrap();
        h.tx.send(Event::Ui(UiAction::new(FeatureId("nobody"), 1u8)))
            .unwrap();
        h.tx.send(Event::Shutdown).unwrap();
        run_with(h, vec![Box::new(a), Box::new(b)]);
        assert_eq!(seen.lock().unwrap().events, vec!["b:ui Some(9)".to_string()]);
    }

    #[test]
    fn timers_reach_only_their_owner_and_ticks_only_subscribers() {
        let h = harness();
        let seen_a = Arc::new(Mutex::new(Seen::default()));
        let seen_b = Arc::new(Mutex::new(Seen::default()));
        let mut a = Probe::new("a", &seen_a);
        a.stop_after_timer = true; // registers a 30 ms timer and shuts the loop down when it fires
        a.subscribe = (true, true);
        let b = Probe::new("b", &seen_b); // no subscriptions
        // `a` shuts the loop down itself when its 30 ms timer fires
        run_with(h, vec![Box::new(a), Box::new(b)]);

        let a = seen_a.lock().unwrap();
        assert_eq!(a.timers, vec![TimerId::new(FeatureId("a"), 1)]);
        assert!(a.ticks50 >= 1, "tick50 delivered to subscriber");
        let b = seen_b.lock().unwrap();
        assert!(b.timers.is_empty() && b.ticks50 == 0 && b.ticks1s == 0);
    }

    #[test]
    fn tick_1s_is_delivered_at_its_own_interval() {
        let h = harness();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let mut a = Probe::new("a", &seen);
        a.subscribe = (true, true);
        let tx = h.tx.clone();
        let handle = std::thread::spawn(move || run_with(h, vec![Box::new(a)]));
        std::thread::sleep(Duration::from_millis(400));
        tx.send(Event::Shutdown).unwrap();
        handle.join().unwrap();
        let s = seen.lock().unwrap();
        // 10 ms ticks over ~400 ms and 60 ms "1 s" ticks: far more 50ms-ticks than 1s-ticks
        assert!(s.ticks50 >= 10, "ticks50 = {}", s.ticks50);
        assert!(s.ticks1s >= 2, "ticks1s = {}", s.ticks1s);
        assert!(s.ticks1s < s.ticks50);
    }

    #[test]
    fn failing_init_disables_only_that_feature() {
        let h = harness();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let mut bad = Probe::new("bad", &seen);
        bad.init_error = true;
        bad.stop_after_timer = true; // its timer must be dropped
        let good = Probe::new("good", &seen);
        h.tx.send(Event::Log(LogLine::new("x"))).unwrap();
        h.tx.send(Event::Shutdown).unwrap();
        run_with(h, vec![Box::new(bad), Box::new(good)]);
        let s = seen.lock().unwrap();
        assert_eq!(s.events, vec!["good:log x".to_string()]);
        assert_eq!(s.order, vec!["bad:init", "good:init", "good:shutdown"]);
        assert!(s.timers.is_empty());
    }

    #[test]
    fn job_results_come_back_through_the_bus() {
        let h = harness();
        let seen = Arc::new(Mutex::new(Seen::default()));
        let a = Probe::new("a", &seen);
        let jobs = h.deps.jobs.clone();
        let tx = h.tx.clone();
        jobs.spawn_blocking(|| 42i32);
        let handle = std::thread::spawn(move || run_with(h, vec![Box::new(a)]));
        let start = Instant::now();
        while seen.lock().unwrap().job_results.is_empty() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "job result never arrived"
            );
            std::thread::sleep(Duration::from_millis(5));
        }
        tx.send(Event::Shutdown).unwrap();
        handle.join().unwrap();
        assert_eq!(seen.lock().unwrap().job_results, vec![42]);
    }

    #[test]
    fn a_closed_bus_stops_the_loop() {
        let h = harness();
        let Harness { deps, _rt, _dir, .. } = h;
        // The loop normally holds a sender itself (for features). Give it an unrelated one and a
        // receiver whose only sender is already gone.
        let (dead_tx, dead_rx) = crossbeam_channel::unbounded::<Event>();
        drop(dead_tx);
        let (other_tx, _other_rx) = crossbeam_channel::unbounded::<Event>();
        let deps = CoreDeps {
            bus: other_tx,
            rx: dead_rx,
            ..deps
        };
        let state = CoreLoop::new(deps).run(vec![]);
        assert!(!state.game_focused);
    }

    type Published = Arc<Mutex<Vec<(FeatureId, Vec<String>)>>>;
    struct CollectSink(Published);
    impl UiSink for CollectSink {
        fn publish(&mut self, feature: FeatureId, panels: Vec<UiPanel>) {
            self.0
                .lock()
                .unwrap()
                .push((feature, panels.iter().map(|p| p.id.0.to_string()).collect()));
        }
    }

    struct UiFeature {
        calls: Arc<Mutex<u32>>,
    }
    impl Feature for UiFeature {
        fn id(&self) -> FeatureId {
            FeatureId("ui")
        }
        fn init(&mut self, _: &mut InitCx<'_>) -> anyhow::Result<()> {
            Ok(())
        }
        fn on_event(&mut self, ev: &Event, cx: &mut Cx<'_>) -> Handled {
            if matches!(ev, Event::Log(_)) {
                cx.invalidate_ui();
            }
            Handled::No
        }
        fn ui(&self, _: &UiCx<'_>, out: &mut UiFrame) {
            *self.calls.lock().unwrap() += 1;
            out.panel(PanelId::new("main"), 0, false, 1u8);
        }
    }

    #[test]
    fn dirty_features_publish_ui_to_the_sink() {
        let h = harness();
        let published = Arc::new(Mutex::new(Vec::new()));
        let calls = Arc::new(Mutex::new(0));
        h.tx.send(Event::Log(LogLine::new("a"))).unwrap();
        h.tx.send(Event::Shutdown).unwrap();
        let sink = CollectSink(Arc::clone(&published));
        let feature = UiFeature {
            calls: Arc::clone(&calls),
        };
        let Harness { deps, _rt, _dir, .. } = h;
        CoreLoop::new(deps)
            .with_ui_sink(Box::new(sink))
            .with_tick_intervals(Duration::from_millis(10), Duration::from_millis(60))
            .run(vec![Box::new(feature)]);
        let published = published.lock().unwrap();
        assert!(!published.is_empty());
        assert!(
            published
                .iter()
                .all(|(f, panels)| *f == FeatureId("ui") && panels == &vec!["main".to_string()])
        );
        // once after init, plus once for the log line: ui() is not called more often than invalidated
        assert_eq!(*calls.lock().unwrap() as usize, published.len());
        assert!(published.len() >= 2);
    }
}
