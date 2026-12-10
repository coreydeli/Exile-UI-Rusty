//! `HotkeySpec`: an AHK hotkey definition.

use std::fmt;
use std::str::FromStr;

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::{KeyCode, ModMask};

/// Why an AHK hotkey string could not be parsed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HotkeyParseError {
    /// The string is empty (after removing prefixes).
    #[error("empty hotkey")]
    Empty,
    /// The key name is not a known AHK key name or scan code.
    #[error("unknown key `{0}`")]
    UnknownKey(String),
}

/// A hotkey as AHK writes it: optional `*` (wildcard) and `~` (pass-through) prefixes, modifier
/// symbols `^ ! + #`, a key, and optionally ` UP` to fire on release (`~+LButton UP`).
///
/// Port of the strings produced by AHK `Hotkeys_Convert()` (modules/hotkeys.ahk), which emits
/// the user's key as `SC0<hex>` unless it is a mouse button, wheel or arrow key. Parsing accepts
/// both the names and the scan-code forms. [`fmt::Display`] renders a canonical form
/// (`*~^!Key`), which re-parses to an equal value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HotkeySpec {
    /// The key or mouse button.
    pub key: KeyCode,
    /// Required modifiers (`^ ! + #`).
    pub mods: ModMask,
    /// `~`: the key press is also delivered to the game (not blocked).
    pub passthrough: bool,
    /// `*`: fire regardless of additional modifiers being held.
    pub wildcard: bool,
    /// ` UP` suffix: fire on key release instead of press. (Extension over the spec'd four
    /// fields: AHK's `hotkeys.ahk` defines `~+LButton UP::` and `~SC02A UP::`.)
    pub on_release: bool,
}

impl HotkeySpec {
    /// A plain blocking hotkey for `key` with no modifiers.
    pub const fn new(key: KeyCode) -> Self {
        Self {
            key,
            mods: ModMask::empty(),
            passthrough: false,
            wildcard: false,
            on_release: false,
        }
    }

    /// Returns a copy with the given modifiers.
    #[must_use]
    pub const fn with_mods(mut self, mods: ModMask) -> Self {
        self.mods = mods;
        self
    }

    /// Returns a copy with the `~` (pass-through) flag set.
    #[must_use]
    pub const fn passthrough(mut self) -> Self {
        self.passthrough = true;
        self
    }

    /// Returns a copy with the `*` (wildcard) flag set.
    #[must_use]
    pub const fn wildcard(mut self) -> Self {
        self.wildcard = true;
        self
    }

    /// Parses AHK hotkey syntax such as `"*~^!F1"`, `"capslock"`, `"SC03A"`, `"~+LButton UP"`.
    ///
    /// Prefix characters are only treated as prefixes while more than one character remains, so a
    /// lone punctuation key is still a key (same rule as `Hotkeys_Convert`).
    pub fn parse_ahk(input: &str) -> Result<Self, HotkeyParseError> {
        let mut rest = input.trim();
        let mut on_release = false;
        let lower = rest.to_ascii_lowercase();
        if lower.ends_with(" up") {
            on_release = true;
            rest = rest[..rest.len() - 3].trim_end();
        }

        let (mut wildcard, mut passthrough, mut mods) = (false, false, ModMask::empty());
        while rest.chars().count() > 1 {
            let Some(c) = rest.chars().next() else { break };
            match c {
                '*' => wildcard = true,
                '~' => passthrough = true,
                _ => match ModMask::from_ahk_symbol(c) {
                    Some(m) => mods |= m,
                    None => break,
                },
            }
            rest = &rest[c.len_utf8()..];
        }

        if rest.is_empty() {
            return Err(HotkeyParseError::Empty);
        }
        let key =
            KeyCode::from_ahk_name(rest).ok_or_else(|| HotkeyParseError::UnknownKey(rest.to_owned()))?;
        Ok(Self {
            key,
            mods,
            passthrough,
            wildcard,
            on_release,
        })
    }
}

impl fmt::Display for HotkeySpec {
    /// Canonical AHK syntax: `*` `~` `^!+#` key [` UP`].
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.wildcard {
            f.write_str("*")?;
        }
        if self.passthrough {
            f.write_str("~")?;
        }
        f.write_str(&self.mods.to_ahk_prefix())?;
        f.write_str(&self.key.to_ahk_name_or_code())?;
        if self.on_release {
            f.write_str(" UP")?;
        }
        Ok(())
    }
}

impl FromStr for HotkeySpec {
    type Err = HotkeyParseError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse_ahk(s)
    }
}

