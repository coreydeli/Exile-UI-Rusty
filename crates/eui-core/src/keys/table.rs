//! `KeyCode` (Linux evdev codes), the `key::` constants and the AHK key-name / scan-code tables.

use std::collections::HashMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use super::ModMask;

/// A key or mouse button, identified by its Linux evdev code (`input-event-codes.h`).
///
/// Mouse buttons use the real `BTN_*` codes (`0x110..`). Wheel notches have no evdev key code, so
/// they use the pseudo-codes [`key::WHEEL_UP`] etc. (`0x2000..`, above every real code).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct KeyCode(pub u16);

/// First wheel pseudo-code. Everything `>= WHEEL_BASE` is a synthetic wheel "key".
pub const WHEEL_BASE: u16 = 0x2000;

macro_rules! define_keys {
    ($( $konst:ident = $code:expr, $name:literal $(, [$($alias:literal),* $(,)?])? ;)*) => {
        /// Constants for the supported keys, named after `input-event-codes.h` without the `KEY_` prefix.
        pub mod key {
            use super::KeyCode;
            $(
                #[doc = concat!("AHK key `", $name, "`.")]
                pub const $konst: KeyCode = KeyCode($code);
            )*
        }

        /// (code, canonical AHK name, extra lower-case aliases)
        static NAMES: &[(KeyCode, &str, &[&str])] = &[
            $((KeyCode($code), $name, &[$($($alias),*)?]),)*
        ];
    };
}

define_keys! {
    // --- control / whitespace
    ESC = 1, "Escape", ["esc"];
    TAB = 15, "Tab";
    ENTER = 28, "Enter", ["return"];
    SPACE = 57, "Space";
    BACKSPACE = 14, "Backspace", ["bs"];
    CAPS_LOCK = 58, "CapsLock";
    NUM_LOCK = 69, "NumLock";
    SCROLL_LOCK = 70, "ScrollLock";
    PRINT_SCREEN = 99, "PrintScreen", ["sysrq"];
    PAUSE = 119, "Pause", ["break"];
    MENU = 127, "AppsKey", ["menu", "apps"];

    // --- modifiers
    LCTRL = 29, "LControl", ["lctrl", "ctrl", "control"];
    RCTRL = 97, "RControl", ["rctrl"];
    LSHIFT = 42, "LShift", ["shift"];
    RSHIFT = 54, "RShift";
    LALT = 56, "LAlt", ["alt"];
    RALT = 100, "RAlt";
    LMETA = 125, "LWin", ["win", "lmeta", "super"];
    RMETA = 126, "RWin", ["rmeta"];

    // --- navigation
    UP = 103, "Up";
    DOWN = 108, "Down";
    LEFT = 105, "Left";
    RIGHT = 106, "Right";
    HOME = 102, "Home";
    END = 107, "End";
    PAGE_UP = 104, "PgUp", ["pageup", "prior"];
    PAGE_DOWN = 109, "PgDn", ["pagedown", "next"];
    INSERT = 110, "Insert", ["ins"];
    DELETE = 111, "Delete", ["del"];

    // --- letters
    A = 30, "a";
    B = 48, "b";
    C = 46, "c";
    D = 32, "d";
    E = 18, "e";
    F = 33, "f";
    G = 34, "g";
    H = 35, "h";
    I = 23, "i";
    J = 36, "j";
    K = 37, "k";
    L = 38, "l";
    M = 50, "m";
    N = 49, "n";
    O = 24, "o";
    P = 25, "p";
    Q = 16, "q";
    R = 19, "r";
    S = 31, "s";
    T = 20, "t";
    U = 22, "u";
    V = 47, "v";
    W = 17, "w";
    X = 45, "x";
    Y = 21, "y";
    Z = 44, "z";

    // --- digits (top row)
    D1 = 2, "1";
    D2 = 3, "2";
    D3 = 4, "3";
    D4 = 5, "4";
    D5 = 6, "5";
    D6 = 7, "6";
    D7 = 8, "7";
    D8 = 9, "8";
    D9 = 10, "9";
    D0 = 11, "0";

    // --- OEM / punctuation (US layout names, as AHK uses the produced character)
    GRAVE = 41, "`";
    MINUS = 12, "-";
    EQUAL = 13, "=";
    LEFT_BRACE = 26, "[";
    RIGHT_BRACE = 27, "]";
    SEMICOLON = 39, ";";
    APOSTROPHE = 40, "'";
    BACKSLASH = 43, "\\";
    COMMA = 51, ",";
    DOT = 52, ".";
    SLASH = 53, "/";

    // --- function keys
    F1 = 59, "F1";
    F2 = 60, "F2";
    F3 = 61, "F3";
    F4 = 62, "F4";
    F5 = 63, "F5";
    F6 = 64, "F6";
    F7 = 65, "F7";
    F8 = 66, "F8";
    F9 = 67, "F9";
    F10 = 68, "F10";
    F11 = 87, "F11";
    F12 = 88, "F12";
    F13 = 183, "F13";
    F14 = 184, "F14";
    F15 = 185, "F15";
    F16 = 186, "F16";
    F17 = 187, "F17";
    F18 = 188, "F18";
    F19 = 189, "F19";
    F20 = 190, "F20";
    F21 = 191, "F21";
    F22 = 192, "F22";
    F23 = 193, "F23";
    F24 = 194, "F24";

    // --- numpad (the NumLock-off names are accepted as aliases)
    KP_0 = 82, "Numpad0", ["numpadins"];
    KP_1 = 79, "Numpad1", ["numpadend"];
    KP_2 = 80, "Numpad2", ["numpaddown"];
    KP_3 = 81, "Numpad3", ["numpadpgdn"];
    KP_4 = 75, "Numpad4", ["numpadleft"];
    KP_5 = 76, "Numpad5", ["numpadclear"];
    KP_6 = 77, "Numpad6", ["numpadright"];
    KP_7 = 71, "Numpad7", ["numpadhome"];
    KP_8 = 72, "Numpad8", ["numpadup"];
    KP_9 = 73, "Numpad9", ["numpadpgup"];
    KP_DOT = 83, "NumpadDot", ["numpaddel"];
    KP_ADD = 78, "NumpadAdd";
    KP_SUB = 74, "NumpadSub";
    KP_MUL = 55, "NumpadMult";
    KP_DIV = 98, "NumpadDiv";
    KP_ENTER = 96, "NumpadEnter";

    // --- mouse buttons (BTN_*) and wheel pseudo-codes
    BTN_LEFT = 0x110, "LButton";
    BTN_RIGHT = 0x111, "RButton";
    BTN_MIDDLE = 0x112, "MButton";
    BTN_SIDE = 0x113, "XButton1";
    BTN_EXTRA = 0x114, "XButton2";
    WHEEL_UP = 0x2000, "WheelUp";
    WHEEL_DOWN = 0x2001, "WheelDown";
    WHEEL_LEFT = 0x2002, "WheelLeft";
    WHEEL_RIGHT = 0x2003, "WheelRight";
}

