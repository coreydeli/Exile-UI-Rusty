//! Game window identification and PoE version detection (ADR-0005 "Game identification").
//!
//! Pure logic, no X11 calls: the tracker reads the window properties and `/proc` and feeds them here,
//! which keeps the tables unit-testable.

use std::path::Path;

use eui_core::GameVersion;
use regex::Regex;

/// The `WM_CLASS` pattern of ADR-0005: the Windows executables (Wine sets the instance/class to
/// the exe name) and the Steam app ids of PoE 1 (238960) and PoE 2 (2694490).
pub const DEFAULT_CLASS_PATTERN: &str =
    r"(?i)^(pathofexile(_x64)?(steam|_kg|_eglauncher)?\.exe|steam_app_(238960|2694490))$";

/// The `/proc/<pid>/cmdline` fallback needle (case-insensitive).
pub const DEFAULT_CMDLINE_NEEDLE: &str = "PathOfExile";

/// The `WM_CLASS` of PoE 2 under Steam/Proton.
const POE2_STEAM_CLASS: &str = "steam_app_2694490";
/// The `WM_CLASS` of PoE 1 under Steam/Proton.
const POE1_STEAM_CLASS: &str = "steam_app_238960";

/// Decides which X11 windows are the game. Overridable through `X11Config`.
#[derive(Debug, Clone)]
pub struct GameMatch {
    class: Option<Regex>,
    cmdline_needle: String,
    any_active: bool,
}

impl GameMatch {
    /// A matcher with a custom `WM_CLASS` regex (tested against both the instance and the class
    /// strings) and `/proc/<pid>/cmdline` needle (case-insensitive substring, empty disables it).
    ///
    /// # Errors
    /// The regex does not compile.
    pub fn new(class_pattern: &str, cmdline_needle: &str) -> Result<Self, regex::Error> {
        Ok(Self {
            class: Some(Regex::new(class_pattern)?),
            cmdline_needle: cmdline_needle.to_ascii_lowercase(),
            any_active: false,
        })
    }

    /// Diagnostic mode (`eui-probe --any`): whichever X11 window is currently active counts as "the
    /// game". Switching the active window reports `GameClosed` followed by `GameAppeared`.
    pub fn any_active() -> Self {
        Self {
            class: None,
            cmdline_needle: String::new(),
            any_active: true,
        }
    }

    /// `true` for the diagnostic [`GameMatch::any_active`] mode.
    pub fn is_any_active(&self) -> bool {
        self.any_active
    }

    /// Whether a window with the given `WM_CLASS` instance/class and (optional) process command line
    /// is a game window.
    pub fn matches(&self, instance: &str, class: &str, cmdline: Option<&str>) -> bool {
        if self.any_active {
            return true;
        }
        if let Some(re) = &self.class
            && (re.is_match(instance) || re.is_match(class))
        {
            return true;
        }
        !self.cmdline_needle.is_empty()
            && cmdline.is_some_and(|c| c.to_ascii_lowercase().contains(&self.cmdline_needle))
    }

    /// `true` if the class strings alone identify the game, so `/proc` need not be read.
    pub fn matches_class(&self, instance: &str, class: &str) -> bool {
        self.matches(instance, class, None)
    }

    /// `true` if reading `/proc/<pid>/cmdline` can change the answer.
    pub fn uses_cmdline(&self) -> bool {
        !self.any_active && !self.cmdline_needle.is_empty()
    }
}

impl Default for GameMatch {
    fn default() -> Self {
        Self::new(DEFAULT_CLASS_PATTERN, DEFAULT_CMDLINE_NEEDLE)
            .expect("DEFAULT_CLASS_PATTERN is a valid regex")
    }
}

