//! `maps*.json` and the `map-info*.txt` parser. Ports of the `maps` and `mapinfo` branches of `DB_Load`.

use std::collections::BTreeMap;
use std::path::Path;

use eui_i18n::strutil;
use serde::Deserialize;

use super::{DbError, load_json};
use crate::text::read_text;

/// One map (or boss area) of `maps*.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct MapEntry {
    /// Display name.
    #[serde(default)]
    pub name: String,
    /// Boss key (translated through `maps_<boss>` in `client.txt`), if the area has a boss.
    #[serde(default)]
    pub boss: Option<String>,
}

/// `maps*.json` (without `_translation_notes`): internal area id to map data.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapsDb {
    /// Area id (lowercased) to entry.
    pub maps: BTreeMap<String, MapEntry>,
}

#[derive(Deserialize)]
struct MapsFile {
    #[serde(default)]
    maps: BTreeMap<String, MapEntry>,
}

impl MapsDb {
    pub(crate) fn load(path: &Path) -> Result<MapsDb, DbError> {
        let file: MapsFile = load_json(path, false)?;
        Ok(MapsDb { maps: file.maps })
    }

    /// Case-insensitive lookup by internal area id (`db.maps.maps[id]`).
    pub fn get(&self, area_id: &str) -> Option<&MapEntry> {
        self.maps.get(&area_id.to_lowercase())
    }

    /// Builds a database from entries (tests and tooling).
    pub fn from_entries<'a>(
        entries: impl IntoIterator<Item = (&'a str, &'a str, Option<&'a str>)>,
    ) -> MapsDb {
        MapsDb {
            maps: entries
                .into_iter()
                .map(|(id, name, boss)| {
                    (
                        id.to_lowercase(),
                        MapEntry {
                            name: name.to_owned(),
                            boss: boss.map(str::to_owned),
                        },
                    )
                })
                .collect(),
        }
    }
}

/// The fields of one mod section of `map-info.txt`.
///
/// Keys that contain `type`, `text` or `ID` are stored (`LLK_PatternMatch(key, "", [...])`).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapMod {
    /// Raw key/value pairs of the section.
    pub fields: BTreeMap<String, String>,
}

impl MapMod {
    /// The mod category (`player`, `monsters`, `bosses`, `area`, `heist`, `expedition`).
    pub fn kind(&self) -> Option<&str> {
        self.fields.get("type").map(String::as_str)
    }

    /// The compact text shown in the map-info panel.
    pub fn text(&self) -> Option<&str> {
        self.fields.get("text").map(String::as_str)
    }

    /// The numeric mod id (kept as text, e.g. `008`).
    pub fn id(&self) -> Option<&str> {
        self.fields.get("ID").map(String::as_str)
    }
}

/// A data problem the AHK tool only reports in dev mode.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MapInfoWarning {
    /// A section defines `ID` twice (`duplicate: <section>`).
    DuplicateId(String),
    /// A section uses a `type` that is not listed in `[mod types]` (`invalid mod-type for: <section>`).
    InvalidModType(String),
}

/// `DB_Load("mapinfo")`: the parsed `map-info*.txt`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct MapInfo {
    /// `[Map Names]`: long name to trimmed name.
    pub localization: BTreeMap<String, String>,
    /// Mod sections (keyed by the section header with `# ` placeholders removed).
    pub mods: BTreeMap<String, MapMod>,
    /// `[mod types]`.
    pub mod_types: Vec<String>,
    /// `[expedition areas]`.
    pub expedition_areas: Vec<String>,
    /// `[expedition groups]`: group name to NPC.
    pub expedition_groups: BTreeMap<String, String>,
    /// Dev-mode consistency warnings found while parsing.
    pub warnings: Vec<MapInfoWarning>,
}

