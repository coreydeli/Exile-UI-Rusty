//! Settings persistence (ADR-0009): one TOML file per settings module, debounced atomic saves.
//!
//! * [`Settings`]: implemented by one serde struct per module (AHK `ini` file/section).
//! * [`ConfigStore`]: typed, cached access (`get`, `update`) with a 250 ms debounced background save.
//! * [`StateStore`]: the same mechanism for the runtime `state.toml` (window positions, timers ...).

mod debounce;
mod fsio;
mod state;

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, Weak};
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use tracing::{debug, error, warn};

use crate::paths::{GameVersion, Paths};
use debounce::Debouncer;

pub use state::{StateSection, StateStore};

/// Default save debounce (ADR-0009).
pub const DEFAULT_DEBOUNCE: Duration = Duration::from_millis(250);

/// Which directory a settings module lives in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// `<config>/common/`: settings AHK keeps in `ini\config.ini` regardless of game version.
    Common,
    /// `<config>/poe1/` or `<config>/poe2/`: AHK `ini\` / `ini 2\`.
    PerGame,
}

/// A settings module: one serde struct per AHK `.ini` file (ADR-0009).
///
/// Implementations should use `#[serde(default)]` on the struct, have a `Default` that reproduces
/// the AHK defaults, and document each field with its AHK ini provenance.
pub trait Settings: Serialize + DeserializeOwned + Default + Clone + Send + 'static {
    /// File stem, e.g. `"hotkeys"` gives `<config>/<scope>/hotkeys.toml`.
    const MODULE: &'static str;
    /// Whether the file is shared between games or per game version.
    const SCOPE: Scope;
}

/// Errors from saving settings or state.
#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    /// A file could not be written.
    #[error("cannot write {}: {source}", path.display())]
    Io {
        /// The file that could not be written.
        path: PathBuf,
        /// Underlying I/O error.
        source: std::io::Error,
    },
    /// A value could not be turned into TOML.
    #[error("cannot serialize `{module}`: {source}")]
    Serialize {
        /// Settings module or state section.
        module: String,
        /// Underlying TOML error.
        source: toml::ser::Error,
    },
}

type SerializeFn = fn(&(dyn Any + Send)) -> Result<String, ConfigError>;

struct Entry {
    module: &'static str,
    path: PathBuf,
    value: Box<dyn Any + Send>,
    serialize: SerializeFn,
    dirty: bool,
}

fn serialize_entry<T: Settings>(value: &(dyn Any + Send)) -> Result<String, ConfigError> {
    let value = value.downcast_ref::<T>().expect("entry type is keyed by TypeId");
    toml::to_string_pretty(value).map_err(|source| ConfigError::Serialize {
        module: T::MODULE.to_owned(),
        source,
    })
}

struct Inner {
    paths: Paths,
    version: GameVersion,
    entries: Mutex<HashMap<TypeId, Entry>>,
    writes: AtomicUsize,
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, HashMap<TypeId, Entry>> {
        self.entries.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Writes every dirty entry. Entries that fail stay dirty so a later save retries them.
    fn save_dirty(&self) -> Result<(), ConfigError> {
        let mut first_err = None;
        let mut entries = self.lock();
        for entry in entries.values_mut().filter(|e| e.dirty) {
            let result = (entry.serialize)(entry.value.as_ref()).and_then(|text| {
                fsio::write_atomic(&entry.path, &text).map_err(|source| ConfigError::Io {
                    path: entry.path.clone(),
                    source,
                })
            });
            match result {
                Ok(()) => {
                    entry.dirty = false;
                    self.writes.fetch_add(1, Ordering::SeqCst);
                    debug!(module = entry.module, path = %entry.path.display(), "settings saved");
                }
                Err(e) => {
                    error!(module = entry.module, error = %e, "saving settings failed");
                    first_err.get_or_insert(e);
                }
            }
        }
        first_err.map_or(Ok(()), Err)
    }
}

/// Typed, cached settings storage with debounced atomic saves.
///
/// Port of the AHK `IniWrite`-everywhere pattern: feature code calls
/// `store.update::<HotkeySettings>(|s| s.omnikey = ...)` and never touches files. The first access
/// to a module loads `<config>/<scope>/<module>.toml`; a missing file yields defaults, a corrupt
/// file is renamed to `<file>.corrupt-<unix_ts>` (with a `warn!`) and defaults are used.
pub struct ConfigStore {
    inner: Arc<Inner>,
    debouncer: Debouncer,
}

impl ConfigStore {
    /// Creates a store for `version` with the default 250 ms debounce.
    pub fn new(paths: Paths, version: GameVersion) -> Self {
        Self::with_debounce(paths, version, DEFAULT_DEBOUNCE)
    }

