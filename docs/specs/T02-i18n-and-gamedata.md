# T02 — `eui-i18n` + `eui-gamedata` (pure parsing layer)

- Branch: `feature/T02-i18n-gamedata` (from `Beta`)
- Crates touched: `crates/eui-i18n`, `crates/eui-gamedata`, root `Cargo.toml` (`[workspace.dependencies]` lines only)
- ADRs: 0009, 0011
- Depends on: nothing. Runs in parallel with T01. **Must not depend on `eui-core`**
  (T01 is in flight). Where a `GameVersion` enum is needed, define
  `eui_gamedata::GameVersion` now. T08 will unify it with core's later via a `From` impl.

## Goal
Everything that turns text and files into typed data, with no platform or UI code:
localisation, Client.txt lines, item clipboard text, the `data/**` databases, Steam/Proton
discovery and the game's `production_Config.ini`.

## Part A — `eui-i18n` (port of `modules/languages.ahk`)
AHK reference: `Init_Lang`, `Lang_Load`, `Lang_Trans`, `Lang_Match`, `Lang_Trim`.

- `LangFile`: parse `data/<lang>/UI.txt` and `client.txt` with exactly the `Lang_Load` rules:
  - strip TABs. Trim spaces. Skip blank lines and lines starting with `;`.
  - The line needs `=` and an even number of `"`. Otherwise record a `ParseWarning{file,line}` and skip it.
  - key = left of the first `=`, trimmed. Value = right side, truncated at `;##`, trimmed,
    outer quotes removed. `;` becomes newline. `&` → `&&` is an AHK GUI escape:
    **do not** reproduce it (egui has no mnemonic escaping).
  - Empty value: skip. The value is split on `#` into **parts** (`Vec<String>`, empty parts dropped).
  - **Repeated keys append**: `key → Vec<Vec<String>>`. Each occurrence is one entry,
    split into parts. Check carefully: in AHK, `array[key].Push(part)` pushes *parts of
    all occurrences into one flat list*. Reproduce exactly that: `key → Vec<String>`
    (flat list, occurrences concatenated). `Lang_Trans(key, index)` indexes into this
    flat list, 1-based.
- `I18n { primary: LangFile (selected UI language), fallback: LangFile (english), client: LangFile (client language overlay) }`:
  load order follows `Init_Lang`. Client-language entries **override** UI-language
  entries with the same key (`vars.lang[key] := val.Clone()`).
- API:
  - `tr(key) -> Cow<str>`, `tr_n(key, index)`: like `Lang_Trans`, falling back to
    english, then the literal `"0000"`.
  - `tr_insert(key, index, inserts: &[&str])`: the `insert` array behaviour of `Lang_Trans`.
  - `tr_trim_colon(…)` for `remove_colon`.
  - `parts(key) -> &[String]` (the raw list, for `Lang_Match` callers).
  - `matches(text, key) -> bool`: `Lang_Match`. **All** parts must be contained,
    case-sensitive by default.
  - `trim(text, key, omit: &str) -> String`: `Lang_Trim`.
- `available_languages(assets) -> Vec<String>` (directories under `data/` containing `UI.txt`).
- Tests: parse the real `data/english/UI.txt` and `client.txt` (0 warnings expected, or
  assert the known warnings), plus synthetic edge cases (repeated keys, `#` parts,
  `;##` comments, `;` newlines, odd quotes).

## Part B — `eui-gamedata`

### B1. Client.txt (`log` module)
AHK reference: `modules/client log.ahk`: `Init_log`, `Log_Loop`, `Log_Parse`, `Log_Get`, `Log_CharacterInfo`.
- `LogTailer` (pure, no inotify): `LogTailer::open(path, start: SeekStart::End | LastBytes(n))`,
  `poll() -> io::Result<Vec<String>>` returns complete new lines. Handles truncation and
  rotation (size shrinks → reopen from 0) and partial trailing lines. `Init_log` reads
  the tail of the file at startup to recover the current area/character. Port that as
  `initial_scan(max_bytes)`, which returns the lines needed to reconstruct the state.
  (Inotify wake-ups are added by the app in T08. The tailer just needs to be cheap to poll every 250 ms.)
- `parse_line(line, &I18n, version) -> Option<LogEvent>` with:
  - `AreaGenerated { date_time, area_id, seed, area_level, area_tier, act: Option<u8> }`:
    exact `Log_Parse` rules, including the bugged PoE2 IDs (`c_g2_9_2_`, `c_g3_16_`),
    the tier math (PoE1 `level-67`, PoE2 `level-64`, zero-padded) and the act lookup through the
    leveltracker areas DB (`act` resolution may take a `&dyn Fn(&str)->Option<u8>` to avoid loading the DB here).
  - `Login` (` connected to ` + `.login.`, or `*****`).
  - `AreaName(String)` (PoE1 `set.source.[…]` rule).
  - `CharacterLevel { name, level, class }` (port of `Log_CharacterInfo`, using
    `log_level`, `log_whois`, `log_whois_class` parts).
  - `ChatLine { channel, name, text }` (`[INFO …] <channel>name: text`, as far as AHK uses it).
  - `Other` is not emitted. Features match raw lines themselves through `I18n::matches`
    (kills, deaths, dialogues, notifications). Expose `LogLineView { date_time, raw, after_bracket }` for that.
