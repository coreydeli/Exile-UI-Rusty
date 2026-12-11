# Backlog — Exile-UI-Rusty (Rust/Linux port)

Owner of this file: the Architect. **Implementers never edit it** (it would conflict between parallel PRs).
Concurrency limit: **2 implementer agents** at a time (Sonnet, high effort). The architect
dispatches the next ready task as soon as a slot frees. It does not wait for PR review
(ADR-0012, stacked branches).

Status values: `Ready` · `In progress` · `In review` (PR open) · `Changes requested` · `Merged` · `Blocked`

| ID | Task | Spec | Depends on | Branch | Status | PR |
|---|---|---|---|---|---|---|
| T00 | ADRs, specs, workspace skeleton, dev container | docs/ | — | `Beta` | Merged (direct, architect) | — |
| T01 | `eui-core` foundation + CI | specs/T01 | — | feature/T01-core-foundation | In review | [#1](https://github.com/coreydeli/Exile-UI-Rusty/pull/1) |
| T02 | `eui-i18n` + `eui-gamedata` | specs/T02 | — | feature/T02-i18n-gamedata | In review | [#2](https://github.com/coreydeli/Exile-UI-Rusty/pull/2) |
| T03 | Platform X11/Xwayland: tracking, hotkeys, key state, cursor | specs/T03 | T01 | feature/T03-platform-x11 (stacked on T01) | In review | [#3](https://github.com/coreydeli/Exile-UI-Rusty/pull/3) |
| T04 | Overlay host (layer-shell + egui + wgpu) | specs/T04 | T01 | feature/T04-overlay-host (stacked on T01) | In progress | |
| T05 | Injection, clipboard, desktop services, packaging rules | specs/T05 | T01, T03 | feature/T05-injection-clipboard-desktop | | |
| T06 | UI kit (GUI.ahk port) | specs/T06 | T02, T04 | feature/T06-ui-kit | | |
| T07 | Capture (portal/PipeWire + KWin ScreenShot2) | specs/T07 | T01 | feature/T07-capture | | |
| T08 | App shell: lifecycle, hotkey engine, omni-key dispatcher | specs/T08 | T03–T06 | feature/T08-app-shell | | |
| T09 | Vision: screen checks, calibration, OCR | specs/T09 | T06, T07 | feature/T09-vision | | |
| T10 | Settings shell + General/Hotkeys/Client/Screen-checks pages | specs/T10 | T08, T09 | feature/T10-settings-shell | | |
| T11 | Native-Wayland mode: KWin tracker | specs/T11-T13 | T08 | feature/T11-kwin-tracker | | |
| T12 | Native-Wayland mode: evdev hotkeys (grab + uinput) | specs/T11-T13 | T05, T11 | feature/T12-evdev-hotkeys | | |
| T13 | Native-Wayland mode: KGlobalAccel hotkeys | specs/T11-T13 | T11 | feature/T13-kglobalaccel | | |
| T20 | Item-info | specs/T20 | T08, T10 | | | |
| T21 | Context menu + web links | specs/T20 | T20 | | | |
| T22 | Clone-frames | specs/T20 | T09, T10 | | | |
| T23 | Act-tracker A | specs/T20 | T10 | | | |
| T24 | Act-tracker B | specs/T20 | T23 | | | |
| T25 | Act-decoder | specs/T20 | T10 | | | |
| T26 | Map-tracker | specs/T20 | T10 | | | |
| T27 | Map-info | specs/T20 | T10 | | | |
| T28 | Stash-Ninja + economy + Rune-Ninja | specs/T20 | T09, T10 | | | |
| T29 | Search-strings + chat macros | specs/T20 | T09, T10 | | | |
| T30 | FilterSpoon | specs/T20 | T10 | | | |
| T31 | Vaal Street | specs/T20 | T09, T10 | | | |
| T32 | Sanctum planner | specs/T20 | T09, T10 | | | |
| T33 | Betrayal + cheat sheets | specs/T20 | T09, T10 | | | |
| T34 | Anoints + recombination | specs/T20 | T10 | | | |
| T35 | Seed-explorer, TLDR, Statlas | specs/T20 | T09, T10 | | | |
| T36 | Minor QoL + notifications | specs/T20 | T10 | | | |
| T37 | Legacy AHK settings importer | specs/T20 | most features | | | |
| T-REL | CachyOS build workflow (tarball + PKGBUILD), release on tag | (to be written) | **Owner calls testing milestone** (expected after T10) | ci/release-cachyos | Gated | |

## Planned dispatch waves (2 slots)
1. T01 ‖ T02
2. T03 ‖ T04 (both stacked on T01)
3. T05 ‖ T07
4. T06 ‖ T08 (T08 starts once T03–T05 land in some branch; T06 first if T08 is not ready)
5. T09 ‖ T11
6. T10 ‖ T12/T13
7. **Testing milestone** → T-REL, then feature ports two at a time, starting with T20 (item-info) ‖ T26 (map-tracker)
