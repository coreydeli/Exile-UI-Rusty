//! Pure logic behind X11 hotkey grabs (ADR-0005 "Hotkeys"): key/button numbering, modifier masks,
//! lock-mask permutations and the mapping from a grab-triggering event back to hotkey ids.
//!
//! Nothing here talks to the X server, so everything is unit-tested without a display.

use eui_core::HotkeyId;
use eui_core::keys::{HotkeySpec, KeyCode, ModMask, WHEEL_BASE, key};

use crate::error::PlatformError;

/// X11 modifier bit: Shift.
pub const SHIFT_MASK: u16 = 0x01;
/// X11 modifier bit: Lock (Caps Lock).
pub const LOCK_MASK: u16 = 0x02;
/// X11 modifier bit: Control.
pub const CONTROL_MASK: u16 = 0x04;
/// X11 modifier bit: Mod1 (Alt).
pub const MOD1_MASK: u16 = 0x08;
/// X11 modifier bit: Mod2 (Num Lock on every common layout).
pub const MOD2_MASK: u16 = 0x10;
/// X11 modifier bit: Mod4 (Super / Windows).
pub const MOD4_MASK: u16 = 0x40;
/// `AnyModifier`: the wildcard modifier of `GrabKey` / `GrabButton`.
pub const ANY_MODIFIER: u16 = 1 << 15;
/// The eight real modifier bits of a core event `state`.
pub const MODIFIER_BITS: u16 = 0xff;

/// X keycodes are evdev codes plus this offset (the `evdev` and `libinput` keymaps, also on Xwayland).
pub const X_KEYCODE_OFFSET: u16 = 8;

/// Converts the hotkey model's modifiers to the X11 mask (`Ctrl=Control`, `Alt=Mod1`, `Super=Mod4`).
pub fn mods_to_x(mods: ModMask) -> u16 {
    let mut m = 0;
    if mods.contains(ModMask::SHIFT) {
        m |= SHIFT_MASK;
    }
    if mods.contains(ModMask::CTRL) {
        m |= CONTROL_MASK;
    }
    if mods.contains(ModMask::ALT) {
        m |= MOD1_MASK;
    }
    if mods.contains(ModMask::SUPER) {
        m |= MOD4_MASK;
    }
    m
}

/// The inverse of [`mods_to_x`]: reads the four modifiers we model out of an event `state`. Lock
/// bits, buttons and unknown modifiers are ignored.
pub fn x_to_mods(state: u16) -> ModMask {
    let mut m = ModMask::empty();
    if state & SHIFT_MASK != 0 {
        m |= ModMask::SHIFT;
    }
    if state & CONTROL_MASK != 0 {
        m |= ModMask::CTRL;
    }
    if state & MOD1_MASK != 0 {
        m |= ModMask::ALT;
    }
    if state & MOD4_MASK != 0 {
        m |= ModMask::SUPER;
    }
    m
}

/// The modifier bits the server uses for the lock keys (they vary with the keymap).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LockMasks {
    /// Caps Lock: always `LockMask`.
    pub caps: u16,
    /// Num Lock: normally `Mod2`.
    pub num: u16,
    /// Scroll Lock: `0` when no modifier carries it (the usual XKB default).
    pub scroll: u16,
}

impl Default for LockMasks {
    fn default() -> Self {
        Self {
            caps: LOCK_MASK,
            num: MOD2_MASK,
            scroll: 0,
        }
    }
}

/// `Num_Lock` keysym.
const XK_NUM_LOCK: u32 = 0xff7f;
/// `Scroll_Lock` keysym.
const XK_SCROLL_LOCK: u32 = 0xff14;