impl Serialize for HotkeySpec {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for HotkeySpec {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let s = String::deserialize(d)?;
        Self::parse_ahk(&s).map_err(serde::de::Error::custom)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::keys::key;

    /// (AHK input, canonical rendering). Covers every default of `Init_hotkeys()` and the forms
    /// `Hotkeys_Convert()` emits (`SC0xx`, mouse/wheel/arrow names, `*` `~` prefixes).
    const TABLE: &[(&str, &str)] = &[
        // --- defaults in Init_hotkeys() and the modules' ini defaults
        ("capslock", "CapsLock"),
        ("F1", "F1"),           // omni-key fallback
        ("lbutton", "LButton"), // move-key default
        ("space", "Space"),     // emergency key
        ("^!space", "^!Space"), // emergency key with ctrl+alt (both default on)
        ("!^space", "^!Space"),
        ("tab", "Tab"),     // tab replacement
        ("f3", "F3"),       // leveltracker hotkey 1
        ("f4", "F4"),       // leveltracker hotkey 2
        ("space", "Space"), // tree hotkey
        ("F2", "F2"),       // stash hotkey
        // --- Hotkeys_Convert() output: SC0<hex> for keys, names for mouse/arrows
        ("SC03A", "CapsLock"),
        ("*SC03A", "*CapsLock"),
        ("SC039", "Space"),
        ("^!SC039", "^!Space"),
        ("SC00F", "Tab"),
        ("SC03B", "F1"),
        ("*SC002", "*1"),
        ("~SC038", "~LAlt"),
        ("SC001", "Escape"),
        ("*SC011", "*w"),
        ("SC0145", "NumLock"),
        ("SC048", "Numpad8"),
        ("SC148", "Up"),
        // --- mouse, wheel, arrows
        ("MButton", "MButton"),
        ("*MButton", "*MButton"),
        ("~*^LButton", "*~^LButton"),
        ("*~LButton", "*~LButton"),
        ("^RButton", "^RButton"),
        ("+RButton", "+RButton"),
        ("XButton1", "XButton1"),
        ("xbutton2", "XButton2"),
        ("WheelUp", "WheelUp"),
        ("*wheeldown", "*WheelDown"),
        ("*Up", "*Up"),
        ("Right", "Right"),
        // --- release hotkeys
        ("~+LButton UP", "~+LButton UP"),
        ("~SC02A UP", "~LShift UP"),
        ("~+RButton up", "~+RButton UP"),
        // --- the full prefix zoo
        ("*~^!F1", "*~^!F1"),
        ("~*^!+#F12", "*~^!+#F12"),
        ("#a", "#a"),
        // --- punctuation keys
        ("^;", "^;"),
        ("`", "`"),
        ("^`", "^`"),
        ("\\", "\\"),
        ("-", "-"),
        ("^-", "^-"),
        ("=", "="),
        ("[", "["),
        ("]", "]"),
        ("'", "'"),
        (",", ","),
        (".", "."),
        ("/", "/"),
        ("ctrl", "LControl"),
        ("  F5  ", "F5"),
    ];

    #[test]
    fn table_parses_and_renders_canonically() {
        assert!(TABLE.len() >= 30);
        for (input, canonical) in TABLE {
            let spec = HotkeySpec::parse_ahk(input).unwrap_or_else(|e| panic!("`{input}`: {e}"));
            assert_eq!(spec.to_string(), *canonical, "render of `{input}`");
            let again = HotkeySpec::parse_ahk(canonical).unwrap_or_else(|e| panic!("`{canonical}`: {e}"));
            assert_eq!(again, spec, "re-parse of `{canonical}`");
            assert_eq!(
                again.to_string(),
                *canonical,
                "idempotent render of `{canonical}`"
            );
        }
    }

    #[test]
    fn parsed_fields_are_correct() {
        let h = HotkeySpec::parse_ahk("*~^!F1").unwrap();
        assert_eq!(h.key, key::F1);
        assert_eq!(h.mods, ModMask::CTRL | ModMask::ALT);
        assert!(h.passthrough && h.wildcard && !h.on_release);

        let h = HotkeySpec::parse_ahk("~+LButton UP").unwrap();
        assert_eq!(h.key, key::BTN_LEFT);
        assert_eq!(h.mods, ModMask::SHIFT);
        assert!(h.passthrough && !h.wildcard && h.on_release);

        let h = HotkeySpec::parse_ahk("#SC01F").unwrap();
        assert_eq!((h.key, h.mods), (key::S, ModMask::SUPER));
    }