    /// Creates a store with a custom debounce (tests use a short one).
    pub fn with_debounce(paths: Paths, version: GameVersion, debounce: Duration) -> Self {
        let inner = Arc::new(Inner {
            paths,
            version,
            entries: Mutex::new(HashMap::new()),
            writes: AtomicUsize::new(0),
        });
        let weak: Weak<Inner> = Arc::downgrade(&inner);
        let debouncer = Debouncer::spawn("eui-config-save", debounce, move || {
            if let Some(inner) = weak.upgrade() {
                // Errors are logged inside; there is nobody to report to on this thread.
                let _ = inner.save_dirty();
            }
        });
        Self { inner, debouncer }
    }

    /// The game version this store's per-game settings belong to.
    pub fn game_version(&self) -> GameVersion {
        self.inner.version
    }

    /// The directory layout the store was created with.
    pub fn paths(&self) -> &Paths {
        &self.inner.paths
    }

    fn load<T: Settings>(&self) -> Entry {
        let path = self
            .inner
            .paths
            .config_file(T::SCOPE, self.inner.version, T::MODULE);
        let value = match fsio::read_optional(&path) {
            None => T::default(),
            Some(text) => match toml::from_str::<T>(&text) {
                Ok(v) => v,
                Err(e) => {
                    fsio::quarantine(&path, &e);
                    T::default()
                }
            },
        };
        Entry {
            module: T::MODULE,
            path,
            value: Box::new(value),
            serialize: serialize_entry::<T>,
            dirty: false,
        }
    }

    /// Returns a clone of the module's current settings (loading them on first use).
    pub fn get<T: Settings>(&self) -> T {
        let mut entries = self.inner.lock();
        let entry = entries
            .entry(TypeId::of::<T>())
            .or_insert_with(|| self.load::<T>());
        entry
            .value
            .downcast_ref::<T>()
            .expect("entry type is keyed by TypeId")
            .clone()
    }

    /// Mutates the module's settings and schedules a debounced save. Returns the closure's result.
    pub fn update<T: Settings, R>(&self, f: impl FnOnce(&mut T) -> R) -> R {
        let result = {
            let mut entries = self.inner.lock();
            let entry = entries
                .entry(TypeId::of::<T>())
                .or_insert_with(|| self.load::<T>());
            let value = entry
                .value
                .downcast_mut::<T>()
                .expect("entry type is keyed by TypeId");
            let r = f(value);
            entry.dirty = true;
            r
        };
        self.debouncer.poke();
        result
    }

    /// Saves every pending change immediately (call on shutdown). Returns the first error, if any;
    /// all dirty modules are attempted regardless.
    pub fn flush(&self) -> Result<(), ConfigError> {
        self.debouncer.cancel();
        self.inner.save_dirty()
    }

    /// Number of file writes performed so far (diagnostics and tests).
    pub fn write_count(&self) -> usize {
        self.inner.writes.load(Ordering::SeqCst)
    }