struct Lookup {
    by_name: HashMap<String, KeyCode>,
    by_code: HashMap<u16, &'static str>,
}

fn lookup() -> &'static Lookup {
    static LOOKUP: OnceLock<Lookup> = OnceLock::new();
    LOOKUP.get_or_init(|| {
        let mut by_name = HashMap::new();
        let mut by_code = HashMap::new();
        for &(code, name, aliases) in NAMES {
            by_name.insert(name.to_ascii_lowercase(), code);
            for a in aliases {
                by_name.insert((*a).to_owned(), code);
            }
            by_code.insert(code.0, name);
        }
        Lookup { by_name, by_code }
    })
}

/// Every key the name table knows: `(code, canonical name, aliases)`.
pub fn all_named_keys() -> impl Iterator<Item = (KeyCode, &'static str, &'static [&'static str])> {
    NAMES.iter().copied()
}

impl KeyCode {
    /// First real mouse-button code (`BTN_LEFT`).
    const BTN_FIRST: u16 = 0x110;
    /// Last mouse-button code we handle (`BTN_EXTRA`).
    const BTN_LAST: u16 = 0x114;

    /// Parses an AHK key name, case-insensitively: `capslock`, `LButton`, `F12`, `Numpad3`, `esc`,
    /// punctuation such as `;` or `\`, and scan codes `SC03A` / `sc1c`.
    ///
    /// Also accepts `KEY_<n>` (raw evdev decimal code), the form [`KeyCode::to_ahk_name_or_code`]
    /// falls back to for keys without an AHK name.
    pub fn from_ahk_name(name: &str) -> Option<KeyCode> {
        let name = name.trim();
        if name.is_empty() {
            return None;
        }
        let lower = name.to_ascii_lowercase();
        if let Some(code) = lookup().by_name.get(&lower) {
            return Some(*code);
        }
        if let Some(hex) = lower.strip_prefix("sc") {
            if !hex.is_empty()
                && hex.len() <= 4
                && let Ok(sc) = u16::from_str_radix(hex, 16)
            {
                return Self::from_scancode(sc);
            }
            return None;
        }
        if let Some(dec) = lower.strip_prefix("key_") {
            return dec.parse::<u16>().ok().map(KeyCode);
        }
        None
    }

    /// The canonical AHK name (`"CapsLock"`, `"LButton"`, `"a"`), if the key has one.
    pub fn to_ahk_name(self) -> Option<&'static str> {
        lookup().by_code.get(&self.0).copied()
    }

    /// The AHK name if there is one, else `SC<hex>` (as AHK itself writes unnamed keys), else `KEY_<n>`.
    pub fn to_ahk_name_or_code(self) -> String {
        if let Some(n) = self.to_ahk_name() {
            n.to_owned()
        } else if let Some(sc) = self.to_scancode() {
            format!("SC{sc:03X}")
        } else {
            format!("KEY_{}", self.0)
        }
    }

    /// Maps a Windows/AHK scan code (as `GetKeySC` returns it, `0x100` bit = extended `E0` key) to
    /// the evdev code.
    ///
    /// For the main block (`0x01..=0x58`) the evdev code equals the PC set-1 make code. Differences
    /// handled here follow AHK: `SC045` is Pause and `SC145` is NumLock.
    pub fn from_scancode(sc: u16) -> Option<KeyCode> {
        Some(match sc {
            0x045 => key::PAUSE,
            0x054 | 0x055 => return None,
            0x001..=0x058 => KeyCode(sc),
            // F13..F23 are 0x64..0x6E, F24 is 0x76 (evdev 183..=193 and 194).
            0x064..=0x06E => KeyCode(183 + (sc - 0x064)),
            0x076 => key::F24,
            // Extended (E0-prefixed) keys.
            0x11C => key::KP_ENTER,
            0x11D => key::RCTRL,
            0x135 => key::KP_DIV,
            0x137 => key::PRINT_SCREEN,
            0x138 => key::RALT,
            0x145 => key::NUM_LOCK,
            0x147 => key::HOME,
            0x148 => key::UP,
            0x149 => key::PAGE_UP,
            0x14B => key::LEFT,
            0x14D => key::RIGHT,
            0x14F => key::END,
            0x150 => key::DOWN,
            0x151 => key::PAGE_DOWN,
            0x152 => key::INSERT,
            0x153 => key::DELETE,
            0x15B => key::LMETA,
            0x15C => key::RMETA,
            0x15D => key::MENU,
            _ => return None,
        })
    }

    /// The inverse of [`KeyCode::from_scancode`], if the key has an AHK scan code.
    pub fn to_scancode(self) -> Option<u16> {
        if self.is_mouse() {
            return None;
        }
        (0x001..=0x15D).find(|&sc| Self::from_scancode(sc) == Some(self))
    }

    /// `true` for the five mouse buttons.
    pub const fn is_mouse_button(self) -> bool {
        self.0 >= Self::BTN_FIRST && self.0 <= Self::BTN_LAST
    }

    /// `true` for the wheel pseudo-codes.
    pub const fn is_wheel(self) -> bool {
        self.0 >= WHEEL_BASE
    }

    /// `true` for mouse buttons and wheel notches (anything that is not a keyboard key).
    pub const fn is_mouse(self) -> bool {
        self.is_mouse_button() || self.is_wheel()
    }

    /// The modifier this key acts as, if it is one of the Ctrl/Shift/Alt/Win keys.
    pub fn modifier(self) -> Option<ModMask> {
        Some(match self {
            key::LCTRL | key::RCTRL => ModMask::CTRL,
            key::LSHIFT | key::RSHIFT => ModMask::SHIFT,
            key::LALT | key::RALT => ModMask::ALT,
            key::LMETA | key::RMETA => ModMask::SUPER,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn names_and_aliases_are_unique() {
        let mut seen = HashSet::new();
        let mut codes = HashSet::new();
        for (code, name, aliases) in all_named_keys() {
            assert!(codes.insert(code), "duplicate code {code:?}");
            assert!(seen.insert(name.to_ascii_lowercase()), "duplicate name {name}");
            for a in aliases {
                assert_eq!(*a, a.to_ascii_lowercase(), "aliases are lower-case: {a}");
                assert!(seen.insert((*a).to_owned()), "duplicate alias {a}");
            }
        }
    }

    #[test]
    fn every_named_key_round_trips_in_any_case() {
        for (code, name, aliases) in all_named_keys() {
            assert_eq!(KeyCode::from_ahk_name(name), Some(code), "{name}");
            assert_eq!(
                KeyCode::from_ahk_name(&name.to_ascii_uppercase()),
                Some(code),
                "{name}"
            );
            assert_eq!(
                KeyCode::from_ahk_name(&name.to_ascii_lowercase()),
                Some(code),
                "{name}"
            );
            assert_eq!(code.to_ahk_name(), Some(name));
            for a in aliases {
                assert_eq!(KeyCode::from_ahk_name(a), Some(code), "alias {a}");
            }
        }
    }

    #[test]
    fn spec_key_names_resolve() {
        use key::*;
        let table: &[(&str, KeyCode)] = &[
            ("capslock", CAPS_LOCK),
            ("tab", TAB),
            ("space", SPACE),
            ("lbutton", BTN_LEFT),
            ("rbutton", BTN_RIGHT),
            ("mbutton", BTN_MIDDLE),
            ("xbutton1", BTN_SIDE),
            ("xbutton2", BTN_EXTRA),
            ("wheelup", WHEEL_UP),
            ("wheeldown", WHEEL_DOWN),
            ("f1", F1),
            ("F24", F24),
            ("a", A),
            ("Z", Z),
            ("0", D0),
            ("9", D9),
            ("numpad0", KP_0),
            ("numpad9", KP_9),
            ("numpadadd", KP_ADD),
            ("up", UP),
            ("down", DOWN),
            ("left", LEFT),
            ("right", RIGHT),
            ("enter", ENTER),
            ("esc", ESC),
            ("escape", ESC),
            ("lcontrol", LCTRL),
            ("rcontrol", RCTRL),
            ("ctrl", LCTRL),
            ("lshift", LSHIFT),
            ("shift", LSHIFT),
            ("lalt", LALT),
            ("alt", LALT),
            ("lwin", LMETA),
            ("backspace", BACKSPACE),
            ("delete", DELETE),
            ("insert", INSERT),
            ("home", HOME),
            ("end", END),
            ("pgup", PAGE_UP),
            ("pgdn", PAGE_DOWN),
            ("`", GRAVE),
            ("-", MINUS),
            ("=", EQUAL),
            ("[", LEFT_BRACE),
            ("]", RIGHT_BRACE),
            (";", SEMICOLON),
            ("'", APOSTROPHE),
            (",", COMMA),
            (".", DOT),
            ("/", SLASH),
            ("\\", BACKSLASH),
        ];
        for (name, code) in table {
            assert_eq!(KeyCode::from_ahk_name(name), Some(*code), "{name}");
        }
        assert_eq!(KeyCode::from_ahk_name("nonsense"), None);
        assert_eq!(KeyCode::from_ahk_name(""), None);
    }

    #[test]
    fn evdev_codes_match_input_event_codes_h() {
        assert_eq!(key::A.0, 30);
        assert_eq!(key::ENTER.0, 28);
        assert_eq!(key::LCTRL.0, 29);
        assert_eq!(key::F12.0, 88);
        assert_eq!(key::F13.0, 183);
        assert_eq!(key::BTN_LEFT.0, 0x110);
        assert_eq!(key::BTN_EXTRA.0, 0x114);
        assert!(key::WHEEL_UP.0 >= WHEEL_BASE && key::WHEEL_DOWN.is_wheel());
    }

    #[test]
    fn scancode_main_block_equals_evdev() {
        assert_eq!(KeyCode::from_ahk_name("SC01E"), Some(key::A));
        assert_eq!(KeyCode::from_ahk_name("sc01e"), Some(key::A));
        assert_eq!(KeyCode::from_ahk_name("SC001"), Some(key::ESC));
        assert_eq!(KeyCode::from_ahk_name("SC002"), Some(key::D1));
        assert_eq!(KeyCode::from_ahk_name("SC00B"), Some(key::D0));
        assert_eq!(KeyCode::from_ahk_name("SC038"), Some(key::LALT));
        assert_eq!(KeyCode::from_ahk_name("SC039"), Some(key::SPACE));
        assert_eq!(KeyCode::from_ahk_name("SC03A"), Some(key::CAPS_LOCK));
        assert_eq!(KeyCode::from_ahk_name("SC03B"), Some(key::F1));
        assert_eq!(KeyCode::from_ahk_name("SC044"), Some(key::F10));
        assert_eq!(KeyCode::from_ahk_name("SC02A"), Some(key::LSHIFT));
        assert_eq!(KeyCode::from_ahk_name("SC057"), Some(key::F11));
        assert_eq!(KeyCode::from_ahk_name("SC058"), Some(key::F12));
        assert_eq!(KeyCode::from_ahk_name("SC064"), Some(key::F13));
        assert_eq!(KeyCode::from_ahk_name("SC076"), Some(key::F24));
    }

    #[test]
    fn scancode_extended_table() {
        let ext: &[(u16, KeyCode)] = &[
            (0x11C, key::KP_ENTER),
            (0x11D, key::RCTRL),
            (0x135, key::KP_DIV),
            (0x137, key::PRINT_SCREEN),
            (0x138, key::RALT),
            (0x145, key::NUM_LOCK),
            (0x147, key::HOME),
            (0x148, key::UP),
            (0x149, key::PAGE_UP),
            (0x14B, key::LEFT),
            (0x14D, key::RIGHT),
            (0x14F, key::END),
            (0x150, key::DOWN),
            (0x151, key::PAGE_DOWN),
            (0x152, key::INSERT),
            (0x153, key::DELETE),
            (0x15B, key::LMETA),
            (0x15C, key::RMETA),
            (0x15D, key::MENU),
        ];
        for (sc, code) in ext {
            assert_eq!(KeyCode::from_scancode(*sc), Some(*code), "{sc:#x}");
            assert_eq!(code.to_scancode(), Some(*sc), "{code:?}");
        }
        // AHK quirk: plain SC045 is Pause, NumLock is the extended SC145.
        assert_eq!(KeyCode::from_scancode(0x045), Some(key::PAUSE));
        assert_eq!(KeyCode::from_ahk_name("SC0145"), Some(key::NUM_LOCK));
        assert_eq!(KeyCode::from_scancode(0x054), None);
        assert_eq!(KeyCode::from_scancode(0x200), None);
        assert_eq!(KeyCode::from_ahk_name("SC"), None);
        assert_eq!(KeyCode::from_ahk_name("SCzz"), None);
    }

    #[test]
    fn scancode_round_trip_for_keyboard_keys() {
        for (code, name, _) in all_named_keys() {
            if code.is_mouse() {
                assert_eq!(code.to_scancode(), None, "{name}");
                continue;
            }
            let sc = code
                .to_scancode()
                .unwrap_or_else(|| panic!("{name} has no scan code"));
            assert_eq!(KeyCode::from_scancode(sc), Some(code), "{name}");
        }
    }

    #[test]
    fn unnamed_keys_fall_back_to_scancode_or_raw() {
        // KEY_102ND: no AHK name, but AHK writes it as SC056.
        let oem102 = KeyCode(86);
        assert_eq!(oem102.to_ahk_name(), None);
        assert_eq!(oem102.to_ahk_name_or_code(), "SC056");
        assert_eq!(KeyCode::from_ahk_name("SC056"), Some(oem102));
        // Something with neither.
        assert_eq!(KeyCode(113).to_ahk_name_or_code(), "KEY_113");
        assert_eq!(KeyCode::from_ahk_name("key_113"), Some(KeyCode(113)));
        assert_eq!(key::A.to_ahk_name_or_code(), "a");
    }

    #[test]
    fn classification_helpers() {
        assert!(key::BTN_LEFT.is_mouse_button() && key::BTN_LEFT.is_mouse());
        assert!(!key::BTN_LEFT.is_wheel());
        assert!(key::WHEEL_DOWN.is_wheel() && !key::WHEEL_DOWN.is_mouse_button());
        assert!(!key::A.is_mouse());
        assert_eq!(key::RCTRL.modifier(), Some(ModMask::CTRL));
        assert_eq!(key::LMETA.modifier(), Some(ModMask::SUPER));
        assert_eq!(key::A.modifier(), None);
    }
}
