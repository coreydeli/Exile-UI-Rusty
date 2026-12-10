//! Client.txt parsing against `tests/fixtures/client_txt_sample.txt` plus tailer and area-name tests.

use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use eui_gamedata::GameVersion;
use eui_gamedata::db::{Db, MapsDb};
use eui_gamedata::log::{
    LogContext, LogEvent, LogLineView, LogState, LogTailer, SeekStart, character_info, display_area_name,
    initial_scan, parse_line_with,
};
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

// ---- fixture DSL --------------------------------------------------------------------------------

struct Case {
    line: String,
    version: GameVersion,
    expect: Option<LogEvent>,
    character: Option<String>,
    expect_line_no: usize,
}

fn kv<'a>(spec: &'a str, key: &str) -> Option<&'a str> {
    let pat = format!("{key}=");
    let at = spec.find(&pat)?;
    // allow values to be quoted (spaces) or end at the next space
    let rest = &spec[at + pat.len()..];
    if let Some(q) = rest.strip_prefix('"') {
        q.split('"').next()
    } else {
        rest.split(' ').next()
    }
}

fn parse_expectation(spec: &str) -> Option<LogEvent> {
    let kind = spec.split(' ').next().unwrap();
    match kind {
        "none" => None,
        "login" => Some(LogEvent::Login),
        "name" => Some(LogEvent::AreaName(spec["name ".len()..].to_owned())),
        "area" => Some(LogEvent::AreaGenerated {
            date_time: kv(spec, "time").unwrap().to_owned(),
            area_id: kv(spec, "id").unwrap().to_owned(),
            seed: kv(spec, "seed").unwrap().to_owned(),
            area_level: kv(spec, "level").unwrap().parse().unwrap(),
            area_tier: kv(spec, "tier").unwrap().to_owned(),
            act: match kv(spec, "act").unwrap() {
                "-" => None,
                n => Some(n.parse().unwrap()),
            },
        }),
        "char" => Some(LogEvent::CharacterLevel {
            name: kv(spec, "name").map(str::to_owned),
            level: kv(spec, "level").unwrap().parse().unwrap(),
            class: kv(spec, "class").unwrap().to_owned(),
        }),
        "chat" => {
            let text_at = spec.find("text=").unwrap();
            Some(LogEvent::ChatLine {
                channel: match kv(spec, "ch").unwrap() {
                    "-" => String::new(),
                    c => c.to_owned(),
                },
                name: kv(spec, "name").unwrap().to_owned(),
                text: spec[text_at + 5..].to_owned(),
            })
        }
        other => panic!("unknown expectation kind `{other}`"),
    }
}

fn load_cases() -> Vec<Case> {
    let text = fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/client_txt_sample.txt"),
    )
    .expect("fixture readable");
    let mut version = GameVersion::Poe1;
    let mut pending: Option<(Option<LogEvent>, Option<String>)> = None;
    let mut cases = Vec::new();
    for (i, raw) in text.lines().enumerate() {
        if raw.is_empty() || raw.starts_with("#!") {
            continue;
        }
        if let Some(v) = raw.strip_prefix("#### ") {
            version = if v.trim() == "POE2" {
                GameVersion::Poe2
            } else {
                GameVersion::Poe1
            };
            pending = None;
        } else if let Some(spec) = raw.strip_prefix("#> ") {
            let (spec, character) = match spec.split_once(" @char=") {
                Some((s, c)) => (s, Some(c.to_owned())),
                None => (spec, None),
            };
            pending = Some((parse_expectation(spec), character));
        } else {
            let (expect, character) = pending
                .take()
                .unwrap_or_else(|| panic!("line {} has no expectation", i + 1));
            cases.push(Case {
                line: raw.to_owned(),
                version,
                expect,
                character,
                expect_line_no: i + 1,
            });
        }
    }
    cases
}

fn fake_act(id: &str) -> Option<u8> {
    match id {
        "1_1_1" | "1_1_town" => Some(1),
        "1_2_2" => Some(2),
        _ => None,
    }
}

#[test]
fn fixture_lines_parse_to_expected_events() {
    let i18n = i18n();
    let cases = load_cases();
    assert!(
        cases.len() >= 40,
        "fixture should have at least 40 lines, has {}",
        cases.len()
    );
    assert!(cases.iter().any(|c| c.version == GameVersion::Poe1));
    assert!(cases.iter().any(|c| c.version == GameVersion::Poe2));
    let act_of = fake_act;
    for c in &cases {
        let ctx = LogContext {
            character: c.character.as_deref(),
            act_of: Some(&act_of),
        };
        let got = parse_line_with(&c.line, &i18n, c.version, &ctx);
        assert_eq!(
            got, c.expect,
            "fixture line {} ({:?}): {}",
            c.expect_line_no, c.version, c.line
        );
    }
}

