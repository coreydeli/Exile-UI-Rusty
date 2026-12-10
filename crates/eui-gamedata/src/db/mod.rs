//! Lazy, cached loaders for the `data/**` databases. Port of `DB_Load()` (modules/_functions.ahk).
//!
//! [`Db`] resolves files like AHK does: `data/<lang>/<file>` if it exists, otherwise
//! `data/english/<file>`, with `" 2"` appended to the file name for PoE2. Files that `LLK_FileRead`
//! reads with `keep_case = 0` are lowercased before parsing (the AHK code compares against lowercase
//! text), all others keep their case. Each loader is run at most once (`OnceLock`).

mod areas;
mod items;
mod legion;
mod maps;
mod misc;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};

use eui_i18n::I18n;

use crate::GameVersion;
use crate::text::read_text;

pub use areas::{Area, AreaInfo, GemQuest, GemsDb, LevelTrackerDb, Poe1Gem, Poe1Gems, Poe2Gems, QuestInfo};
pub use items::{ItemBases, ItemDropTiers, ItemMods};
pub use legion::LegionSeeds;
pub use maps::{MapEntry, MapInfo, MapInfoWarning, MapMod, MapsDb};
pub use misc::{Anoint, AnointsDb, Essences, Relics, StashTabEntry, StashTabs, TimelessJewels, Tldr};

/// Errors raised by the database loaders.
#[derive(Debug, thiserror::Error)]
pub enum DbError {
    /// A data file could not be read.
    #[error("cannot read {}: {source}", path.display())]
    Io {
        /// The file that failed to load.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// A JSON data file could not be parsed.
    #[error("cannot parse {}: {source}", path.display())]
    Json {
        /// The file that failed to parse.
        path: PathBuf,
        /// The underlying JSON error.
        source: serde_json::Error,
    },
    /// A data file parsed but does not have the expected structure.
    #[error("unexpected format in {}: {message}", path.display())]
    Format {
        /// The offending file.
        path: PathBuf,
        /// What was wrong.
        message: String,
    },
}

/// Reads a JSON file like `LLK_FileRead` + `Json.Load`.
pub(crate) fn load_json<T: serde::de::DeserializeOwned>(path: &Path, keep_case: bool) -> Result<T, DbError> {
    let text = read_text(path, keep_case).map_err(|source| DbError::Io {
        path: path.to_path_buf(),
        source,
    })?;
    serde_json::from_str(&text).map_err(|source| DbError::Json {
        path: path.to_path_buf(),
        source,
    })
}

pub(crate) fn format_err(path: &Path, message: impl Into<String>) -> DbError {
    DbError::Format {
        path: path.to_path_buf(),
        message: message.into(),
    }
}

/// Lazy database registry for one game version and language selection.
///
/// All accessors return `Result<&T, DbError>`; the first successful call loads and caches the data.
#[derive(Debug)]
pub struct Db {
    assets: PathBuf,
    version: GameVersion,
    ui_lang: String,
    client_lang: String,
    leveltracker: OnceLock<LevelTrackerDb>,
    maps: OnceLock<MapsDb>,
    item_mods: OnceLock<ItemMods>,
    item_bases: OnceLock<ItemBases>,
    item_drops: OnceLock<ItemDropTiers>,
    anoints: OnceLock<AnointsDb>,
    essences: OnceLock<Essences>,
    mapinfo: OnceLock<MapInfo>,
    tldr: OnceLock<Tldr>,
    timeless: OnceLock<TimelessJewels>,
    relics: OnceLock<Relics>,
    stash_tabs: OnceLock<StashTabs>,
    legion: Mutex<HashMap<String, Arc<LegionSeeds>>>,
}

fn cached<T>(cell: &OnceLock<T>, load: impl FnOnce() -> Result<T, DbError>) -> Result<&T, DbError> {
    if let Some(v) = cell.get() {
        return Ok(v);
    }
    let v = load()?;
    Ok(cell.get_or_init(|| v))
}

impl Db {
    /// Creates a registry. Nothing is read until an accessor is called.
    ///
    /// `ui_lang` is `settings.general.lang`, `client_lang` is `settings.general.lang_client`
    /// (use `"unknown"` or any missing directory name to always fall back to English).
    pub fn new(assets: impl Into<PathBuf>, version: GameVersion, ui_lang: &str, client_lang: &str) -> Db {
        Db {
            assets: assets.into(),
            version,
            ui_lang: ui_lang.to_owned(),
            client_lang: client_lang.to_owned(),
            leveltracker: OnceLock::new(),
            maps: OnceLock::new(),
            item_mods: OnceLock::new(),
            item_bases: OnceLock::new(),
            item_drops: OnceLock::new(),
            anoints: OnceLock::new(),
            essences: OnceLock::new(),
            mapinfo: OnceLock::new(),
            tldr: OnceLock::new(),
            timeless: OnceLock::new(),
            relics: OnceLock::new(),
            stash_tabs: OnceLock::new(),
            legion: Mutex::new(HashMap::new()),
        }
    }

    /// The game version this registry loads data for.
    pub fn version(&self) -> GameVersion {
        self.version
    }

    /// `data/<lang>/<file>` if it exists, else `data/english/<file>` (the AHK `FileExist` fallback).
    fn lang_path(&self, lang: &str, file: &str) -> PathBuf {
        let preferred = self.assets.join("data").join(lang).join(file);
        if preferred.is_file() {
            preferred
        } else {
            self.assets.join("data/english").join(file)
        }
    }

