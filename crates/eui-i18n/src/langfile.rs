//! `UI.txt` / `client.txt` parser. Port of `Lang_Load()` (modules/languages.ahk).

use std::collections::BTreeMap;
use std::path::Path;

use crate::I18nError;

/// A line `Lang_Load` refused to parse (AHK shows a message box and skips the line).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParseWarning {
    /// Label of the file the line belongs to (usually the path relative to `data/`).
    pub file: String,
    /// 1-based line number in the file.
    pub line: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Entry {
    /// The key as first written in the file (AHK keeps the original case when enumerating).
    key: String,
    /// Flat list of parts: every occurrence of the key is split on `#`, then concatenated.
    parts: Vec<String>,
}

/// One parsed language file: `key -> flat list of parts`.
///
/// Keys are case-insensitive, like AHK associative arrays, and enumerate in sorted order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LangFile {
    entries: BTreeMap<String, Entry>,
    warnings: Vec<ParseWarning>,
}

fn norm_key(key: &str) -> String {
    key.to_lowercase()
}

/// AHK treats a value as false when it is empty or evaluates to the number 0.
fn is_blank_or_zero(val: &str) -> bool {
    val.is_empty() || val.trim().parse::<f64>().is_ok_and(|n| n == 0.0)
}

impl LangFile {
    /// Parses the text of a language file with the `Lang_Load` rules.
    ///
    /// * TABs are stripped, spaces are trimmed, blank lines and lines starting with `;` are skipped.
    /// * A line needs `=` and an even number of `"`, otherwise a [`ParseWarning`] is recorded.
    /// * The value is cut at `;##`, trimmed, its outer characters (the quotes) are removed and `;`
    ///   becomes a newline. Empty (or `"0"`) values are skipped.
    /// * The value is split on `#`; empty parts are dropped. Repeated keys append to the same flat list.
    ///
    /// Unlike AHK, `&` is *not* doubled (that was a GUI mnemonic escape).
    pub fn parse(text: &str, file_label: &str) -> LangFile {
        let mut out = LangFile::default();
        let text = text.strip_prefix('\u{feff}').unwrap_or(text);
        for (idx, raw) in text.split('\n').enumerate() {
            let line_no = idx + 1;
            let line: String = raw.trim_matches('\r').chars().filter(|&c| c != '\t').collect();
            let line = line.trim_matches(' ');
            if line.is_empty() || line.starts_with(';') {
                continue;
            }
            let quotes = line.matches('"').count();
            let Some(eq) = line.find('=') else {
                out.warn(file_label, line_no);
                continue;
            };
            if !quotes.is_multiple_of(2) {
                out.warn(file_label, line_no);
                continue;
            }
            let key = line[..eq].trim_matches(' ');
            let mut val = &line[eq + 1..];
            if let Some(i) = val.find(";##") {
                val = &val[..i];
            }
            let val = val.trim_matches(' ');
            // `SubStr(val, 2, -1)`: drop the first and the last character (the quotes).
            let mut chars = val.chars();
            chars.next();
            chars.next_back();
            let val = chars.as_str().replace(';', "\n");

            if key.is_empty() || is_blank_or_zero(&val) {
                continue;
            }
            let entry = out.entries.entry(norm_key(key)).or_insert_with(|| Entry {
                key: key.to_owned(),
                parts: Vec::new(),
            });
            entry
                .parts
                .extend(val.split('#').filter(|p| !p.is_empty()).map(str::to_owned));
        }
        out
    }

    /// Reads and parses a language file from disk.
    pub fn load(path: &Path, file_label: &str) -> Result<LangFile, I18nError> {
        let bytes = std::fs::read(path).map_err(|source| I18nError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(Self::parse(&String::from_utf8_lossy(&bytes), file_label))
    }

    fn warn(&mut self, file: &str, line: usize) {
        self.warnings.push(ParseWarning {
            file: file.to_owned(),
            line,
        });
    }

    /// The parts of `key`, if present (and non-empty).
    pub fn get(&self, key: &str) -> Option<&[String]> {
        self.entries.get(&norm_key(key)).map(|e| e.parts.as_slice())
    }

    /// Iterates over `(key, parts)` in AHK enumeration order (case-insensitively sorted).
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[String])> {
        self.entries
            .values()
            .map(|e| (e.key.as_str(), e.parts.as_slice()))
    }