#[test]
fn log_state_folds_events_like_log_parse() {
    let i18n = i18n();
    let cases = load_cases();
    let act_of = fake_act;
    let ctx = LogContext {
        character: None,
        act_of: Some(&act_of),
    };
    let mut st = LogState::default();
    st.apply_lines(
        cases
            .iter()
            .filter(|c| c.version == GameVersion::Poe1)
            .map(|c| c.line.as_str()),
        &i18n,
        GameVersion::Poe1,
        &ctx,
    );
    // the PoE1 section ends with a login line
    assert_eq!(st.area_id, "login");
    assert_eq!(st.date_time, "2024/05/01 20:45:00");
    assert_eq!(st.area_seed, "16");
    assert_eq!(st.area_tier, "16");
    assert_eq!(st.level, 91, "last level-up of any character");
    assert_eq!(
        st.character_class, "elementalist",
        "whois replies need the character name, so they are skipped"
    );
    assert_eq!(st.character, "Foo2");

    // an area line resets the PoE1 area name; the name line sets it afterwards
    let mut st = LogState::default();
    for l in [
        "2024/05/01 19:20:11 1 a [DEBUG Client 1] Set Source [Highgate]",
        "2024/05/01 19:20:12 1 a [INFO Client 1] Generating level 1 area \"1_1_town\" with seed 1",
    ] {
        st.apply_lines([l], &i18n, GameVersion::Poe1, &ctx);
    }
    assert_eq!(st.area_name, "");
    st.apply_lines(
        ["2024/05/01 19:20:13 1 a [DEBUG Client 1] Set Source [Lioneye's Watch]"],
        &i18n,
        GameVersion::Poe1,
        &ctx,
    );
    assert_eq!(st.area_name, "lioneye's watch");
}

#[test]
fn set_source_skips_act_markers_and_parentheses() {
    let i18n = i18n();
    let p = |l: &str| parse_line_with(l, &i18n, GameVersion::Poe1, &LogContext::default());
    assert_eq!(
        p("2024/05/01 1:00:00 1 a [DEBUG Client 1] Set Source [Act 3]"),
        None
    );
    assert_eq!(
        p("2024/05/01 1:00:00 1 a [DEBUG Client 1] Set Source [(null)]"),
        None
    );
    assert_eq!(
        p("2024/05/01 1:00:00 1 a [DEBUG Client 1] SET SOURCE [Karui Fortress]"),
        Some(LogEvent::AreaName("karui fortress".into()))
    );
}

#[test]
fn feature_matching_through_the_line_view() {
    let i18n = i18n();
    let slain = "2024/05/01 20:10:01 394600100 cff94c0f [INFO Client 4308] : Fooey has been slain.";
    let view = LogLineView::new(slain, &i18n);
    assert_eq!(view.date_time, "2024/05/01 20:10:01");
    assert_eq!(
        view.raw,
        &slain[..slain.len() - 1],
        "full stop is trimmed like StrSplit's omit chars"
    );
    assert_eq!(view.after_bracket, ": Fooey has been slain");
    assert!(i18n.matches(view.raw, "log_slain"));
    assert!(!i18n.matches(view.raw, "log_suicide"));

    let suicide = LogLineView::new(
        "2024/05/01 20:10:02 1 a [INFO Client 1] : Fooey has committed suicide.\r",
        &i18n,
    );
    assert!(i18n.matches(suicide.raw, "log_suicide"));

    let kills = LogLineView::new(
        "2024/05/01 20:10:03 1 a [INFO Client 1] : You have killed 3,456 monsters.",
        &i18n,
    );
    assert!(i18n.matches(kills.raw, "log_killed"));
    // like `Log_Parse`: cut from the first pattern part, `Lang_Trim` the parts, keep the digits
    let from = &kills.raw[kills.raw.find(i18n.parts_of("log_killed")[0].as_str()).unwrap()..];
    let digits: String = i18n
        .trim(from, "log_killed", "")
        .chars()
        .filter(char::is_ascii_digit)
        .collect();
    // `Lang_Trim` removes the pattern parts; AHK then keeps only the digits of what is left
    assert_eq!(digits, "3456");

    let dialogue = LogLineView::new(
        "2024/05/01 20:51:10 1 a [INFO Client 1] Strange Voice: Disgusting!",
        &i18n,
    );
    assert!(i18n.matches_any(dialogue.raw, "log_delirium"));
    let rog = LogLineView::new(
        "2024/05/01 20:51:00 1 a [INFO Client 1] Rog: Welcome back, exile.",
        &i18n,
    );
    assert!(i18n.matches_any(rog.raw, "log_expedition"));
}

