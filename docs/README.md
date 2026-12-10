# Exile-UI-Rusty — architecture & delivery docs

## Architecture Decision Records
| # | Decision |
|---|---|
| [0001](adr/0001-rewrite-in-rust-for-linux.md) | Rewrite in Rust as a Linux-native app; AHK stays as read-only reference |
| [0002](adr/0002-prefer-native-linux-components.md) | Prefer existing Linux components; authoritative Windows→Linux mapping table |
| [0003](adr/0003-target-platform.md) | Target: CachyOS + KDE Plasma 6 Wayland; Proton game |
| [0004](adr/0004-overlay-layer-shell-egui.md) | Overlay: one layer-shell surface per output, egui + wgpu, dynamic input region |
| [0005](adr/0005-window-tracking-and-hotkeys-via-xwayland.md) | Xwayland-game mode: EWMH tracking, X11 grabs, XI2 key state, cursor |
| [0006](adr/0006-input-injection-and-clipboard.md) | Injection via uinput (XTEST fallback); clipboard via X11 selection |
| [0007](adr/0007-screen-capture-portal-pipewire.md) | Capture via ScreenCast portal + PipeWire; KWin ScreenShot2 fallback |
| [0008](adr/0008-ocr-and-vision.md) | OCR via tesseract CLI; pixel/template checks via imageproc |
| [0009](adr/0009-configuration-paths-and-game-files.md) | TOML config under XDG; Steam/Proton game-file discovery |
| [0010](adr/0010-runtime-architecture-and-concurrency.md) | Core actor + event bus; features as modules; UI hand-off |
| [0011](adr/0011-workspace-and-crate-layout.md) | Cargo workspace & crate layering |
| [0012](adr/0012-git-workflow-and-agent-process.md) | Branching, PRs, stacked branches, agent rules |
| [0013](adr/0013-build-environment-and-ci.md) | Podman dev container; GitHub Actions on archlinux |
| [0014](adr/0014-scope-and-dropped-features.md) | Dropped/deferred features |
| [0015](adr/0015-wayland-first-guarantee.md) | Wayland-first guarantee; native-Wayland game mode is Tier 1 |

## Specs
[00 Conventions](specs/00-conventions.md) · [T01](specs/T01-core-foundation-and-ci.md) · [T02](specs/T02-i18n-and-gamedata.md) · [T03](specs/T03-platform-x11-tracking-hotkeys.md) · [T04](specs/T04-overlay-host.md) · [T05](specs/T05-injection-clipboard-desktop.md) · [T06](specs/T06-ui-kit.md) · [T07](specs/T07-capture.md) · [T08](specs/T08-app-shell.md) · [T09](specs/T09-vision-screenchecks-ocr.md) · [T10](specs/T10-settings-shell.md) · [T11–T13](specs/T11-T13-native-wayland-game-mode.md) · [T20–T37 features](specs/T20-features-port.md)

## Backlog
[BACKLOG.md](BACKLOG.md)

## System overview
```
                       ┌──────────────── KDE Plasma 6 (Wayland, KWin) ────────────────┐
  PoE (Proton) ──X11──▶│ Xwayland ◀── x11rb: EWMH tracking · grabs · XI2 · cursor ·   │
                       │              XTEST · CLIPBOARD (eui-platform)                 │
                       │ layer-shell ◀── eui-overlay (egui + wgpu)                     │
                       │ xdg-desktop-portal ScreenCast ─PipeWire─▶ eui-capture         │
                       │ KWin D-Bus (ScreenShot2, scripting) · kglobalaccel · SNI tray │
                       └───────────────────────────────────────────────────────────────┘
  /dev/uinput ◀── eui-platform injector          tesseract CLI ◀── eui-vision OCR
                    eui-app core loop (single-owner AppState) ⇄ eui-features (one module per feature)
```
