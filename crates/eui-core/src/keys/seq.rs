//! `KeySeq`: AHK `SendInput` strings parsed into key actions.

use super::{KeyCode, ModMask, key};

/// A mouse button that can be clicked.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum MouseButton {
    /// Primary button (`BTN_LEFT`, AHK `LButton`).
    Left,
    /// Secondary button (`BTN_RIGHT`, AHK `RButton`).
    Right,
    /// Wheel button (`BTN_MIDDLE`, AHK `MButton`).
    Middle,
    /// Back button (`BTN_SIDE`, AHK `XButton1`).
    X1,
    /// Forward button (`BTN_EXTRA`, AHK `XButton2`).
    X2,
}

impl MouseButton {
    /// The evdev pseudo key code of the button.
    pub const fn key_code(self) -> KeyCode {
        match self {
            Self::Left => key::BTN_LEFT,
            Self::Right => key::BTN_RIGHT,
            Self::Middle => key::BTN_MIDDLE,
            Self::X1 => key::BTN_SIDE,
            Self::X2 => key::BTN_EXTRA,
        }
    }

    /// The button for a `BTN_*` key code.
    pub fn from_key_code(code: KeyCode) -> Option<Self> {
        [Self::Left, Self::Right, Self::Middle, Self::X1, Self::X2]
            .into_iter()
            .find(|b| b.key_code() == code)
    }
}

/// One step of a parsed key sequence.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeyAction {
    /// Press and hold a key (`{LControl down}`).
    Down(KeyCode),
    /// Release a key (`{LControl up}`).
    Up(KeyCode),
    /// Press and release `key` while `mods` are held (`^{c}`, `{ENTER}`).
    Tap {
        /// The key.
        key: KeyCode,
        /// Modifiers held around the tap.
        mods: ModMask,
    },
    /// Click a mouse button while `mods` are held (`+{Click}`, `{LButton}`).
    Click {
        /// The button.
        button: MouseButton,
        /// Modifiers held around the click.
        mods: ModMask,
    },
}

/// What went wrong while parsing a key sequence.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum KeySeqErrorKind {
    /// A `{` without a matching `}`.
    #[error("unterminated `{{`")]
    Unterminated,
    /// A `}` without a preceding `{`.
    #[error("unmatched `}}` (write `{{}}}}` to send a brace)")]
    UnmatchedBrace,
    /// `{}` with nothing inside.
    #[error("empty `{{}}`")]
    EmptyBraces,
    /// A key name inside braces that is not known.
    #[error("unknown key `{0}`")]
    UnknownKey(String),
    /// A character that cannot be sent as a key (non-ASCII or unmapped).
    #[error("cannot send character `{0}`")]
    UnsupportedChar(char),
    /// A modifier prefix (`^ + ! #`) with nothing to apply to.
    #[error("modifier prefix without a key")]
    DanglingModifier,
    /// Modifier prefixes combined with `down`/`up` (not supported).
    #[error("modifiers cannot be combined with `down`/`up`")]
    ModifiersWithDownUp,
    /// An unsupported `{key arg}` form (`{Blind}`, `{Click 10 20}`, ...).
    #[error("unsupported construct `{0}`")]
    Unsupported(String),
    /// A bad argument such as `{Tab foo}`.
    #[error("invalid argument `{0}`")]
    BadArgument(String),
    /// A repeat count that is zero or too large.
    #[error("repeat count `{0}` out of range (1..=1000)")]
    BadRepeat(String),
}

/// A parse error with the byte offset in the input where it was detected.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("at byte {pos}: {kind}")]
pub struct KeySeqError {
    /// Byte offset into the input string.
    pub pos: usize,
    /// What went wrong.
    pub kind: KeySeqErrorKind,
}

