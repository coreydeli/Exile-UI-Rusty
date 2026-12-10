//! Item databases: bases, mods and drop tiers. Ports of the `item_bases`, `item_mods` and
//! `item_drops` branches of `DB_Load`.

use std::collections::BTreeMap;
use std::path::Path;

use eui_i18n::strutil;
use serde_json::{Map, Value};

use super::{DbError, format_err, load_json};
use crate::GameVersion;

/// `data/global/item mods*.json`, lowercased like AHK reads it (`keep_case = 0`).
///
/// The structure is large and feature-specific, so it is exposed as JSON with accessors.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemMods {
    root: Map<String, Value>,
}

impl ItemMods {
    pub(crate) fn load(path: &Path) -> Result<ItemMods, DbError> {
        Ok(ItemMods {
            root: load_json(path, false)?,
        })
    }

    /// Names of the top-level groups (`abyss jewels`, `flasks`, `universal`, ...).
    pub fn groups(&self) -> impl Iterator<Item = &str> {
        self.root.keys().map(String::as_str)
    }

    /// One group: mod id to its definition(s).
    pub fn group(&self, name: &str) -> Option<&Map<String, Value>> {
        self.root.get(name).and_then(Value::as_object)
    }

    /// The whole document.
    pub fn raw(&self) -> &Map<String, Value> {
        &self.root
    }
}

/// `data/global/item drop-tiers*.json`: unique item name to tier (`T1`, `League`, `Boss`, ...),
/// lowercased like AHK reads it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ItemDropTiers {
    /// Item name to tier label.
    pub tiers: BTreeMap<String, String>,
}

impl ItemDropTiers {
    pub(crate) fn load(path: &Path) -> Result<ItemDropTiers, DbError> {
        Ok(ItemDropTiers {
            tiers: load_json(path, false)?,
        })
    }

    /// Tier of an item (case-insensitive).
    pub fn get(&self, name: &str) -> Option<&str> {
        self.tiers.get(&name.to_lowercase()).map(String::as_str)
    }
}

/// `data/global/item bases*.json` (case preserved).
///
/// * PoE1: `class -> [subtype ->] base -> data`, plus `_bases` (`base -> 1-based class index`) and
///   `_classes` (class names).
/// * PoE2: `class -> base -> {AR/EV/ES/HY/tags/...}` with lowercase keys.
///
/// AHK object keys are case-insensitive; all lookups here are too.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemBases {
    version: GameVersion,
    root: Map<String, Value>,
    /// PoE1 `_bases`, sorted like AHK enumerates (case-insensitively).
    base_list: Vec<(String, usize)>,
    /// PoE1 `_classes`.
    classes: Vec<String>,
}

impl ItemBases {
    pub(crate) fn load(version: GameVersion, path: &Path) -> Result<ItemBases, DbError> {
        let root: Map<String, Value> = load_json(path, true)?;
        let mut base_list = Vec::new();
        let mut classes = Vec::new();
        if !version.is_poe2() {
            let bases = root
                .get("_bases")
                .and_then(Value::as_object)
                .ok_or_else(|| format_err(path, "missing `_bases` object"))?;
            for (name, idx) in bases {
                let idx = match idx {
                    Value::String(s) => s.trim().parse::<usize>().ok(),
                    Value::Number(n) => n.as_u64().and_then(|n| usize::try_from(n).ok()),
                    _ => None,
                }
                .ok_or_else(|| format_err(path, format!("`_bases.{name}` is not a class index")))?;
                base_list.push((name.clone(), idx));
            }
            base_list.sort_by_cached_key(|(n, _)| n.to_lowercase());
            classes = root
                .get("_classes")
                .and_then(Value::as_array)
                .ok_or_else(|| format_err(path, "missing `_classes` array"))?
                .iter()
                .filter_map(|v| v.as_str().map(str::to_owned))
                .collect();
        }
        Ok(ItemBases {
            version,
            root,
            base_list,
            classes,
        })
    }

