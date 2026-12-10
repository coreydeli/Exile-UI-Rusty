//! Act-tracker databases: areas and gems. Port of the `leveltracker` branch of `DB_Load`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use eui_i18n::I18n;
use serde::Deserialize;
use serde_json::Value;

use super::{DbError, format_err, load_json};
use crate::GameVersion;

/// One area entry of `[leveltracker] areas*.json`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct Area {
    /// Internal area id as written in `Client.txt` (lowercased, e.g. `1_1_town`, `g1_town`).
    pub id: String,
    /// Display name.
    pub name: String,
    /// Monster level of the area.
    #[serde(default)]
    pub lvl: Option<u32>,
    /// Name of the area when it is also a map (PoE1).
    #[serde(default)]
    pub map_name: Option<String>,
    /// Crafting recipe of the area (PoE1 `crafting_recipe`).
    #[serde(default)]
    pub crafting_recipe: Option<String>,
    /// Recommended gear/level hint (PoE2).
    #[serde(default)]
    pub recommendation: Option<String>,
}

/// Entry of the derived `areaIDs` index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AreaInfo {
    /// Display name.
    pub name: String,
    /// Map name, if the area doubles as a map.
    pub map_name: Option<String>,
    /// Crafting recipe, if the area has one.
    pub craft: Option<String>,
}

/// A gem's acquisition by quest (PoE1 `quests` object).
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct GemQuest {
    /// Classes that receive the gem as a quest reward.
    #[serde(default)]
    pub quest: Vec<String>,
    /// Classes that can buy the gem from the vendor.
    #[serde(default)]
    pub vendor: Vec<String>,
}

/// A PoE1 gem of `[leveltracker] gems.json`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Deserialize)]
pub struct Poe1Gem {
    /// Attribute colour (1 = str, 2 = dex, 3 = int).
    #[serde(default)]
    pub attribute: u8,
    /// Required character level.
    #[serde(default)]
    pub level: u32,
    /// Translated name, when the language file provides one.
    #[serde(default)]
    pub name: Option<String>,
    /// Quest name to acquisition info.
    #[serde(default)]
    pub quests: BTreeMap<String, GemQuest>,
}

/// Quest metadata (`_quests` of the PoE1 gems file).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct QuestInfo {
    /// Act of the quest.
    pub act: u32,
    /// NPC that hands out the reward.
    pub npc: String,
}

/// PoE1 gems file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Poe1Gems {
    /// Gem name to data.
    pub gems: BTreeMap<String, Poe1Gem>,
    /// `_quests`: quest name to act/npc.
    pub quests: BTreeMap<String, QuestInfo>,
}

/// PoE2 gems file: `group (skill / spirit / support) -> gem name -> [level, attribute]`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Poe2Gems {
    /// The gem groups.
    pub groups: BTreeMap<String, BTreeMap<String, [u32; 2]>>,
}

/// Gem database, shaped per game version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GemsDb {
    /// Path of Exile 1.
    Poe1(Poe1Gems),
    /// Path of Exile 2.
    Poe2(Poe2Gems),
}

/// Everything `DB_Load("leveltracker")` builds.
#[derive(Debug, Clone)]
pub struct LevelTrackerDb {
    /// Acts in order (index 0 = act 1); each act lists its areas.
    pub areas: Vec<Vec<Area>>,
    /// `areaIDs`: area id to name/map name/crafting recipe.
    pub area_ids: HashMap<String, AreaInfo>,
    /// `arealvls`: area id to monster level.
    pub area_levels: HashMap<String, u32>,
    /// The gem database.
    pub gems: GemsDb,
    /// `renamed_gems` (old name to new name), taken from the gems file's `renamed` key.
    pub renamed_gems: BTreeMap<String, String>,
    /// Passive-tree versions the tool ships (`trees.supported`).
    pub supported_trees: Vec<String>,
}

