//! The event bus vocabulary (ADR-0010).

use std::any::Any;
use std::fmt;
use std::path::PathBuf;

use crate::geom::{GameGeometry, GamePoint};
use crate::paths::GameVersion;

/// Identifies a feature (`"leveltracker"`, `"maptracker"` ...). A `'static` string so ids are free to copy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FeatureId(pub &'static str);

impl fmt::Display for FeatureId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.0)
    }
}

impl FeatureId {
    /// The owner of core-generated timer ids ([`TimerId::TICK_50`], [`TimerId::TICK_1S`]).
    pub const CORE: FeatureId = FeatureId("core");
}

/// Name of a settings module (`Settings::MODULE`), carried by `Event::ConfigChanged`.
pub type ModuleId = &'static str;

/// Identifies a registered hotkey binding. Assigned by the hotkey engine in `eui-app`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct HotkeyId(pub u32);

/// Press or release of a hotkey.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum HotkeyPhase {
    /// The key went down (auto-repeat is suppressed by the engine).
    Press,
    /// The key came up.
    Release,
}

/// A timer owned by one feature. Timer events are delivered only to the owner.
///
/// `TimerId::new(FeatureId("maptracker"), 1)`: pick any `n` per feature, the owner makes ids
/// unique across features.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TimerId {
    /// The feature that receives the timer event.
    pub owner: FeatureId,
    /// Feature-local number.
    pub n: u32,
}

impl TimerId {
    /// 50 ms tick, replaces AHK `Loop_main`. Delivered to features that subscribed in `init`.
    pub const TICK_50: TimerId = TimerId {
        owner: FeatureId::CORE,
        n: 0,
    };
    /// 1 s tick, replaces AHK `Loop` / `Log_Loop`. Delivered to features that subscribed in `init`.
    pub const TICK_1S: TimerId = TimerId {
        owner: FeatureId::CORE,
        n: 1,
    };

    /// A timer id owned by `owner`.
    pub const fn new(owner: FeatureId, n: u32) -> Self {
        Self { owner, n }
    }

    /// `true` for the reserved core ticks.
    pub fn is_tick(self) -> bool {
        self == Self::TICK_50 || self == Self::TICK_1S
    }
}

/// Identifies a background job started through [`JobSpawner`](crate::job::JobSpawner).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct JobId(pub u64);

/// The type-erased result of a job, delivered with `Event::JobDone`.
///
/// Receivers use [`JobResult::downcast_ref`] with the result type they spawned the job with.
pub struct JobResult(Box<dyn Any + Send>);

impl JobResult {
    /// Wraps a value.
    pub fn new<T: Send + 'static>(value: T) -> Self {
        Self(Box::new(value))
    }

    /// Borrows the value if it is a `T`.
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.0.downcast_ref::<T>()
    }

    /// Takes the value out if it is a `T`, otherwise gives the result back.
    pub fn downcast<T: 'static>(self) -> Result<T, Self> {
        match self.0.downcast::<T>() {
            Ok(b) => Ok(*b),
            Err(b) => Err(Self(b)),
        }
    }

    /// `true` if the value is a `T`.
    pub fn is<T: 'static>(&self) -> bool {
        self.0.is::<T>()
    }
}

impl fmt::Debug for JobResult {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("JobResult(..)")
    }
}

/// A user interaction coming back from the overlay (click, edit ...), addressed to one feature (ADR-0010).
pub struct UiAction {
    /// The feature that owns the widget.
    pub feature: FeatureId,
    /// The feature's own action type, boxed.
    pub action: Box<dyn Any + Send>,
}

impl UiAction {
    /// Creates an action for `feature`.
    pub fn new<T: Send + 'static>(feature: FeatureId, action: T) -> Self {
        Self {
            feature,
            action: Box::new(action),
        }
    }

    /// Borrows the action if it is a `T`.
    pub fn downcast_ref<T: 'static>(&self) -> Option<&T> {
        self.action.downcast_ref::<T>()
    }
}

impl fmt::Debug for UiAction {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("UiAction")
            .field("feature", &self.feature)
            .finish_non_exhaustive()
    }
}

/// One line of Client.txt, as read by the log tailer.
///
/// The richer parse (`LogEvent`) lives in `eui-gamedata`; features call it on the line. Keeping the
/// event this small keeps `eui-core` independent of gamedata (ADR-0011).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LogLine {
    /// The complete line without the trailing newline.
    pub raw: String,
    /// The leading `YYYY/MM/DD HH:MM:SS` timestamp, if the tailer extracted it.
    pub ts: Option<String>,
}

