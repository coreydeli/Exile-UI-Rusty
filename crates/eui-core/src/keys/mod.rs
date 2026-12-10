//! Hotkey and key-sequence models (no platform code).
//!
//! * [`KeyCode`] / [`key`]: Linux evdev key codes with the AHK key-name and scan-code tables.
//! * [`HotkeySpec`]: an AHK hotkey definition (`*~^!F1`) parsed from and rendered to AHK syntax.
//! * [`KeySeq`]: an AHK `SendInput` string (`^{a}^{v}{ENTER}`) parsed into [`KeyAction`]s.

mod hotkey;
mod seq;
mod table;

pub use hotkey::{HotkeyParseError, HotkeySpec};
pub use seq::{KeyAction, KeySeq, KeySeqError, KeySeqErrorKind, MouseButton};
pub use table::{KeyCode, WHEEL_BASE, all_named_keys, key};

bitflags::bitflags! {
    /// Modifier keys, AHK symbols `^` `+` `!` `#`.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct ModMask: u8 {
        /// Ctrl, AHK `^`.
        const CTRL = 0b0001;
        /// Shift, AHK `+`.
        const SHIFT = 0b0010;
        /// Alt, AHK `!`.
        const ALT = 0b0100;
        /// Super / Windows key, AHK `#`.
        const SUPER = 0b1000;
    }
}

impl ModMask {
    /// The AHK prefix symbols in canonical order (`^!+#`).
    pub fn to_ahk_prefix(self) -> String {
        let mut s = String::new();
        for (flag, sym) in [
            (Self::CTRL, '^'),
            (Self::ALT, '!'),
            (Self::SHIFT, '+'),
            (Self::SUPER, '#'),
        ] {
            if self.contains(flag) {
                s.push(sym);
            }
        }
        s
    }

    /// The modifier an AHK prefix symbol stands for.
    pub fn from_ahk_symbol(c: char) -> Option<Self> {
        match c {
            '^' => Some(Self::CTRL),
            '+' => Some(Self::SHIFT),
            '!' => Some(Self::ALT),
            '#' => Some(Self::SUPER),
            _ => None,
        }
    }

    /// The left-hand modifier keys for this mask, in press order.
    pub fn keys(self) -> Vec<KeyCode> {
        let mut v = Vec::new();
        for (flag, k) in [
            (Self::CTRL, key::LCTRL),
            (Self::SHIFT, key::LSHIFT),
            (Self::ALT, key::LALT),
            (Self::SUPER, key::LMETA),
        ] {
            if self.contains(flag) {
                v.push(k);
            }
        }
        v
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefix_rendering_and_symbols() {
        assert_eq!((ModMask::CTRL | ModMask::ALT).to_ahk_prefix(), "^!");
        assert_eq!(ModMask::all().to_ahk_prefix(), "^!+#");
        assert_eq!(ModMask::empty().to_ahk_prefix(), "");
        for (c, m) in [
            ('^', ModMask::CTRL),
            ('+', ModMask::SHIFT),
            ('!', ModMask::ALT),
            ('#', ModMask::SUPER),
        ] {
            assert_eq!(ModMask::from_ahk_symbol(c), Some(m));
        }
        assert_eq!(ModMask::from_ahk_symbol('a'), None);
    }

    #[test]
    fn keys_in_press_order() {
        assert_eq!(
            (ModMask::SHIFT | ModMask::CTRL).keys(),
            vec![key::LCTRL, key::LSHIFT]
        );
    }
}
