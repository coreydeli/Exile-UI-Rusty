//! Auto-repeat filtering for grabbed keys (spec T03 note 3).
//!
//! While a key is held the X server (without `DetectableAutoRepeat`) delivers a `KeyRelease` +
//! `KeyPress` pair with the same timestamp for every repeat. A hotkey `Release` must only fire on the
//! physical release, so a release that is immediately followed by a press of the same key at the
//! same time is a synthetic one and is dropped (and the press is a repeat of a key that is still
//! held).

/// The parts of a core key event the filter needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KeyEvt {
    /// `true` for `KeyPress`, `false` for `KeyRelease`.
    pub press: bool,
    /// X11 keycode.
    pub keycode: u8,
    /// Server timestamp in milliseconds.
    pub time: u32,
}

/// Timestamps of a synthetic pair may differ by a rounding millisecond or two.
const SAME_TIME_TOLERANCE_MS: u32 = 2;

/// `true` if `release` is the synthetic half of an auto-repeat pair, given the event that follows it
/// in the queue. `next` must be the genuinely next event: when `release` is the last queued event the
/// caller first needs to make sure the connection is drained (a round trip) before passing `None`.
pub fn is_repeat_release(release: &KeyEvt, next: Option<&KeyEvt>) -> bool {
    !release.press
        && next.is_some_and(|n| {
            n.press && n.keycode == release.keycode && n.time.abs_diff(release.time) <= SAME_TIME_TOLERANCE_MS
        })
}

/// Removes the synthetic release+press pairs from a sequence (the batch form of [`is_repeat_release`],
/// used by the tests and the probe's trace output). The press that completes a pair is dropped too,
/// the key never went up as far as the user is concerned.
pub fn collapse_repeats(events: &[KeyEvt]) -> Vec<KeyEvt> {
    let mut out = Vec::with_capacity(events.len());
    let mut i = 0;
    while i < events.len() {
        if is_repeat_release(&events[i], events.get(i + 1)) {
            i += 2;
        } else {
            out.push(events[i]);
            i += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(keycode: u8, time: u32) -> KeyEvt {
        KeyEvt {
            press: true,
            keycode,
            time,
        }
    }
    fn r(keycode: u8, time: u32) -> KeyEvt {
        KeyEvt {
            press: false,
            keycode,
            time,
        }
    }

    #[test]
    fn single_tap_is_untouched() {
        let seq = [p(66, 100), r(66, 180)];
        assert_eq!(collapse_repeats(&seq), seq);
    }

    #[test]
    fn held_key_with_repeats_collapses_to_press_and_final_release() {
        // press, then three repeat pairs, then the physical release
        let seq = [
            p(66, 100),
            r(66, 600),
            p(66, 600),
            r(66, 633),
            p(66, 633),
            r(66, 666),
            p(66, 667), // 1 ms jitter
            r(66, 700),
        ];
        assert_eq!(collapse_repeats(&seq), vec![p(66, 100), r(66, 700)]);
    }

    #[test]
    fn real_release_followed_by_a_new_tap_is_kept() {
        // release at 200, the user presses again at 350: distinct timestamps
        let seq = [p(66, 100), r(66, 200), p(66, 350), r(66, 400)];
        assert_eq!(collapse_repeats(&seq), seq);
    }

    #[test]
    fn different_key_is_not_a_repeat() {
        let seq = [p(66, 100), p(67, 105), r(66, 200), p(67, 200), r(67, 300)];
        // release of 66 followed by press of 67 at the same time: not the same key
        assert_eq!(collapse_repeats(&seq), seq);
        assert!(!is_repeat_release(&r(66, 1), Some(&p(67, 1))));
    }

    #[test]
    fn interleaved_keys_each_filtered_independently_when_adjacent() {
        let seq = [
            p(10, 0),
            p(20, 5),
            r(10, 500),
            p(10, 500),
            r(20, 505),
            p(20, 505),
            r(10, 600),
            r(20, 610),
        ];
        assert_eq!(
            collapse_repeats(&seq),
            vec![p(10, 0), p(20, 5), r(10, 600), r(20, 610)]
        );
    }

    #[test]
    fn release_without_a_following_event_is_real() {
        assert!(!is_repeat_release(&r(66, 1), None));
        assert!(
            !is_repeat_release(&p(66, 1), Some(&p(66, 1))),
            "only releases can be synthetic"
        );
        assert!(!is_repeat_release(&r(66, 1), Some(&r(66, 1))));
    }
}