impl LogLine {
    /// Creates a line without a timestamp.
    pub fn new(raw: impl Into<String>) -> Self {
        Self {
            raw: raw.into(),
            ts: None,
        }
    }
}

/// What the tracker knows about the game window when it appears.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameWindowInfo {
    /// Process id (`_NET_WM_PID`).
    pub pid: u32,
    /// Window title.
    pub title: String,
    /// `WM_CLASS`.
    pub wm_class: String,
    /// Detected game version (port of `CheckClient()`).
    pub version: GameVersion,
    /// Path of the game executable, if readable.
    pub exe_path: Option<PathBuf>,
}

/// Events from the platform layer (tracker, cursor, hotkey grabs).
#[derive(Debug, Clone, PartialEq)]
pub enum PlatformEvent {
    /// The game window appeared.
    GameAppeared {
        /// Details of the window.
        info: GameWindowInfo,
    },
    /// The game window is gone.
    GameClosed,
    /// The game window gained or lost focus.
    FocusChanged(bool),
    /// The client area moved or resized, or the output mapping changed.
    GeometryChanged(GameGeometry),
    /// More than one game client was found (AHK shows an error).
    MultipleClients,
    /// The cursor moved (only while the game is focused), in game space.
    CursorMoved(GamePoint),
    /// A hotkey grab failed because another client owns the key.
    HotkeyConflict {
        /// The binding that could not be installed.
        id: HotkeyId,
    },
}

/// Everything that flows over the bus into the core loop.
#[derive(Debug)]
pub enum Event {
    /// Platform layer events.
    Platform(PlatformEvent),
    /// A registered hotkey fired.
    Hotkey {
        /// The binding.
        id: HotkeyId,
        /// Press or release.
        phase: HotkeyPhase,
    },
    /// A new Client.txt line.
    Log(LogLine),
    /// A timer fired (or a core tick).
    Timer(TimerId),
    /// A background job finished.
    JobDone(JobId, JobResult),
    /// An interaction from the overlay.
    Ui(UiAction),
    /// A settings module changed on disk or through the settings menu.
    ConfigChanged(ModuleId),
    /// Stop the core loop.
    Shutdown,
}

/// Whether a feature consumed an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handled {
    /// Consumed: for events with first-match semantics (hotkeys) no further feature sees it.
    Yes,
    /// Not consumed.
    No,
}

impl Handled {
    /// `true` for [`Handled::Yes`].
    pub fn is_yes(self) -> bool {
        self == Handled::Yes
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn job_result_downcasts() {
        let r = JobResult::new(42u32);
        assert!(r.is::<u32>());
        assert_eq!(r.downcast_ref::<u32>(), Some(&42));
        assert_eq!(r.downcast_ref::<String>(), None);
        let r = r.downcast::<String>().unwrap_err();
        assert_eq!(r.downcast::<u32>().unwrap(), 42);
    }

    #[test]
    fn ui_action_downcasts() {
        #[derive(Debug, PartialEq)]
        struct Click(u8);
        let a = UiAction::new(FeatureId("x"), Click(3));
        assert_eq!(a.downcast_ref::<Click>(), Some(&Click(3)));
        assert_eq!(a.downcast_ref::<u8>(), None);
        assert!(format!("{a:?}").contains("UiAction"));
    }

    #[test]
    fn timer_ids_are_owner_scoped() {
        let a = TimerId::new(FeatureId("a"), 1);
        let b = TimerId::new(FeatureId("b"), 1);
        assert_ne!(a, b);
        assert!(TimerId::TICK_50.is_tick() && TimerId::TICK_1S.is_tick());
        assert!(!a.is_tick());
        assert_eq!(FeatureId("maptracker").to_string(), "maptracker");
    }

    #[test]
    fn events_are_send() {
        fn assert_send<T: Send>() {}
        assert_send::<Event>();
        assert_send::<PlatformEvent>();
    }

    #[test]
    fn log_line_helper() {
        let l = LogLine::new("2026/12/10 10:00:00 123 [INFO Client 1] hello");
        assert_eq!(l.ts, None);
        assert!(l.raw.ends_with("hello"));
        assert!(Handled::Yes.is_yes() && !Handled::No.is_yes());
    }
}
