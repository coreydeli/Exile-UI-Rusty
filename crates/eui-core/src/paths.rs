//! Filesystem locations (ADR-0009): XDG directories for our own files, plus resolution of the
//! bundled read-only assets (`data/`, `img/`).

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use tracing::{debug, warn};

use crate::config::Scope;

/// Directory name used below every XDG base directory.
pub const APP_DIR_NAME: &str = "exile-ui-rusty";

/// System-wide assets location used by distro packages.
pub const SYSTEM_ASSETS_DIR: &str = "/usr/share/exile-ui-rusty";

/// Environment variable overriding the assets directory.
pub const ASSETS_ENV: &str = "EUI_ASSETS";

/// Which Path of Exile game is being played. Replaces AHK `vars.poe_version` (`""` / `"2"`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum GameVersion {
    /// Path of Exile 1.
    #[default]
    Poe1,
    /// Path of Exile 2.
    Poe2,
}

impl GameVersion {
    /// Name of the per-game profile directory (`poe1` / `poe2`), the counterpart of AHK `ini\` / `ini 2\`.
    pub const fn profile_dir_name(self) -> &'static str {
        match self {
            Self::Poe1 => "poe1",
            Self::Poe2 => "poe2",
        }
    }

    /// The suffix AHK appends to version-specific file names (`""` for PoE1, `" 2"` for PoE2),
    /// e.g. `maps.json` / `maps 2.json`.
    pub const fn ahk_suffix(self) -> &'static str {
        match self {
            Self::Poe1 => "",
            Self::Poe2 => " 2",
        }
    }
}

/// Errors while resolving paths.
#[derive(Debug, thiserror::Error)]
pub enum PathsError {
    /// The platform could not provide a home directory.
    #[error("cannot determine the user's home directory")]
    NoHomeDir,
    /// No directory containing the bundled `data/` and `img/` folders was found.
    #[error(
        "could not locate the bundled assets (data/ and img/); set {ASSETS_ENV} to the directory containing them"
    )]
    AssetsNotFound,
}

/// All directories the application uses. Fields are public so tests and tools can build custom layouts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// `$XDG_CONFIG_HOME/exile-ui-rusty`: holds `common/`, `poe1/`, `poe2/` settings.
    pub config_dir: PathBuf,
    /// `$XDG_STATE_HOME/exile-ui-rusty`: holds `poe1/state.toml`, `poe2/state.toml` and `log/`.
    pub state_dir: PathBuf,
    /// `$XDG_DATA_HOME/exile-ui-rusty`: user data (calibration snips, cheat sheets, logs, exports).
    pub data_dir: PathBuf,
    /// `$XDG_CACHE_HOME/exile-ui-rusty`: caches (prices, leagues).
    pub cache_dir: PathBuf,
    /// Directory of the rolling application log.
    pub log_dir: PathBuf,
    /// Root of the bundled read-only assets; contains `data/` and `img/`.
    pub assets_dir: PathBuf,
}

impl Paths {
    /// Resolves the XDG directories via the `directories` crate and locates the assets.
    ///
    /// Assets resolution order: `$EUI_ASSETS`, `<exe>/../share/exile-ui-rusty`,
    /// `/usr/share/exile-ui-rusty`, then a walk up from the current directory (dev mode).
    pub fn discover() -> Result<Self, PathsError> {
        let dirs = ProjectDirs::from("org", "", APP_DIR_NAME).ok_or(PathsError::NoHomeDir)?;
        let state_dir = dirs
            .state_dir()
            .map(Path::to_path_buf)
            .unwrap_or_else(|| dirs.data_local_dir().join("state"));
        let exe = std::env::current_exe().ok();
        let cwd = std::env::current_dir().ok();
        let env = std::env::var_os(ASSETS_ENV);
        let assets_dir = resolve_assets_dir(
            env.as_deref(),
            exe.as_deref(),
            Path::new(SYSTEM_ASSETS_DIR),
            cwd.as_deref(),
        )
        .ok_or(PathsError::AssetsNotFound)?;
        debug!(assets = %assets_dir.display(), "resolved assets directory");
        Ok(Self {
            config_dir: dirs.config_dir().to_path_buf(),
            log_dir: state_dir.join("log"),
            state_dir,
            data_dir: dirs.data_dir().to_path_buf(),
            cache_dir: dirs.cache_dir().to_path_buf(),
            assets_dir,
        })
    }

    /// Builds a layout rooted at `root` (`root/config`, `root/state`, `root/data`, `root/cache`),
    /// with the given assets directory. Intended for tests and portable setups.
    pub fn with_root(root: impl AsRef<Path>, assets_dir: impl Into<PathBuf>) -> Self {
        let root = root.as_ref();
        let state_dir = root.join("state");
        Self {
            config_dir: root.join("config"),
            log_dir: state_dir.join("log"),
            state_dir,
            data_dir: root.join("data"),
            cache_dir: root.join("cache"),
            assets_dir: assets_dir.into(),
        }
    }

