//! The `Feature` trait and the contexts features receive (ADR-0010).

use std::any::Any;
use std::borrow::Cow;
use std::collections::BTreeSet;
use std::ops::{Deref, DerefMut};
use std::sync::Arc;

use crossbeam_channel::Sender;

use crate::config::{ConfigStore, StateStore};
use crate::event::{Event, FeatureId, Handled, TimerId};
use crate::job::JobSpawner;
use crate::platform_api::PlatformHandles;
use crate::state::AppState;
use crate::timer::Timers;

/// Identifies one UI panel of a feature (`"main"`, `"settings"`, `"timer"` ...).
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct PanelId(pub Cow<'static, str>);

impl PanelId {
    /// A panel id from a static string.
    pub const fn new(id: &'static str) -> Self {
        Self(Cow::Borrowed(id))
    }
}

/// One panel's retained UI description, produced by [`Feature::ui`].
///
/// `eui-core` does not know egui. `draw` is a type-erased handle: the UI layer (`eui-ui` /
/// `eui-overlay`) defines the concrete closure type (for example
/// `Arc<dyn Fn(&egui::Context, &GameSpace) + Send + Sync>`) and recovers it with
/// [`UiPanel::draw_as`].
#[derive(Clone)]
pub struct UiPanel {
    /// Panel identity, unique within the feature.
    pub id: PanelId,
    /// Stacking order, higher is on top.
    pub z: i32,
    /// `true` if the panel takes mouse input (part of the overlay's input region).
    pub interactive: bool,
    /// The type-erased draw closure (an immutable snapshot of what to draw).
    pub draw: Arc<dyn Any + Send + Sync>,
}

impl UiPanel {
    /// Borrows the draw closure if it is a `T`.
    pub fn draw_as<T: Any>(&self) -> Option<&T> {
        self.draw.downcast_ref::<T>()
    }
}

impl std::fmt::Debug for UiPanel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("UiPanel")
            .field("id", &self.id)
            .field("z", &self.z)
            .field("interactive", &self.interactive)
            .finish_non_exhaustive()
    }
}

/// Collects the panels a feature publishes in [`Feature::ui`]. A panel absent from a later
/// frame is removed by the UI layer.
#[derive(Debug)]
pub struct UiFrame {
    feature: FeatureId,
    panels: Vec<UiPanel>,
}

impl UiFrame {
    /// An empty frame for `feature`.
    pub fn new(feature: FeatureId) -> Self {
        Self {
            feature,
            panels: Vec::new(),
        }
    }

    /// The feature this frame belongs to.
    pub fn feature(&self) -> FeatureId {
        self.feature
    }

    /// Publishes a panel; `draw` is the UI layer's closure type (see [`UiPanel`]).
    pub fn panel<T: Any + Send + Sync>(&mut self, id: PanelId, z: i32, interactive: bool, draw: T) {
        self.panels.push(UiPanel {
            id,
            z,
            interactive,
            draw: Arc::new(draw),
        });
    }

    /// The panels published so far.
    pub fn panels(&self) -> &[UiPanel] {
        &self.panels
    }

    /// Consumes the frame, returning its panels.
    pub fn into_panels(self) -> Vec<UiPanel> {
        self.panels
    }
}

/// Read-only context for [`Feature::ui`].
pub struct UiCx<'a> {
    /// Shared application state.
    pub state: &'a AppState,
    /// Settings.
    pub config: &'a ConfigStore,
    /// The feature being asked for UI.
    pub feature: FeatureId,
}

/// A page in the settings menu, contributed by [`Feature::settings_ui`]. Type-erased like [`UiPanel`];
/// the settings shell (T10) defines the concrete page type.
#[derive(Clone)]
pub struct SettingsPage {
    /// i18n key of the page title / section name.
    pub title_key: &'static str,
    /// The page body, defined by the settings shell.
    pub body: Arc<dyn Any + Send + Sync>,
}

impl std::fmt::Debug for SettingsPage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsPage")
            .field("title_key", &self.title_key)
            .finish_non_exhaustive()
    }
}

