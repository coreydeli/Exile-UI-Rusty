//! Smaller databases: anoints, essences, relics, TLDR tooltips, timeless jewels, stash tabs.

use std::collections::BTreeMap;
use std::path::Path;

use serde::Deserialize;
use serde_json::{Map, Value};

use super::{DbError, format_err, load_json};
use crate::GameVersion;

/// One anoint recipe.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Anoint {
    /// Oil recipe as written in the data (`"1, 10, 10"`, oil indexes).
    #[serde(default)]
    pub recipe: String,
    /// Stat lines the anoint grants.
    #[serde(default)]
    pub stats: Vec<String>,
}

/// `DB_Load("anoints")`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AnointsDb {
    /// `_timestamp` (`vars.anoints.timestamp`).
    pub timestamp: String,
    /// Named anoints: PoE1 amulet notables, or all PoE2 anoints.
    pub named: BTreeMap<String, Anoint>,
    /// PoE1 ring anoints (unnamed tower recipes).
    pub rings: Vec<Anoint>,
    /// PoE1 oil names in recipe order (hard-coded by `DB_Load`); empty for PoE2.
    pub oils: Vec<String>,
}

impl AnointsDb {
    pub(crate) fn load(version: GameVersion, path: &Path) -> Result<AnointsDb, DbError> {
        let mut raw: Map<String, Value> = load_json(path, true)?;
        let mut db = AnointsDb::default();
        if let Some(Value::String(ts)) = raw.remove("_timestamp") {
            db.timestamp = ts;
        }
        let bad = |what: &str, e: serde_json::Error| format_err(path, format!("{what}: {e}"));
        if version.is_poe2() {
            db.named = serde_json::from_value(Value::Object(raw)).map_err(|e| bad("anoints", e))?;
        } else {
            if let Some(v) = raw.remove("amulets") {
                db.named = serde_json::from_value(v).map_err(|e| bad("amulets", e))?;
            }
            if let Some(v) = raw.remove("rings") {
                db.rings = serde_json::from_value(v).map_err(|e| bad("rings", e))?;
            }
            db.oils = [
                "clear", "sepia", "amber", "verd", "teal", "azure", "indi", "violet", "crim", "black",
                "opal", "silver", "gold", "prism",
            ]
            .iter()
            .map(|s| (*s).to_owned())
            .collect();
        }
        Ok(db)
    }
}

/// `DB_Load("essences")`: for each essence family, one `(applies_to, mods)` pair per tier.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Essences {
    /// `_tiers`: tier names in ascending order (`whispering` ... `deafening`).
    pub tiers: Vec<String>,
    /// Essence family (`anger`, `anguish`, ...) to the list of tiers, each `[item classes, mod lines]`.
    pub essences: BTreeMap<String, Vec<[Vec<String>; 2]>>,
}

impl Essences {
    pub(crate) fn load(path: &Path) -> Result<Essences, DbError> {
        let mut raw: Map<String, Value> = load_json(path, false)?;
        let tiers = match raw.remove("_tiers") {
            Some(v) => serde_json::from_value(v).map_err(|e| format_err(path, format!("_tiers: {e}")))?,
            None => Vec::new(),
        };
        let mut essences = BTreeMap::new();
        for (name, v) in raw {
            let tiers: Vec<[Vec<String>; 2]> =
                serde_json::from_value(v).map_err(|e| format_err(path, format!("essence `{name}`: {e}")))?;
            essences.insert(name, tiers);
        }
        Ok(Essences { tiers, essences })
    }
}

/// `DB_Load("relics")`: sanctum/sekhema relic mod pattern to `[label, optional suffix]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Relics {
    /// Mod pattern to label parts.
    pub relics: BTreeMap<String, Vec<String>>,
}

impl Relics {
    pub(crate) fn load(path: &Path) -> Result<Relics, DbError> {
        Ok(Relics {
            relics: load_json(path, false)?,
        })
    }
}

/// `DB_Load("TLDR")`: eldritch-altar and vaal-side-area tooltips plus the dictionaries `DB_Load` derives.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tldr {
    /// `db.altars[key]` for `boss`, `minions`, `player`: `[mod lines (joined by \n), short label]`.
    pub altars: BTreeMap<String, Vec<Vec<String>>>,
    /// `db.altars[key "_check"]`: unique mod lines per group.
    pub altar_checks: BTreeMap<String, Vec<String>>,
    /// `db.altar_dictionary`: unique words of all altar mod lines (boss, minions, player order).
    pub altar_dictionary: Vec<String>,
    /// `db.vaalareas`: modifier text to `[label, category]`.
    pub vaal_areas: BTreeMap<String, Vec<String>>,
    /// `db.vaalareas_dictionary`: unique words of the vaal-area keys.
    pub vaal_dictionary: Vec<String>,
}

#[derive(Deserialize)]
struct TldrFile {
    #[serde(rename = "eldritch altars", default)]
    altars: BTreeMap<String, Vec<Vec<String>>>,
    #[serde(rename = "vaal side areas", default)]
    vaal: BTreeMap<String, Vec<String>>,
}

fn push_unique(list: &mut Vec<String>, value: &str) {
    if !value.is_empty() && !list.iter().any(|v| v.eq_ignore_ascii_case(value)) {
        list.push(value.to_owned());
    }
}

