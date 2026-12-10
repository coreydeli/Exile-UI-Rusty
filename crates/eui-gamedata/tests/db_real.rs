//! Every `DB_Load` database loads from the real `data/` files, for both game versions.

use std::path::{Path, PathBuf};
use std::time::Instant;

use eui_gamedata::GameVersion;
use eui_gamedata::db::{Db, GemsDb};
use eui_i18n::I18n;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root exists")
}

fn db(version: GameVersion) -> Db {
    Db::new(repo_root(), version, "english", "english")
}

fn i18n() -> I18n {
    I18n::load(&repo_root(), "english", Some("english")).expect("language files load")
}

#[test]
fn leveltracker_poe1() {
    let i18n = i18n();
    let db = db(GameVersion::Poe1);
    let lt = db.leveltracker(&i18n).expect("poe1 leveltracker");
    assert_eq!(lt.areas.len(), 11, "ten acts plus the endgame list");
    // areas are lowercased like the AHK DB_Load reads them
    assert_eq!(lt.act_of("1_1_1"), Some(1));
    assert_eq!(lt.act_of("1_3_1"), Some(3));
    assert_eq!(lt.act_of("2_10_9"), Some(10));
    assert_eq!(lt.act_of("2_8_2_2"), Some(8));
    assert_eq!(
        lt.act_of("2_8_2_2".to_uppercase().as_str()),
        Some(8),
        "ids compare case-insensitively"
    );
    assert_eq!(lt.act_of("nope"), None);
    let sarn = lt.area_info("1_3_1").expect("city of sarn");
    assert_eq!(sarn.name, "city of sarn");
    assert!(sarn.craft.is_some());
    let prison = lt.area_info("1_1_7_1").unwrap();
    assert_eq!(prison.map_name.as_deref(), Some("the prison"));
    assert_eq!(lt.area_level("1_1_1"), Some(1));
    assert_eq!(lt.supported_trees, ["3_29", "3_30"]);
    let GemsDb::Poe1(gems) = &lt.gems else {
        panic!("poe1 gems expected")
    };
    assert!(gems.gems.len() > 400);
    let absolution = &gems.gems["absolution"];
    assert_eq!(absolution.level, 12);
    assert!(
        absolution.quests.contains_key("fallen from grace"),
        "post-processing adds the A6 quest"
    );
    assert!(!gems.gems.contains_key("_quests"));
    assert_eq!(gems.quests["a fixture of fate"].npc, "siosa");
}

#[test]
fn leveltracker_poe2() {
    let i18n = i18n();
    let db = db(GameVersion::Poe2);
    let lt = db.leveltracker(&i18n).expect("poe2 leveltracker");
    assert_eq!(lt.areas.len(), 8);
    assert_eq!(lt.act_of("g1_1"), Some(1));
    assert_eq!(lt.act_of("g1_town"), Some(1));
    assert_eq!(lt.supported_trees, ["0_4", "0_5"]);
    let GemsDb::Poe2(gems) = &lt.gems else {
        panic!("poe2 gems expected")
    };
    assert_eq!(
        gems.groups.keys().map(String::as_str).collect::<Vec<_>>(),
        ["skill", "spirit", "support"]
    );
    assert_eq!(gems.groups["skill"]["arc"], [5, 3]);
}

#[test]
fn maps_both_versions() {
    let maps2 = db(GameVersion::Poe2).maps().expect("poe2 maps").clone();
    assert_eq!(maps2.get("AlpineRidge").unwrap().name, "alpine ridge");
    assert_eq!(
        maps2.get("alpineridge").unwrap().boss.as_deref(),
        Some("beira + ignagduk")
    );
    assert!(!maps2.maps.contains_key("_translation_notes"));
    assert!(maps2.maps.len() > 100);
    // PoE1 has no `maps.json`, only `maps 2.json`; the loader reports a typed error instead of panicking
    assert!(db(GameVersion::Poe1).maps().is_err());
}

#[test]
fn item_databases() {
    for version in [GameVersion::Poe1, GameVersion::Poe2] {
        let db = db(version);
        let bases = db
            .item_bases()
            .unwrap_or_else(|e| panic!("{version:?} item bases: {e}"));
        let mods = db
            .item_mods()
            .unwrap_or_else(|e| panic!("{version:?} item mods: {e}"));
        let drops = db
            .item_drops()
            .unwrap_or_else(|e| panic!("{version:?} item drops: {e}"));
        assert!(mods.groups().count() >= 5);
        assert!(drops.tiers.len() > 100);
        match version {
            GameVersion::Poe1 => {
                assert_eq!(bases.class_of_base("Abyssal Axe"), Some("Two Hand Axes"));
                assert_eq!(bases.class_of_base("abyssal axe"), Some("Two Hand Axes"));
                assert_eq!(bases.classes().len(), 41);
                assert_eq!(bases.attributes("Body Armours", "Astral Plate"), "_str");
                assert_eq!(bases.attributes("Body Armours", "Vaal Regalia"), "_int");
                assert_eq!(
                    bases.base_in_name("Doom Shell Astral Plate"),
                    Some("Astral Plate")
                );
                assert_eq!(drops.get("abberath's hooves"), Some("t1"));
            }
            GameVersion::Poe2 => {
                assert!(bases.has_class("body armours"));
                assert_eq!(bases.attributes("Body Armours", "Abyssal Cuirass"), "_str");
                assert_eq!(bases.attributes("Body Armours", "Altar Robe"), "_int");
                assert_eq!(bases.attributes("Boots", "Adherent Leggings"), "_str_int");
            }
        }
    }
}

