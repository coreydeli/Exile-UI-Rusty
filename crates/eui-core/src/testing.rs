//! A harness for unit-testing features with fakes (ADR-0010: "drive `on_event` with synthetic events").
//!
//! ```no_run
//! # use eui_core::testing::Harness;
//! # use eui_core::{Paths, GameVersion, Event, LogLine, Feature};
//! # fn demo(mut feature: impl Feature, paths: Paths) {
//! let mut h = Harness::new(paths, GameVersion::Poe1);
//! h.init(&mut feature).unwrap();
//! h.send(&mut feature, &Event::Log(LogLine::new("...")));
//! let posted = h.drain_bus(); // events the feature posted via `cx.send`
//! # }
//! ```

use crossbeam_channel::{Receiver, Sender};

use crate::config::{ConfigStore, StateStore};
use crate::event::{Event, FeatureId, Handled};
use crate::feature::{Cx, Feature, InitCx, Subscriptions, UiInvalidation};
use crate::job::{JobRuntime, JobSpawner};
use crate::paths::{GameVersion, Paths};
use crate::platform_api::{NullPlatform, PlatformHandles};
use crate::state::AppState;
use crate::timer::Timers;

/// Owns everything a [`Cx`] borrows. Fields are public so tests can inspect and preload them.
pub struct Harness {
    /// Settings store backed by the given paths.
    pub config: ConfigStore,
    /// State store backed by the given paths.
    pub persist: StateStore,
    /// Shared application state.
    pub state: AppState,
    /// Timers a feature registered.
    pub timers: Timers,
    /// UI invalidation requests.
    pub ui: UiInvalidation,
    /// Platform fakes (defaults to [`NullPlatform`]).
    pub platform: Box<dyn PlatformHandles>,
    /// Job spawner posting to [`Harness::rx`].
    pub jobs: JobSpawner,
    /// Sender side of the bus.
    pub bus: Sender<Event>,
    /// Receiver side of the bus: what the feature (or its jobs) posted.
    pub rx: Receiver<Event>,
    /// Keeps the job runtime alive.
    _runtime: JobRuntime,
}

impl Harness {
    /// A harness with a [`NullPlatform`]. Use a temp directory for `paths`.
    pub fn new(paths: Paths, version: GameVersion) -> Self {
        let (bus, rx) = crossbeam_channel::unbounded();
        let runtime = JobRuntime::new(1).expect("tokio runtime starts");
        Self {
            persist: StateStore::new(&paths, version),
            config: ConfigStore::new(paths, version),
            state: AppState::new(version),
            timers: Timers::new(),
            ui: UiInvalidation::default(),
            platform: Box::new(NullPlatform),
            jobs: runtime.spawner(bus.clone()),
            bus,
            rx,
            _runtime: runtime,
        }
    }

    /// Replaces the platform fakes.
    #[must_use]
    pub fn with_platform(mut self, platform: impl PlatformHandles + 'static) -> Self {
        self.platform = Box::new(platform);
        self
    }

    /// A context for `feature`.
    pub fn cx(&mut self, feature: FeatureId) -> Cx<'_> {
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

    /// Runs `feature.init` and returns the tick subscriptions it asked for.
    pub fn init(&mut self, feature: &mut dyn Feature) -> anyhow::Result<Subscriptions> {
        let mut subs = Subscriptions::default();
        let id = feature.id();
        let mut icx = InitCx::new(self.cx(id), &mut subs);
        feature.init(&mut icx)?;
        Ok(subs)
    }

    /// Delivers one event to `feature`.
    pub fn send(&mut self, feature: &mut dyn Feature, ev: &Event) -> Handled {
        if let Event::Platform(pe) = ev {
            self.state.apply_platform_event(pe);
        }
        let id = feature.id();
        let mut cx = self.cx(id);
        feature.on_event(ev, &mut cx)
    }

    /// Runs `feature.shutdown`.
    pub fn shutdown(&mut self, feature: &mut dyn Feature) {
        let id = feature.id();
        let mut cx = self.cx(id);
        feature.shutdown(&mut cx);
    }

    /// Takes every event currently on the bus.
    pub fn drain_bus(&self) -> Vec<Event> {
        self.rx.try_iter().collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::event::{LogLine, TimerId};

    struct Echo {
        logs: Vec<String>,
    }
    impl Feature for Echo {
        fn id(&self) -> FeatureId {
            FeatureId("echo")
        }
        fn init(&mut self, cx: &mut InitCx<'_>) -> anyhow::Result<()> {
            cx.subscribe_tick1s();
            cx.once_ms(1, 5000);
            Ok(())
        }
        fn on_event(&mut self, ev: &Event, cx: &mut Cx<'_>) -> Handled {
            if let Event::Log(l) = ev {
                self.logs.push(l.raw.clone());
                cx.send(Event::ConfigChanged("echo"));
                cx.invalidate_ui();
                return Handled::Yes;
            }
            Handled::No
        }
    }

    #[test]
    fn harness_drives_a_feature() {
        let dir = tempfile::tempdir().unwrap();
        let mut h = Harness::new(
            Paths::with_root(dir.path(), dir.path().join("a")),
            GameVersion::Poe2,
        );
        let mut f = Echo { logs: vec![] };

        let subs = h.init(&mut f).unwrap();
        assert!(subs.tick1s && !subs.tick50);
        assert!(h.timers.is_active(TimerId::new(FeatureId("echo"), 1)));

        assert_eq!(h.send(&mut f, &Event::Log(LogLine::new("hi"))), Handled::Yes);
        assert_eq!(h.send(&mut f, &Event::Shutdown), Handled::No);
        assert_eq!(f.logs, vec!["hi"]);
        assert!(h.ui.any_dirty());
        let posted = h.drain_bus();
        assert!(matches!(posted.as_slice(), [Event::ConfigChanged("echo")]));
        assert!(h.drain_bus().is_empty());
        assert_eq!(h.state.poe_version, GameVersion::Poe2);
        h.shutdown(&mut f);
    }
}