/// Tracks which features need their UI rebuilt. Features call [`Cx::invalidate_ui`]; the core
/// loop calls [`Feature::ui`] for dirty features (and every tick for continuous ones) and hands
/// the panels to the UI layer.
#[derive(Debug, Default)]
pub struct UiInvalidation {
    dirty: BTreeSet<FeatureId>,
    continuous: BTreeSet<FeatureId>,
}

impl UiInvalidation {
    /// Marks a feature's UI as changed.
    pub fn invalidate(&mut self, feature: FeatureId) {
        self.dirty.insert(feature);
    }

    /// Asks for the UI to be rebuilt on every tick (clone-frames, timers ...) or stops doing so.
    pub fn set_continuous(&mut self, feature: FeatureId, on: bool) {
        if on {
            self.continuous.insert(feature);
        } else {
            self.continuous.remove(&feature);
        }
    }

    /// `true` if the feature requested continuous redraw.
    pub fn is_continuous(&self, feature: FeatureId) -> bool {
        self.continuous.contains(&feature)
    }

    /// `true` if any feature is dirty.
    pub fn any_dirty(&self) -> bool {
        !self.dirty.is_empty()
    }

    /// Marks every continuous feature dirty (called once per tick).
    pub fn mark_continuous_dirty(&mut self) {
        self.dirty.extend(self.continuous.iter().copied());
    }

    /// Takes the dirty set (in feature-id order).
    pub fn take_dirty(&mut self) -> Vec<FeatureId> {
        std::mem::take(&mut self.dirty).into_iter().collect()
    }
}

/// What a feature can reach while handling an event. Plain references, so tests can build one
/// from fakes (see [`crate::testing::Harness`]).
pub struct Cx<'a> {
    /// Settings (debounced, atomic saves).
    pub config: &'a ConfigStore,
    /// Runtime state (`state.toml`): window positions, restore tokens ...
    pub persist: &'a StateStore,
    /// Shared application state.
    pub state: &'a mut AppState,
    /// Timers (`SetTimer`).
    pub timers: &'a mut Timers,
    /// Background jobs.
    pub jobs: &'a JobSpawner,
    /// The event bus, for posting events to the core loop (including to other features).
    pub bus: &'a Sender<Event>,
    /// UI invalidation.
    pub ui: &'a mut UiInvalidation,
    /// Platform services (injector, clipboard, opener ...).
    pub platform: &'a dyn PlatformHandles,
    /// The feature this context was created for.
    pub feature: FeatureId,
}

impl Cx<'_> {
    /// Posts an event to the core loop. Returns `false` if the loop has stopped.
    pub fn send(&self, ev: Event) -> bool {
        self.bus.send(ev).is_ok()
    }

    /// Marks this feature's UI as changed.
    pub fn invalidate_ui(&mut self) {
        self.ui.invalidate(self.feature);
    }

    /// A timer id owned by this feature.
    pub fn timer_id(&self, n: u32) -> TimerId {
        TimerId::new(self.feature, n)
    }

    /// Starts (or restarts) this feature's periodic timer `n`. Port of `SetTimer, label, <ms>`.
    pub fn every_ms(&mut self, n: u32, ms: u64) -> TimerId {
        let id = self.timer_id(n);
        self.timers.every_ms(id, ms);
        id
    }

    /// Starts (or restarts) this feature's one-shot timer `n`. Port of `SetTimer, label, -<ms>`.
    pub fn once_ms(&mut self, n: u32, ms: u64) -> TimerId {
        let id = self.timer_id(n);
        self.timers.once_ms(id, ms);
        id
    }

    /// Stops this feature's timer `n`. Port of `SetTimer, label, Off`.
    pub fn cancel_timer(&mut self, n: u32) -> bool {
        let id = self.timer_id(n);
        self.timers.cancel(id)
    }
}

/// Which core ticks a feature wants (ADR-0010: "ticks are only delivered to features that subscribed").
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Subscriptions {
    /// Wants `Event::Timer(TimerId::TICK_50)`.
    pub tick50: bool,
    /// Wants `Event::Timer(TimerId::TICK_1S)`.
    pub tick1s: bool,
}

/// The context passed to [`Feature::init`]: everything in [`Cx`] plus subscriptions.
pub struct InitCx<'a> {
    cx: Cx<'a>,
    subs: &'a mut Subscriptions,
}

