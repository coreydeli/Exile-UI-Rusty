//! Item clipboard parsing against `tests/fixtures/item_samples.txt`.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use eui_gamedata::GameVersion;
use eui_gamedata::db::Db;
use eui_gamedata::item::{ItemParseError, ParsedItem, Rarity, poedb_kind};
use eui_i18n::I18n;

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../..")
        .canonicalize()
        .expect("repo root exists")
}

fn i18n() -> I18n {
    I18n::load(&repo_root(), "english", Some("english")).expect("language files load")
}

struct Sample {
    id: String,
    version: GameVersion,
    expect: BTreeMap<String, String>,
    text: String,
}

fn load_samples() -> Vec<Sample> {
    let raw =
        fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/item_samples.txt"))
            .expect("fixture readable");
    let mut samples: Vec<Sample> = Vec::new();
    for line in raw.lines() {
        if let Some(head) = line.strip_prefix("=== ") {
            let (id, ver) = head.split_once(" | ").expect("`=== id | version`");
            samples.push(Sample {
                id: id.trim().to_owned(),
                version: if ver.trim() == "poe2" {
                    GameVersion::Poe2
                } else {
                    GameVersion::Poe1
                },
                expect: BTreeMap::new(),
                text: String::new(),
            });
        } else if line.starts_with("#!") {
            continue;
        } else if let Some(s) = samples.last_mut() {
            if let Some(kv) = line.strip_prefix("#> ") {
                let (k, v) = kv.split_once('=').expect("`#> key=value`");
                s.expect.insert(k.to_owned(), v.to_owned());
            } else {
                s.text.push_str(line);
                s.text.push('\n');
            }
        }
    }
    for s in &mut samples {
        s.text = s.text.trim().to_owned();
    }
    samples
}

fn opt<T: ToString>(v: Option<T>) -> String {
    v.map(|v| v.to_string()).unwrap_or_default()
}

fn rarity_str(r: &Option<Rarity>) -> String {
    match r {
        None => String::new(),
        Some(Rarity::Normal) => "Normal".into(),
        Some(Rarity::Magic) => "Magic".into(),
        Some(Rarity::Rare) => "Rare".into(),
        Some(Rarity::Unique) => "Unique".into(),
        Some(Rarity::Currency) => "Currency".into(),
        Some(Rarity::Gem) => "Gem".into(),
        Some(Rarity::Other(o)) => format!("other:{o}"),
    }
}

fn field(item: &ParsedItem, key: &str) -> String {
    match key {
        "class" => opt(item.item_class.clone()),
        "class_copy" => opt(item.class_copy.clone()),
        "rarity" => rarity_str(&item.rarity),
        "name" => item.name.clone(),
        "base" => item.base.clone(),
        "lvl_req" => opt(item.lvl_req),
        "str" => opt(item.str),
        "dex" => opt(item.dex),
        "int" => opt(item.int),
        "ilvl" => opt(item.ilvl),
        "sockets" => opt(item.sockets),
        "tier" => opt(item.map_tier),
        "stack" => opt(item.stack),
        "enchant" => opt(item.cluster_enchant.clone()),
        "attributes" => item.attributes.clone(),
        "quality" => opt(item.quality),
        "corrupted" => item.corrupted.to_string(),
        "mirrored" => item.mirrored.to_string(),
        "unid" => item.unidentified.to_string(),
        "note" => opt(item.note.clone()),
        "price" => opt(item.price_text()),
        other => panic!("unknown expectation key `{other}`"),
    }
}

#[test]
fn item_fixtures_parse_to_expected_fields() {
    let i18n = i18n();
    let samples = load_samples();
    assert!(
        samples.len() >= 15,
        "need at least 15 samples, have {}",
        samples.len()
    );
    assert!(samples.iter().filter(|s| s.version == GameVersion::Poe1).count() >= 7);
    assert!(samples.iter().filter(|s| s.version == GameVersion::Poe2).count() >= 7);

    let db1 = Db::new(repo_root(), GameVersion::Poe1, "english", "english");
    let db2 = Db::new(repo_root(), GameVersion::Poe2, "english", "english");
    for s in &samples {
        let bases = match s.version {
            GameVersion::Poe1 => db1.item_bases(),
            GameVersion::Poe2 => db2.item_bases(),
        }
        .expect("item bases load");
        // clipboard text comes with `\r\n` from Windows/Wine and with `\n` from Wayland: both must work
        for (label, text) in [("lf", s.text.clone()), ("crlf", s.text.replace('\n', "\r\n"))] {
            let item = ParsedItem::parse_with_bases(&text, &i18n, s.version, bases)
                .unwrap_or_else(|e| panic!("{} ({label}): {e}", s.id));
            assert_eq!(item.raw, text, "{}: raw text is kept verbatim", s.id);
            for (key, want) in &s.expect {
                assert_eq!(
                    &field(&item, key),
                    want,
                    "{} ({label}): field `{key}`\n{item:#?}",
                    s.id
                );
            }
        }
    }
}

