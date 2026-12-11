//! Small traits describing the platform services features use.
//!
//! They live in `eui-core` so that `eui-platform` (and its mocks) implement them without features
//! depending on platform internals (ADR-0011). Features reach them through [`PlatformHandles`]
//! on the [`Cx`](crate::Cx).
//!
//! Anything that can take longer than a frame is **callback based** (`copy_from_game`,
//! `pick_file`): the implementation works on its own thread and invokes the callback when done.
//! Pair the callback with [`JobSpawner::completer`](crate::job::JobSpawner::completer) to turn the
//! result into an `Event::JobDone`. Nothing here may block the core thread (ADR-0010).

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use crate::keys::{KeyCode, KeySeq, ModMask, MouseButton};

/// Error returned by platform services.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PlatformApiError {
    /// The backend is not available (no `/dev/uinput`, no portal, headless test platform ...).
    #[error("platform service unavailable: {0}")]
    Unavailable(String),
    /// The backend is available but the operation failed.
    #[error("platform operation failed: {0}")]
    Failed(String),
}

/// Result alias for platform calls.
pub type ApiResult<T> = Result<T, PlatformApiError>;

/// Completion callback for asynchronous platform calls. Runs on a platform worker thread.
pub type Done<T> = Box<dyn FnOnce(ApiResult<T>) + Send + 'static>;

/// Synthetic keyboard and mouse input (ADR-0006). Port of AHK `SendInput`.
pub trait Injector: Send + Sync {
    /// Presses and holds a key (`{LControl down}`).
    fn key_down(&self, key: KeyCode) -> ApiResult<()>;
    /// Releases a key (`{LControl up}`).
    fn key_up(&self, key: KeyCode) -> ApiResult<()>;
    /// Taps a chord: every key but the last is held while the last is pressed and released.
    fn tap(&self, chord: &[KeyCode]) -> ApiResult<()>;
    /// Clicks a mouse button at the current pointer position while `mods` are held.
    fn click(&self, button: MouseButton, mods: ModMask) -> ApiResult<()>;
    /// Sends a parsed `SendInput` sequence.
    fn send(&self, seq: &KeySeq) -> ApiResult<()>;
}

/// The system clipboard (ADR-0006).
pub trait ClipboardApi: Send + Sync {
    /// Current text content, `None` if empty or not text.
    fn get_text(&self) -> ApiResult<Option<String>>;
    /// Replaces the clipboard content.
    fn set_text(&self, text: &str) -> ApiResult<()>;
    /// Empties the clipboard.
    fn clear(&self) -> ApiResult<()>;
    /// Port of `Clipboard := "" / SendInput ^{c} / ClipWait`: clears the clipboard, makes the game
    /// copy the hovered item and polls until text arrives or `timeout` passes (`Ok(None)`).
    ///
    /// Returns immediately; `done` is called from a worker thread. Never block the core thread.
    fn copy_from_game(&self, timeout: Duration, done: Done<Option<String>>);
}

/// Opens URLs and folders with the desktop's default handler. Port of AHK `Run, <url>` / `Run, explore <dir>`.
pub trait Opener: Send + Sync {
    /// Opens a URL in the default browser.
    fn open_url(&self, url: &str) -> ApiResult<()>;
    /// Opens a file or folder with the default application / file manager.
    fn open_path(&self, path: &Path) -> ApiResult<()>;
}

/// Whether a poll of a key release finished.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ReleaseState {
    /// The key is up.
    Released,
    /// Still held and the deadline has not passed.
    Pending,
    /// Still held, but the deadline passed (AHK `KeyWait, key, T<n>` with `ErrorLevel = 1`).
    TimedOut,
}

/// Physical key and button state. Port of AHK `GetKeyState(key, "P")`.
pub trait InputStateApi: Send + Sync {
    /// Whether `key` is physically held right now.
    fn is_down(&self, key: KeyCode) -> bool;

    /// Currently held modifier keys.
    fn held_modifiers(&self) -> ModMask;

    /// Non-blocking replacement for AHK `KeyWait, key, T<seconds>`: check this from a timer tick
    /// until the result is not [`ReleaseState::Pending`].
    fn wait_release_deadline(&self, key: KeyCode, deadline: Instant) -> ReleaseState {
        if !self.is_down(key) {
            ReleaseState::Released
        } else if Instant::now() >= deadline {
            ReleaseState::TimedOut
        } else {
            ReleaseState::Pending
        }
    }
}

/// A file type filter for the file chooser.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileFilter {
    /// Display name (`"Config files"`).
    pub name: String,
    /// Glob patterns (`"*.ini"`).
    pub patterns: Vec<String>,
}

/// A request to the file chooser. Port of AHK `FileSelectFile`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct FileChooserRequest {
    /// Dialog title.
    pub title: String,
    /// Allowed file types; empty means any.
    pub filters: Vec<FileFilter>,
    /// Pick a directory instead of a file.
    pub directory: bool,
    /// Folder the dialog starts in.
    pub start_dir: Option<PathBuf>,
}

/// Native file chooser (xdg-desktop-portal).
pub trait FileChooserApi: Send + Sync {
    /// Shows the dialog; `done` receives the chosen path or `None` if cancelled.
    fn pick_file(&self, request: FileChooserRequest, done: Done<Option<PathBuf>>);
}

