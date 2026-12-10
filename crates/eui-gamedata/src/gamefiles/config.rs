//! `production_Config.ini` reader. Port of the config checks in `Init_client()` (Exile UI.ahk).

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use ini::{Ini, ParseOption};

/// Reasons the game's config cannot be used. They mirror the error dialogs of `Init_client`.
#[derive(Debug, thiserror::Error)]
pub enum GameConfigError {
    /// The file could not be read.
    #[error("cannot read the PoE config-file {}: {source}", path.display())]
    Io {
        /// The config path.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
    /// The file is not valid INI.
    #[error("cannot parse the PoE config-file: {0}")]
    Parse(String),
    /// "PoE-config returns empty": no section could be read.
    #[error("PoE-config returns empty")]
    Empty,
    /// "Cannot read state of exclusive fullscreen": `[DISPLAY] fullscreen` is missing or empty.
    #[error("cannot read state of exclusive fullscreen")]
    FullscreenUnreadable,
    /// "The game-client is set to exclusive fullscreen": `[DISPLAY] fullscreen=true`.
    #[error("the game-client is set to exclusive fullscreen; set it to windowed fullscreen")]
    ExclusiveFullscreen,
    /// "Cannot read state of borderless fullscreen": `borderless_windowed_fullscreen` is missing or empty.
    #[error("cannot read state of borderless fullscreen")]
    BorderlessUnreadable,
}

/// The parts of `production_Config.ini` the tool uses, plus the full key/value map.
///
/// Section and key lookups are case-insensitive (AHK object semantics).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GameConfig {
    /// Every section (lowercased name) with its keys (lowercased) and values.
    pub raw: BTreeMap<String, BTreeMap<String, String>>,
    /// `[DISPLAY] fullscreen=true`: the client runs in exclusive fullscreen (unsupported).
    pub exclusive_fullscreen: bool,
    /// `[DISPLAY] borderless_windowed_fullscreen=true`: windowed fullscreen (`vars.client.fullscreen`).
    pub borderless_windowed_fullscreen: bool,
    /// `[LANGUAGE] language`, if present and not empty (`en`, `de`, `ko-kr`, ...).
    pub language: Option<String>,
}