impl LevelTrackerDb {
    pub(crate) fn load(
        version: GameVersion,
        areas_path: &Path,
        gems_path: &Path,
        i18n: &I18n,
    ) -> Result<LevelTrackerDb, DbError> {
        let areas: Vec<Vec<Area>> = load_json(areas_path, false)?;

        let mut area_ids = HashMap::new();
        let mut area_levels = HashMap::new();
        for act in &areas {
            for a in act {
                area_ids.insert(
                    a.id.clone(),
                    AreaInfo {
                        name: a.name.clone(),
                        map_name: a.map_name.clone().filter(|s| !s.is_empty()),
                        craft: a.crafting_recipe.clone().filter(|s| !s.is_empty()),
                    },
                );
                if let Some(lvl) = a.lvl.filter(|&l| l != 0) {
                    area_levels.insert(a.id.clone(), lvl);
                }
            }
        }

        let raw: serde_json::Map<String, Value> = load_json(gems_path, false)?;
        let mut renamed_gems = BTreeMap::new();
        let mut raw = raw;
        if let Some(Value::Object(r)) = raw.remove("renamed") {
            for (k, v) in r {
                if let Value::String(s) = v {
                    renamed_gems.insert(k, s);
                }
            }
        }

        let gems = if version.is_poe2() {
            let mut groups = BTreeMap::new();
            for (group, v) in raw {
                let g: BTreeMap<String, [u32; 2]> = serde_json::from_value(v)
                    .map_err(|e| format_err(gems_path, format!("gem group `{group}`: {e}")))?;
                groups.insert(group, g);
            }
            GemsDb::Poe2(Poe2Gems { groups })
        } else {
            let mut out = Poe1Gems::default();
            for (name, v) in raw {
                match name.as_str() {
                    "_comments" => {}
                    "_quests" => {
                        out.quests = serde_json::from_value(v)
                            .map_err(|e| format_err(gems_path, format!("_quests: {e}")))?;
                    }
                    _ => {
                        let gem: Poe1Gem = serde_json::from_value(v)
                            .map_err(|e| format_err(gems_path, format!("gem `{name}`: {e}")))?;
                        out.gems.insert(name, gem);
                    }
                }
            }
            // Every gem (except flasks, quests, comments) can also be obtained via "Fallen from Grace".
            let fallen = i18n.tr("quest_fallen").into_owned();
            for (name, gem) in &mut out.gems {
                let n = name.to_lowercase();
                if !(n.contains("flask") || n.contains("quest") || n.contains("comment")) {
                    gem.quests.insert(
                        fallen.clone(),
                        GemQuest {
                            quest: Vec::new(),
                            vendor: Vec::new(),
                        },
                    );
                }
            }
            GemsDb::Poe1(out)
        };

        let supported_trees = if version.is_poe2() {
            ["0_4", "0_5"]
        } else {
            ["3_29", "3_30"]
        }
        .iter()
        .map(|s| (*s).to_owned())
        .collect();

        Ok(LevelTrackerDb {
            areas,
            area_ids,
            area_levels,
            gems,
            renamed_gems,
            supported_trees,
        })
    }

    /// Port of `LLK_HasVal(db.leveltracker.areas, areaID,,,, 1)`: the 1-based act that contains the
    /// area id (compared case-insensitively), if any.
    pub fn act_of(&self, area_id: &str) -> Option<u8> {
        self.areas
            .iter()
            .position(|act| act.iter().any(|a| a.id.eq_ignore_ascii_case(area_id)))
            .and_then(|i| u8::try_from(i + 1).ok())
    }

    /// Looks up the derived `areaIDs` entry (case-insensitive).
    pub fn area_info(&self, area_id: &str) -> Option<&AreaInfo> {
        self.area_ids.get(&area_id.to_lowercase())
    }

    /// Looks up the monster level from `arealvls` (case-insensitive).
    pub fn area_level(&self, area_id: &str) -> Option<u32> {
        self.area_levels.get(&area_id.to_lowercase()).copied()
    }
}