impl<'a> InitCx<'a> {
    /// Creates an init context.
    pub fn new(cx: Cx<'a>, subs: &'a mut Subscriptions) -> Self {
        Self { cx, subs }
    }

    /// Subscribe to the 50 ms tick (port of `Loop_main`).
    pub fn subscribe_tick50(&mut self) {
        self.subs.tick50 = true;
    }

    /// Subscribe to the 1 s tick (port of `Loop` / `Log_Loop`).
    pub fn subscribe_tick1s(&mut self) {
        self.subs.tick1s = true;
    }
}

impl<'a> Deref for InitCx<'a> {
    type Target = Cx<'a>;
    fn deref(&self) -> &Cx<'a> {
        &self.cx
    }
}

impl<'a> DerefMut for InitCx<'a> {
    fn deref_mut(&mut self) -> &mut Cx<'a> {
        &mut self.cx
    }
}

/// A unit of functionality (one AHK module), owned and driven by the core loop (ADR-0010).
pub trait Feature: Send {
    /// Stable identifier, also the owner of this feature's timers and UI panels.
    fn id(&self) -> FeatureId;

    /// Loads settings, registers timers and tick subscriptions. An error disables the feature
    /// (logged), the rest of the application keeps running.
    fn init(&mut self, cx: &mut InitCx<'_>) -> anyhow::Result<()>;

    /// Handles an event. See `Event` for routing: hotkeys stop at the first feature returning
    /// [`Handled::Yes`], timers go to their owner, UI actions to the addressed feature, everything
    /// else is offered to every feature.
    fn on_event(&mut self, ev: &Event, cx: &mut Cx<'_>) -> Handled;

    /// Publishes UI panels. Called on the core thread when the feature invalidated its UI.
    fn ui(&self, _cx: &UiCx<'_>, _out: &mut UiFrame) {}

    /// The feature's page in the settings menu, if it has one.
    fn settings_ui(&self) -> Option<SettingsPage> {
        None
    }

    /// Persists state on exit (port of the AHK `Exit()` subroutine). Config and state stores are
    /// flushed by the core loop afterwards.
    fn shutdown(&mut self, _cx: &mut Cx<'_>) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    const F: FeatureId = FeatureId("f");
    const G: FeatureId = FeatureId("g");

    #[test]
    fn invalidation_tracks_dirty_and_continuous() {
        let mut ui = UiInvalidation::default();
        assert!(!ui.any_dirty());
        ui.invalidate(G);
        ui.invalidate(F);
        ui.invalidate(F);
        assert!(ui.any_dirty());
        assert_eq!(ui.take_dirty(), vec![F, G]);
        assert!(!ui.any_dirty());

        ui.set_continuous(F, true);
        assert!(ui.is_continuous(F));
        ui.mark_continuous_dirty();
        assert_eq!(ui.take_dirty(), vec![F]);
        ui.set_continuous(F, false);
        ui.mark_continuous_dirty();
        assert!(ui.take_dirty().is_empty());
    }

    #[test]
    fn frame_collects_panels_and_type_erased_draw_roundtrips() {
        type Draw = Arc<dyn Fn(i32) -> i32 + Send + Sync>;
        let mut frame = UiFrame::new(F);
        let draw: Draw = Arc::new(|x| x + 1);
        frame.panel(PanelId::new("main"), 5, true, draw);
        frame.panel(PanelId::new("tip"), 9, false, 123u8);
        assert_eq!(frame.feature(), F);
        let panels = frame.into_panels();
        assert_eq!(panels.len(), 2);
        assert_eq!(panels[0].id, PanelId::new("main"));
        assert!(panels[0].interactive && !panels[1].interactive);
        let f = panels[0].draw_as::<Draw>().expect("closure type recovered");
        assert_eq!(f(41), 42);
        assert!(panels[0].draw_as::<u8>().is_none());
        assert_eq!(panels[1].draw_as::<u8>(), Some(&123));
    }

    #[test]
    fn subscriptions_default_to_none() {
        assert_eq!(
            Subscriptions::default(),
            Subscriptions {
                tick50: false,
                tick1s: false
            }
        );
    }
}
