//! Small string helpers reproducing AutoHotkey v1 semantics that the ported code relies on.
//!
//! AHK's `InStr()` and `StrReplace()` are case-insensitive by default, and `InStr(..., 1)` is
//! case-sensitive. Rust has no direct equivalent, so the helpers live here.

/// `true` if two chars are equal ignoring case (simple Unicode lowercase folding).
fn char_eq_ci(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Finds `needle` in `haystack`, ignoring case. Returns the byte range of the first match.
///
/// An empty needle never matches (AHK `InStr(x, "")` is treated as "not found").
pub fn find_ci(haystack: &str, needle: &str) -> Option<(usize, usize)> {
    if needle.is_empty() {
        return None;
    }
    let needle_chars: Vec<char> = needle.chars().collect();
    for (start, _) in haystack.char_indices() {
        let mut iter = haystack[start..].char_indices();
        let mut end = start;
        let mut ok = true;
        for &n in &needle_chars {
            match iter.next() {
                Some((off, h)) if char_eq_ci(h, n) => end = start + off + h.len_utf8(),
                _ => {
                    ok = false;
                    break;
                }
            }
        }
        if ok {
            return Some((start, end));
        }
    }
    None
}

/// Port of AHK `InStr(haystack, needle, case_sensitive)` as a boolean.
pub fn contains(haystack: &str, needle: &str, case_sensitive: bool) -> bool {
    if needle.is_empty() {
        return false;
    }
    if case_sensitive {
        haystack.contains(needle)
    } else {
        find_ci(haystack, needle).is_some()
    }
}

/// Port of `StrReplace(haystack, needle, with, , limit)` (case-insensitive, like AHK's default).
/// `limit == 0` replaces every occurrence.
pub fn replace_ci(haystack: &str, needle: &str, with: &str, limit: usize) -> String {
    if needle.is_empty() {
        return haystack.to_owned();
    }
    let mut out = String::with_capacity(haystack.len());
    let mut rest = haystack;
    let mut count = 0;
    while limit == 0 || count < limit {
        let Some((s, e)) = find_ci(rest, needle) else {
            break;
        };
        out.push_str(&rest[..s]);
        out.push_str(with);
        rest = &rest[e..];
        count += 1;
    }
    out.push_str(rest);
    out
}

/// Port of the AHK `A = B` string comparison (case-insensitive equality).
pub fn eq_ci(a: &str, b: &str) -> bool {
    a == b || a.to_lowercase() == b.to_lowercase()
}

/// Port of AHK `SubStr(text, InStr(text, ":") + 2)`: the text after the first `:` and one more char
/// (the space of `Key: value`). Returns `""` when there is no colon.
pub fn after_colon(text: &str) -> &str {
    match text.find(':') {
        Some(i) => {
            let rest = &text[i + 1..];
            match rest.chars().next() {
                Some(c) => &rest[c.len_utf8()..],
                None => "",
            }
        }
        None => "",
    }
}

/// Port of `LLK_StringCase(string, 0, 1)`: lowercase everything, then upper-case the first letter of
/// every word (AHK `StringLower ... T`).
pub fn title_case(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut start_of_word = true;
    for c in s.chars() {
        if c.is_alphabetic() {
            if start_of_word {
                out.extend(c.to_uppercase());
            } else {
                out.extend(c.to_lowercase());
            }
            start_of_word = false;
        } else {
            out.push(c);
            start_of_word = c.is_whitespace();
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn find_and_replace_ci() {
        assert_eq!(find_ci("Hello World", "WORLD"), Some((6, 11)));
        assert_eq!(find_ci("Hello", ""), None);
        assert_eq!(replace_ci("A (Unmet) b (unmet)", " (unmet)", "", 0), "A b");
        assert_eq!(replace_ci("aXbxc", "x", "-", 1), "a-bxc");
        assert!(contains("Quality: +20%", "quality:", false));
        assert!(!contains("Quality: +20%", "quality:", true));
    }

    #[test]
    fn colon_and_title() {
        assert_eq!(after_colon("Item Level: 84"), "84");
        assert_eq!(after_colon("no colon"), "");
        assert_eq!(title_case("heist brooches"), "Heist Brooches");
    }
}