    /// Creates every writable directory (config scopes, state/data profiles, cache, log).
    pub fn ensure_dirs(&self) -> std::io::Result<()> {
        for scope in [
            "common",
            GameVersion::Poe1.profile_dir_name(),
            GameVersion::Poe2.profile_dir_name(),
        ] {
            std::fs::create_dir_all(self.config_dir.join(scope))?;
        }
        for version in [GameVersion::Poe1, GameVersion::Poe2] {
            std::fs::create_dir_all(self.state_dir.join(version.profile_dir_name()))?;
            std::fs::create_dir_all(self.data_dir.join(version.profile_dir_name()))?;
        }
        std::fs::create_dir_all(&self.cache_dir)?;
        std::fs::create_dir_all(&self.log_dir)?;
        Ok(())
    }

    /// Directory for a settings scope: `<config>/common` or `<config>/poe1|poe2`.
    pub fn config_scope_dir(&self, scope: Scope, version: GameVersion) -> PathBuf {
        match scope {
            Scope::Common => self.config_dir.join("common"),
            Scope::PerGame => self.config_dir.join(version.profile_dir_name()),
        }
    }

    /// Path of a module's settings file, e.g. `<config>/poe2/hotkeys.toml`.
    pub fn config_file(&self, scope: Scope, version: GameVersion, module: &str) -> PathBuf {
        self.config_scope_dir(scope, version)
            .join(format!("{module}.toml"))
    }

    /// Path of the runtime-state file `<state>/poe1|poe2/state.toml`.
    pub fn state_file(&self, version: GameVersion) -> PathBuf {
        self.state_dir.join(version.profile_dir_name()).join("state.toml")
    }

    /// Per-game user data directory `<data>/poe1|poe2`.
    pub fn user_data_dir(&self, version: GameVersion) -> PathBuf {
        self.data_dir.join(version.profile_dir_name())
    }

    /// A path below the bundled assets, e.g. `asset("data/Resolutions.ini")`.
    pub fn asset(&self, rel: &str) -> PathBuf {
        self.assets_dir.join(rel)
    }

    /// Path of a version-specific data file in the default language directory:
    /// `data/english/<stem><ahk_suffix>.<ext>`.
    ///
    /// `versioned_asset("[leveltracker] areas", "json", Poe2)` gives
    /// `<assets>/data/english/[leveltracker] areas 2.json`.
    pub fn versioned_asset(&self, stem: &str, ext: &str, version: GameVersion) -> PathBuf {
        self.versioned_asset_in("english", stem, ext, version)
    }

    /// Like [`Paths::versioned_asset`] for an explicit language directory (`"english"`, ...)
    /// or the language-independent `"global"` directory.
    pub fn versioned_asset_in(
        &self,
        lang_or_global: &str,
        stem: &str,
        ext: &str,
        version: GameVersion,
    ) -> PathBuf {
        self.assets_dir
            .join("data")
            .join(lang_or_global)
            .join(format!("{stem}{}.{ext}", version.ahk_suffix()))
    }
}

