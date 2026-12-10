# T08 — `eui-app`: application shell, lifecycle, hotkey engine, omni-key dispatcher

- Branch: `feature/T08-app-shell` (stacked on the latest of T03–T06 if unmerged)
- Crates touched: `crates/eui-app`, `crates/eui-features` (only the `Feature` registry scaffold), small additions to `eui-core` if needed (coordinate with the architect via the PR)
- ADRs: 0010, 0015, 0005, 0009, 0014
- Depends on: T01–T06 (T07 is optional: wire it if merged, else behind a `capture` stub)
- AHK reference: `Exile UI.ahk` (startup sequence, `Exit`, `Loop`, `Loop_main`,
  `Init_client`, `Resolution_check`), `modules/omni-key.ahk` (`Omnikey`, `Omnikey2`,
  `Omni_Release`, `Omni_Context` — **dispatch structure only**), `modules/hotkeys.ahk`,
  `modules/client log.ahk` (`Init_log`, `Log_Loop` loop mechanics).

## Deliverables
1. **CLI** (`clap`): `exile-ui [--poe 1|2] [--log-level] [--assets DIR] [--import-ahk DIR (stub: "not yet implemented")]`.
2. **Startup sequence** (port of the top of `Exile UI.ahk`):
   init logging → paths → `PlatformSelector` (ADR-0015, Xwayland mode now. Native-Wayland
   slots stay `None` until T11–T13) → wait for the game window (with the AHK "kill
   script after N minutes" setting) → detect version → `ConfigStore` for that
   version → game files discovery + `GameConfig` checks (exclusive-fullscreen error,
   etc.) → `ClientMetrics` + `CoordinateMapper` (X11 RandR monitor ↔ overlay
   `Outputs` by connector name) → I18n (UI + client language) → feature `init` in the AHK
   `Init_*` order → overlay host targeting the game's output → wait for focus → start the
   log tailer (inotify via `notify` + 250 ms poll fallback) → run `CoreLoop`.
3. **Focus gating**: on `FocusChanged(false)`, hide overlay panels flagged
   `hide_when_unfocused` (default true) and `set_active(false)` on hotkeys. Reverse on regain.
   This mirrors AHK `LLK_Overlay("hide"/"show")` on focus.
4. **Hotkey engine** (`eui-app::hotkeys`): features register
   `HotkeyBinding { id, spec, condition: Box<dyn Fn(&AppState)->bool>, handler: FeatureId }`.
   The engine computes the minimal set of grabs, resolves conflicts by priority, and
   re-emits blocked keys whose condition is false (ADR-0005), suppressing auto-repeat.
   Built-ins: the emergency restart (`^!space` default → re-exec) and ESC handling
   (`Hotkeys_ESC` port: close the topmost closable panel; **long-press ESC 250 ms →
   menu widget**).
5. **Omni-key dispatcher** (ADR-0010): on omni-key press, a `copy_from_game` job runs.
   With an item, parse it (`ParsedItem`) and offer it to features in the AHK
   `Omni_Context` order through `omni_item`. Without an item, run `Omnikey2` logic:
   modifier cheat-sheets, image checks (via `eui-vision` once T09 lands; stub
   `ScreenChecks::none()` until then), then features through `omni_blank`. Supports
   `omnikey2` / "C-key rebound" settings. Release → `Omni_Release` semantics.
6. **Persistence on exit** (port of `Exit()`): call every feature's `shutdown`, flush config/state.
7. **Tray** (from T05): Settings / Restart / Exit.
8. **Feature registry** in `eui-features`: `pub fn all(version) -> Vec<Box<dyn Feature>>`
   with no features yet, except a `diagnostics` feature that shows a small overlay panel
   (game version, client size, area, character level from the log, last omni-key result).
   It proves the whole pipeline end-to-end.

## Acceptance criteria
- [ ] With PoE running on CachyOS Plasma Wayland: `exile-ui` starts, finds the game, shows
      the diagnostics panel at the right place on the right monitor, updates the area on
      zone change, and shows the item class/name on omni-key (default `capslock`, which
      does not toggle caps in game) over an item.
- [ ] ESC/emergency hotkeys work. Alt-tab hides the overlay and returning shows it.
- [ ] Unit tests: hotkey-engine grab minimisation, conflict resolution, condition-false
      re-emit (with mocks), omni dispatcher order (mock features), startup state machine with a mock tracker.
- [ ] Clean shutdown in < 500 ms. Config flushed.
