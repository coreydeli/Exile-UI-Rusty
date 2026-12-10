# ADR-0001: Rewrite Exile-UI in Rust as a Linux-native application

- Status: Accepted
- Date: 2026-12-10
- Deciders: Project owner (Corey), Architect (Opus)

## Context

Exile-UI is a ~37k-line AutoHotkey v1 (AHK) overlay for Path of Exile 1 & 2. Every
layer depends on Windows:

| Concern | AHK / Windows mechanism | Volume in source |
|---|---|---|
| Overlay windows | `Gui` + layered windows, `WinSet Trans/TransColor`, `E0x20` click-through | ~2,400 `Gui,` / 712 `GuiControl` |
| Hotkeys | `Hotkey` (low-level keyboard/mouse hooks), `KeyWait`, `GetKeyState` | ~190 / 257 / 123 |
| Synthetic input | `SendInput` (Ctrl+C item copy, chat commands, Ctrl+V) | 72 |
| Clipboard | `Clipboard`, `ClipWait` | 153 / 19 |
| Screen capture | GDI+ `Gdip_BitmapFromHWND`, `Gdip_ImageSearch`, `PixelSearch` | ~50 |
| OCR | WinRT `Windows.Media.Ocr` via a spawned AHK process | 1 subsystem |
| Window tracking | `ahk_class POEWindowClass`, `WinGetPos`, `WinActive` | 163+ |
| HTTP | `WinHttp.WinHttpRequest` COM | 1 helper |
| Misc | `FileSelectFile`, `Run explore`, `Run <url>`, Windows tray | ~40 |

AHK itself does not run on Linux. Running it under Wine does not work for an overlay:
the hooks, layered windows and capture APIs only reach Wine windows, not the
Wayland compositor.

## Decision

Rewrite the application in **Rust** as a Linux-native program in this repository.
`Exile UI.ahk`, `modules/*.ahk` and `data/*.ahk` stay in the repository, untouched,
as the **behavioural reference implementation** until the port is complete.

- The game-facing behaviour (features, data formats, UI layout, strings) is ported faithfully.
- The platform layer is redesigned from scratch on Linux primitives (see ADR-0002 to ADR-0008).
- Reusable assets are used as they are: `data/**/*.json|csv|txt`, `img/**`,
  `data/Fontin-SmallCaps.ttf`, `data/Resolutions.ini`, `data/<lang>/UI.txt` and `client.txt`.

## Consequences

- A clean, typed codebase. A single static-ish binary plus asset directory.
- Large porting effort. This is mitigated by an explicit task backlog (`docs/BACKLOG.md`)
  and per-feature port specs that point at the AHK reference functions.
- Behaviour may drift from upstream Exile-UI over time. Data files can still be synced
  from upstream, because we keep their formats unchanged.
- Windows support is **out of scope**. The AHK version still exists upstream for Windows users.