/// A parsed `SendInput` string.
///
/// Supported syntax (every form used by the AHK sources): modifier prefixes `^ + ! #` applying to
/// the next key, `{Key}`, `{Key down}`, `{Key up}`, `{Key N}` (repeat), `{Click}` /
/// `{Click Right}`, mouse names such as `{LButton}`, escaped literals (`{{}`, `{}}`, `{^}` ...),
/// and raw characters (`^v`, `a`, `A` = Shift+a). Key names follow [`KeyCode::from_ahk_name`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeySeq {
    actions: Vec<KeyAction>,
}

/// Maximum repeat count accepted for `{key N}`.
const MAX_REPEAT: usize = 1000;

impl KeySeq {
    /// Parses AHK `SendInput` syntax.
    pub fn parse(input: &str) -> Result<Self, KeySeqError> {
        let mut actions = Vec::new();
        let mut mods = ModMask::empty();
        let mut mods_pos = 0;
        let mut i = 0; // byte offset

        while let Some(c) = input[i..].chars().next() {
            let pos = i;
            i += c.len_utf8();
            if let Some(m) = ModMask::from_ahk_symbol(c) {
                if mods.is_empty() {
                    mods_pos = pos;
                }
                mods |= m;
                continue;
            }
            let err = |kind| KeySeqError { pos, kind };
            match c {
                '{' => {
                    let rest = &input[i..];
                    // `{}}` sends a literal `}`: the first `}` ends an (empty) name.
                    let (token, consumed) = if rest.starts_with("}}") {
                        ("}", 2)
                    } else {
                        let end = rest.find('}').ok_or_else(|| err(KeySeqErrorKind::Unterminated))?;
                        (&rest[..end], end + 1)
                    };
                    i += consumed;
                    parse_brace(token, mods, pos, &mut actions)?;
                    mods = ModMask::empty();
                }
                '}' => return Err(err(KeySeqErrorKind::UnmatchedBrace)),
                '(' | ')' => return Err(err(KeySeqErrorKind::Unsupported(c.to_string()))),
                other => {
                    let (code, shift) =
                        char_key(other).ok_or_else(|| err(KeySeqErrorKind::UnsupportedChar(other)))?;
                    let m = if shift { mods | ModMask::SHIFT } else { mods };
                    actions.push(KeyAction::Tap { key: code, mods: m });
                    mods = ModMask::empty();
                }
            }
        }
        if !mods.is_empty() {
            return Err(KeySeqError {
                pos: mods_pos,
                kind: KeySeqErrorKind::DanglingModifier,
            });
        }
        Ok(Self { actions })
    }

    /// The parsed steps in order.
    pub fn actions(&self) -> &[KeyAction] {
        &self.actions
    }

    /// `true` if the sequence has no steps.
    pub fn is_empty(&self) -> bool {
        self.actions.is_empty()
    }

    /// Builds a sequence from steps.
    pub fn from_actions(actions: Vec<KeyAction>) -> Self {
        Self { actions }
    }

    /// A single chord tap: all but the last key are held as modifiers (`tap(&[LCTRL, C])`).
    pub fn chord(chord: &[KeyCode]) -> Self {
        let Some((last, held)) = chord.split_last() else {
            return Self::default();
        };
        let mut mods = ModMask::empty();
        let mut others = Vec::new();
        for k in held {
            match k.modifier() {
                Some(m) => mods |= m,
                None => others.push(*k),
            }
        }
        let mut actions: Vec<KeyAction> = others.iter().map(|k| KeyAction::Down(*k)).collect();
        actions.push(KeyAction::Tap { key: *last, mods });
        actions.extend(others.iter().rev().map(|k| KeyAction::Up(*k)));
        Self { actions }
    }
}

impl IntoIterator for KeySeq {
    type Item = KeyAction;
    type IntoIter = std::vec::IntoIter<KeyAction>;
    fn into_iter(self) -> Self::IntoIter {
        self.actions.into_iter()
    }
}