    #[test]
    fn modifier_symbols_as_the_key_itself() {
        // Only one character left -> it is the key, not a prefix. No evdev key exists for `+` etc.
        assert_eq!(
            HotkeySpec::parse_ahk("^+"),
            Err(HotkeyParseError::UnknownKey("+".into()))
        );
        assert_eq!(
            HotkeySpec::parse_ahk("+"),
            Err(HotkeyParseError::UnknownKey("+".into()))
        );
    }

    #[test]
    fn errors() {
        assert_eq!(HotkeySpec::parse_ahk(""), Err(HotkeyParseError::Empty));
        assert_eq!(HotkeySpec::parse_ahk("   "), Err(HotkeyParseError::Empty));
        assert_eq!(
            HotkeySpec::parse_ahk("~ UP"),
            Err(HotkeyParseError::UnknownKey("~".into()))
        );
        assert_eq!(
            HotkeySpec::parse_ahk("^!"),
            Err(HotkeyParseError::UnknownKey("!".into()))
        );
        assert_eq!(
            HotkeySpec::parse_ahk("nokey"),
            Err(HotkeyParseError::UnknownKey("nokey".into()))
        );
        assert_eq!(
            HotkeySpec::parse_ahk("^SC999"),
            Err(HotkeyParseError::UnknownKey("SC999".into()))
        );
    }

    #[test]
    fn up_key_is_not_a_release_suffix() {
        let h = HotkeySpec::parse_ahk("Up").unwrap();
        assert_eq!(h.key, key::UP);
        assert!(!h.on_release);
        let h = HotkeySpec::parse_ahk("^Up").unwrap();
        assert!(!h.on_release && h.mods == ModMask::CTRL);
    }

    #[test]
    fn every_hotkey_defined_in_hotkeys_ahk_round_trips() {
        let text = include_str!("../../tests/fixtures/hotkey_definitions.txt");
        let lines: Vec<_> = text.lines().filter(|l| !l.trim().is_empty()).collect();
        assert!(lines.len() >= 60, "fixture looks truncated: {}", lines.len());
        for line in lines {
            let spec = HotkeySpec::parse_ahk(line).unwrap_or_else(|e| panic!("`{line}`: {e}"));
            let rendered = spec.to_string();
            assert_eq!(
                HotkeySpec::parse_ahk(&rendered).unwrap(),
                spec,
                "`{line}` -> `{rendered}`"
            );
        }
    }

    #[test]
    fn every_key_in_the_name_table_survives_a_round_trip() {
        for (code, name, _) in crate::keys::all_named_keys() {
            let spec = HotkeySpec::parse_ahk(name).unwrap();
            assert_eq!(spec.key, code);
            assert_eq!(HotkeySpec::parse_ahk(&spec.to_string()).unwrap(), spec);
            let with_prefix = HotkeySpec::parse_ahk(&format!("*~^+{name}")).unwrap();
            assert_eq!(
                HotkeySpec::parse_ahk(&with_prefix.to_string()).unwrap(),
                with_prefix,
                "{name}"
            );
        }
    }

    #[test]
    fn unnamed_key_renders_as_scancode_and_parses_back() {
        let spec = HotkeySpec::new(KeyCode(86))
            .with_mods(ModMask::CTRL)
            .passthrough();
        assert_eq!(spec.to_string(), "~^SC056");
        assert_eq!(HotkeySpec::parse_ahk("~^SC056").unwrap(), spec);
        let raw = HotkeySpec::new(KeyCode(113));
        assert_eq!(raw.to_string(), "KEY_113");
        assert_eq!(HotkeySpec::parse_ahk("KEY_113").unwrap(), raw);
    }

    #[test]
    fn serde_uses_the_ahk_string() {
        #[derive(Serialize, Deserialize, PartialEq, Debug)]
        struct S {
            hk: HotkeySpec,
        }
        let s = S {
            hk: HotkeySpec::parse_ahk("*~^!F1").unwrap(),
        };
        let text = toml::to_string(&s).unwrap();
        assert_eq!(text.trim(), "hk = \"*~^!F1\"");
        assert_eq!(toml::from_str::<S>(&text).unwrap(), s);
        assert!(toml::from_str::<S>("hk = \"bogus\"").is_err());
    }

    #[test]
    fn builder_helpers() {
        let h = HotkeySpec::new(key::A)
            .with_mods(ModMask::CTRL | ModMask::SHIFT)
            .wildcard()
            .passthrough();
        assert_eq!(h.to_string(), "*~^+a");
        assert_eq!("*~^+a".parse::<HotkeySpec>().unwrap(), h);
    }
}