/// Port of AHK `CheckClient()` (modules/_functions.ahk), adapted to Linux.
///
/// AHK returns `" 2"` when the window title plus the name of the exe's folder contains `2` or `ii`.
/// On Linux `/proc/<pid>/exe` is usually `wine64-preloader`, so the Windows install path is taken from
/// the command line instead (`Z:\...\Path of Exile 2\PathOfExileSteam.exe`). PoE 2 is detected when:
/// * `WM_CLASS` is `steam_app_2694490`, or
/// * the title, the exe path or the command line contains `Path of Exile 2` (or `... II`).
///
/// `steam_app_238960` is always PoE 1. Everything else is PoE 1.
pub fn detect_version(
    instance: &str,
    class: &str,
    title: &str,
    exe: Option<&Path>,
    cmdline: Option<&str>,
) -> GameVersion {
    let is = |want: &str| instance.eq_ignore_ascii_case(want) || class.eq_ignore_ascii_case(want);
    if is(POE2_STEAM_CLASS) {
        return GameVersion::Poe2;
    }
    if is(POE1_STEAM_CLASS) {
        return GameVersion::Poe1;
    }
    let exe = exe.map(|p| p.to_string_lossy().into_owned()).unwrap_or_default();
    let cmdline = cmdline.unwrap_or_default();
    if [title, exe.as_str(), cmdline].iter().any(|h| names_poe2(h)) {
        GameVersion::Poe2
    } else {
        GameVersion::Poe1
    }
}

/// `true` if the text contains `Path of Exile 2` / `Path of Exile II` (case-insensitive, separators
/// between the words may be spaces or underscores).
fn names_poe2(text: &str) -> bool {
    let norm: String = text
        .chars()
        .map(|c| {
            if c == '_' || c == '\0' {
                ' '
            } else {
                c.to_ascii_lowercase()
            }
        })
        .collect();
    [
        "path of exile 2",
        "path of exile ii",
        "pathofexile 2",
        "pathofexile2",
    ]
    .iter()
    .any(|needle| {
        norm.match_indices(needle).any(|(i, m)| {
            // The digit/`ii` must end the word: `Path of Exile 20` is not PoE 2.
            !norm[i + m.len()..]
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric())
        })
    })
}

/// Splits the raw `WM_CLASS` property (`instance\0class\0`) into its two strings.
pub fn split_wm_class(raw: &[u8]) -> (String, String) {
    let mut parts = raw
        .split(|b| *b == 0)
        .map(|s| String::from_utf8_lossy(s).into_owned());
    let instance = parts.next().unwrap_or_default();
    let class = parts.next().unwrap_or_default();
    (instance, class)
}

