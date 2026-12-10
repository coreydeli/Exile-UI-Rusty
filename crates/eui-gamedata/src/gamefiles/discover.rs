//! Steam / Proton discovery (ADR-0009).

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use keyvalues_parser::{Value, Vdf};

use crate::GameVersion;

/// Steam app id of Path of Exile.
pub const POE1_APP_ID: u32 = 238_960;
/// Steam app id of Path of Exile 2.
pub const POE2_APP_ID: u32 = 2_694_490;

/// A Steam installation of one of the games.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GameInstall {
    /// Which game.
    pub version: GameVersion,
    /// The Steam library that holds the game (contains `steamapps/`).
    pub steam_library: PathBuf,
    /// `<library>/steamapps/common/Path of Exile[ 2]/`.
    pub install_dir: PathBuf,
    /// `<install>/logs/Client.txt` (or `LatestClient.txt`, whichever is newer), if one exists.
    pub client_log: Option<PathBuf>,
    /// `<library>/steamapps/compatdata/<appid>/pfx/`, if the Proton prefix exists.
    pub prefix: Option<PathBuf>,
    /// `<pfx>/drive_c/users/steamuser/Documents/My Games/Path of Exile[ 2]/`, if it exists. It holds
    /// `production_Config.ini` and the loot filters.
    pub documents_dir: Option<PathBuf>,
}

impl GameInstall {
    /// Steam app id of this install.
    pub fn app_id(&self) -> u32 {
        app_id(self.version)
    }

    /// Path of the game's `production_Config.ini` (`poe2_production_Config.ini` for PoE2) if it exists.
    pub fn config_file(&self) -> Option<PathBuf> {
        let name = match self.version {
            GameVersion::Poe1 => "production_Config.ini",
            GameVersion::Poe2 => "poe2_production_Config.ini",
        };
        let p = self.documents_dir.as_ref()?.join(name);
        p.is_file().then_some(p)
    }
}

fn app_id(v: GameVersion) -> u32 {
    match v {
        GameVersion::Poe1 => POE1_APP_ID,
        GameVersion::Poe2 => POE2_APP_ID,
    }
}

fn dir_name(v: GameVersion) -> &'static str {
    match v {
        GameVersion::Poe1 => "Path of Exile",
        GameVersion::Poe2 => "Path of Exile 2",
    }
}

/// The Steam root directories to look at, relative to `home`.
fn steam_roots(home: &Path) -> [PathBuf; 3] {
    [
        home.join(".local/share/Steam"),
        home.join(".steam/steam"),
        home.join(".var/app/com.valvesoftware.Steam/.local/share/Steam"),
    ]
}

/// Library folders listed in `steamapps/libraryfolders.vdf` of `root`, plus `root` itself.
///
/// Understands both formats Steam has written: `"1" { "path" "/x" ... }` and the legacy `"1" "/x"`.
/// A missing or unparsable file yields only `root`.
fn libraries_of(root: &Path) -> Vec<PathBuf> {
    let mut libs = vec![root.to_path_buf()];
    let Ok(text) = std::fs::read_to_string(root.join("steamapps/libraryfolders.vdf")) else {
        return libs;
    };
    let text = text.strip_prefix('\u{feff}').unwrap_or(&text);
    let vdf = match keyvalues_parser::parse(text).map(Vdf::from) {
        Ok(v) => v,
        Err(e) => {
            tracing::warn!(root = %root.display(), error = %e, "cannot parse libraryfolders.vdf");
            return libs;
        }
    };
    let Value::Obj(folders) = &vdf.value else {
        return libs;
    };
    for (key, values) in folders.iter() {
        if !key.chars().all(|c| c.is_ascii_digit()) {
            continue; // `contentstatsid` and friends
        }
        for value in values {
            let path = match value {
                Value::Str(s) => Some(s.to_string()),
                Value::Obj(o) => o
                    .get("path")
                    .and_then(|v| v.first())
                    .and_then(Value::get_str)
                    .map(str::to_owned),
            };
            if let Some(p) = path.filter(|p| !p.is_empty()) {
                libs.push(PathBuf::from(p));
            }
        }
    }
    libs
}