impl GameConfig {
    /// Reads and validates a config file like `Init_client()`.
    ///
    /// Returns an error for the same situations in which the AHK tool aborts: unreadable file, empty
    /// config, unreadable or exclusive fullscreen state and unreadable borderless state.
    pub fn read(path: &Path) -> Result<GameConfig, GameConfigError> {
        let bytes = std::fs::read(path).map_err(|source| GameConfigError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        let cfg = GameConfig::parse(&String::from_utf8_lossy(&bytes))?;
        cfg.validate()?;
        Ok(cfg)
    }

    /// Parses INI text (BOM tolerated) without validating the display state.
    pub fn parse(text: &str) -> Result<GameConfig, GameConfigError> {
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        let opts = ParseOption {
            enabled_quote: false,
            enabled_escape: false,
            ..ParseOption::default()
        };
        let ini = Ini::load_from_str_opt(text, opts).map_err(|e| GameConfigError::Parse(e.to_string()))?;

        let mut raw: BTreeMap<String, BTreeMap<String, String>> = BTreeMap::new();
        for (section, props) in &ini {
            let Some(section) = section else { continue };
            let entry = raw.entry(section.to_lowercase()).or_default();
            for (k, v) in props.iter() {
                entry.insert(k.to_lowercase(), v.trim().to_owned());
            }
        }
        let get = |s: &str, k: &str| raw.get(s).and_then(|m| m.get(k)).filter(|v| !v.is_empty());
        let exclusive_fullscreen =
            get("display", "fullscreen").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let borderless =
            get("display", "borderless_windowed_fullscreen").is_some_and(|v| v.eq_ignore_ascii_case("true"));
        let language = get("language", "language").cloned();
        Ok(GameConfig {
            raw,
            exclusive_fullscreen,
            borderless_windowed_fullscreen: borderless,
            language,
        })
    }

    /// The checks `Init_client()` makes on the parsed config.
    pub fn validate(&self) -> Result<(), GameConfigError> {
        if self.raw.is_empty() {
            return Err(GameConfigError::Empty);
        }
        if self.get("display", "fullscreen").is_none() {
            return Err(GameConfigError::FullscreenUnreadable);
        }
        if self.exclusive_fullscreen {
            return Err(GameConfigError::ExclusiveFullscreen);
        }
        if self.get("display", "borderless_windowed_fullscreen").is_none() {
            return Err(GameConfigError::BorderlessUnreadable);
        }
        Ok(())
    }

    /// Looks up a value (`game_config.section.key`), case-insensitively. Empty values count as missing.
    pub fn get(&self, section: &str, key: &str) -> Option<&str> {
        self.raw
            .get(&section.to_lowercase())
            .and_then(|m| m.get(&key.to_lowercase()))
            .map(String::as_str)
            .filter(|v| !v.is_empty())
    }

    /// The `data/<lang>/` directory name for the client language, like `Init_client()` derives
    /// `settings.general.lang_client0`: no language or `en` means `english` (or `ko-kr` for the Kakao
    /// client, recognised by `kakao` in the `Client.txt` path), anything else is used as written.
    pub fn client_language(&self, client_log: Option<&Path>) -> String {
        match self.language.as_deref() {
            None => {
                let kakao = client_log.is_some_and(|p| p.to_string_lossy().to_lowercase().contains("kakao"));
                if kakao {
                    "ko-kr".to_owned()
                } else {
                    "english".to_owned()
                }
            }
            Some("en") => "english".to_owned(),
            Some(other) => other.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = "\u{feff}[DISPLAY]\r\nadapter_name=NVIDIA GeForce RTX\r\nfullscreen=false\r\nborderless_windowed_fullscreen=true\r\nresolution_width=2560\r\n\r\n[LANGUAGE]\r\nlanguage=en\r\n\r\n[UI]\r\nitem_filter=filterspoon.filter\r\n; comment\r\nweird=C:\\Users\\steamuser\\x;y\r\n";

    #[test]
    fn reads_display_state_and_language() {
        let c = GameConfig::parse(GOOD).unwrap();
        c.validate().unwrap();
        assert!(!c.exclusive_fullscreen);
        assert!(c.borderless_windowed_fullscreen);
        assert_eq!(c.language.as_deref(), Some("en"));
        assert_eq!(c.client_language(None), "english");
        assert_eq!(c.get("UI", "Item_Filter"), Some("filterspoon.filter"));
        assert_eq!(c.get("ui", "weird"), Some("C:\\Users\\steamuser\\x;y"));
        assert_eq!(c.get("display", "adapter_name"), Some("NVIDIA GeForce RTX"));
    }

    #[test]
    fn exclusive_fullscreen_is_an_error() {
        let c =
            GameConfig::parse("[DISPLAY]\nfullscreen=true\nborderless_windowed_fullscreen=false\n").unwrap();
        assert!(c.exclusive_fullscreen);
        assert!(matches!(c.validate(), Err(GameConfigError::ExclusiveFullscreen)));
    }

    #[test]
    fn missing_values_map_to_init_client_errors() {
        let empty = GameConfig::parse("").unwrap();
        assert!(matches!(empty.validate(), Err(GameConfigError::Empty)));
        let no_fs = GameConfig::parse("[DISPLAY]\nborderless_windowed_fullscreen=true\n").unwrap();
        assert!(matches!(
            no_fs.validate(),
            Err(GameConfigError::FullscreenUnreadable)
        ));
        let no_bl = GameConfig::parse("[display]\nfullscreen=false\n").unwrap();
        assert!(matches!(
            no_bl.validate(),
            Err(GameConfigError::BorderlessUnreadable)
        ));
    }

    #[test]
    fn language_mapping() {
        let de = GameConfig::parse("[LANGUAGE]\nlanguage=de\n").unwrap();
        assert_eq!(de.client_language(None), "de");
        let none = GameConfig::parse("[DISPLAY]\nfullscreen=false\n").unwrap();
        assert_eq!(
            none.client_language(Some(Path::new("/x/Kakao Games/logs/Client.txt"))),
            "ko-kr"
        );
        assert_eq!(
            none.client_language(Some(Path::new("/x/Path of Exile/logs/Client.txt"))),
            "english"
        );
    }

    #[test]
    fn read_reports_io_errors() {
        let err = GameConfig::read(Path::new("/definitely/not/here.ini")).unwrap_err();
        assert!(matches!(err, GameConfigError::Io { .. }));
    }
}