/// Converts the NUL-separated `/proc/<pid>/cmdline` into one space-separated string.
pub fn cmdline_to_string(raw: &[u8]) -> String {
    let trimmed = raw.strip_suffix(&[0]).unwrap_or(raw);
    String::from_utf8_lossy(trimmed).replace('\0', " ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn class_table() {
        let m = GameMatch::default();
        // (instance, class, cmdline, expected)
        let cases: &[(&str, &str, Option<&str>, bool)] = &[
            ("steam_app_238960", "steam_app_238960", None, true),
            ("steam_app_2694490", "steam_app_2694490", None, true),
            ("STEAM_APP_238960", "x", None, true),
            ("pathofexile.exe", "PathOfExile.exe", None, true),
            ("PathOfExile_x64.exe", "x", None, true),
            ("pathofexilesteam.exe", "x", None, true),
            ("PathOfExile_x64Steam.exe", "x", None, true),
            ("pathofexile_kg.exe", "x", None, true),
            ("pathofexile_x64_kg.exe", "x", None, true),
            ("pathofexile_x64_eglauncher.exe", "x", None, true),
            ("PathOfExileEGS.exe", "x", None, false),
            ("firefox", "Navigator", None, false),
            ("steam_app_730", "steam_app_730", None, false),
            ("steam_app_2389601", "x", None, false),
            ("steam", "Steam", None, false),
            // cmdline fallback
            (
                "explorer.exe",
                "explorer.exe",
                Some(r"Z:\games\Path of Exile\PathOfExile.exe"),
                true,
            ),
            (
                "explorer.exe",
                "explorer.exe",
                Some("c:\\x\\pathofexile_x64.exe"),
                true,
            ),
            ("explorer.exe", "explorer.exe", Some("notepad.exe"), false),
            ("explorer.exe", "explorer.exe", None, false),
        ];
        for (i, c, cmd, want) in cases {
            assert_eq!(m.matches(i, c, *cmd), *want, "{i} / {c} / {cmd:?}");
        }
        assert!(m.uses_cmdline());
        assert!(!m.is_any_active());
    }

    #[test]
    fn custom_match_and_any_mode() {
        let m = GameMatch::new("^mygame$", "").unwrap();
        assert!(m.matches("mygame", "x", None));
        assert!(!m.matches("steam_app_238960", "x", None));
        assert!(
            !m.matches("a", "b", Some("pathofexile")),
            "empty needle disables the cmdline test"
        );
        assert!(!m.uses_cmdline());
        assert!(GameMatch::new("(", "").is_err());

        let any = GameMatch::any_active();
        assert!(any.is_any_active() && any.matches("anything", "at all", None));
    }

    #[test]
    fn version_table() {
        let p = |s: &str| Some(Path::new(s).to_owned());
        type Case<'a> = (
            &'a str,
            &'a str,
            &'a str,
            Option<&'a str>,
            Option<&'a str>,
            GameVersion,
        );
        let cases: &[Case] = &[
            // (instance, class, title, exe, cmdline, want)
            (
                "steam_app_2694490",
                "steam_app_2694490",
                "Path of Exile",
                None,
                None,
                GameVersion::Poe2,
            ),
            (
                "steam_app_238960",
                "steam_app_238960",
                "Path of Exile 2",
                None,
                None,
                GameVersion::Poe1,
            ),
            (
                "steam_app_238960",
                "steam_app_238960",
                "Path of Exile",
                None,
                None,
                GameVersion::Poe1,
            ),
            (
                "pathofexilesteam.exe",
                "x",
                "Path of Exile 2",
                None,
                None,
                GameVersion::Poe2,
            ),
            (
                "pathofexilesteam.exe",
                "x",
                "Path of Exile II",
                None,
                None,
                GameVersion::Poe2,
            ),
            (
                "pathofexilesteam.exe",
                "x",
                "Path of Exile",
                None,
                None,
                GameVersion::Poe1,
            ),
            (
                "explorer.exe",
                "x",
                "",
                None,
                Some(r"Z:\steam\common\Path of Exile 2\PathOfExile.exe"),
                GameVersion::Poe2,
            ),
            (
                "explorer.exe",
                "x",
                "",
                None,
                Some(r"Z:\steam\common\Path of Exile\PathOfExile.exe"),
                GameVersion::Poe1,
            ),
            ("x", "x", "Path of Exile 20", None, None, GameVersion::Poe1),
            ("x", "x", "Path of Exile 2", None, None, GameVersion::Poe2),
            ("x", "x", "path_of_exile_2", None, None, GameVersion::Poe2),
            ("x", "x", "", None, None, GameVersion::Poe1),
        ];
        for (i, c, t, e, cmd, want) in cases {
            assert_eq!(
                detect_version(i, c, t, e.map(Path::new), *cmd),
                *want,
                "{i} {c} {t:?} {e:?} {cmd:?}"
            );
        }
        let exe = p("/home/u/.steam/steamapps/common/Path of Exile 2/PathOfExile.exe");
        assert_eq!(
            detect_version("x", "x", "", exe.as_deref(), None),
            GameVersion::Poe2
        );
    }

    #[test]
    fn property_helpers() {
        assert_eq!(
            split_wm_class(b"steam_app_238960\0steam_app_238960\0"),
            ("steam_app_238960".to_owned(), "steam_app_238960".to_owned())
        );
        assert_eq!(split_wm_class(b""), (String::new(), String::new()));
        assert_eq!(split_wm_class(b"only\0"), ("only".to_owned(), String::new()));
        assert_eq!(cmdline_to_string(b"wine\0a b\0c\0"), "wine a b c");
        assert_eq!(cmdline_to_string(b""), "");
    }
}