/// Desktop notifications (D-Bus). Developer-facing and error messages only; in-game feedback uses the overlay.
pub trait NotifierApi: Send + Sync {
    /// Shows a notification.
    fn notify(&self, summary: &str, body: &str) -> ApiResult<()>;
}

/// Everything platform-specific a feature can reach. Implemented by `eui-app` (real backends) and by
/// [`NullPlatform`] / test fakes.
pub trait PlatformHandles: Send + Sync {
    /// Synthetic input.
    fn injector(&self) -> &dyn Injector;
    /// Clipboard.
    fn clipboard(&self) -> &dyn ClipboardApi;
    /// URL / folder opener.
    fn opener(&self) -> &dyn Opener;
    /// Physical key state.
    fn input_state(&self) -> &dyn InputStateApi;
    /// File chooser.
    fn file_chooser(&self) -> &dyn FileChooserApi;
    /// Notifications.
    fn notifier(&self) -> &dyn NotifierApi;
}

/// A platform whose every service reports [`PlatformApiError::Unavailable`] (and no key is down).
///
/// For headless runs and as a base for unit-test fakes.
#[derive(Debug, Default, Clone, Copy)]
pub struct NullPlatform;

fn unavailable<T>(what: &str) -> ApiResult<T> {
    Err(PlatformApiError::Unavailable(what.to_owned()))
}

impl Injector for NullPlatform {
    fn key_down(&self, _: KeyCode) -> ApiResult<()> {
        unavailable("injector")
    }
    fn key_up(&self, _: KeyCode) -> ApiResult<()> {
        unavailable("injector")
    }
    fn tap(&self, _: &[KeyCode]) -> ApiResult<()> {
        unavailable("injector")
    }
    fn click(&self, _: MouseButton, _: ModMask) -> ApiResult<()> {
        unavailable("injector")
    }
    fn send(&self, _: &KeySeq) -> ApiResult<()> {
        unavailable("injector")
    }
}

impl ClipboardApi for NullPlatform {
    fn get_text(&self) -> ApiResult<Option<String>> {
        unavailable("clipboard")
    }
    fn set_text(&self, _: &str) -> ApiResult<()> {
        unavailable("clipboard")
    }
    fn clear(&self) -> ApiResult<()> {
        unavailable("clipboard")
    }
    fn copy_from_game(&self, _: Duration, done: Done<Option<String>>) {
        done(unavailable("clipboard"));
    }
}

impl Opener for NullPlatform {
    fn open_url(&self, _: &str) -> ApiResult<()> {
        unavailable("opener")
    }
    fn open_path(&self, _: &Path) -> ApiResult<()> {
        unavailable("opener")
    }
}

impl InputStateApi for NullPlatform {
    fn is_down(&self, _: KeyCode) -> bool {
        false
    }
    fn held_modifiers(&self) -> ModMask {
        ModMask::empty()
    }
}

impl FileChooserApi for NullPlatform {
    fn pick_file(&self, _: FileChooserRequest, done: Done<Option<PathBuf>>) {
        done(unavailable("file chooser"));
    }
}

impl NotifierApi for NullPlatform {
    fn notify(&self, _: &str, _: &str) -> ApiResult<()> {
        unavailable("notifier")
    }
}

impl PlatformHandles for NullPlatform {
    fn injector(&self) -> &dyn Injector {
        self
    }
    fn clipboard(&self) -> &dyn ClipboardApi {
        self
    }
    fn opener(&self) -> &dyn Opener {
        self
    }
    fn input_state(&self) -> &dyn InputStateApi {
        self
    }
    fn file_chooser(&self) -> &dyn FileChooserApi {
        self
    }
    fn notifier(&self) -> &dyn NotifierApi {
        self
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::key;
    use std::sync::mpsc;

    #[test]
    fn null_platform_reports_unavailable() {
        let p = NullPlatform;
        assert!(matches!(
            p.injector().tap(&[key::A]),
            Err(PlatformApiError::Unavailable(_))
        ));
        assert!(matches!(
            p.clipboard().get_text(),
            Err(PlatformApiError::Unavailable(_))
        ));
        assert!(!p.input_state().is_down(key::A));
        assert_eq!(p.input_state().held_modifiers(), ModMask::empty());
        let (tx, rx) = mpsc::channel();
        p.clipboard()
            .copy_from_game(Duration::from_millis(1), Box::new(move |r| tx.send(r).unwrap()));
        assert!(matches!(
            rx.recv().unwrap(),
            Err(PlatformApiError::Unavailable(_))
        ));
    }

    struct Held(KeyCode);
    impl InputStateApi for Held {
        fn is_down(&self, key: KeyCode) -> bool {
            key == self.0
        }
        fn held_modifiers(&self) -> ModMask {
            ModMask::empty()
        }
    }

    #[test]
    fn wait_release_deadline_is_a_non_blocking_poll() {
        let s = Held(key::LCTRL);
        let now = Instant::now();
        assert_eq!(
            s.wait_release_deadline(key::A, now + Duration::from_secs(5)),
            ReleaseState::Released
        );
        assert_eq!(
            s.wait_release_deadline(key::LCTRL, now + Duration::from_secs(5)),
            ReleaseState::Pending
        );
        assert_eq!(s.wait_release_deadline(key::LCTRL, now), ReleaseState::TimedOut);
    }
}
