//! Display names for area ids. Port of `Log_Get(log_text, "areaname")` (modules/client log.ahk).

use eui_i18n::{I18n, strutil};

use crate::db::MapsDb;

/// `Lang_Trans` returns this when a key is missing. AHK treats the numeric string `0000` as false,
/// which the original code relies on in `?:` fallbacks.
const MISSING: &str = "0000";

fn starts_with_ci(s: &str, prefix: &str) -> bool {
    s.get(..prefix.len()).is_some_and(|p| strutil::eq_ci(p, prefix))
}

fn tr_opt(i18n: &I18n, key: &str) -> Option<String> {
    let v = i18n.tr(key);
    (v != MISSING).then(|| v.into_owned())
}

/// Port of `Log_Get(area_id, "areaname")`: turns an internal area id (`MapAlpineRidge`,
/// `ExpeditionX`, `MapUberBoss_Xesht`, `MapHideoutLimestone_Claimable`...) into the lowercase text the
/// map-tracker shows.
///
/// `rename` is `settings.maptracker.rename` ("boss: <name>" instead of "<name> (boss)"). Names that
/// the maps database does not know are split at capital letters (`SomeNewMap` -> `some new map`).
pub fn display_area_name(area_id: &str, maps: &MapsDb, i18n: &I18n, rename: bool) -> String {
    let colon = i18n.tr("global_colon");
    let boss_word = i18n.tr("maps_boss");

    if !["map", "breach", "ritual", "expedition"]
        .iter()
        .any(|p| starts_with_ci(area_id, p))
    {
        return area_id.to_lowercase();
    }

    if strutil::contains(area_id, "expedition", false) {
        let entry = maps.get(area_id);
        let (name, boss) = match entry.filter(|e| !e.name.is_empty()) {
            Some(e) => (e.name.clone(), e.boss.clone().filter(|b| !b.is_empty())),
            None => (
                area_id
                    .split_once('_')
                    .map_or(String::new(), |(_, r)| r.to_owned()),
                None,
            ),
        };
        return match boss {
            Some(boss) if rename => {
                format!("{boss_word}{colon} {}", i18n.tr(&format!("maps_{boss}"))).to_lowercase()
            }
            Some(_) => format!("{} ({boss_word})", name).to_lowercase(),
            None => name.to_lowercase(),
        };
    }

    // `RegExMatch(log_text, "Hideout.*_Claimable")` (case-sensitive)
    if let Some(h) = area_id.find("Hideout")
        && area_id[h..].contains("_Claimable")
    {
        let hideout = strutil::replace_ci(
            &strutil::replace_ci(area_id, "_claimable", "", 0),
            "maphideout",
            "",
            0,
        )
        .to_lowercase();
        let named = tr_opt(i18n, &format!("maps_{hideout}_hideout"))
            .unwrap_or_else(|| format!("{hideout} {}", i18n.tr("maps_hideout")));
        return named.to_lowercase();
    }

    let mut data = if starts_with_ci(area_id, "map") {
        strutil::replace_ci(&area_id[3..], "_noboss", "", 0)
    } else {
        area_id.to_owned()
    };
    let entry = maps.get(&data);
    let map_name = entry.map(|e| e.name.clone()).filter(|n| !n.is_empty());
    let boss = entry
        .and_then(|e| e.boss.as_deref())
        .filter(|b| !b.is_empty())
        .and_then(|b| tr_opt(i18n, &format!("maps_{b}")));

    let lower = data.to_lowercase();
    let is_boss_area =
        lower.contains("uberboss_") || lower.contains("ritualleagueboss") || lower.contains("breachdomain");
    if is_boss_area {
        let prefix = if rename {
            format!("{boss_word}{colon} ")
        } else {
            String::new()
        };
        let body = match (&boss, rename) {
            (Some(b), true) => b.clone(),
            _ => map_name
                .clone()
                .unwrap_or_else(|| strutil::replace_ci(&data, "uberboss_", "", 0)),
        };
        let suffix = if rename {
            String::new()
        } else {
            format!(" ({boss_word})")
        };
        data = format!("{prefix}{body}{suffix}");
    } else if starts_with_ci(&data, "unique") {
        let unique = i18n.tr("items_unique");
        let mut overridden = false;
        // `For key, val in {"merchant": "seer", "vault": "vaults"}` (sorted)
        for (key, val) in [("merchant", "seer"), ("vault", "vaults")] {
            if !overridden && strutil::contains(&data, key, false) {
                data = format!("{unique}{colon} {}", i18n.tr(&format!("maps_{val}")));
                overridden = true;
            }
        }
        if !overridden {
            let name = map_name.clone().unwrap_or_else(|| data.chars().skip(6).collect());
            data = format!("{unique}{colon} {name}");
        }
    } else if ["losttowers", "swamptower", "mesa", "bluff", "alpineridge"]
        .iter()
        .any(|p| strutil::contains(area_id, p, false))
    {
        let mut name = map_name.clone().unwrap_or_else(|| data.clone());
        if !strutil::contains(area_id, "losttowers", false) {
            name.push_str(&format!(" ({})", i18n.tr("maps_tower")));
        }
        data = name;
    } else if strutil::eq_ci(&data, "voidreliquary") {
        data = i18n.tr(&format!("maps_{data}")).into_owned();
    } else if let Some(name) = map_name {
        data = name;
    } else {
        // split CamelCase: insert a space before every capital that does not follow a space
        let mut out = String::with_capacity(data.len() + 4);
        for (i, c) in data.chars().enumerate() {
            if i != 0 && !out.ends_with(' ') && c.is_ascii_uppercase() {
                out.push(' ');
            }
            out.push(c);
        }
        data = out;
    }
    data.to_lowercase()
}
