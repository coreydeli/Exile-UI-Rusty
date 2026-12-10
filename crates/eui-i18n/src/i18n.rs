//! Layered translation lookup. Port of `Init_Lang`, `Lang_Trans`, `Lang_Match`, `Lang_Trim`
//! (modules/languages.ahk).

use std::borrow::Cow;
use std::path::{Path, PathBuf};

use crate::langfile::{LangFile, ParseWarning};
use crate::strutil;

/// Errors raised while loading language files.
#[derive(Debug, thiserror::Error)]
pub enum I18nError {
    /// A language file could not be read.
    #[error("cannot read language file {}: {source}", path.display())]
    Io {
        /// The file that failed to load.
        path: PathBuf,
        /// The underlying I/O error.
        source: std::io::Error,
    },
}

/// What `Lang_Trans` returns when a key exists in neither language.
const MISSING: &str = "0000";

/// Lists the languages available under `<assets>/data/`: every directory that contains a `UI.txt`.
/// The result is sorted alphabetically.
pub fn available_languages(assets: &Path) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(assets.join("data")) else {
        return Vec::new();
    };
    let mut langs: Vec<String> = rd
        .filter_map(Result::ok)
        .filter(|e| e.path().join("UI.txt").is_file())
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    langs.sort();
    langs
}

/// All translations the app needs: UI language, English fallback and the client-language overlay.
///
/// Lookups follow `Lang_Trans`: the *merged* `vars.lang` (client-language keys replace the UI-language
/// keys of the same name) comes first, `vars.lang2` (English `UI.txt`) is the per-index fallback, and the
/// literal `"0000"` is returned when both miss.
#[derive(Debug, Clone, Default)]
pub struct I18n {
    primary: LangFile,
    fallback: LangFile,
    client: LangFile,
    ui_lang: String,
    client_lang: String,
}

impl I18n {
    /// Loads the language files like `Init_Lang`.
    ///
    /// * `ui_lang`: directory name under `data/` for `UI.txt` (falls back to `english` when missing).
    /// * `client_lang`: language of the game client (`data/<lang>/client.txt`); `None` or a missing
    ///   directory means "unknown" and no client overlay is loaded.
    pub fn load(assets: &Path, ui_lang: &str, client_lang: Option<&str>) -> Result<I18n, I18nError> {
        let data = assets.join("data");
        let ui_lang = if data.join(ui_lang).join("UI.txt").is_file() {
            ui_lang
        } else {
            "english"
        };
        let load =
            |lang: &str, file: &str| LangFile::load(&data.join(lang).join(file), &format!("{lang}/{file}"));
        let primary = load(ui_lang, "UI.txt")?;
        let fallback = if ui_lang == "english" {
            primary.clone()
        } else {
            load("english", "UI.txt")?
        };
        let (client, client_lang) = match client_lang {
            Some(lang) if data.join(lang).join("client.txt").is_file() => {
                (load(lang, "client.txt")?, lang.to_owned())
            }
            _ => (LangFile::default(), "unknown".to_owned()),
        };
        Ok(I18n {
            primary,
            fallback,
            client,
            ui_lang: ui_lang.to_owned(),
            client_lang,
        })
    }

    /// Builds an `I18n` from already parsed files (tests, embedded defaults).
    pub fn from_files(
        primary: LangFile,
        fallback: LangFile,
        client: LangFile,
        ui_lang: &str,
        client_lang: &str,
    ) -> I18n {
        I18n {
            primary,
            fallback,
            client,
            ui_lang: ui_lang.to_owned(),
            client_lang: client_lang.to_owned(),
        }
    }

    /// Name of the active UI language (`settings.general.lang`).
    pub fn ui_lang(&self) -> &str {
        &self.ui_lang
    }

    /// Name of the client language (`settings.general.lang_client`), `"unknown"` if no overlay is loaded.
    pub fn client_lang(&self) -> &str {
        &self.client_lang
    }

    /// `true` when the game client runs in English (`settings.general.lang_client = "english"`).
    pub fn is_english_client(&self) -> bool {
        self.client_lang == "english"
    }

    /// Parse warnings of every loaded file (the AHK tool shows one message box per entry).
    pub fn warnings(&self) -> impl Iterator<Item = &ParseWarning> {
        self.primary
            .warnings()
            .iter()
            .chain(if self.ui_lang == "english" {
                [].iter()
            } else {
                self.fallback.warnings().iter()
            })
            .chain(self.client.warnings().iter())
    }

    /// `vars.lang[key]`: client overlay first, then UI language. No English fallback.
    pub fn parts(&self, key: &str) -> &[String] {
        self.client
            .get(key)
            .or_else(|| self.primary.get(key))
            .unwrap_or(&[])
    }