impl<'a> IntoIterator for &'a KeySeq {
    type Item = &'a KeyAction;
    type IntoIter = std::slice::Iter<'a, KeyAction>;
    fn into_iter(self) -> Self::IntoIter {
        self.actions.iter()
    }
}

impl std::str::FromStr for KeySeq {
    type Err = KeySeqError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

/// US-layout shifted symbols and the unshifted key they live on.
const SHIFTED: &[(char, char)] = &[
    ('~', '`'),
    ('!', '1'),
    ('@', '2'),
    ('#', '3'),
    ('$', '4'),
    ('%', '5'),
    ('^', '6'),
    ('&', '7'),
    ('*', '8'),
    ('(', '9'),
    (')', '0'),
    ('_', '-'),
    ('+', '='),
    ('{', '['),
    ('}', ']'),
    ('|', '\\'),
    (':', ';'),
    ('"', '\''),
    ('<', ','),
    ('>', '.'),
    ('?', '/'),
];

/// Maps a character to the key that produces it on a US layout, and whether Shift is needed.
fn char_key(c: char) -> Option<(KeyCode, bool)> {
    match c {
        ' ' => return Some((key::SPACE, false)),
        '\n' | '\r' => return Some((key::ENTER, false)),
        '\t' => return Some((key::TAB, false)),
        _ => {}
    }
    if !c.is_ascii() {
        return None;
    }
    let by_name = |ch: char| KeyCode::from_ahk_name(ch.encode_utf8(&mut [0; 4]));
    if let Some(&(_, base)) = SHIFTED.iter().find(|(s, _)| *s == c) {
        return by_name(base).map(|k| (k, true));
    }
    if c.is_ascii_uppercase() {
        return by_name(c.to_ascii_lowercase()).map(|k| (k, true));
    }
    // letters, digits, unshifted punctuation
    by_name(c).filter(|k| !k.is_mouse()).map(|k| (k, false))
}

/// Parses the inside of `{...}` and appends actions.
fn parse_brace(token: &str, mods: ModMask, pos: usize, out: &mut Vec<KeyAction>) -> Result<(), KeySeqError> {
    let err = |kind| KeySeqError { pos, kind };
    let mut parts = token.split_whitespace();
    let Some(name) = parts.next() else {
        // `{}` has no name; `{ }` is likewise empty. (`{}}` was handled by the caller.)
        return Err(err(KeySeqErrorKind::EmptyBraces));
    };
    let arg = parts.next();
    if let Some(extra) = parts.next() {
        return Err(err(KeySeqErrorKind::Unsupported(format!(
            "{name} {} {extra}",
            arg.unwrap_or("")
        ))));
    }
    let lname = name.to_ascii_lowercase();

    // {Click} / {Click Right}
    if lname == "click" {
        let button = match arg.map(str::to_ascii_lowercase).as_deref() {
            None | Some("left") | Some("l") => MouseButton::Left,
            Some("right") | Some("r") => MouseButton::Right,
            Some("middle") | Some("m") => MouseButton::Middle,
            Some("x1") => MouseButton::X1,
            Some("x2") => MouseButton::X2,
            Some(other) => return Err(err(KeySeqErrorKind::Unsupported(format!("Click {other}")))),
        };
        out.push(KeyAction::Click { button, mods });
        return Ok(());
    }
    if matches!(lname.as_str(), "blind" | "raw" | "text" | "asc" | "vk" | "sc") {
        return Err(err(KeySeqErrorKind::Unsupported(token.to_owned())));
    }

    // Single character names are literals (`{^}`, `{!}`, `{{}`, `{a}`). Letters are case-insensitive
    // inside braces; shifted symbols still need Shift.
    let mut chars = name.chars();
    let single = match (chars.next(), chars.next()) {
        (Some(c), None) => Some(c),
        _ => None,
    };
    let target: (KeyCode, bool) = match single {
        Some(c) => {
            let c = if c.is_ascii_alphabetic() {
                c.to_ascii_lowercase()
            } else {
                c
            };
            char_key(c).ok_or_else(|| err(KeySeqErrorKind::UnknownKey(name.to_owned())))?
        }
        None => (
            KeyCode::from_ahk_name(name).ok_or_else(|| err(KeySeqErrorKind::UnknownKey(name.to_owned())))?,
            false,
        ),
    };
    let (code, shift) = target;
    let tap_mods = if shift { mods | ModMask::SHIFT } else { mods };

    let push_one = |out: &mut Vec<KeyAction>| match MouseButton::from_key_code(code) {
        Some(button) => out.push(KeyAction::Click {
            button,
            mods: tap_mods,
        }),
        None => out.push(KeyAction::Tap {
            key: code,
            mods: tap_mods,
        }),
    };

    match arg.map(str::to_ascii_lowercase).as_deref() {
        None => push_one(out),
        Some("down") | Some("up") => {
            if !mods.is_empty() {
                return Err(err(KeySeqErrorKind::ModifiersWithDownUp));
            }
            let action = if arg.is_some_and(|a| a.eq_ignore_ascii_case("down")) {
                KeyAction::Down(code)
            } else {
                KeyAction::Up(code)
            };
            out.push(action);
        }
        Some(n) if n.chars().all(|c| c.is_ascii_digit()) => {
            let count: usize = n.parse().unwrap_or(0);
            if count == 0 || count > MAX_REPEAT {
                return Err(err(KeySeqErrorKind::BadRepeat(n.to_owned())));
            }
            for _ in 0..count {
                push_one(out);
            }
        }
        Some(other) => return Err(err(KeySeqErrorKind::BadArgument(other.to_owned()))),
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use KeyAction::{Click, Down, Tap, Up};

    fn parse(s: &str) -> Vec<KeyAction> {
        KeySeq::parse(s)
            .unwrap_or_else(|e| panic!("`{s}`: {e}"))
            .actions()
            .to_vec()
    }

    fn tap(k: KeyCode) -> KeyAction {
        Tap {
            key: k,
            mods: ModMask::empty(),
        }
    }
    fn ctrl(k: KeyCode) -> KeyAction {
        Tap {
            key: k,
            mods: ModMask::CTRL,
        }
    }

    #[test]
    fn copy_and_paste_chords() {
        assert_eq!(parse("^{c}"), vec![ctrl(key::C)]);
        assert_eq!(parse("^{f}"), vec![ctrl(key::F)]);
        assert_eq!(
            parse("^{a}^{v}{ENTER}"),
            vec![ctrl(key::A), ctrl(key::V), tap(key::ENTER)]
        );
        assert_eq!(
            parse("{ENTER}^v{ENTER}"),
            vec![tap(key::ENTER), ctrl(key::V), tap(key::ENTER)]
        );
    }

    #[test]
    fn named_keys_in_braces() {
        assert_eq!(parse("{ESC}"), vec![tap(key::ESC)]);
        assert_eq!(parse("{Tab}"), vec![tap(key::TAB)]);
        assert_eq!(parse("{Space}"), vec![tap(key::SPACE)]);
        assert_eq!(parse("{BS}"), vec![tap(key::BACKSPACE)]);
        assert_eq!(parse("{Del}"), vec![tap(key::DELETE)]);
        assert_eq!(parse("{END}"), vec![tap(key::END)]);
        assert_eq!(
            parse("{DEL}^{v}{Enter}"),
            vec![tap(key::DELETE), ctrl(key::V), tap(key::ENTER)]
        );
    }

    #[test]
    fn down_and_up() {
        assert_eq!(parse("{LControl down}"), vec![Down(key::LCTRL)]);
        assert_eq!(parse("{LControl up}"), vec![Up(key::LCTRL)]);
        assert_eq!(parse("{ESC down}"), vec![Down(key::ESC)]);
        assert_eq!(parse("{ESC up}"), vec![Up(key::ESC)]);
        // the dynamic forms AHK builds at runtime: "{" key " DOWN}" / " UP}"
        assert_eq!(parse("{tab DOWN}"), vec![Down(key::TAB)]);
        assert_eq!(parse("{capslock UP}"), vec![Up(key::CAPS_LOCK)]);
        assert_eq!(parse("{f1}"), vec![tap(key::F1)]);
        assert_eq!(parse("{SC03B}"), vec![tap(key::F1)]);
    }

    #[test]
    fn super_shift_combo() {
        assert_eq!(
            parse("#+{s}"),
            vec![Tap {
                key: key::S,
                mods: ModMask::SUPER | ModMask::SHIFT
            }]
        );
    }

    #[test]
    fn mouse_clicks() {
        assert_eq!(
            parse("{Click}"),
            vec![Click {
                button: MouseButton::Left,
                mods: ModMask::empty()
            }]
        );
        assert_eq!(
            parse("+{Click}"),
            vec![Click {
                button: MouseButton::Left,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("^{Click Right}"),
            vec![Click {
                button: MouseButton::Right,
                mods: ModMask::CTRL
            }]
        );
        assert_eq!(
            parse("{LButton}"),
            vec![Click {
                button: MouseButton::Left,
                mods: ModMask::empty()
            }]
        );
        assert_eq!(
            parse("{RButton}"),
            vec![Click {
                button: MouseButton::Right,
                mods: ModMask::empty()
            }]
        );
        assert_eq!(parse("{LButton down}"), vec![Down(key::BTN_LEFT)]);
    }

    #[test]
    fn repeats() {
        assert_eq!(parse("{Tab 3}"), vec![tap(key::TAB); 3]);
        assert_eq!(parse("^{Down 2}"), vec![ctrl(key::DOWN); 2]);
        assert!(matches!(
            KeySeq::parse("{Tab 0}"),
            Err(KeySeqError {
                kind: KeySeqErrorKind::BadRepeat(_),
                ..
            })
        ));
        assert!(matches!(
            KeySeq::parse("{Tab 5000}"),
            Err(KeySeqError {
                kind: KeySeqErrorKind::BadRepeat(_),
                ..
            })
        ));
    }

    #[test]
    fn raw_characters() {
        assert_eq!(parse("a"), vec![tap(key::A)]);
        assert_eq!(
            parse("A"),
            vec![Tap {
                key: key::A,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("/lvl"),
            vec![tap(key::SLASH), tap(key::L), tap(key::V), tap(key::L)]
        );
        assert_eq!(parse("1 2"), vec![tap(key::D1), tap(key::SPACE), tap(key::D2)]);
        assert_eq!(
            parse("?"),
            vec![Tap {
                key: key::SLASH,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(parse("^c"), vec![ctrl(key::C)]);
    }

    #[test]
    fn escaped_literals() {
        assert_eq!(
            parse("{^}"),
            vec![Tap {
                key: key::D6,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("{!}"),
            vec![Tap {
                key: key::D1,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("{#}"),
            vec![Tap {
                key: key::D3,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("{+}"),
            vec![Tap {
                key: key::EQUAL,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("{{}"),
            vec![Tap {
                key: key::LEFT_BRACE,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("{}}"),
            vec![Tap {
                key: key::RIGHT_BRACE,
                mods: ModMask::SHIFT
            }]
        );
        assert_eq!(
            parse("{}}a"),
            vec![
                Tap {
                    key: key::RIGHT_BRACE,
                    mods: ModMask::SHIFT
                },
                tap(key::A)
            ]
        );
        assert_eq!(
            parse("^{}}"),
            vec![Tap {
                key: key::RIGHT_BRACE,
                mods: ModMask::CTRL | ModMask::SHIFT
            }]
        );
    }

    #[test]
    fn empty_input_is_empty_sequence() {
        assert!(KeySeq::parse("").unwrap().is_empty());
    }

    #[test]
    fn errors_carry_positions() {
        let e = KeySeq::parse("^{c}{nope}").unwrap_err();
        assert_eq!(e.pos, 4);
        assert_eq!(e.kind, KeySeqErrorKind::UnknownKey("nope".into()));
        assert_eq!(e.to_string(), "at byte 4: unknown key `nope`");

        let e = KeySeq::parse("{ENTER").unwrap_err();
        assert_eq!((e.pos, e.kind), (0, KeySeqErrorKind::Unterminated));

        let e = KeySeq::parse("a}").unwrap_err();
        assert_eq!((e.pos, e.kind), (1, KeySeqErrorKind::UnmatchedBrace));

        let e = KeySeq::parse("{}").unwrap_err();
        assert_eq!(e.kind, KeySeqErrorKind::EmptyBraces);

        let e = KeySeq::parse("{ENTER}^").unwrap_err();
        assert_eq!((e.pos, e.kind), (7, KeySeqErrorKind::DanglingModifier));

        let e = KeySeq::parse("^{LControl down}").unwrap_err();
        assert_eq!(e.kind, KeySeqErrorKind::ModifiersWithDownUp);

        let e = KeySeq::parse("ab\u{e9}").unwrap_err();
        assert_eq!((e.pos, e.kind), (2, KeySeqErrorKind::UnsupportedChar('\u{e9}')));

        assert!(matches!(
            KeySeq::parse("{Blind}{3}").unwrap_err().kind,
            KeySeqErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            KeySeq::parse("{Click 10 20}").unwrap_err().kind,
            KeySeqErrorKind::Unsupported(_)
        ));
        assert!(matches!(
            KeySeq::parse("{Tab foo}").unwrap_err().kind,
            KeySeqErrorKind::BadArgument(_)
        ));
        assert!(matches!(
            KeySeq::parse("^(ab)").unwrap_err().kind,
            KeySeqErrorKind::Unsupported(_)
        ));
    }

    #[test]
    fn error_position_points_at_the_offending_brace() {
        let e = KeySeq::parse("{a}{zzzz}").unwrap_err();
        assert_eq!(e.pos, 3);
        let e = KeySeq::parse("{ENTER}{ENTER}{x y z}").unwrap_err();
        assert_eq!(e.pos, 14);
    }

    #[test]
    fn chord_helper() {
        assert_eq!(KeySeq::chord(&[key::LCTRL, key::C]).actions(), &[ctrl(key::C)]);
        assert_eq!(
            KeySeq::chord(&[key::LCTRL, key::LSHIFT, key::A]).actions(),
            &[Tap {
                key: key::A,
                mods: ModMask::CTRL | ModMask::SHIFT
            }]
        );
        assert_eq!(KeySeq::chord(&[key::F1]).actions(), &[tap(key::F1)]);
        assert!(KeySeq::chord(&[]).is_empty());
    }

    #[test]
    fn mouse_button_codes() {
        for b in [
            MouseButton::Left,
            MouseButton::Right,
            MouseButton::Middle,
            MouseButton::X1,
            MouseButton::X2,
        ] {
            assert_eq!(MouseButton::from_key_code(b.key_code()), Some(b));
        }
        assert_eq!(MouseButton::from_key_code(key::A), None);
    }

    /// Every literal `SendInput` string in `modules/*.ahk` (collected with grep, see the fixture).
    #[test]
    fn every_sendinput_literal_in_the_ahk_source_parses() {
        let text = include_str!("../../tests/fixtures/sendinput_literals.txt");
        let lines: Vec<_> = text.lines().filter(|l| !l.is_empty()).collect();
        assert!(lines.len() >= 24, "fixture looks truncated: {}", lines.len());
        for line in lines {
            let seq = KeySeq::parse(line).unwrap_or_else(|e| panic!("`{line}`: {e}"));
            assert!(!seq.is_empty(), "`{line}` produced no actions");
        }
    }
}