impl LockMasks {
    /// Finds the modifier bits of Num Lock and Scroll Lock from the keyboard and modifier mappings.
    ///
    /// * `min_keycode`, `keysyms_per_keycode`, `keysyms`: the `GetKeyboardMapping` reply.
    /// * `keycodes_per_modifier`, `modmap`: the `GetModifierMapping` reply (8 rows: Shift, Lock,
    ///   Control, Mod1 ... Mod5).
    pub fn detect(
        min_keycode: u8,
        keysyms_per_keycode: u8,
        keysyms: &[u32],
        keycodes_per_modifier: u8,
        modmap: &[u8],
    ) -> Self {
        let per = usize::from(keysyms_per_keycode.max(1));
        let keycodes_of = |sym: u32| -> Vec<u8> {
            keysyms
                .chunks(per)
                .enumerate()
                .filter(|(_, syms)| syms.contains(&sym))
                .filter_map(|(i, _)| u8::try_from(usize::from(min_keycode) + i).ok())
                .collect()
        };
        let k = usize::from(keycodes_per_modifier.max(1));
        let mask_of = |sym: u32| -> Option<u16> {
            let codes = keycodes_of(sym);
            modmap
                .chunks(k)
                .enumerate()
                .skip(3) // Shift, Lock and Control are never the lock keys we look for
                .find(|(_, row)| row.iter().any(|c| *c != 0 && codes.contains(c)))
                .map(|(i, _)| 1u16 << i)
        };
        let defaults = Self::default();
        Self {
            caps: LOCK_MASK,
            num: mask_of(XK_NUM_LOCK).unwrap_or(defaults.num),
            scroll: mask_of(XK_SCROLL_LOCK).unwrap_or(0),
        }
    }

    /// The union of all lock bits.
    pub fn all(&self) -> u16 {
        self.caps | self.num | self.scroll
    }

    /// Every combination of the lock bits (`2^n` for the `n` distinct non-zero locks), including `0`.
    pub fn permutations(&self) -> Vec<u16> {
        let mut bits: Vec<u16> = [self.caps, self.num, self.scroll]
            .into_iter()
            .filter(|b| *b != 0)
            .collect();
        bits.sort_unstable();
        bits.dedup();
        (0..1u32 << bits.len())
            .map(|combo| {
                bits.iter()
                    .enumerate()
                    .filter(|(i, _)| combo & (1 << i) != 0)
                    .fold(0, |acc, (_, b)| acc | *b)
            })
            .collect()
    }
}

/// The modifier arguments to register for one hotkey.
///
/// * not wildcard: the modifiers combined with every lock permutation (AHK ignores lock state);
/// * wildcard without modifiers: a single [`ANY_MODIFIER`] grab;
/// * wildcard with modifiers: every superset of the required modifiers (X11 cannot say "these and
///   any others", so the other `8 - n` bits are enumerated: at most 128 grabs).
pub fn grab_modifier_sets(mods: ModMask, wildcard: bool, locks: &LockMasks) -> Vec<u16> {
    let base = mods_to_x(mods);
    if !wildcard {
        return locks.permutations().into_iter().map(|l| base | l).collect();
    }
    if base == 0 {
        return vec![ANY_MODIFIER];
    }
    let free: Vec<u16> = (0..8).map(|i| 1u16 << i).filter(|b| base & b == 0).collect();
    (0..1u32 << free.len())
        .map(|combo| {
            free.iter()
                .enumerate()
                .filter(|(i, _)| combo & (1 << i) != 0)
                .fold(base, |acc, (_, b)| acc | *b)
        })
        .collect()
}

/// What triggers a grab: a keyboard key or a pointer button, in X11 numbering.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Trigger {
    /// An X11 keycode (`evdev + 8`).
    Key(u8),
    /// An X11 pointer button (1 left, 2 middle, 3 right, 4/5 wheel up/down, 6/7 wheel left/right,
    /// 8 `XButton1`, 9 `XButton2`).
    Button(u8),
}

impl Trigger {
    /// `true` for the four wheel buttons (4 to 7), which only ever produce instantaneous events.
    pub fn is_wheel(self) -> bool {
        matches!(self, Trigger::Button(4..=7))
    }

    /// The trigger for a key from the hotkey model.
    ///
    /// # Errors
    /// [`PlatformError::InvalidHotkey`] if the key has no X11 keycode (evdev codes above 247).
    pub fn from_key(key: KeyCode) -> Result<Self, PlatformError> {
        let c = key.0;
        if c >= WHEEL_BASE {
            return match key {
                key::WHEEL_UP => Ok(Trigger::Button(4)),
                key::WHEEL_DOWN => Ok(Trigger::Button(5)),
                key::WHEEL_LEFT => Ok(Trigger::Button(6)),
                key::WHEEL_RIGHT => Ok(Trigger::Button(7)),
                _ => Err(PlatformError::InvalidHotkey(format!("unknown wheel code {c:#x}"))),
            };
        }
        if key.is_mouse_button() {
            return Ok(Trigger::Button(match key {
                key::BTN_LEFT => 1,
                key::BTN_MIDDLE => 2,
                key::BTN_RIGHT => 3,
                key::BTN_SIDE => 8,
                _ => 9, // BTN_EXTRA
            }));
        }
        match u8::try_from(c + X_KEYCODE_OFFSET) {
            Ok(x) if c >= 1 => Ok(Trigger::Key(x)),
            _ => Err(PlatformError::InvalidHotkey(format!(
                "evdev code {c} has no X11 keycode"
            ))),
        }
    }