fn mtime(p: &Path) -> Option<SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// `<install>/logs/Client.txt` or `LatestClient.txt`, the one modified last.
fn pick_client_log(install: &Path) -> Option<PathBuf> {
    ["Client.txt", "LatestClient.txt"]
        .iter()
        .map(|n| install.join("logs").join(n))
        .filter(|p| p.is_file())
        .max_by_key(|p| mtime(p))
}

/// Finds every Steam install of PoE1/PoE2 reachable from `home` (ADR-0009 steps 1 and 2).
///
/// Roots that point at the same directory (the `~/.steam/steam` symlink) and libraries listed more
/// than once are reported once. The result is ordered PoE1 before PoE2, then by discovery order.
pub fn discover(home: &Path) -> Vec<GameInstall> {
    let mut seen_libs: HashSet<PathBuf> = HashSet::new();
    let mut libraries: Vec<PathBuf> = Vec::new();
    for root in steam_roots(home) {
        if !root.join("steamapps").is_dir() {
            continue;
        }
        for lib in libraries_of(&root) {
            let key = std::fs::canonicalize(&lib).unwrap_or_else(|_| lib.clone());
            if seen_libs.insert(key) {
                libraries.push(lib);
            }
        }
    }

    let mut installs = Vec::new();
    for version in [GameVersion::Poe1, GameVersion::Poe2] {
        for lib in &libraries {
            let install_dir = lib.join("steamapps/common").join(dir_name(version));
            if !install_dir.is_dir() {
                continue;
            }
            let pfx = lib
                .join("steamapps/compatdata")
                .join(app_id(version).to_string())
                .join("pfx");
            let prefix = pfx.is_dir().then_some(pfx);
            let documents_dir = prefix
                .as_ref()
                .map(|p| {
                    p.join("drive_c/users/steamuser/Documents/My Games")
                        .join(dir_name(version))
                })
                .filter(|d| d.is_dir());
            installs.push(GameInstall {
                version,
                steam_library: lib.clone(),
                client_log: pick_client_log(&install_dir),
                install_dir,
                prefix,
                documents_dir,
            });
        }
    }
    installs
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use tempfile::TempDir;

    fn mkdir(p: &Path) {
        fs::create_dir_all(p).unwrap();
    }

    fn write(p: &Path, s: &str) {
        mkdir(p.parent().unwrap());
        fs::write(p, s).unwrap();
    }

    /// Lays out a Steam root with PoE1 + PoE2 in `lib` (a library under `root`).
    fn install_game(lib: &Path, name: &str, appid: u32, with_prefix: bool) {
        write(
            &lib.join("steamapps/common").join(name).join("logs/Client.txt"),
            "x\n",
        );
        if with_prefix {
            let docs = lib
                .join("steamapps/compatdata")
                .join(appid.to_string())
                .join("pfx/drive_c/users/steamuser/Documents/My Games")
                .join(name);
            write(
                &docs.join(if name.ends_with('2') {
                    "poe2_production_Config.ini"
                } else {
                    "production_Config.ini"
                }),
                "[DISPLAY]\n",
            );
        }
    }

    #[test]
    fn finds_games_in_default_root_and_extra_library() {
        let home = TempDir::new().unwrap();
        let root = home.path().join(".local/share/Steam");
        let extra = home.path().join("games/SteamLibrary");
        write(
            &root.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"libraryfolders\"\n{{\n\t\"0\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t\t\"apps\"\n\t\t{{\n\t\t\t\"238960\"\t\t\"1\"\n\t\t}}\n\t}}\n\t\"1\"\n\t{{\n\t\t\"path\"\t\t\"{}\"\n\t}}\n\t\"contentstatsid\"\t\t\"123\"\n}}\n",
                root.display(),
                extra.display()
            ),
        );
        install_game(&root, "Path of Exile", POE1_APP_ID, true);
        install_game(&extra, "Path of Exile 2", POE2_APP_ID, true);
        mkdir(&extra.join("steamapps"));

        let found = discover(home.path());
        assert_eq!(found.len(), 2, "{found:#?}");
        let poe1 = &found[0];
        assert_eq!(poe1.version, GameVersion::Poe1);
        assert_eq!(poe1.steam_library, root);
        assert_eq!(
            poe1.client_log.as_deref(),
            Some(
                root.join("steamapps/common/Path of Exile/logs/Client.txt")
                    .as_path()
            )
        );
        assert_eq!(
            poe1.prefix.as_deref(),
            Some(root.join("steamapps/compatdata/238960/pfx").as_path())
        );
        assert!(
            poe1.documents_dir
                .as_ref()
                .unwrap()
                .ends_with("My Games/Path of Exile")
        );
        assert!(poe1.config_file().unwrap().ends_with("production_Config.ini"));
        assert_eq!(poe1.app_id(), POE1_APP_ID);

        let poe2 = &found[1];
        assert_eq!(poe2.version, GameVersion::Poe2);
        assert_eq!(poe2.steam_library, extra);
        assert!(
            poe2.config_file()
                .unwrap()
                .ends_with("poe2_production_Config.ini")
        );
    }

    #[test]
    fn symlinked_root_is_reported_once() {
        let home = TempDir::new().unwrap();
        let real = home.path().join(".local/share/Steam");
        install_game(&real, "Path of Exile", POE1_APP_ID, false);
        mkdir(&home.path().join(".steam"));
        #[cfg(unix)]
        std::os::unix::fs::symlink(&real, home.path().join(".steam/steam")).unwrap();

        let found = discover(home.path());
        assert_eq!(found.len(), 1, "{found:#?}");
        assert_eq!(found[0].prefix, None);
        assert_eq!(found[0].documents_dir, None);
        assert_eq!(found[0].config_file(), None);
    }

    #[test]
    fn flatpak_root_and_legacy_vdf() {
        let home = TempDir::new().unwrap();
        let root = home
            .path()
            .join(".var/app/com.valvesoftware.Steam/.local/share/Steam");
        let extra = home.path().join("lib2");
        write(
            &root.join("steamapps/libraryfolders.vdf"),
            &format!(
                "\"LibraryFolders\"\n{{\n\t\"TimeNextStatsReport\"\t\"1\"\n\t\"1\"\t\t\"{}\"\n}}\n",
                extra.display()
            ),
        );
        install_game(&root, "Path of Exile 2", POE2_APP_ID, true);
        install_game(&extra, "Path of Exile", POE1_APP_ID, false);

        let found = discover(home.path());
        let versions: Vec<_> = found
            .iter()
            .map(|g| (g.version, g.steam_library.clone()))
            .collect();
        assert_eq!(versions, [(GameVersion::Poe1, extra), (GameVersion::Poe2, root)]);
    }

    #[test]
    fn newest_of_client_and_latest_client_wins() {
        let home = TempDir::new().unwrap();
        let root = home.path().join(".steam/steam");
        install_game(&root, "Path of Exile", POE1_APP_ID, false);
        let logs = root.join("steamapps/common/Path of Exile/logs");
        write(&logs.join("LatestClient.txt"), "newer\n");
        let older = SystemTime::now() - std::time::Duration::from_secs(3600);
        fs::File::options()
            .write(true)
            .open(logs.join("Client.txt"))
            .unwrap()
            .set_modified(older)
            .unwrap();

        let found = discover(home.path());
        assert_eq!(
            found[0].client_log.as_deref(),
            Some(logs.join("LatestClient.txt").as_path())
        );
    }

    #[test]
    fn nothing_found_in_empty_home() {
        let home = TempDir::new().unwrap();
        assert!(discover(home.path()).is_empty());
    }

    #[test]
    fn broken_vdf_still_finds_default_library() {
        let home = TempDir::new().unwrap();
        let root = home.path().join(".local/share/Steam");
        write(
            &root.join("steamapps/libraryfolders.vdf"),
            "\"libraryfolders\" { this is not vdf",
        );
        install_game(&root, "Path of Exile", POE1_APP_ID, false);
        assert_eq!(discover(home.path()).len(), 1);
    }
}