impl Tldr {
    pub(crate) fn load(path: &Path) -> Result<Tldr, DbError> {
        let file: TldrFile = load_json(path, false)?;
        Ok(Tldr::build(file.altars, file.vaal))
    }

    fn build(altars: BTreeMap<String, Vec<Vec<String>>>, vaal: BTreeMap<String, Vec<String>>) -> Tldr {
        const GROUPS: [&str; 3] = ["boss", "minions", "player"];
        let mut altar_checks: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for key in GROUPS {
            let list = altar_checks.entry(key.to_owned()).or_default();
            for entry in altars.get(key).into_iter().flatten() {
                if let Some(text) = entry.first() {
                    for line in text.split('\n') {
                        push_unique(list, line.trim_matches('\r'));
                    }
                }
            }
        }
        let mut altar_dictionary = Vec::new();
        for key in GROUPS {
            for line in &altar_checks[key] {
                for word in line.replace('\n', " ").split(' ') {
                    push_unique(&mut altar_dictionary, word);
                }
            }
        }
        let mut vaal_dictionary = Vec::new();
        for key in vaal.keys() {
            for word in key.split(' ') {
                push_unique(&mut vaal_dictionary, word);
            }
        }
        Tldr {
            altars,
            altar_checks,
            altar_dictionary,
            vaal_areas: vaal,
            vaal_dictionary,
        }
    }
}

/// `DB_Load("legion")`: `timeless jewels.json` (PoE1). Exposed as JSON because the structure is
/// consumed by a single feature (seed-explorer).
#[derive(Debug, Clone, PartialEq)]
pub struct TimelessJewels {
    /// `jewels`: jewel name to decoder/notable/description tables.
    pub jewels: Map<String, Value>,
    /// `notables`: the notable list.
    pub notables: Vec<Value>,
    /// `sockets`: socket id to position data.
    pub sockets: Map<String, Value>,
}

impl TimelessJewels {
    pub(crate) fn load(path: &Path) -> Result<TimelessJewels, DbError> {
        let mut raw: Map<String, Value> = load_json(path, false)?;
        let jewels = match raw.remove("jewels") {
            Some(Value::Object(o)) => o,
            _ => return Err(format_err(path, "missing `jewels` object")),
        };
        let notables = match raw.remove("notables") {
            Some(Value::Array(a)) => a,
            _ => Vec::new(),
        };
        let sockets = match raw.remove("sockets") {
            Some(Value::Object(o)) => o,
            _ => Map::new(),
        };
        Ok(TimelessJewels {
            jewels,
            notables,
            sockets,
        })
    }
}

/// One cell of a stash-ninja tab layout: the pixel position of an item/sub-tab in the stash tab and
/// the names stash-ninja uses to find it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StashTabEntry {
    /// X pixel offset (in the reference resolution).
    pub x: i32,
    /// Y pixel offset (in the reference resolution).
    pub y: i32,
    /// Item name (or `tab_<name>` for sub-tab switchers).
    pub name: String,
    /// poe.ninja slug, when present.
    pub slug: Option<String>,
}

/// `data/global/[stash-ninja] tabs*.json`: tab name to its layout entries.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StashTabs {
    /// Tab name to entries.
    pub tabs: BTreeMap<String, Vec<StashTabEntry>>,
}

fn value_to_i32(v: &Value) -> Option<i32> {
    match v {
        Value::Number(n) => n.as_i64().and_then(|n| i32::try_from(n).ok()),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

impl StashTabs {
    pub(crate) fn load(path: &Path) -> Result<StashTabs, DbError> {
        let raw: BTreeMap<String, Vec<Vec<Value>>> = load_json(path, false)?;
        let mut tabs = BTreeMap::new();
        for (tab, entries) in raw {
            let mut out = Vec::with_capacity(entries.len());
            for e in entries {
                let (x, y, name) = match e.as_slice() {
                    [x, y, Value::String(name), ..] => (value_to_i32(x), value_to_i32(y), name.clone()),
                    _ => (None, None, String::new()),
                };
                let (Some(x), Some(y)) = (x, y) else {
                    return Err(format_err(path, format!("tab `{tab}` has a malformed entry")));
                };
                let slug = match e.get(3) {
                    Some(Value::String(s)) => Some(s.clone()),
                    _ => None,
                };
                out.push(StashTabEntry { x, y, name, slug });
            }
            tabs.insert(tab, out);
        }
        Ok(StashTabs { tabs })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tldr_dictionaries() {
        let mut altars = BTreeMap::new();
        altars.insert(
            "boss".to_owned(),
            vec![
                vec![
                    "to maximum cold resistance\r\nto cold resistance".to_owned(),
                    "cold res".to_owned(),
                ],
                vec!["to cold resistance".to_owned(), "dup".to_owned()],
            ],
        );
        altars.insert(
            "player".to_owned(),
            vec![vec!["life regeneration".to_owned(), "regen".to_owned()]],
        );
        let mut vaal = BTreeMap::new();
        vaal.insert(
            "area contains many totems".to_owned(),
            vec!["many totems".to_owned(), "area".to_owned()],
        );
        let t = Tldr::build(altars, vaal);
        assert_eq!(
            t.altar_checks["boss"],
            ["to maximum cold resistance", "to cold resistance"]
        );
        assert_eq!(
            t.altar_dictionary,
            ["to", "maximum", "cold", "resistance", "life", "regeneration"]
        );
        assert_eq!(t.vaal_dictionary, ["area", "contains", "many", "totems"]);
    }
}