    /// The file a settings module is stored in.
    pub fn file_of<T: Settings>(&self) -> PathBuf {
        self.inner
            .paths
            .config_file(T::SCOPE, self.inner.version, T::MODULE)
    }
}

impl Drop for ConfigStore {
    fn drop(&mut self) {
        if let Err(e) = self.flush() {
            warn!(error = %e, "final settings flush failed");
        }
        self.debouncer.stop();
    }
}

impl std::fmt::Debug for ConfigStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConfigStore")
            .field("version", &self.inner.version)
            .finish_non_exhaustive()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde::Deserialize;
    use std::fs;
    use std::time::Instant;

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Hotkeys {
        omnikey: String,
        count: u32,
        enabled: bool,
        nested: Nested,
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
    #[serde(default)]
    struct Nested {
        values: Vec<i32>,
        label: Option<String>,
    }

    impl Default for Hotkeys {
        fn default() -> Self {
            Self {
                omnikey: "capslock".into(),
                count: 3,
                enabled: true,
                nested: Nested::default(),
            }
        }
    }

    impl Settings for Hotkeys {
        const MODULE: &'static str = "hotkeys";
        const SCOPE: Scope = Scope::PerGame;
    }

    #[derive(Debug, Clone, PartialEq, Serialize, Deserialize, Default)]
    #[serde(default)]
    struct General {
        lang: String,
    }

    impl Settings for General {
        const MODULE: &'static str = "config";
        const SCOPE: Scope = Scope::Common;
    }

    fn store(dir: &tempfile::TempDir, debounce_ms: u64) -> ConfigStore {
        let paths = Paths::with_root(dir.path(), dir.path().join("assets"));
        ConfigStore::with_debounce(paths, GameVersion::Poe2, Duration::from_millis(debounce_ms))
    }

    fn wait_until(what: &str, mut cond: impl FnMut() -> bool) {
        let start = Instant::now();
        while !cond() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "timed out waiting for {what}"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    #[test]
    fn defaults_when_no_file() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir, 20);
        assert_eq!(s.get::<Hotkeys>(), Hotkeys::default());
        // reading alone never writes
        s.flush().unwrap();
        assert_eq!(s.write_count(), 0);
        assert!(!s.file_of::<Hotkeys>().exists());
    }

    #[test]
    fn round_trip_through_disk() {
        let dir = tempfile::tempdir().unwrap();
        {
            let s = store(&dir, 20);
            s.update::<Hotkeys, _>(|h| {
                h.omnikey = "F1".into();
                h.count = 9;
                h.nested.values = vec![1, 2, 3];
                h.nested.label = Some("x".into());
            });
            s.flush().unwrap();
            assert_eq!(s.write_count(), 1);
        }
        let s2 = store(&dir, 20);
        let h = s2.get::<Hotkeys>();
        assert_eq!(h.omnikey, "F1");
        assert_eq!(h.count, 9);
        assert_eq!(
            h.nested,
            Nested {
                values: vec![1, 2, 3],
                label: Some("x".into())
            }
        );
        let path = dir.path().join("config/poe2/hotkeys.toml");
        assert_eq!(s2.file_of::<Hotkeys>(), path);
        assert!(path.is_file());
    }