#[test]
fn sections_and_lines_are_exposed() {
    let i18n = i18n();
    let s = load_samples()
        .into_iter()
        .find(|s| s.id == "poe1_rare_body_armour")
        .unwrap();
    let item = ParsedItem::parse(&s.text, &i18n, GameVersion::Poe1).unwrap();
    assert_eq!(item.sections.len(), 7);
    assert_eq!(
        item.sections[0],
        [
            "Item Class: Body Armours",
            "Rarity: Rare",
            "Doom Shell",
            "Astral Plate"
        ]
    );
    assert_eq!(item.sections[3], ["Sockets: R-R-R-R-R-R"]);
    assert!(item.lines().any(|l| l == "+82(80-89) to maximum Life"));
    // without the database nothing is derived beyond the header
    assert_eq!(item.attributes, "");
    assert_eq!(item.base, "Astral Plate");
}

#[test]
fn base_is_derived_from_the_database_for_unlisted_headers() {
    let i18n = i18n();
    let db = Db::new(repo_root(), GameVersion::Poe1, "english", "english");
    let bases = db.item_bases().unwrap();
    // the clipboard has no base line: the longest known base type inside the name wins
    let text = "Item Class: Body Armours\nRarity: Rare\nDoom Shell Astral Plate\n--------\nItem Level: 80";
    let without = ParsedItem::parse(text, &i18n, GameVersion::Poe1).unwrap();
    assert_eq!(without.base, "");
    let with = ParsedItem::parse_with_bases(text, &i18n, GameVersion::Poe1, bases).unwrap();
    assert_eq!(with.base, "Astral Plate");
    assert_eq!(with.attributes, "_str");
    // English magic items never consult the database (affix names come from the advanced lines)
    let magic =
        "Item Class: Body Armours\nRarity: Magic\nSturdy Astral Plate of the Whale\n--------\nItem Level: 80";
    let magic = ParsedItem::parse_with_bases(magic, &i18n, GameVersion::Poe1, bases).unwrap();
    assert_eq!(magic.base, "Sturdy Astral Plate of the Whale");
}

#[test]
fn cleanup_rules_of_iteminfo() {
    let i18n = i18n();
    let text = "Item Class: Body Armours\nRarity: Unique\nThe Maelström\nSpiked Plate\n--------\n\
                You cannot use this item. Its stats will be ignored\n--------\n\
                Requirements:\nLevel: 40 (unmet)\nStr: 100 (unmet)\n--------\n\
                +20 to Armour — Unscalable Value\n";
    let item = ParsedItem::parse(text, &i18n, GameVersion::Poe1).unwrap();
    assert!(!item.text.contains("(unmet)"));
    assert!(!item.text.contains("Unscalable"));
    assert!(!item.text.contains("cannot use"));
    assert_eq!(item.name, "The maelstrom");
    assert_eq!(item.lvl_req, Some(40));
    assert_eq!(item.str, Some(100));
    assert_eq!(item.raw, text);
}

#[test]
fn errors_for_non_items() {
    let i18n = i18n();
    assert_eq!(
        ParsedItem::parse("", &i18n, GameVersion::Poe1).unwrap_err(),
        ItemParseError::Empty
    );
    assert_eq!(
        ParsedItem::parse("  \r\n ", &i18n, GameVersion::Poe1).unwrap_err(),
        ItemParseError::Empty
    );
    assert_eq!(
        ParsedItem::parse("hello world\nthis is chat", &i18n, GameVersion::Poe1).unwrap_err(),
        ItemParseError::NotAnItem
    );
}

#[test]
fn mercenary_warrant_header_uses_line_five() {
    let i18n = i18n();
    let text = "Item Class: Mercenary Warrants\nRarity: Normal\nMercenary Warrant\n--------\nMagic Weaver\n--------\n\
                Build: Spark\nMercenary Level: 70\n";
    let item = ParsedItem::parse(text, &i18n, GameVersion::Poe1).unwrap();
    assert_eq!(item.base, "Mercenary Warrant");
    assert_eq!(item.name, "Magic Weaver (Spark)");
    assert_eq!(item.ilvl, Some(70));
}

#[test]
fn poedb_classes() {
    assert_eq!(poedb_kind("Body Armours"), Some(2));
    assert_eq!(poedb_kind("body armours"), Some(2));
    assert_eq!(poedb_kind("Rings"), Some(1));
    assert_eq!(poedb_kind("Augment"), None);
}
