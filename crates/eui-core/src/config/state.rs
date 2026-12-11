//! `state.toml`: runtime state such as window positions, restore tokens and timers (ADR-0009).

use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::{debug, error, warn};

use super::debounce::Debouncer;
use super::{ConfigError, DEFAULT_DEBOUNCE, fsio};
use crate::paths::{GameVersion, Paths};

/// One named section (`[section]`) of `state.toml`.
pub trait StateSection: Serialize + DeserializeOwned + Default + Clone + Send + 'static {
    /// The TOML table name.
    const SECTION: &'static str;
}

struct Data {
    table: toml::Table,
    dirty: bool,
    writes: usize,
}

struct Inner {
    path: PathBuf,
    data: Mutex<Data>,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, Data> {
        self.data.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn save_if_dirty(&self) -> Result<(), ConfigError> {
        let mut data = self.lock();
        if !data.dirty {
            return Ok(());
        }
        let text = toml::to_string_pretty(&data.table).map_err(|source| ConfigError::Serialize {
            module: "state".into(),
            source,
        })?;
        fsio::write_atomic(&self.path, &text)
            .map_err(|source| ConfigError::Io {
                path: self.path.clone(),
                source,
            })
            .inspect_err(|e| error!(error = %e, "saving state failed"))?;
        data.dirty = false;
        data.writes += 1;
        debug!(path = %self.path.display(), "state saved");
        Ok(())
    }
}

/// Debounced, atomically saved store for `state.toml`.
///
/// Sections the running version does not know are preserved when saving.
pub struct StateStore {
    inner: Arc<Inner>,
    debouncer: Debouncer,
}

impl StateStore {
    /// Opens (or starts empty) `<state>/<poe1|poe2>/state.toml` with the default 250 ms debounce.
    pub fn new(paths: &Paths, version: GameVersion) -> Self {
        Self::with_debounce(paths, version, DEFAULT_DEBOUNCE)
    }

    /// Like [`StateStore::new`] with a custom debounce.
    pub fn with_debounce(paths: &Paths, version: GameVersion, debounce: Duration) -> Self {
        let path = paths.state_file(version);
        let table = match fsio::read_optional(&path) {
            None => toml::Table::new(),
            Some(text) => match text.parse::<toml::Table>() {
                Ok(t) => t,
                Err(e) => {
                    fsio::quarantine(&path, &e);
                    toml::Table::new()
                }
            },
        };
        let inner = Arc::new(Inner {
            path,
            data: Mutex::new(Data {
                table,
                dirty: false,
                writes: 0,
            }),
        });
        let weak: Weak<Inner> = Arc::downgrade(&inner);
        let debouncer = Debouncer::spawn("eui-state-save", debounce, move || {
            if let Some(inner) = weak.upgrade() {
                let _ = inner.save_if_dirty();
            }
        });
        Self { inner, debouncer }
    }

    /// Returns the section, or its default if it is absent or malformed (malformed sections are
    /// logged and replaced on the next update).
    pub fn get_state<T: StateSection>(&self) -> T {
        let data = self.inner.lock();
        match data.table.get(T::SECTION) {
            None => T::default(),
            Some(v) => v.clone().try_into::<T>().unwrap_or_else(|e| {
                warn!(section = T::SECTION, error = %e, "malformed state section, using defaults");
                T::default()
            }),
        }
    }

    /// Mutates a section and schedules a debounced save.
    pub fn update_state<T: StateSection, R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let result = {
            let mut data = self.inner.lock();
            let mut section = match data.table.get(T::SECTION) {
                None => T::default(),
                Some(v) => v.clone().try_into::<T>().unwrap_or_default(),
            };
            let r = f(&mut section);
            match toml::Value::try_from(&section) {
                Ok(v) => {
                    data.table.insert(T::SECTION.to_owned(), v);
                    data.dirty = true;
                }
                Err(e) => error!(section = T::SECTION, error = %e, "cannot serialize state section"),
            }
            r
        };
        self.debouncer.poke();
        result
    }

    /// Saves now if anything changed.
    pub fn flush(&self) -> Result<(), ConfigError> {
        self.debouncer.cancel();
        self.inner.save_if_dirty()
    }

    /// Number of file writes performed so far (diagnostics and tests).
    pub fn write_count(&self) -> usize {
        self.inner.lock().writes
    }