#[test]
fn anoints_essences_relics_and_friends() {
    let poe1 = db(GameVersion::Poe1);
    let a1 = poe1.anoints().expect("poe1 anoints");
    assert_eq!(a1.named["Acrimony"].recipe, "1, 10, 10");
    assert!(a1.rings.len() > 50);
    assert_eq!(a1.oils.len(), 14);
    assert!(a1.timestamp.contains("utc"));
    let poe2 = db(GameVersion::Poe2);
    let a2 = poe2.anoints().expect("poe2 anoints");
    assert_eq!(a2.named["Abasement"].recipe, "4, 7, 8");
    assert!(a2.oils.is_empty());

    let e = poe1.essences().expect("essences");
    assert_eq!(e.tiers.len(), 7);
    assert!(e.essences.contains_key("anger"));
    assert_eq!(e.essences["anger"].len(), 7);

    assert!(
        poe1.relics()
            .expect("relics 1")
            .relics
            .contains_key("+# to maximum resolve")
    );
    assert!(
        poe2.relics()
            .expect("relics 2")
            .relics
            .contains_key("#% increased maximum life")
    );

    let t = poe1.timeless_jewels().expect("timeless jewels");
    assert!(t.jewels.contains_key("brutal restraint"));
    assert!(!t.notables.is_empty());

    for v in [&poe1, &poe2] {
        let tabs = v.stash_tabs().expect("stash tabs");
        assert!(tabs.tabs.contains_key("currency1"));
    }
    let tabs1 = poe1.stash_tabs().unwrap();
    assert_eq!(tabs1.tabs["blight"][0].x, 65);
    assert_eq!(tabs1.tabs["blight"][0].name, "clear");
    assert_eq!(tabs1.tabs["blight"][0].slug.as_deref(), Some("clear-oil"));
}

#[test]
fn mapinfo_both_versions() {
    for version in [GameVersion::Poe1, GameVersion::Poe2] {
        let db = db(version);
        let mi = db.mapinfo().unwrap_or_else(|e| panic!("{version:?}: {e}"));
        assert!(!mi.mod_types.is_empty(), "{version:?} has [mod types]");
        assert!(mi.mods.len() > 30, "{version:?} has mod sections");
        let unknown = mi.mod_by_section("unknown mod").expect("unknown mod section");
        assert_eq!(unknown.id(), Some("000"));
        assert_eq!(unknown.kind(), Some("area"));
        assert!(
            mi.warnings.is_empty(),
            "shipped map-info has data warnings for {version:?}: {:?}",
            mi.warnings
        );
    }
    let poe1 = db(GameVersion::Poe1);
    let mi1 = poe1.mapinfo().unwrap();
    assert_eq!(mi1.localization["Maven's Invitation: The Feared"], "The Feared");
    assert_eq!(mi1.expedition_groups["black scythe mercenaries"], "tujen");
    assert!(mi1.expedition_areas.contains(&"battleground graves".to_owned()));
}

#[test]
fn tldr_dictionaries_are_derived() {
    let poe1 = db(GameVersion::Poe1);
    let t = poe1.tldr().expect("tldr");
    assert!(!t.altar_checks["boss"].is_empty());
    assert!(t.altar_dictionary.contains(&"resistance".to_owned()));
    assert!(t.vaal_dictionary.contains(&"totems".to_owned()));
    assert!(t.vaal_areas.len() > 50);
}

#[test]
fn legion_csvs_load_fast() {
    let db = db(GameVersion::Poe1);
    assert_eq!(db.legion_version().unwrap(), "3.25");
    let start = Instant::now();
    let mut total_rows = 0;
    for jewel in [
        "brutal restraint",
        "elegant hubris",
        "glorious vanity",
        "lethal pride",
        "militant faith",
    ] {
        let t = db.legion_seeds(jewel).unwrap_or_else(|e| panic!("{jewel}: {e}"));
        assert_eq!(t.columns.len(), 296, "{jewel}");
        assert!(t.len() > 7000, "{jewel} has {} rows", t.len());
        total_rows += t.len();
        let first = t.seeds[0];
        assert_eq!(t.row(first).unwrap().len(), 296);
    }
    let elapsed = start.elapsed();
    eprintln!("legion: {total_rows} rows in {elapsed:?}");
    assert!(total_rows > 38_000);
    // the spec's budget is for release builds; debug builds are allowed ten times as long
    let budget = if cfg!(debug_assertions) { 15.0 } else { 1.5 };
    assert!(elapsed.as_secs_f64() < budget, "legion loading took {elapsed:?}");

    // cached: second call is the same allocation
    let a = db.legion_seeds("Lethal Pride").unwrap();
    let b = db.legion_seeds("lethal pride").unwrap();
    assert!(std::sync::Arc::ptr_eq(&a, &b));
    assert_eq!(a.row(10000).map(<[u8]>::len), Some(296));
}

#[test]
fn language_fallback_to_english() {
    // a missing language directory transparently uses data/english
    let db = Db::new(repo_root(), GameVersion::Poe2, "klingon", "unknown");
    assert!(db.maps().is_ok());
    assert!(db.mapinfo().is_ok());
    assert!(db.essences().is_ok());
}