/// Pure assets-directory resolution (see [`Paths::discover`]); all inputs are explicit so it can be tested.
pub fn resolve_assets_dir(
    env_override: Option<&OsStr>,
    exe: Option<&Path>,
    system_dir: &Path,
    cwd: Option<&Path>,
) -> Option<PathBuf> {
    if let Some(env) = env_override.filter(|v| !v.is_empty()) {
        let p = PathBuf::from(env);
        if p.is_dir() {
            return Some(p);
        }
        warn!(path = %p.display(), "{ASSETS_ENV} does not point to a directory, ignoring it");
    }
    if let Some(p) = exe
        .and_then(|e| e.parent())
        .and_then(|bin| bin.parent())
        .map(|prefix| prefix.join("share").join(APP_DIR_NAME))
        .filter(|p| p.is_dir())
    {
        return Some(p);
    }
    if system_dir.is_dir() {
        return Some(system_dir.to_path_buf());
    }
    cwd.and_then(|cwd| {
        cwd.ancestors()
            .find(|dir| dir.join("data").is_dir() && dir.join("img").is_dir())
    })
    .map(Path::to_path_buf)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn game_version_names() {
        assert_eq!(GameVersion::Poe1.profile_dir_name(), "poe1");
        assert_eq!(GameVersion::Poe2.profile_dir_name(), "poe2");
        assert_eq!(GameVersion::Poe1.ahk_suffix(), "");
        assert_eq!(GameVersion::Poe2.ahk_suffix(), " 2");
        assert_eq!(GameVersion::default(), GameVersion::Poe1);
    }

    #[test]
    fn versioned_asset_names() {
        let paths = Paths::with_root("/tmp/x", "/assets");
        assert_eq!(
            paths.versioned_asset("[leveltracker] areas", "json", GameVersion::Poe2),
            PathBuf::from("/assets/data/english/[leveltracker] areas 2.json")
        );
        assert_eq!(
            paths.versioned_asset("maps", "json", GameVersion::Poe1),
            PathBuf::from("/assets/data/english/maps.json")
        );
        assert_eq!(
            paths.versioned_asset_in("global", "x", "csv", GameVersion::Poe2),
            PathBuf::from("/assets/data/global/x 2.csv")
        );
        assert_eq!(
            paths.asset("img/GUI/tray.ico"),
            PathBuf::from("/assets/img/GUI/tray.ico")
        );
    }

    #[test]
    fn config_and_state_layout() {
        let paths = Paths::with_root("/r", "/a");
        assert_eq!(
            paths.config_file(Scope::Common, GameVersion::Poe2, "config"),
            PathBuf::from("/r/config/common/config.toml")
        );
        assert_eq!(
            paths.config_file(Scope::PerGame, GameVersion::Poe2, "hotkeys"),
            PathBuf::from("/r/config/poe2/hotkeys.toml")
        );
        assert_eq!(
            paths.state_file(GameVersion::Poe1),
            PathBuf::from("/r/state/poe1/state.toml")
        );
        assert_eq!(
            paths.user_data_dir(GameVersion::Poe2),
            PathBuf::from("/r/data/poe2")
        );
        assert_eq!(paths.log_dir, PathBuf::from("/r/state/log"));
    }

    #[test]
    fn ensure_dirs_creates_everything() {
        let tmp = tempfile::tempdir().unwrap();
        let paths = Paths::with_root(tmp.path(), tmp.path().join("assets"));
        paths.ensure_dirs().unwrap();
        for d in [
            "config/common",
            "config/poe1",
            "config/poe2",
            "state/poe1",
            "state/poe2",
            "state/log",
            "data/poe1",
            "data/poe2",
            "cache",
        ] {
            assert!(tmp.path().join(d).is_dir(), "{d}");
        }
        // idempotent
        paths.ensure_dirs().unwrap();
    }

    #[test]
    fn assets_env_override_wins() {
        let tmp = tempfile::tempdir().unwrap();
        let env = tmp.path().to_path_buf();
        let got = resolve_assets_dir(Some(env.as_os_str()), None, Path::new("/nonexistent"), None);
        assert_eq!(got, Some(env));
    }

    #[test]
    fn assets_env_ignored_when_missing() {
        let got = resolve_assets_dir(
            Some(OsStr::new("/definitely/not/here")),
            None,
            Path::new("/nonexistent"),
            None,
        );
        assert_eq!(got, None);
    }

    #[test]
    fn assets_from_exe_share_dir() {
        let tmp = tempfile::tempdir().unwrap();
        let share = tmp.path().join("share").join(APP_DIR_NAME);
        fs::create_dir_all(&share).unwrap();
        fs::create_dir_all(tmp.path().join("bin")).unwrap();
        let exe = tmp.path().join("bin").join("exile-ui");
        let got = resolve_assets_dir(None, Some(&exe), Path::new("/nonexistent"), None);
        assert_eq!(got, Some(share));
    }

    #[test]
    fn assets_system_dir_before_cwd_walk() {
        let tmp = tempfile::tempdir().unwrap();
        let sys = tmp.path().join("sys");
        fs::create_dir_all(&sys).unwrap();
        let got = resolve_assets_dir(None, None, &sys, Some(tmp.path()));
        assert_eq!(got, Some(sys));
    }

    #[test]
    fn assets_walk_up_from_cwd() {
        let tmp = tempfile::tempdir().unwrap();
        let root = tmp.path().join("repo");
        fs::create_dir_all(root.join("data")).unwrap();
        fs::create_dir_all(root.join("img")).unwrap();
        let deep = root.join("crates").join("eui-core").join("src");
        fs::create_dir_all(&deep).unwrap();
        // a sibling that only has data/ must not match
        fs::create_dir_all(root.join("crates").join("data")).unwrap();
        let got = resolve_assets_dir(None, None, Path::new("/nonexistent"), Some(&deep));
        assert_eq!(got, Some(root));
    }

    #[test]
    fn assets_walk_up_requires_both_dirs() {
        let tmp = tempfile::tempdir().unwrap();
        fs::create_dir_all(tmp.path().join("data")).unwrap();
        let got = resolve_assets_dir(None, None, Path::new("/nonexistent"), Some(tmp.path()));
        // tmp itself only has data/; ancestors of a tempdir (e.g. /tmp) will not have both either.
        assert!(got.as_deref() != Some(tmp.path()));
    }
}
