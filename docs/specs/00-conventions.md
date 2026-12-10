# Spec 00 — Engineering conventions (applies to every task)

## 1. Reading order for an implementer
1. `CLAUDE.md` (repo root)
2. This file
3. The ADRs referenced by your task spec
4. Your task spec `docs/specs/T<NN>-*.md`
5. The AHK reference functions named in the task spec (plain file reads, *only* those functions)
6. Existing Rust code you depend on, read through **Codegraph**:
   - `codegraph sync` (once, after checkout/pull)
   - `codegraph explore "<topic>"`: relevant symbols + call paths
   - `codegraph node <Symbol>`: one symbol's source + callers/callees, or `codegraph node <file>` to read a file with line numbers
   - `codegraph query <name>`, `codegraph callers <sym>`, `codegraph impact <sym>`
   - Fall back to plain reads only for non-Rust files (AHK, JSON, TOML, Markdown).

## 2. Rust style
- Edition 2024, stable toolchain, `cargo fmt` (max_width 110), clippy clean with `-D warnings`.
- Errors: `thiserror` enums in library crates (`pub enum XError`), `anyhow` only in
  binaries (`eui-app`, `eui-probe`) and in `Feature::init`. No `unwrap()`/`expect()` on
  runtime data. `expect("…invariant…")` is allowed only for true invariants.
- Logging: `tracing` macros. `info!` for lifecycle (one line per AHK `LLK_Log`
  equivalent), `debug!` for per-event detail, `warn!` for degraded fallbacks. Never log
  clipboard contents above `trace!` (they may contain chat whispers).
- No `unsafe` except in FFI glue (overlay/capture), and every block gets a `// SAFETY:` comment.
- Public items get `///` docs. Ported functions get a provenance line:
  `/// Port of AHK \`Omni_ItemInfo()\` (modules/omni-key.ahk).`
- Settings structs follow ADR-0009 (serde, `#[serde(default)]`, AHK ini provenance in docs).
- Time: `std::time::Instant` for durations, `time`/`chrono`-free where possible. Use the
  `jiff` crate if calendar time is needed (map-tracker dates, log timestamps).
- Strings shown to users always come from `eui-i18n` (`tr("key")`), never hard-coded English.
  Exception: developer diagnostics in `eui-probe` and logs.
- Keep modules under ~800 lines. Split by concern.

## 3. Porting rules (AHK → Rust)
| AHK pattern | Rust equivalent |
|---|---|
| `vars.x.y` global state | Fields in the owning feature's state struct, or `AppState` for shared state (client geometry, log area, poe version) |
| `settings.x.y` + `IniWrite` | Feature settings struct + `ConfigStore::update` (debounced atomic save) |
| `Lang_Trans("key", n)` | `i18n.tr_n("key", n)` / `tr("key")` |
| `LLK_ToolTip(msg, dur, x, y, name, color)` | `eui_ui::toast(…)` / `Tooltip` widget (spec T06) |
| `Gui, New` … `Show NA` | A `UiFrame` panel closure (ADR-0010). Never a new OS window. |
| `SetTimer, fn, ms` | `cx.timers.every(ms, TimerId)` / `cx.timers.once(ms, …)` |
| `KeyWait` / `While GetKeyState(..,"P")` loops | State machine on `Hotkey{Release}` / `InputState` + timer. **Never block the core thread.** |
| `Sleep` inside handlers | Timer continuation, or (inside a tokio job only) `tokio::time::sleep` |
| `SendInput` | `cx.platform.injector.send(&KeySeq::parse("^{c}")?)` |
| `Clipboard := "" / SendInput ^c / ClipWait` | `cx.platform.clipboard.copy_from_game(timeout)` (run as a job, result as event) |
| `Gdip_BitmapFromHWND` / ImageSearch / PixelSearch | `eui-capture` frame + `eui-vision` checks |
| `Run, <url>` / `Run, explore <dir>` | `cx.platform.opener.open_url/open_path` |
| `FileSelectFile` | `cx.platform.file_chooser.pick_file(…)` (portal, async job) |
| `Reload` | Re-init the feature in-process. Re-exec only if the spec says so. |
| `A_TickCount` | `Instant::now()` |
| `IsNumber`, `Blank`, `LLK_*` string helpers | `eui-core::util` ports, only when actually needed |

**Faithfulness rule:** reproduce user-visible behaviour (what appears, where, when,
the default values, keyboard/mouse interactions). Do **not** reproduce AHK workarounds
for Windows quirks (DPI hacks, `WinActivate` dances, `Sleep` padding), but list any
such omission in the PR.

## 4. Testing
- Unit tests next to code (`#[cfg(test)] mod tests`). Parsing code needs table-driven
  tests with **real sample inputs**. Put fixtures in `crates/<crate>/tests/fixtures/`.
  Item clipboard samples and Client.txt lines are fine to hand-write from the formats
  visible in AHK code and data files.
- Platform code: logic is tested against mocks (`eui-platform::mock`, etc.). X11 code
  gets Xvfb integration tests (`#[ignore]` unless `EUI_X11_TESTS=1`).
  `scripts/dev.sh bash -c 'EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored'`.
- Wayland/PipeWire live tests: `#[ignore]` + `EUI_LIVE_TESTS=1`, run by the owner on CachyOS.
- Every PR runs `scripts/dev.sh check` green before pushing.

## 5. Definition of done (every task)
- [ ] Acceptance criteria in the task spec are met. Each is ticked in the PR body.
- [ ] `scripts/dev.sh check` passes. CI is green.
- [ ] No new clippy `allow`s without a justification comment.
- [ ] Public API documented. Provenance comments on ported functions.
- [ ] Deviations and decisions listed in the PR.
- [ ] Manual test steps for the owner (CachyOS) included where behaviour is runtime-visible.
- [ ] Do **not** edit `docs/BACKLOG.md` (architect-owned, to avoid merge conflicts between parallel PRs).
