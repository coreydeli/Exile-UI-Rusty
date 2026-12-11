//! The physically-pressed key set shared between the X11 thread and the core (`InputStateApi`).

use std::sync::Mutex;

use eui_core::keys::{KeyCode, ModMask, key};
use eui_core::platform_api::InputStateApi;

/// Highest key code tracked (evdev `KEY_MAX` is `0x2ff`).
const CAPACITY_BITS: usize = 0x300;
const WORDS: usize = CAPACITY_BITS / 64;

/// A fixed-size bit set indexed by evdev key code.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeySet {
    words: [u64; WORDS],
}

impl KeySet {
    /// An empty set.
    pub const fn new() -> Self {
        Self { words: [0; WORDS] }
    }

    /// Sets or clears `key`. Codes outside the evdev range (wheel pseudo-codes) are ignored.
    pub fn set(&mut self, key: KeyCode, down: bool) {
        let i = usize::from(key.0);
        if i >= CAPACITY_BITS {
            return;
        }
        let (w, b) = (i / 64, i % 64);
        if down {
            self.words[w] |= 1 << b;
        } else {
            self.words[w] &= !(1 << b);
        }
    }

    /// Whether `key` is in the set.
    pub fn contains(&self, key: KeyCode) -> bool {
        let i = usize::from(key.0);
        i < CAPACITY_BITS && self.words[i / 64] & (1 << (i % 64)) != 0
    }

    /// Number of keys in the set.
    pub fn len(&self) -> usize {
        self.words.iter().map(|w| w.count_ones() as usize).sum()
    }

    /// `true` if no key is held.
    pub fn is_empty(&self) -> bool {
        self.words.iter().all(|w| *w == 0)
    }

    /// The held keys in ascending order.
    pub fn iter(&self) -> impl Iterator<Item = KeyCode> + '_ {
        (0..CAPACITY_BITS as u16)
            .map(KeyCode)
            .filter(|k| self.contains(*k))
    }

    /// Clears everything.
    pub fn clear(&mut self) {
        self.words = [0; WORDS];
    }
}

/// [`InputStateApi`] backed by a mutex-guarded [`KeySet`]. The platform thread updates it, any thread reads.
#[derive(Debug, Default)]
pub struct SharedInputState {
    keys: Mutex<KeySet>,
}

impl SharedInputState {
    /// An empty state.
    pub fn new() -> Self {
        Self::default()
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, KeySet> {
        // A poisoned lock only means a panic elsewhere while holding it; the bit set is always valid.
        self.keys.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Records a press or release.
    pub fn set(&self, key: KeyCode, down: bool) {
        self.lock().set(key, down);
    }

    /// Replaces the whole state (resync after a focus change).
    pub fn replace(&self, keys: KeySet) {
        *self.lock() = keys;
    }

    /// A copy of the current state.
    pub fn snapshot(&self) -> KeySet {
        self.lock().clone()
    }
}

/// The modifiers represented by a key set.
pub fn modifiers_of(keys: &KeySet) -> ModMask {
    let mut m = ModMask::empty();
    for (k, flag) in [
        (key::LCTRL, ModMask::CTRL),
        (key::RCTRL, ModMask::CTRL),
        (key::LSHIFT, ModMask::SHIFT),
        (key::RSHIFT, ModMask::SHIFT),
        (key::LALT, ModMask::ALT),
        (key::RALT, ModMask::ALT),
        (key::LMETA, ModMask::SUPER),
        (key::RMETA, ModMask::SUPER),
    ] {
        if keys.contains(k) {
            m |= flag;
        }
    }
    m
}

impl InputStateApi for SharedInputState {
    fn is_down(&self, key: KeyCode) -> bool {
        self.lock().contains(key)
    }

    fn held_modifiers(&self) -> ModMask {
        modifiers_of(&self.lock())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use eui_core::platform_api::ReleaseState;
    use std::time::{Duration, Instant};

    #[test]
    fn set_and_query() {
        let mut s = KeySet::new();
        assert!(s.is_empty());
        s.set(key::A, true);
        s.set(key::BTN_LEFT, true);
        s.set(key::WHEEL_UP, true); // ignored
        assert!(s.contains(key::A) && s.contains(key::BTN_LEFT) && !s.contains(key::WHEEL_UP));
        assert_eq!(s.len(), 2);
        assert_eq!(s.iter().collect::<Vec<_>>(), vec![key::A, key::BTN_LEFT]);
        s.set(key::A, false);
        assert!(!s.contains(key::A));
        s.clear();
        assert!(s.is_empty());
        // boundary
        s.set(KeyCode(0x2ff), true);
        assert!(s.contains(KeyCode(0x2ff)) && !s.contains(KeyCode(0x300)));
    }

    #[test]
    fn shared_state_implements_input_state() {
        let st = SharedInputState::new();
        assert!(!st.is_down(key::LCTRL));
        st.set(key::RCTRL, true);
        st.set(key::LSHIFT, true);
        assert!(st.is_down(key::RCTRL));
        assert_eq!(st.held_modifiers(), ModMask::CTRL | ModMask::SHIFT);

        let now = Instant::now();
        assert_eq!(
            st.wait_release_deadline(key::RCTRL, now + Duration::from_secs(9)),
            ReleaseState::Pending
        );
        assert_eq!(st.wait_release_deadline(key::RCTRL, now), ReleaseState::TimedOut);
        st.set(key::RCTRL, false);
        assert_eq!(st.wait_release_deadline(key::RCTRL, now), ReleaseState::Released);

        let mut fresh = KeySet::new();
        fresh.set(key::LALT, true);
        st.replace(fresh.clone());
        assert_eq!(st.snapshot(), fresh);
        assert_eq!(st.held_modifiers(), ModMask::ALT);
    }
}