#[test]
fn character_info_matches_log_character_info() {
    let i18n = i18n();
    let line = "2024/05/01 20:01:02 1 a [INFO Client 1] : Fooey (Elementalist) is now level 12";
    let info = character_info(line, &i18n, Some("Fooey"), false).unwrap();
    assert_eq!(
        (info.level, info.class.as_str(), info.name.as_deref()),
        (12, "elementalist", Some("Fooey"))
    );
    // another character's line is ignored unless any_character is set
    assert!(character_info(line, &i18n, Some("Other"), false).is_none());
    assert!(character_info(line, &i18n, Some("Other"), true).is_some());
    // names are matched ignoring case and a following space before the parenthesis
    assert!(character_info(line, &i18n, Some("fooey"), false).is_some());
    let whois =
        "2024/05/01 20:10:00 1 a [INFO Client 1] : Fooey is a level 94 Deadeye in the Standard league";
    let info = character_info(whois, &i18n, Some("Fooey"), false).unwrap();
    assert_eq!(
        (info.level, info.class.as_str(), info.name),
        (94, "deadeye", None)
    );
    assert!(
        character_info(whois, &i18n, None, true).is_none(),
        "whois needs the character name"
    );
}

// ---- area names ----------------------------------------------------------------------------------

fn maps() -> MapsDb {
    Db::new(repo_root(), GameVersion::Poe2, "english", "english")
        .maps()
        .expect("maps")
        .clone()
}

#[test]
fn display_names_follow_log_get() {
    let i18n = i18n();
    let maps = maps();
    let n = |id: &str, rename: bool| display_area_name(id, &maps, &i18n, rename);

    // not a map-like id: lowercased as is
    assert_eq!(n("g1_town", false), "g1_town");
    assert_eq!(n("Hideout", false), "hideout");
    // regular maps: the name from maps 2.json, `map` prefix and `_noboss` dropped
    assert_eq!(n("MapAlpineRidge", false), "alpine ridge (tower)");
    assert_eq!(n("MapAbyss", false), "abyss");
    assert_eq!(n("MapAbyss_NoBoss", false), "abyss");
    // unknown maps get their CamelCase split
    assert_eq!(n("MapSomeNewMapName", false), "some new map name");
    // uber bosses and ritual/breach bosses
    assert_eq!(n("MapUberBoss_Xesht", false), "xesht (boss)");
    assert_eq!(n("MapUberBoss_Xesht", true), "boss: xesht");
    // claimable hideouts use the translated name, or fall back to `<name> hideout`
    assert_eq!(n("MapHideoutLimestone_Claimable", false), "limestone hideout");
    assert_eq!(n("MapHideoutUnknown_Claimable", false), "unknown hideout");
    // unique maps
    assert_eq!(n("MapUniqueVault", false), "unique: vaults of kamasa");
    assert_eq!(n("MapUniqueMerchantStuff", false), "unique: nameless seer");
    // reliquary
    assert_eq!(n("MapVoidReliquary", false), "the reliquary vault");
    // expedition areas without a database entry: the part after the first underscore
    assert_eq!(n("Expedition_Cemetery", false), "cemetery");
}

#[test]
fn real_act_database_resolves_log_areas() {
    let i18n = i18n();
    let db1 = Db::new(repo_root(), GameVersion::Poe1, "english", "english");
    let lt = db1.leveltracker(&i18n).unwrap();
    let act_of = |id: &str| lt.act_of(id);
    let ctx = LogContext {
        character: None,
        act_of: Some(&act_of),
    };
    let line = "2024/05/01 19:20:11 1 a [INFO Client 1] Generating level 23 area \"1_3_1\" with seed 9";
    match parse_line_with(line, &i18n, GameVersion::Poe1, &ctx) {
        Some(LogEvent::AreaGenerated { act, area_tier, .. }) => {
            assert_eq!(act, Some(3));
            assert_eq!(area_tier, "23");
        }
        other => panic!("unexpected {other:?}"),
    }
}

// ---- tailer --------------------------------------------------------------------------------------

fn append(path: &Path, text: &str) {
    let mut f = OpenOptions::new().create(true).append(true).open(path).unwrap();
    f.write_all(text.as_bytes()).unwrap();
}