    /// The model key for an X11 keycode.
    pub fn key_from_keycode(x: u8) -> Option<KeyCode> {
        u16::from(x)
            .checked_sub(X_KEYCODE_OFFSET)
            .filter(|c| *c >= 1)
            .map(KeyCode)
    }

    /// The model key (or wheel pseudo-key) for an X11 pointer button.
    pub fn key_from_button(b: u8) -> Option<KeyCode> {
        Some(match b {
            1 => key::BTN_LEFT,
            2 => key::BTN_MIDDLE,
            3 => key::BTN_RIGHT,
            4 => key::WHEEL_UP,
            5 => key::WHEEL_DOWN,
            6 => key::WHEEL_LEFT,
            7 => key::WHEEL_RIGHT,
            8 => key::BTN_SIDE,
            9 => key::BTN_EXTRA,
            _ => return None,
        })
    }

    /// The model key of this trigger.
    pub fn key(self) -> Option<KeyCode> {
        match self {
            Trigger::Key(k) => Self::key_from_keycode(k),
            Trigger::Button(b) => Self::key_from_button(b),
        }
    }
}

/// One X11 grab (all permutations share it) and the hotkeys that fan out from it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GrabEntry {
    /// What is grabbed.
    pub trigger: Trigger,
    /// Required modifiers.
    pub mods: ModMask,
    /// `*`: extra modifiers allowed.
    pub wildcard: bool,
    /// `~`: replay the event to the game. `true` only if **every** hotkey of the entry is
    /// pass-through (one blocking binding makes the whole grab blocking).
    pub passthrough: bool,
    /// The hotkeys that fire for this grab, in registration order.
    pub ids: Vec<HotkeyId>,
}

impl GrabEntry {
    fn matches(&self, trigger: Trigger, state_mods: ModMask) -> bool {
        self.trigger == trigger
            && if self.wildcard {
                state_mods.contains(self.mods)
            } else {
                state_mods == self.mods
            }
    }
}

/// The set of grabs derived from a hotkey list: one entry per distinct (trigger, mods, wildcard).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct GrabTable {
    entries: Vec<GrabEntry>,
}

impl GrabTable {
    /// Builds the table. Hotkeys that share (key, mods, wildcard) share one grab (X11 would only keep
    /// one of two identical grabs of the same client) and all of their ids fire.
    ///
    /// # Errors
    /// [`PlatformError::InvalidHotkey`] for a key without X11 representation.
    pub fn build(keys: &[(HotkeyId, HotkeySpec)]) -> Result<Self, PlatformError> {
        let mut entries: Vec<GrabEntry> = Vec::new();
        for (id, spec) in keys {
            let trigger = Trigger::from_key(spec.key)?;
            match entries
                .iter_mut()
                .find(|e| e.trigger == trigger && e.mods == spec.mods && e.wildcard == spec.wildcard)
            {
                Some(e) => {
                    e.passthrough &= spec.passthrough;
                    if !e.ids.contains(id) {
                        e.ids.push(*id);
                    }
                }
                None => entries.push(GrabEntry {
                    trigger,
                    mods: spec.mods,
                    wildcard: spec.wildcard,
                    passthrough: spec.passthrough,
                    ids: vec![*id],
                }),
            }
        }
        Ok(Self { entries })
    }

    /// The grabs to install.
    pub fn entries(&self) -> &[GrabEntry] {
        &self.entries
    }

    /// `true` when nothing is grabbed.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }

