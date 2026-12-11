//! Small helpers ported from `modules/_functions.ahk`. Only what is needed so far.

/// Formats a number of seconds as AHK's `FormatSeconds()` does.
///
/// `hh:mm:ss`, prefixed with `dd:` once the duration reaches a day. With
/// `leading_zeroes == false`, leading `0` and `:` characters are removed while more than four
/// characters remain (`65` seconds gives `1:05`, one hour gives `1:00:00`). Negative input is
/// treated as zero.
///
/// Port of AHK `FormatSeconds()` (modules/_functions.ahk).
pub fn fmt_seconds(seconds: i64, leading_zeroes: bool) -> String {
    let seconds = seconds.max(0);
    let days = seconds / 86_400;
    let rem = seconds % 86_400;
    let mut text = format!("{:02}:{:02}:{:02}", rem / 3600, (rem % 3600) / 60, rem % 60);
    if days > 0 {
        text = format!("{}{days}:{text}", if days < 10 { "0" } else { "" });
    }
    if !leading_zeroes {
        let strip = text.chars().take_while(|c| *c == '0' || *c == ':').count();
        // AHK strips one character at a time while `StrLen > 4`.
        let max_strip = text.len().saturating_sub(4);
        text.drain(..strip.min(max_strip));
    }
    text
}

/// Removes trailing zeros (and a then-dangling decimal point) from a decimal string.
///
/// `"1.500"` gives `"1.5"`, `"2.000"` gives `"2"`, `"100"` is returned unchanged (no decimal point).
///
/// Port of AHK `LLK_TrimDecimals()` (modules/_functions.ahk).
pub fn trim_decimals(s: &str) -> String {
    if !s.contains('.') {
        return s.to_owned();
    }
    let mut out = s;
    while let Some(last) = out.chars().last() {
        if last != '0' && last != '.' {
            break;
        }
        out = &out[..out.len() - 1];
        if last == '.' {
            break;
        }
    }
    out.to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seconds_with_leading_zeroes() {
        assert_eq!(fmt_seconds(0, true), "00:00:00");
        assert_eq!(fmt_seconds(5, true), "00:00:05");
        assert_eq!(fmt_seconds(65, true), "00:01:05");
        assert_eq!(fmt_seconds(3661, true), "01:01:01");
        assert_eq!(fmt_seconds(86_399, true), "23:59:59");
    }

    #[test]
    fn seconds_with_days() {
        assert_eq!(fmt_seconds(86_400, true), "01:00:00:00");
        assert_eq!(fmt_seconds(86_400 * 2 + 3661, true), "02:01:01:01");
        assert_eq!(fmt_seconds(86_400 * 12, true), "12:00:00:00");
    }

    #[test]
    fn seconds_without_leading_zeroes() {
        assert_eq!(fmt_seconds(0, false), "0:00");
        assert_eq!(fmt_seconds(5, false), "0:05");
        assert_eq!(fmt_seconds(65, false), "1:05");
        assert_eq!(fmt_seconds(600, false), "10:00");
        assert_eq!(fmt_seconds(3600, false), "1:00:00");
        assert_eq!(fmt_seconds(3661, false), "1:01:01");
        assert_eq!(fmt_seconds(36_000, false), "10:00:00");
        assert_eq!(fmt_seconds(86_400, false), "1:00:00:00");
    }

    #[test]
    fn negative_seconds_clamp_to_zero() {
        assert_eq!(fmt_seconds(-5, true), "00:00:00");
    }

    #[test]
    fn decimals() {
        assert_eq!(trim_decimals("1.500"), "1.5");
        assert_eq!(trim_decimals("2.000"), "2");
        assert_eq!(trim_decimals("10.0"), "10");
        assert_eq!(trim_decimals("0.0"), "0");
        assert_eq!(trim_decimals("0.25"), "0.25");
        assert_eq!(trim_decimals("100"), "100"); // no decimal point: untouched
        assert_eq!(trim_decimals("100.10"), "100.1");
        assert_eq!(trim_decimals(""), "");
        assert_eq!(trim_decimals("3."), "3");
    }
}