#[test]
fn tailer_returns_only_new_complete_lines() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("Client.txt");
    fs::write(&log, "old line 1\nold line 2\n").unwrap();

    let mut t = LogTailer::open(&log, SeekStart::End).unwrap();
    assert!(t.poll().unwrap().is_empty());

    append(&log, "first\r\nsecond\npart");
    assert_eq!(t.poll().unwrap(), ["first", "second"]);
    append(&log, "ial third\n");
    assert_eq!(t.poll().unwrap(), ["partial third"]);
    assert!(t.poll().unwrap().is_empty());
}

#[test]
fn tailer_handles_truncation_rotation_and_deletion() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("Client.txt");
    fs::write(&log, "aaaaaaaaaaaaaaaaaaaa\nbbbbbbbbbbbbbbbbbbbb\n").unwrap();
    let mut t = LogTailer::open(&log, SeekStart::End).unwrap();

    // truncation: file shrinks, everything in the new content is new
    fs::write(&log, "fresh\n").unwrap();
    assert_eq!(t.poll().unwrap(), ["fresh"]);

    // rotation: the old file is renamed away and a new, larger file takes its place
    fs::rename(&log, dir.path().join("Client.old")).unwrap();
    fs::write(&log, "rotated 1\nrotated 2\nrotated 3\n").unwrap();
    assert_eq!(t.poll().unwrap(), ["rotated 1", "rotated 2", "rotated 3"]);

    // deletion: nothing happens until the file comes back
    fs::remove_file(&log).unwrap();
    assert!(t.poll().unwrap().is_empty());
    assert!(t.poll().unwrap().is_empty());
    fs::write(&log, "back\n").unwrap();
    assert_eq!(t.poll().unwrap(), ["back"]);
}

#[test]
fn tailer_last_bytes_drops_the_partial_first_line() {
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("Client.txt");
    fs::write(&log, "0123456789\nabcdefghij\nlast line\n").unwrap();
    let mut t = LogTailer::open(&log, SeekStart::LastBytes(18)).unwrap();
    // 18 bytes = "hij\nlast line\n" plus 4 bytes before it -> starts inside `abcdefghij`
    assert_eq!(t.poll().unwrap(), ["last line"]);

    let mut t = LogTailer::open(&log, SeekStart::Beginning).unwrap();
    assert_eq!(t.poll().unwrap().len(), 3);
    assert!(LogTailer::open(dir.path().join("missing.txt"), SeekStart::End).is_err());
}

#[test]
fn initial_scan_rebuilds_area_and_character_state() {
    let i18n = i18n();
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("Client.txt");
    let mut content = String::new();
    // ten areas, a level-up in between, a trailing chat line
    for n in 1..=10 {
        content.push_str(&format!(
            "2024/05/01 10:{n:02}:00 1 a [INFO Client 1] Generating level {} area \"MapArea{n}\" with seed {n}\n",
            70 + n
        ));
        if n == 4 {
            content.push_str("2024/05/01 10:04:30 1 a [INFO Client 1] : Fooey (Witch) is now level 88\n");
        }
        content.push_str(&format!(
            "2024/05/01 10:{n:02}:10 1 a [INFO Client 1] : You have entered Area {n}.\n"
        ));
    }
    content.push_str("2024/05/01 11:00:00 1 a [INFO Client 1] #Someone: gg\n");
    fs::write(&log, content).unwrap();

    let scan = initial_scan(&log, 10_000_000, Some("Fooey"), &i18n).unwrap();
    // AHK starts at the third-last `Generating level`: areas 8, 9, 10
    assert!(
        scan.area_lines[0].contains("MapArea8"),
        "{:?}",
        scan.area_lines[0]
    );
    assert_eq!(
        scan.area_lines
            .iter()
            .filter(|l| l.contains("Generating level"))
            .count(),
        3
    );
    let info = scan.character.expect("character level found");
    assert_eq!((info.level, info.class.as_str()), (88, "witch"));
    assert!(scan.character_line.unwrap().contains("Fooey (Witch)"));

    let mut st = LogState::default();
    st.apply_lines(
        scan.area_lines.iter().map(String::as_str),
        &i18n,
        GameVersion::Poe1,
        &LogContext::default(),
    );
    assert_eq!(st.area_id, "MapArea10");
    assert_eq!(st.area_level, Some(80));
    assert_eq!(st.area_tier, "13");
    assert_eq!(st.date_time, "2024/05/01 10:10:00");

    // no character known: only the area part is reconstructed
    let scan = initial_scan(&log, 10_000_000, None, &i18n).unwrap();
    assert!(scan.character.is_none());
    assert!(!scan.area_lines.is_empty());

    // a tiny budget cannot see three areas
    let scan = initial_scan(&log, 100, None, &i18n).unwrap();
    assert!(scan.area_lines.is_empty());
}
