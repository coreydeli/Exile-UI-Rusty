# ADR-0011: Cargo workspace and crate layout

- Status: Accepted
- Date: 2026-12-10

## Decision

Single Cargo workspace at the repo root. Edition 2024, `rust-toolchain.toml` = stable.
Shared dependency versions go in `[workspace.dependencies]`. Crates may only depend
**downward** in this table. Dependency direction is enforced in review.

| Layer | Crate | Purpose | Depends on |
|---|---|---|---|
| 0 | `eui-core` | geom (game space, rects, `CoordinateMapper` types), paths, `ConfigStore`, logging setup, event/Feature/Cx traits, hotkey **model** (`HotkeySpec`, AHK string parser), `KeySeq` parser, timers, job spawner | — |
| 0 | `eui-i18n` | `UI.txt` / `client.txt` loader, `tr!("key")` / `Lang_Trans` port, `Lang_Match`/`Lang_Trim` | — |
| 0 | `eui-gamedata` | Pure parsing + data: Client.txt line parser, item clipboard parser (`ParsedItem`), loaders for `data/**` JSON/CSV (mods, bases, gems, anoints, essences, legion…), Steam/Proton discovery, `production_Config.ini` reader | `eui-i18n` |
| 1 | `eui-platform` | Traits + Linux impls: `GameWindowTracker`, `CoordinateMapper` impl, `HotkeyBackend`, `InputState`, `CursorTracker`, `InputInjector`, `Clipboard`, `Opener` (xdg-open), `FileChooser` (portal), `Notifier`, `Tray` (ksni), `Sound` | `eui-core` |
| 1 | `eui-capture` | `FrameSource` + portal/PipeWire + KWin ScreenShot2 impls | `eui-core` |
| 1 | `eui-overlay` | `OverlayHost` (sctk layer-shell + wgpu + egui), `UiRegistry`, output info | `eui-core` |
| 2 | `eui-ui` | Exile-UI widget kit on egui: theme, Fontin font, tooltip, panel, label button, drop-down, slider, RGB picker, radial menu, msgbox, help tooltip, hold-to-confirm progress, graph, `ImageCache`, drag handles | `eui-core`, `eui-i18n` (egui) |
| 2 | `eui-vision` | pixel/template checks, screen-check registry + calibration logic, snipping tool state machine, OCR (tesseract) | `eui-core`, `eui-capture` |
| 3 | `eui-features` | One module per feature (`features/<name>/mod.rs`), each implementing `Feature` | all of the above except `eui-app` |
| 4 | `eui-app` | Binary `exile-ui`: wiring, lifecycle (wait for client, focus gate), omni-key dispatcher, hotkey engine, settings-menu shell, tray, CLI | all |
| tool | `eui-probe` | Binary `eui-probe`: diagnostics for every platform backend | `eui-platform`, `eui-capture`, `eui-overlay`, `eui-vision` |

Directory layout:
```
Cargo.toml  rust-toolchain.toml  CLAUDE.md
crates/eui-core/ … crates/eui-app/   tools/eui-probe/
dev/Containerfile  scripts/dev.sh  packaging/  .github/workflows/
data/  img/  (shared assets, unchanged)    modules/ "Exile UI.ahk" (AHK reference, read-only)
docs/adr/  docs/specs/  docs/BACKLOG.md
```

### Platform gating
`eui-platform`, `eui-capture` and `eui-overlay` implementations are
`#[cfg(target_os = "linux")]`. Each crate also provides a `mock` module (always
compiled) with in-memory fakes: `MockTracker`, `MockInjector`, `MockClipboard`,
`MockFrameSource` (frames from PNG files), and so on. Feature crates are tested
against the mocks.

## Consequences

- Layers 0, 2 and 3 can be developed and unit-tested without a display.
- Two agents can work in parallel when they touch different crates. `Cargo.toml` at
  the root is the main merge-conflict hotspot. Agents add dependencies only to their
  own crate's `Cargo.toml`, plus `[workspace.dependencies]` lines in alphabetical order.