    fn global_path(&self, file: &str) -> PathBuf {
        self.assets.join("data/global").join(file)
    }

    fn versioned(&self, stem: &str, ext: &str) -> String {
        format!("{stem}{}.{ext}", self.version.suffix())
    }

    /// `DB_Load("leveltracker")`: areas, gems and the derived indexes. Uses the UI language for areas
    /// (and PoE1 gems) and the *client* language for PoE2 gems, exactly like the AHK code.
    /// `i18n` supplies `quest_fallen` for the PoE1 gem post-processing.
    pub fn leveltracker(&self, i18n: &I18n) -> Result<&LevelTrackerDb, DbError> {
        cached(&self.leveltracker, || {
            let areas = self.lang_path(&self.ui_lang, &self.versioned("[leveltracker] areas", "json"));
            let gems_lang = if self.version.is_poe2() {
                &self.client_lang
            } else {
                &self.ui_lang
            };
            let gems = self.lang_path(gems_lang, &self.versioned("[leveltracker] gems", "json"));
            LevelTrackerDb::load(self.version, &areas, &gems, i18n)
        })
    }

    /// `DB_Load("maps")`: map names/bosses by internal area id (client language).
    pub fn maps(&self) -> Result<&MapsDb, DbError> {
        cached(&self.maps, || {
            MapsDb::load(&self.lang_path(&self.client_lang, &self.versioned("maps", "json")))
        })
    }

    /// `DB_Load("item_mods")`.
    pub fn item_mods(&self) -> Result<&ItemMods, DbError> {
        cached(&self.item_mods, || {
            ItemMods::load(&self.global_path(&self.versioned("item mods", "json")))
        })
    }

    /// `DB_Load("item_bases")` (case preserved).
    pub fn item_bases(&self) -> Result<&ItemBases, DbError> {
        cached(&self.item_bases, || {
            ItemBases::load(
                self.version,
                &self.global_path(&self.versioned("item bases", "json")),
            )
        })
    }

    /// `DB_Load("item_drops")`: drop tiers of unique items.
    pub fn item_drops(&self) -> Result<&ItemDropTiers, DbError> {
        cached(&self.item_drops, || {
            ItemDropTiers::load(&self.global_path(&self.versioned("item drop-tiers", "json")))
        })
    }

    /// `DB_Load("anoints")` (case preserved, client language).
    pub fn anoints(&self) -> Result<&AnointsDb, DbError> {
        cached(&self.anoints, || {
            AnointsDb::load(
                self.version,
                &self.lang_path(&self.client_lang, &self.versioned("anoints", "json")),
            )
        })
    }

    /// `DB_Load("essences")` (client language).
    pub fn essences(&self) -> Result<&Essences, DbError> {
        cached(&self.essences, || {
            Essences::load(&self.lang_path(&self.client_lang, "essences.json"))
        })
    }

    /// `DB_Load("mapinfo")`: the `map-info.txt` sections (client language, case preserved).
    pub fn mapinfo(&self) -> Result<&MapInfo, DbError> {
        cached(&self.mapinfo, || {
            MapInfo::load(&self.lang_path(&self.client_lang, &self.versioned("map-info", "txt")))
        })
    }

    /// `DB_Load("TLDR")`: eldritch altars and vaal side areas with their derived dictionaries (English only).
    pub fn tldr(&self) -> Result<&Tldr, DbError> {
        cached(&self.tldr, || {
            Tldr::load(&self.assets.join("data/english/TLDR-tooltips.json"))
        })
    }

    /// `DB_Load("legion")`: timeless-jewel metadata from `timeless jewels.json` (PoE1).
    pub fn timeless_jewels(&self) -> Result<&TimelessJewels, DbError> {
        cached(&self.timeless, || {
            TimelessJewels::load(&self.lang_path(&self.client_lang, "timeless jewels.json"))
        })
    }

    /// `DB_Load("relics")`: sanctum/sekhema relic mod texts (client language).
    pub fn relics(&self) -> Result<&Relics, DbError> {
        cached(&self.relics, || {
            Relics::load(&self.lang_path(&self.client_lang, &self.versioned("[sanctum] relics", "json")))
        })
    }

    /// stash-ninja tab layouts (`data/global/[stash-ninja] tabs[ 2].json`).
    pub fn stash_tabs(&self) -> Result<&StashTabs, DbError> {
        cached(&self.stash_tabs, || {
            StashTabs::load(&self.global_path(&self.versioned("[stash-ninja] tabs", "json")))
        })
    }

    /// Version string of the legion CSV set (`data/global/[legion] version.txt`).
    pub fn legion_version(&self) -> Result<String, DbError> {
        let path = self.global_path("[legion] version.txt");
        read_text(&path, true).map_err(|source| DbError::Io { path, source })
    }

    /// Streaming loader for one legion CSV (`brutal restraint`, `elegant hubris`, `glorious vanity`,
    /// `lethal pride`, `militant faith`). Loaded on first use and cached.
    pub fn legion_seeds(&self, jewel: &str) -> Result<Arc<LegionSeeds>, DbError> {
        let key = jewel.to_lowercase();
        if let Some(found) = self.legion.lock().unwrap_or_else(|e| e.into_inner()).get(&key) {
            return Ok(Arc::clone(found));
        }
        let path = self.global_path(&format!("[legion] {key}.csv"));
        let seeds = Arc::new(LegionSeeds::load(&key, &path)?);
        self.legion
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(key, Arc::clone(&seeds));
        Ok(seeds)
    }
}