    #[test]
    fn scopes_use_separate_directories() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir, 20);
        s.update::<General, _>(|g| g.lang = "german".into());
        s.update::<Hotkeys, _>(|h| h.count = 1);
        s.flush().unwrap();
        assert!(dir.path().join("config/common/config.toml").is_file());
        assert!(dir.path().join("config/poe2/hotkeys.toml").is_file());
        assert!(!dir.path().join("config/poe1/hotkeys.toml").exists());
    }

    #[test]
    fn update_returns_closure_result_and_get_sees_it() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir, 20);
        let old = s.update::<Hotkeys, _>(|h| std::mem::replace(&mut h.count, 42));
        assert_eq!(old, 3);
        assert_eq!(s.get::<Hotkeys>().count, 42);
    }

    #[test]
    fn debounce_coalesces_ten_updates_into_one_write() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir, 150);
        for i in 0..10 {
            s.update::<Hotkeys, _>(|h| h.count = i);
        }
        assert_eq!(
            s.write_count(),
            0,
            "nothing is written before the debounce elapses"
        );
        wait_until("debounced write", || s.write_count() >= 1);
        std::thread::sleep(Duration::from_millis(450));
        assert_eq!(s.write_count(), 1);
        let text = fs::read_to_string(s.file_of::<Hotkeys>()).unwrap();
        assert!(text.contains("count = 9"), "{text}");
    }

    #[test]
    fn write_is_atomic_and_leaves_no_tmp_file() {
        let dir = tempfile::tempdir().unwrap();
        let s = store(&dir, 20);
        s.update::<Hotkeys, _>(|h| h.count = 5);
        s.flush().unwrap();
        let names: Vec<String> = fs::read_dir(dir.path().join("config/poe2"))
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names, vec!["hotkeys.toml".to_string()]);
    }

    #[test]
    fn corrupt_file_is_quarantined_and_defaults_used() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_dir = dir.path().join("config/poe2");
        fs::create_dir_all(&cfg_dir).unwrap();
        let file = cfg_dir.join("hotkeys.toml");
        fs::write(&file, "omnikey = [this is not toml").unwrap();
        let s = store(&dir, 20);
        assert_eq!(s.get::<Hotkeys>(), Hotkeys::default());
        assert!(!file.exists(), "corrupt file moved away");
        let corrupt: Vec<_> = fs::read_dir(&cfg_dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .filter(|n| n.starts_with("hotkeys.toml.corrupt-"))
            .collect();
        assert_eq!(corrupt.len(), 1, "{corrupt:?}");
        let ts = corrupt[0].trim_start_matches("hotkeys.toml.corrupt-");
        assert!(ts.parse::<u64>().is_ok(), "timestamp suffix: {ts}");
        // the store keeps working and writes a fresh valid file afterwards
        s.update::<Hotkeys, _>(|h| h.count = 8);
        s.flush().unwrap();
        assert!(file.is_file());
    }

    #[test]
    fn wrong_type_counts_as_corrupt() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_dir = dir.path().join("config/poe2");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::write(cfg_dir.join("hotkeys.toml"), "count = \"many\"\n").unwrap();
        let s = store(&dir, 20);
        assert_eq!(s.get::<Hotkeys>(), Hotkeys::default());
        assert!(!cfg_dir.join("hotkeys.toml").exists());
    }

    #[test]
    fn unknown_keys_and_missing_keys_are_tolerated() {
        let dir = tempfile::tempdir().unwrap();
        let cfg_dir = dir.path().join("config/poe2");
        fs::create_dir_all(&cfg_dir).unwrap();
        fs::write(
            cfg_dir.join("hotkeys.toml"),
            "omnikey = \"F2\"\nfuture_option = 12\n[future_table]\nx = 1\n",
        )
        .unwrap();
        let s = store(&dir, 20);
        let h = s.get::<Hotkeys>();
        assert_eq!(h.omnikey, "F2");
        assert_eq!(h.count, 3, "missing keys fall back to defaults");
        assert!(
            cfg_dir.join("hotkeys.toml").is_file(),
            "tolerated file is not quarantined"
        );
    }

    #[test]
    fn drop_flushes_pending_changes() {
        let dir = tempfile::tempdir().unwrap();
        {
            let s = store(&dir, 60_000);
            s.update::<Hotkeys, _>(|h| h.count = 77);
        }
        let s = store(&dir, 20);
        assert_eq!(s.get::<Hotkeys>().count, 77);
    }

    #[test]
    fn unwritable_location_reports_error_and_stays_dirty() {
        let dir = tempfile::tempdir().unwrap();
        // A *file* where the scope directory should be makes create_dir_all fail.
        fs::create_dir_all(dir.path().join("config")).unwrap();
        fs::write(dir.path().join("config/poe2"), "in the way").unwrap();
        let s = store(&dir, 20);
        s.update::<Hotkeys, _>(|h| h.count = 1);
        assert!(matches!(s.flush(), Err(ConfigError::Io { .. })));
        assert_eq!(s.write_count(), 0);
        // free the path; a later flush succeeds because the entry stayed dirty
        fs::remove_file(dir.path().join("config/poe2")).unwrap();
        s.flush().unwrap();
        assert_eq!(s.write_count(), 1);
    }

    #[test]
    fn store_is_shareable_across_threads() {
        let dir = tempfile::tempdir().unwrap();
        let s = Arc::new(store(&dir, 20));
        let handles: Vec<_> = (0..4)
            .map(|_| {
                let s = Arc::clone(&s);
                std::thread::spawn(move || {
                    for _ in 0..25 {
                        s.update::<Hotkeys, _>(|h| h.count += 1);
                    }
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
        assert_eq!(s.get::<Hotkeys>().count, 3 + 100);
    }
}