- `display_area_name(area_id, &MapsDb, &I18n, rename: bool) -> String`: port of `Log_Get(…, "areaname")`.
- Fixture file `tests/fixtures/client_txt_sample.txt`: ≥ 40 realistic lines for PoE1 and
  PoE2 (area generation for town/hideout/maps/uber bosses/expedition/sanctum, level ups,
  whois responses, deaths, `/kills`, NPC dialogue, login). Write them from the patterns in
  the AHK code and `data/english/client.txt`.

### B2. Item clipboard (`item` module)
AHK reference: `Omni_ItemInfo` (omni-key.ahk) and the parsing part of `Iteminfo()` /
`Iteminfo(2)` (item-checker.ahk). Read enough to find where `vars.omnikey.item` fields
(`name`, `itembase`, `class`, `rarity`, `name_copy`, …) are set.
- `ParsedItem::parse(clipboard: &str, &I18n, version) -> Result<ParsedItem, ItemParseError>`
  - `sections: Vec<Vec<String>>` split on `--------`. Header: `item_class`, `rarity`,
    `name`, `base` (rarity-aware: normal/magic single name line, rare/unique two lines).
  - Fields used across features: `lvl_req` (zero-padded string → store `u8`), `str/dex/int`,
    `ilvl`, `sockets`, `map_tier`, `stack`, `cluster_enchant`, `attributes`
    (`_str/_dex/_int`, computed with the item-bases DB as in `Omni_ItemInfo`), corrupted,
    unidentified, mirrored, quality, `note` (`Note: ~b/o …`), and PoE2 `Requires:` line format.
  - Keep `raw: String` and `lines()` for features that do their own matching.
- Fixtures: ≥ 15 clipboard samples covering PoE1 and PoE2 (rare armour, magic flask,
  unique, gem, currency stack, map, cluster jewel, timeless jewel, essence, divination
  card, unidentified, corrupted, priced with note, PoE2 waystone, PoE2 rune/soul core).

### B3. Databases (`db` module)
AHK reference: `DB_Load` (`modules/_functions.ahk`).
- `Db` with **lazy, cached** loaders (`OnceLock`/`OnceCell`). Each takes
  `(assets_dir, version, ui_lang, client_lang)` and applies the AHK language fallback
  (`data/<lang>/x.json` if it exists, else `data/english/x.json`). Version suffix `" 2"` for PoE2.
- Typed where the structure is stable (areas, gems, maps, essences, anoints, item bases,
  drop tiers, stash-ninja tabs, map-info txt parser), otherwise `serde_json::Value`
  wrapped in a newtype with accessor methods. Include the derived indexes `DB_Load`
  builds (`areaIDs`, `arealvls`, `renamed_gems`, `altar_dictionary`, …).
- `mapinfo` txt parser: port the section/key rules above exactly.
- Legion CSVs (~30 MB, PoE1 only): a streaming loader returning a compact index. Load
  only on demand. Benchmark: < 1.5 s in release for all five files.
- Tests: every loader succeeds on the real files for both versions where they exist.

### B4. Steam/Proton discovery + game config (`gamefiles` module)
Per ADR-0009 "Game file discovery".
- `discover(home: &Path) -> Vec<GameInstall { version, steam_library, install_dir,
  client_log: Option<PathBuf>, prefix: Option<PathBuf>, documents_dir: Option<PathBuf> }>`.
  Uses `keyvalues-parser` for `libraryfolders.vdf`. Tested against a synthetic directory
  tree in a tempdir (both Steam root variants plus Flatpak).
- `GameConfig::read(path)`: parse `production_Config.ini` (`rust-ini`, case-insensitive
  section/keys, tolerate BOM). Exposes `exclusive_fullscreen`,
  `borderless_windowed_fullscreen`, `language` and the raw map. Errors mirror the
  `Init_client` messages (as error variants, not strings).

## Acceptance criteria
- [ ] Real `data/english/UI.txt` and `client.txt` load. `tr("global_success")` etc. return the expected strings in tests.
- [ ] ≥ 40 Client.txt fixture lines are parsed with asserted outputs (area, tier, act, level-up, login).
- [ ] ≥ 15 item fixtures are parsed with asserted header and fields for PoE1 and PoE2.
- [ ] All `DB_Load` databases load for PoE1 and PoE2 (where files exist) in tests.
- [ ] Discovery tests pass on synthetic Steam trees.
- [ ] No dependency on `eui-core` or any platform crate. `scripts/dev.sh check` green.
