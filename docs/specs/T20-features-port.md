# T20–T36 — Feature ports (common spec + per-feature briefs)

> The architect **refines each brief into a full spec section before dispatching it**
> (exact settings struct, UI panels, events, acceptance tests). Implementers must use
> the refined version in this file at dispatch time.

## Common rules for every feature port
- Location: `crates/eui-features/src/<feature>/` with `mod.rs` (the `Feature` impl),
  `settings.rs` (serde struct with AHK ini provenance), `ui.rs` (panel closures using `eui-ui`),
  `logic.rs` (pure, unit-tested), and `settings_page.rs` (the settings-menu page, port of `Settings_<x>` / `Settings_<x>2`).
- Register the feature in `eui_features::all()` in the AHK `Init_*` order.
- Port **behaviour**, not code structure. Convert every blocking loop
  (`While GetKeyState`, `KeyWait`, `Sleep`) into events + timers (spec 00 §3).
- Every user-visible string comes from `UI.txt` keys. If a needed key is missing, add it to
  `data/english/UI.txt` in the matching section and list it in the PR.
- Tests: pure logic ≥ 70% line coverage of `logic.rs`. Feature-level tests drive
  `on_event` with mocks (`MockInjector`, `MockClipboard`, `MockFrameSource`, fixtures from `eui-gamedata`).
- PR includes **owner test script**: numbered in-game steps with expected results, PoE1 and PoE2 where applicable.

## Briefs

| ID | Feature | AHK reference (files → key functions) | Platform needs | Porting hazards |
|---|---|---|---|---|
| T20 | **Item-info** tooltip | `item-checker.ahk` (2.9k lines): `Init_iteminfo`, `Iteminfo*`; `data/global/item mods*.json`, `item bases*.json` | clipboard, overlay | Largest parser. Mod tiering/weights/highlights, compare-mode uses `inventory` pixel check. Split logic vs UI carefully. |
| T21 | **Context menu** + web links | `omni-key.ahk`: `Omni_Context`, `Omni_ContextMenu`, `Omni_ContextMenuPick`; `URL()` | opener | poedb/wiki/craftofexile/trade URLs per version and language |
| T22 | **Clone-frames** | `clone-frames.ahk`, `_secondary thread.ahk` (`Loop_clone`, `Cloneframes_Thread2`) | capture @ N FPS, overlay continuous redraw | Upload cropped regions as textures each frame. Opacity/zoom. Gamescreen/inventory pixel conditions. |
| T23 | **Act-tracker A**: guide, timer, progress, hints, experience, gem pickups | `leveling tracker.ahk` (3.7k): `Init_leveltracker`, `Leveltracker`, `_Load`, `_Progress`, `_Timer*`, `_Hints`, `_Experience`, `_GemPickups`, `_Fade`, `_Toggle`, `_Hotkeys`; `[leveltracker] *.json` | log events, overlay | Guide page drawing (`Leveltracker_PageDraw`) with inline icons from `img/GUI/leveling tracker` |
| T24 | **Act-tracker B**: PoB import, skill-tree overlays, gem links, gemcutting, gear tracker, guide editor, screencap menu | same file: `_PobImport`, `_PobSkilltree*`, `_PobGemLinks`, `_PobGemCutting`, `Geartracker*`, `_GuideEditor`, `_Screencap*`, `_Skilltree*` | clipboard (PoB code), capture (screencap), image check `skilltree` | PoB code decoding (base64 + zlib → `flate2`, replaces `zlib1.dll`). PoE2 PoB features removed upstream (see git log), so check the current AHK. |
| T25 | **Act-decoder** | `act-decoder.ahk`; `img/GUI/act-decoder/zones*` | log area, overlay images | Image updater (`Actdecoder_UpdateCheck`) → HTTP download into the data dir |
| T26 | **Map-tracker** + log viewer + CSV export | `map tracker.ahk` (2k): all `Maptracker*` | log events (area, deaths, kills, dialogues), injector (`/kills`), clipboard | Persistent log storage: port the ini log to `maptracker/log.toml` or SQLite (`rusqlite`)? **Decision at refinement** |
| T27 | **Map-info** panel/tooltip | `map-info.ahk`; `map-info*.txt` | clipboard item (map/waystone) | Mod ranking UI |
| T28 | **Stash-Ninja**, economy updater, **Rune-Ninja** (PoE2) | `stash-ninja.ahk`, `rune-ninja.ahk`, `Economy_Update` (main script) | HTTP poe.ninja, capture/OCR (runeshaping) | Price-history graph. Fixed stash-tab layouts (`[stash-ninja] tabs*.json`) positioned in game space |
| T29 | **Search-strings** + **Chat macros** | `search-strings.ahk`, `macros.ahk` | injector (`^f`, paste), clipboard, image checks for string triggers | Scroll-through-strings mode (`String_Scroll`) bound to wheel while menu open |
| T30 | **FilterSpoon** (loot filter editor) | `lootfilter.ahk` (2.4k) | game Documents dir (Proton prefix), log line "Finished reloading online filter", clipboard | Filter file encoding (UTF-8 BOM), online-filter folder path inside the prefix |
| T31 | **Vaal Street**: currency exchange + async trade | `exchange.ahk` (1.6k) | image checks exchange/async, clipboard notes `~b/o`, injector | Candle graph, logs viewer, ratio calculator |
| T32 | **Sanctum/Sekhema planner** + relic manager | `sanctum.ahk` | capture (floor scan by pixel colours), calibration, inventory check | `Sanctum_Scan` pixel heuristics, which must work on portal frames |
| T33 | **Betrayal-info** (PoE1) + **Cheat sheets** | `betrayal-info.ahk`, `cheat sheets.ahk` (1.4k); `cheat-sheets 2/[sample]…` | image checks, capture, opener | Cheat-sheet "app" type → command launcher (ADR-0014) |
| T34 | **Enchant finder (anoints)** + **Recombination simulator** | `anoints.ahk`, `recombination.ahk` | clipboard items, OCR-free | Regex/keyword filter |
| T35 | **Seed-explorer (legion)**, **TLDR tooltips**, **Statlas** (PoE2) | `seed-explorer.ahk`, `TLDR tooltips.ahk`, `statlas.ahk` | OCR (TLDR, Statlas), legion CSV DB | OCR accuracy vs WinRT. Use fuzzy matching (ADR-0008) |
| T36 | **Minor QoL**: notepad + sticky notes, alarm/stopwatch, lab overlay, essence tooltip; **Notifications** | `qol tools.ahk` (minus QuickPoB), `notifications.ahk` | overlay, log lines, HTTP (poelab image) | Notepad text editing needs keyboard focus (overlay on-demand) |
| T37 | **Legacy AHK settings importer** | all `Init_*` ini reads | — | Uses the provenance doc comments in settings structs |