    /// The `state.toml` path.
    pub fn path(&self) -> &std::path::Path {
        &self.inner.path
    }
}

impl Drop for StateStore {
    fn drop(&mut self) {
        if let Err(e) = self.flush() {
            warn!(error = %e, "final state flush failed");
        }
        self.debouncer.stop();
    }
}

impl std::fmt::Debug for StateStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StateStore")
            .field("path", &self.inner.path)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::fs;
    use std::time::Instant;

    #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct WindowPos {
        x: i32,
        y: i32,
    }
    impl StateSection for WindowPos {
        const SECTION: &'static str = "window_pos";
    }

    #[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
    #[serde(default)]
    struct Tokens {
        restore: Option<String>,
    }
    impl StateSection for Tokens {
        const SECTION: &'static str = "tokens";
    }

    fn open(dir: &tempfile::TempDir, ms: u64) -> StateStore {
        let paths = Paths::with_root(dir.path(), dir.path().join("assets"));
        StateStore::with_debounce(&paths, GameVersion::Poe1, Duration::from_millis(ms))
    }

    #[test]
    fn round_trip_two_sections() {
        let dir = tempfile::tempdir().unwrap();
        {
            let s = open(&dir, 20);
            assert_eq!(s.get_state::<WindowPos>(), WindowPos::default());
            s.update_state::<WindowPos, _>(|w| {
                w.x = 10;
                w.y = -4;
            });
            s.update_state::<Tokens, _>(|t| t.restore = Some("abc".into()));
            s.flush().unwrap();
        }
        let s = open(&dir, 20);
        assert_eq!(s.get_state::<WindowPos>(), WindowPos { x: 10, y: -4 });
        assert_eq!(s.get_state::<Tokens>().restore.as_deref(), Some("abc"));
        assert!(dir.path().join("state/poe1/state.toml").is_file());
    }

    #[test]
    fn debounce_coalesces_updates() {
        let dir = tempfile::tempdir().unwrap();
        let s = open(&dir, 150);
        for i in 0..10 {
            s.update_state::<WindowPos, _>(|w| w.x = i);
        }
        let start = Instant::now();
        while s.write_count() == 0 {
            assert!(start.elapsed() < Duration::from_secs(10));
            std::thread::sleep(Duration::from_millis(10));
        }
        std::thread::sleep(Duration::from_millis(450));
        assert_eq!(s.write_count(), 1);
    }

    #[test]
    fn corrupt_state_file_is_quarantined() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state/poe1");
        fs::create_dir_all(&state_dir).unwrap();
        fs::write(state_dir.join("state.toml"), "[[[nope").unwrap();
        let s = open(&dir, 20);
        assert_eq!(s.get_state::<WindowPos>(), WindowPos::default());
        let moved = fs::read_dir(&state_dir)
            .unwrap()
            .filter(|e| {
                e.as_ref()
                    .unwrap()
                    .file_name()
                    .to_string_lossy()
                    .starts_with("state.toml.corrupt-")
            })
            .count();
        assert_eq!(moved, 1);
    }

    #[test]
    fn unknown_sections_survive_a_save() {
        let dir = tempfile::tempdir().unwrap();
        let state_dir = dir.path().join("state/poe1");
        fs::create_dir_all(&state_dir).unwrap();
        fs::write(state_dir.join("state.toml"), "[from_the_future]\nanswer = 42\n").unwrap();
        let s = open(&dir, 20);
        s.update_state::<WindowPos, _>(|w| w.x = 1);
        s.flush().unwrap();
        let text = fs::read_to_string(state_dir.join("state.toml")).unwrap();
        assert!(text.contains("answer = 42"), "{text}");
        assert!(text.contains("[window_pos]"), "{text}");
    }

    #[test]
    fn flush_without_changes_does_not_write() {
        let dir = tempfile::tempdir().unwrap();
        let s = open(&dir, 20);
        s.flush().unwrap();
        assert_eq!(s.write_count(), 0);
        assert!(!s.path().exists());
    }

    #[test]
    fn drop_flushes() {
        let dir = tempfile::tempdir().unwrap();
        {
            let s = open(&dir, 60_000);
            s.update_state::<WindowPos, _>(|w| w.y = 99);
        }
        assert_eq!(open(&dir, 20).get_state::<WindowPos>().y, 99);
    }
}