    /// The whole document (class tables plus `_bases` / `_classes` in PoE1).
    pub fn raw(&self) -> &Map<String, Value> {
        &self.root
    }

    /// PoE1 `_classes` (item class names, 1-based index in AHK).
    pub fn classes(&self) -> &[String] {
        &self.classes
    }

    /// `true` if `class` is a key of the database (`db.item_bases.HasKey(class)`), case-insensitive.
    pub fn has_class(&self, class: &str) -> bool {
        self.root.keys().any(|k| k.eq_ignore_ascii_case(class))
    }

    /// PoE1: the item class of a base type (`_classes[_bases[base]]`).
    pub fn class_of_base(&self, base: &str) -> Option<&str> {
        let (_, idx) = self
            .base_list
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(base))?;
        self.classes.get(idx.checked_sub(1)?).map(String::as_str)
    }

    /// PoE1: the longest base type whose name occurs in `item_name` as a whole word at the start or end
    /// (`InStr(name, " " key, 1) || InStr(name, key " ", 1)`), as used when the clipboard has no base line.
    pub fn base_in_name(&self, item_name: &str) -> Option<&str> {
        let mut best: Option<&str> = None;
        for (key, _) in &self.base_list {
            if (item_name.contains(&format!(" {key}")) || item_name.contains(&format!("{key} ")))
                && key.chars().count() > best.map_or(0, |b| b.chars().count())
            {
                best = Some(key);
            }
        }
        best
    }

    /// Port of the attribute lookup in `Omni_ItemInfo`: which attributes (`_str`, `_dex`, `_int`)
    /// an item of `class` and `base` scales with. The result concatenates one entry per matching
    /// armour sub-type (PoE1) or per defence stat of the base (PoE2).
    pub fn attributes(&self, class: &str, base: &str) -> String {
        let mut out = String::new();
        for (class_key, class_val) in &self.root {
            if class_key.starts_with('_') && self.version == GameVersion::Poe1 {
                // `_bases` / `_classes` can never be contained in an item class name
                continue;
            }
            let Some(class_obj) = class_val.as_object() else {
                continue;
            };
            if !strutil::contains(class, class_key, false) {
                continue;
            }
            if self.version.is_poe2() {
                if let Some(entry) = get_ci(class_obj, base).and_then(Value::as_object) {
                    let has = |k: &str| get_ci(entry, k).is_some_and(truthy);
                    if has("ar") {
                        out.push_str("_str");
                    }
                    if has("ev") {
                        out.push_str("_dex");
                    }
                    if has("es") {
                        out.push_str("_int");
                    }
                }
            } else {
                for (subtype, sub) in class_obj {
                    if sub.as_object().is_some_and(|o| get_ci(o, base).is_some()) {
                        if strutil::contains(subtype, "armour", false) {
                            out.push_str("_str");
                        }
                        if strutil::contains(subtype, "evasion", false) {
                            out.push_str("_dex");
                        }
                        if strutil::contains(subtype, "energy", false) {
                            out.push_str("_int");
                        }
                    }
                }
            }
        }
        out
    }
}

/// Case-insensitive object lookup (AHK object keys are case-insensitive).
fn get_ci<'a>(obj: &'a Map<String, Value>, key: &str) -> Option<&'a Value> {
    obj.get(key).or_else(|| {
        obj.iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    })
}

/// AHK truthiness of a JSON value: non-empty and not 0.
fn truthy(v: &Value) -> bool {
    match v {
        Value::Null | Value::Bool(false) => false,
        Value::Number(n) => n.as_f64().is_some_and(|f| f != 0.0),
        Value::String(s) => !s.is_empty() && s.parse::<f64>() != Ok(0.0),
        Value::Array(a) => !a.is_empty(),
        Value::Object(o) => !o.is_empty(),
        Value::Bool(true) => true,
    }
}