    /// Lines that were skipped because they were malformed.
    pub fn warnings(&self) -> &[ParseWarning] {
        &self.warnings
    }

    /// Number of distinct keys.
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// `true` if no key was loaded.
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(text: &str) -> LangFile {
        LangFile::parse(text, "test.txt")
    }

    #[test]
    fn basic_pair_and_comments() {
        let f = p("\t\tfoo\t=\t\"bar\"\t;## trailing comment\n;## full comment\n\nbaz = \"qux\"\r\n");
        assert_eq!(f.get("foo"), Some(&["bar".to_owned()][..]));
        assert_eq!(f.get("baz"), Some(&["qux".to_owned()][..]));
        assert!(f.warnings().is_empty());
        assert_eq!(f.len(), 2);
    }

    #[test]
    fn repeated_keys_concatenate_flat() {
        let f = p("k = \"a#b\"\nk = \"c\"\nk = \"d#e#f\"");
        assert_eq!(f.get("k").unwrap(), ["a", "b", "c", "d", "e", "f"]);
    }

    #[test]
    fn hash_parts_and_placeholders() {
        let f = p("log_killed = \"You have killed # monsters\"\nlog_whois = \"is a level # in the\"");
        assert_eq!(f.get("log_killed").unwrap(), ["You have killed ", " monsters"]);
        assert_eq!(f.get("log_whois").unwrap(), ["is a level ", " in the"]);
        // leading/trailing placeholder: empty parts are dropped
        let f = p("x = \"#abc#\"");
        assert_eq!(f.get("x").unwrap(), ["abc"]);
    }

    #[test]
    fn semicolon_becomes_newline_and_double_hash_is_comment() {
        let f = p("a = \"line 1;line 2\"   ;## the comment\nb = \"x ;## y\"");
        assert_eq!(f.get("a").unwrap(), ["line 1\nline 2"]);
        // the `;##` cut happens before the quote removal, which then eats the last char: value is empty
        assert!(f.get("b").is_none());
    }

    #[test]
    fn inner_quotes_need_an_even_count() {
        let f = p("betrayal = \"Guff \"Tiny\" Grenn:\"\nbad = \"odd quote\nnoeq \"x\"");
        assert_eq!(f.get("betrayal").unwrap(), ["Guff \"Tiny\" Grenn:"]);
        assert!(f.get("bad").is_none());
        assert_eq!(
            f.warnings(),
            [
                ParseWarning {
                    file: "test.txt".into(),
                    line: 2
                },
                ParseWarning {
                    file: "test.txt".into(),
                    line: 3
                }
            ]
        );
    }

    #[test]
    fn empty_and_zero_values_are_skipped() {
        let f = p("a = \"\"\nb = \"0\"\nc = \"0.0\"\nd = \"00\"\ne = \"x\"");
        assert!(f.get("a").is_none());
        assert!(f.get("b").is_none());
        assert!(f.get("c").is_none());
        assert!(f.get("d").is_none());
        assert!(f.get("e").is_some());
    }

    #[test]
    fn keys_are_case_insensitive_and_keep_original_case() {
        let f = p("items_class_Claws = \"Claws\"\nitems_class_claws = \"More\"");
        assert_eq!(f.get("ITEMS_CLASS_CLAWS").unwrap(), ["Claws", "More"]);
        assert_eq!(f.iter().next().unwrap().0, "items_class_Claws");
    }

    #[test]
    fn ampersand_is_not_doubled() {
        let f = p("amp = \"a & b\"");
        assert_eq!(f.get("amp").unwrap(), ["a & b"]);
    }

    #[test]
    fn bom_and_values_with_equals() {
        let f = p("\u{feff}k = \"a=b\"");
        assert_eq!(f.get("k").unwrap(), ["a=b"]);
    }
}