    /// Finds the entry a triggering event belongs to: exact modifier matches beat wildcards, and
    /// among wildcards the one requiring the most modifiers wins (the most specific binding).
    pub fn resolve(&self, trigger: Trigger, state: u16) -> Option<&GrabEntry> {
        let state_mods = x_to_mods(state & MODIFIER_BITS);
        self.entries
            .iter()
            .filter(|e| e.matches(trigger, state_mods))
            .max_by_key(|e| (!e.wildcard, e.mods.bits().count_ones()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hk(s: &str) -> HotkeySpec {
        HotkeySpec::parse_ahk(s).unwrap()
    }

    #[test]
    fn mod_mask_roundtrip() {
        for bits in 0..16u8 {
            let m = ModMask::from_bits_truncate(bits);
            assert_eq!(x_to_mods(mods_to_x(m)), m);
        }
        assert_eq!(mods_to_x(ModMask::CTRL | ModMask::ALT), CONTROL_MASK | MOD1_MASK);
        assert_eq!(mods_to_x(ModMask::SHIFT | ModMask::SUPER), SHIFT_MASK | MOD4_MASK);
        // lock bits and button bits are ignored when reading a state
        assert_eq!(
            x_to_mods(LOCK_MASK | MOD2_MASK | 0x100 | CONTROL_MASK),
            ModMask::CTRL
        );
    }

    #[test]
    fn lock_permutations() {
        let d = LockMasks::default();
        let mut p = d.permutations();
        p.sort_unstable();
        assert_eq!(p, vec![0, LOCK_MASK, MOD2_MASK, LOCK_MASK | MOD2_MASK]);

        let three = LockMasks {
            caps: LOCK_MASK,
            num: MOD2_MASK,
            scroll: 0x80,
        };
        let p = three.permutations();
        assert_eq!(p.len(), 8);
        let mut uniq = p.clone();
        uniq.sort_unstable();
        uniq.dedup();
        assert_eq!(uniq.len(), 8);
        assert!(p.contains(&0) && p.contains(&(LOCK_MASK | MOD2_MASK | 0x80)));
        assert_eq!(three.all(), LOCK_MASK | MOD2_MASK | 0x80);

        // identical bits collapse
        let dup = LockMasks {
            caps: LOCK_MASK,
            num: LOCK_MASK,
            scroll: 0,
        };
        assert_eq!(dup.permutations().len(), 2);
    }

    #[test]
    fn lock_mask_detection_from_mappings() {
        // keycodes 8..=11 with 2 keysyms each. Num_Lock at keycode 10, Scroll_Lock at keycode 11.
        let keysyms = [0x61, 0, 0x62, 0, XK_NUM_LOCK, 0, XK_SCROLL_LOCK, 0];
        // 2 keycodes per modifier. Rows: Shift, Lock, Control, Mod1, Mod2, Mod3, Mod4, Mod5
        let mut modmap = [0u8; 16];
        modmap[8] = 10; // Mod2 row (index 4) holds keycode 10 (Num_Lock)
        modmap[10] = 11; // Mod3 row (index 5) holds keycode 11 (Scroll_Lock)
        let l = LockMasks::detect(8, 2, &keysyms, 2, &modmap);
        assert_eq!(
            l,
            LockMasks {
                caps: LOCK_MASK,
                num: 0x10,
                scroll: 0x20
            }
        );

        // Num_Lock on Mod5, no Scroll_Lock modifier
        let mut modmap = [0u8; 16];
        modmap[14] = 10;
        let l = LockMasks::detect(8, 2, &keysyms, 2, &modmap);
        assert_eq!(l.num, 0x80);
        assert_eq!(l.scroll, 0);

        // nothing mapped: defaults
        assert_eq!(
            LockMasks::detect(8, 2, &keysyms, 2, &[0u8; 16]),
            LockMasks::default()
        );
    }

    #[test]
    fn modifier_sets() {
        let locks = LockMasks::default();
        // plain `capslock`: 4 lock permutations, nothing else
        let mut s = grab_modifier_sets(ModMask::empty(), false, &locks);
        s.sort_unstable();
        assert_eq!(s, vec![0, 2, 16, 18]);
        // `^F1`
        let mut s = grab_modifier_sets(ModMask::CTRL, false, &locks);
        s.sort_unstable();
        assert_eq!(s, vec![4, 6, 20, 22]);
        // `*capslock`: one AnyModifier grab
        assert_eq!(
            grab_modifier_sets(ModMask::empty(), true, &locks),
            vec![ANY_MODIFIER]
        );
        // `*^a`: every superset of Control: 2^7 sets, all contain Control, all distinct
        let s = grab_modifier_sets(ModMask::CTRL, true, &locks);
        assert_eq!(s.len(), 128);
        assert!(s.iter().all(|m| m & CONTROL_MASK != 0 && *m <= 0xff));
        let mut u = s.clone();
        u.sort_unstable();
        u.dedup();
        assert_eq!(u.len(), 128);
        assert!(s.contains(&(CONTROL_MASK | SHIFT_MASK | LOCK_MASK)));
    }

    #[test]
    fn key_and_button_numbering() {
        assert_eq!(Trigger::from_key(key::CAPS_LOCK).unwrap(), Trigger::Key(66)); // evdev 58 + 8
        assert_eq!(Trigger::from_key(key::ESC).unwrap(), Trigger::Key(9));
        assert_eq!(Trigger::from_key(key::BTN_LEFT).unwrap(), Trigger::Button(1));
        assert_eq!(Trigger::from_key(key::BTN_MIDDLE).unwrap(), Trigger::Button(2));
        assert_eq!(Trigger::from_key(key::BTN_RIGHT).unwrap(), Trigger::Button(3));
        assert_eq!(Trigger::from_key(key::BTN_SIDE).unwrap(), Trigger::Button(8));
        assert_eq!(Trigger::from_key(key::BTN_EXTRA).unwrap(), Trigger::Button(9));
        assert_eq!(Trigger::from_key(key::WHEEL_UP).unwrap(), Trigger::Button(4));
        assert_eq!(Trigger::from_key(key::WHEEL_DOWN).unwrap(), Trigger::Button(5));
        assert_eq!(Trigger::from_key(key::WHEEL_LEFT).unwrap(), Trigger::Button(6));
        assert_eq!(Trigger::from_key(key::WHEEL_RIGHT).unwrap(), Trigger::Button(7));
        assert!(Trigger::from_key(KeyCode(248)).is_err());
        assert!(Trigger::from_key(KeyCode(0)).is_err());
        assert!(Trigger::from_key(KeyCode(0x2100)).is_err());
        assert!(
            Trigger::Button(4).is_wheel() && !Trigger::Button(8).is_wheel() && !Trigger::Key(66).is_wheel()
        );
        // reverse mapping
        for k in [
            key::A,
            key::F2,
            key::CAPS_LOCK,
            key::BTN_LEFT,
            key::BTN_EXTRA,
            key::WHEEL_DOWN,
        ] {
            assert_eq!(Trigger::from_key(k).unwrap().key(), Some(k));
        }
        assert_eq!(Trigger::key_from_keycode(7), None);
        assert_eq!(Trigger::key_from_button(10), None);
    }

    #[test]
    fn table_merges_and_resolves() {
        let table = GrabTable::build(&[
            (HotkeyId(1), hk("*capslock")),
            (HotkeyId(2), hk("*~capslock")), // same grab as 1, mixed pass-through => blocking
            (HotkeyId(3), hk("~F2")),
            (HotkeyId(4), hk("^F2")),
            (HotkeyId(5), hk("*F2")),
            (HotkeyId(6), hk("*^!F2")),
            (HotkeyId(1), hk("*capslock")), // duplicate id ignored
        ])
        .unwrap();
        assert_eq!(table.entries().len(), 5);
        let caps = table.resolve(Trigger::Key(66), 0).unwrap();
        assert_eq!(caps.ids, vec![HotkeyId(1), HotkeyId(2)]);
        assert!(!caps.passthrough);
        // wildcard capslock fires with shift held too
        assert_eq!(table.resolve(Trigger::Key(66), SHIFT_MASK).unwrap().ids, caps.ids);

        let f2 = Trigger::from_key(key::F2).unwrap();
        // exact beats wildcard
        assert_eq!(table.resolve(f2, 0).unwrap().ids, vec![HotkeyId(3)]);
        assert!(table.resolve(f2, 0).unwrap().passthrough);
        assert_eq!(table.resolve(f2, CONTROL_MASK).unwrap().ids, vec![HotkeyId(4)]);
        // lock bits never matter
        assert_eq!(
            table.resolve(f2, LOCK_MASK | MOD2_MASK).unwrap().ids,
            vec![HotkeyId(3)]
        );
        // shift: only the plain wildcard matches
        assert_eq!(table.resolve(f2, SHIFT_MASK).unwrap().ids, vec![HotkeyId(5)]);
        // ctrl+alt+shift: the most specific wildcard (`*^!`) wins over `*`
        assert_eq!(
            table
                .resolve(f2, CONTROL_MASK | MOD1_MASK | SHIFT_MASK)
                .unwrap()
                .ids,
            vec![HotkeyId(6)]
        );
        // unknown trigger
        assert!(table.resolve(Trigger::Key(200), 0).is_none());
        assert!(GrabTable::build(&[(HotkeyId(1), HotkeySpec::new(KeyCode(900)))]).is_err());
        assert!(GrabTable::default().is_empty());
    }
}