    /// Iterates over every key of the merged `vars.lang` (UI language keys, with client keys replacing
    /// same-named ones), in AHK enumeration order. Used for prefix scans like `items_class_*`.
    pub fn iter(&self) -> impl Iterator<Item = (&str, &[String])> {
        let mut keys: Vec<(&str, &[String])> = Vec::new();
        for (k, v) in self.primary.iter() {
            keys.push((k, self.client.get(k).unwrap_or(v)));
        }
        for (k, v) in self.client.iter() {
            if self.primary.get(k).is_none() {
                keys.push((k, v));
            }
        }
        keys.sort_by_cached_key(|(k, _)| k.to_lowercase());
        keys.into_iter()
    }

    /// Keys of the merged language list that start with `prefix` (case-sensitive, like
    /// `LLK_PatternMatch(key, "items_", ...)`), with their parts.
    pub fn with_prefix<'a>(&'a self, prefix: &'a str) -> impl Iterator<Item = (&'a str, &'a [String])> {
        self.iter().filter(move |(k, _)| k.starts_with(prefix))
    }

    /// Port of `Lang_Trans(key, index, insert, remove_colon)`. `index` is 1-based.
    ///
    /// * Value: `lang[key][index]`, else `lang2[key][index]` (English), else `"0000"`.
    /// * `inserts`: with an insert list the result becomes `part[index] + inserts[0] + part[index+1] +
    ///   inserts[1] ...` (missing inserts count as empty).
    /// * `remove_colon`: trims trailing `:` and the characters of `global_colon` instead of the
    ///   default trailing space/TAB trim.
    pub fn trans(&self, key: &str, index: usize, inserts: Option<&[&str]>, remove_colon: bool) -> String {
        let lang = self.parts(key);
        let fallback = self.fallback.get(key).unwrap_or(&[]);
        let use_lang = index >= 1 && lang.get(index - 1).is_some();
        let list: &[String] = if use_lang { lang } else { fallback };

        let value: String = match inserts {
            Some(ins) => {
                let mut value = String::new();
                let mut check = 0usize;
                for (i0, part) in list.iter().enumerate() {
                    let i0 = i0 + 1;
                    if i0 >= index {
                        check += 1;
                        value.push_str(part);
                        value.push_str(ins.get(check - 1).copied().unwrap_or(""));
                    }
                }
                value
            }
            None => match list.get(index.wrapping_sub(1)) {
                Some(v) if index >= 1 => v.clone(),
                _ => String::new(),
            },
        };
        if value.is_empty() {
            return MISSING.to_owned();
        }
        if remove_colon {
            let colon = self.trans("global_colon", 1, None, false);
            value
                .trim_end_matches(|c| c == ':' || colon.contains(c))
                .to_owned()
        } else {
            value.trim_end_matches([' ', '\t']).to_owned()
        }
    }

    /// `Lang_Trans(key)`.
    pub fn tr(&self, key: &str) -> Cow<'_, str> {
        self.tr_n(key, 1)
    }

    /// `Lang_Trans(key, index)`: 1-based index into the flat parts list.
    pub fn tr_n(&self, key: &str, index: usize) -> Cow<'_, str> {
        let lang = self.parts(key);
        let list = if index >= 1 && lang.get(index - 1).is_some() {
            lang
        } else {
            self.fallback.get(key).unwrap_or(&[])
        };
        match list.get(index.wrapping_sub(1)) {
            Some(v) if index >= 1 && !v.is_empty() => Cow::Borrowed(v.trim_end_matches([' ', '\t'])),
            _ => Cow::Borrowed(MISSING),
        }
    }

    /// `Lang_Trans(key, index, inserts)`: interleaves the parts with `inserts` (see [`I18n::trans`]).
    pub fn tr_insert(&self, key: &str, index: usize, inserts: &[&str]) -> String {
        self.trans(key, index, Some(inserts), false)
    }

    /// `Lang_Trans(key, index, "", 1)`: translation without a trailing colon.
    pub fn tr_trim_colon(&self, key: &str, index: usize) -> String {
        self.trans(key, index, None, true)
    }

    /// The raw parts list of `key` for `Lang_Match` / `Lang_Trim` callers (`vars.lang.<key>`).
    pub fn parts_of(&self, key: &str) -> &[String] {
        self.parts(key)
    }

    /// Port of `Lang_Match(text, vars.lang[key])` with the default `case := 1` (case-sensitive):
    /// `true` only if **every** part is contained in `text`. A missing/empty key never matches.
    pub fn matches(&self, text: &str, key: &str) -> bool {
        Self::matches_parts(text, self.parts(key), true)
    }

    /// `true` if **any** part of `key` occurs in `text` (case-sensitive `InStr`).
    ///
    /// Keys that list alternatives (`log_delirium`, `log_betrayal`, `log_infamous`, ...) are matched
    /// this way by the notification code (`For index, line in vars.lang["log_" type]`), unlike
    /// [`I18n::matches`], which needs every part (patterns such as `You have killed # monsters`).
    pub fn matches_any(&self, text: &str, key: &str) -> bool {
        self.parts(key).iter().any(|p| strutil::contains(text, p, true))
    }

    /// Like [`I18n::matches`] with an explicit case-sensitivity switch (`Lang_Match(..., case)`).
    pub fn matches_case(&self, text: &str, key: &str, case_sensitive: bool) -> bool {
        Self::matches_parts(text, self.parts(key), case_sensitive)
    }

    /// `Lang_Match` for an arbitrary parts list.
    pub fn matches_parts(text: &str, parts: &[String], case_sensitive: bool) -> bool {
        !parts.is_empty() && parts.iter().all(|p| strutil::contains(text, p, case_sensitive))
    }

    /// Port of `Lang_Trim(text, vars.lang[key], omit)`: removes the first occurrence of each part
    /// (case-insensitively, like `StrReplace`), then strips leading and trailing characters that are
    /// a space or part of `omit`.
    pub fn trim(&self, text: &str, key: &str, omit: &str) -> String {
        Self::trim_parts(text, self.parts(key), omit)
    }

    /// `Lang_Trim` for an arbitrary parts list.
    pub fn trim_parts(text: &str, parts: &[String], omit: &str) -> String {
        let mut text = text.to_owned();
        for part in parts {
            text = strutil::replace_ci(&text, part, "", 1);
        }
        text.trim_matches(|c: char| c == ' ' || omit.contains(c))
            .to_owned()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lf(s: &str) -> LangFile {
        LangFile::parse(s, "t")
    }

    fn sample() -> I18n {
        I18n::from_files(
            lf("a = \"ui a\"\nb = \"ui b1#ui b2\"\nglobal_colon = \":\"\ncol = \"hello: \"\nboth = \"x\""),
            lf("a = \"en a\"\nc = \"en c\"\nb = \"en b1#en b2#en b3\"\nboth = \"y\""),
            lf(
                "both = \"client\"\nlog_killed = \"You have killed # monsters\"\nlog_level = \"is now level\"",
            ),
            "german",
            "english",
        )
    }

    #[test]
    fn lookup_and_fallback() {
        let i = sample();
        assert_eq!(i.tr("a"), "ui a");
        assert_eq!(i.tr("c"), "en c");
        assert_eq!(i.tr("nonexistent"), "0000");
        assert_eq!(i.tr_n("b", 2), "ui b2");
        // index 3 is missing in the UI list, English has it
        assert_eq!(i.tr_n("b", 3), "en b3");
        assert_eq!(i.tr_n("b", 0), "0000");
        // client overlay replaces the whole key
        assert_eq!(i.tr("both"), "client");
    }

    #[test]
    fn trailing_space_trim_and_colon() {
        let i = sample();
        assert_eq!(i.tr("col"), "hello:");
        assert_eq!(i.tr_trim_colon("col", 1), "hello: ");
        assert_eq!(i.trans("b", 1, None, false), "ui b1");
        let i2 = I18n::from_files(
            lf("global_colon = \":\"\nh = \"head:\""),
            LangFile::default(),
            LangFile::default(),
            "english",
            "unknown",
        );
        assert_eq!(i2.tr_trim_colon("h", 1), "head");
    }

    #[test]
    fn inserts_interleave_parts() {
        let i = sample();
        assert_eq!(i.tr_insert("log_killed", 1, &["5"]), "You have killed 5 monsters");
        assert_eq!(i.tr_insert("b", 1, &["1", "2"]), "ui b11ui b22");
        assert_eq!(i.tr_insert("b", 2, &["X"]), "ui b2X");
        assert_eq!(i.tr_insert("missing", 1, &["X"]), "0000");
    }

    #[test]
    fn match_requires_all_parts_case_sensitive() {
        let i = sample();
        assert!(i.matches("You have killed 17 monsters", "log_killed"));
        assert!(!i.matches("You have killed 17 Monsters", "log_killed"));
        assert!(i.matches_case("You have killed 17 Monsters", "log_killed", false));
        assert!(!i.matches("nothing", "log_killed"));
        assert!(!i.matches("anything", "no_such_key"));
    }

    #[test]
    fn matches_any_accepts_alternatives() {
        let i = I18n::from_files(
            lf("log_delirium = \"Strange Voice:\"\nlog_delirium = \"The Raven:\""),
            LangFile::default(),
            LangFile::default(),
            "english",
            "unknown",
        );
        assert!(i.matches_any("x The Raven: boo", "log_delirium"));
        assert!(!i.matches("x The Raven: boo", "log_delirium"));
        assert!(!i.matches_any("nothing", "log_delirium"));
    }

    #[test]
    fn trim_removes_parts_and_edges() {
        let i = sample();
        let t = i.trim("You have killed 1,234 monsters.", "log_killed", ",.");
        assert_eq!(t, "1,234");
        assert_eq!(
            i.trim(" ... You have killed 12 monsters ", "log_killed", "."),
            "12"
        );
    }

    #[test]
    fn merged_iteration_prefers_client_keys() {
        let i = sample();
        let keys: Vec<_> = i.with_prefix("log_").map(|(k, _)| k).collect();
        assert_eq!(keys, ["log_killed", "log_level"]);
        let both = i.iter().find(|(k, _)| *k == "both").unwrap().1;
        assert_eq!(both, ["client"]);
    }
}