impl MapInfo {
    pub(crate) fn load(path: &Path) -> Result<MapInfo, DbError> {
        let text = read_text(path, true).map_err(|source| DbError::Io {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(MapInfo::parse(&text))
    }

    /// Port of the `mapinfo` loop of `DB_Load`.
    ///
    /// * TABs are removed. A line starting with `[` starts a section; its name is the text between the
    ///   brackets with `# ` and ` #` placeholders removed.
    /// * Blank lines, `;` comments and section headers produce no data. `;##` ends a line.
    /// * `[Map Names]` and `[expedition groups]` hold `key=value` pairs, `[mod types]` and
    ///   `[expedition areas]` are plain lists, any other section is a mod with `type`/`text`/`ID` keys.
    /// * Keys and values are **not** trimmed (like the AHK code, which relies on tabs being removed).
    pub fn parse(text: &str) -> MapInfo {
        let mut out = MapInfo::default();
        let mut section = String::new();
        for raw in text.replace('\t', "").split('\n') {
            let field = raw.trim_matches('\r');
            if let Some(rest) = field.strip_prefix('[') {
                let name = rest.split_once(']').map_or("", |(n, _)| n);
                section = strutil::replace_ci(&strutil::replace_ci(name, "# ", "", 0), " #", "", 0);
            }
            if field.is_empty() || field == "0" || field.starts_with(';') || field.starts_with('[') {
                continue;
            }
            let line = field.split_once(";##").map_or(field, |(l, _)| l);
            let (key, val) = match line.split_once('=') {
                Some((k, v)) => (k, v),
                None => ("", ""),
            };
            let has_eq = line.contains('=');

            if strutil::eq_ci(&section, "Map Names") && has_eq {
                out.localization.insert(key.to_owned(), val.to_owned());
            } else if section.contains("mod types") {
                out.mod_types.push(line.to_owned());
            } else if section.contains("expedition areas") {
                out.expedition_areas.push(line.to_owned());
            } else if strutil::eq_ci(&section, "expedition groups") {
                out.expedition_groups.insert(key.to_owned(), val.to_owned());
            } else if key.contains("type") || key.contains("text") || key.contains("ID") {
                let entry = out.mods.entry(section.clone()).or_default();
                if key == "ID" && entry.fields.contains_key("ID") {
                    out.warnings.push(MapInfoWarning::DuplicateId(section.clone()));
                }
                entry.fields.insert(key.to_owned(), val.to_owned());
            }
        }
        // `type` values must be declared in `[mod types]` (expedition mods are exempt).
        for (name, m) in &out.mods {
            if let Some(kind) = m.kind()
                && kind != "expedition"
                && !out.mod_types.iter().any(|t| strutil::eq_ci(t, kind))
            {
                out.warnings.push(MapInfoWarning::InvalidModType(name.clone()));
            }
        }
        out
    }

    /// Finds a mod section by its (placeholder-free) header, case-insensitively.
    pub fn mod_by_section(&self, section: &str) -> Option<&MapMod> {
        self.mods
            .iter()
            .find(|(k, _)| strutil::eq_ci(k, section))
            .map(|(_, v)| v)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = "\
;## comment
[Map Names]
Maven's Invitation: The Feared\t\t=\tThe Feared
Expedition Logbook\t=\tLogbook

[mod types]
player
monsters

[expedition groups]
black scythe mercenaries\t=\ttujen

[expedition areas]
battleground graves
bluffs

[unknown mod]\t\t\t;## do not translate this line
type\t=\tarea
text\t=\tunknown mods:
ID\t=\t000

[# increased Quantity of Items found in this Area]
type\t=\tplayer
text\t=\tquant: +%
ID\t=\t001
ID\t=\t002

[monsters have # increased critical strike chance|# to monster critical strike multiplier]
type\t=\tmonsters
text\t=\tcrit/multi: +%
ID\t=\t012
";

    #[test]
    fn parses_all_section_kinds() {
        let m = MapInfo::parse(SAMPLE);
        assert_eq!(m.localization["Maven's Invitation: The Feared"], "The Feared");
        assert_eq!(m.localization["Expedition Logbook"], "Logbook");
        assert_eq!(m.mod_types, ["player", "monsters"]);
        assert_eq!(m.expedition_areas, ["battleground graves", "bluffs"]);
        assert_eq!(m.expedition_groups["black scythe mercenaries"], "tujen");

        let unknown = &m.mods["unknown mod"];
        assert_eq!(unknown.kind(), Some("area"));
        assert_eq!(unknown.text(), Some("unknown mods:"));
        assert_eq!(unknown.id(), Some("000"));

        let quant = &m.mods["increased Quantity of Items found in this Area"];
        assert_eq!(quant.text(), Some("quant: +%"));
        assert_eq!(quant.id(), Some("002"), "later ID overwrites");
        let crit = m.mod_by_section(
            "MONSTERS HAVE increased critical strike chance|to monster critical strike multiplier",
        );
        assert_eq!(crit.and_then(MapMod::id), Some("012"));
    }

    #[test]
    fn reports_dev_warnings() {
        let m = MapInfo::parse(SAMPLE);
        assert!(m.warnings.contains(&MapInfoWarning::DuplicateId(
            "increased Quantity of Items found in this Area".into()
        )));
        // `area` is not declared in the sample's [mod types]
        assert!(
            m.warnings
                .contains(&MapInfoWarning::InvalidModType("unknown mod".into()))
        );
    }
}
