# ADR-0002: Prefer existing Linux-native components over new code

- Status: Accepted
- Date: 2026-12-10

## Context

The project owner's directive: *"Use Linux native tooling as needed in place of
writing something new. If none exist with exact functionality, then write something new."*

## Decision

For every Windows dependency we use, in order of preference:

1. **A standard Linux/freedesktop service or protocol** the desktop already provides
   (xdg-desktop-portal, PipeWire, D-Bus services, X11/Xwayland, kernel uinput, udev).
2. **An established system tool or library** packaged by Arch/CachyOS (tesseract, xdg-open).
3. **A mature Rust crate** that wraps 1 or 2.
4. **New code**, only where nothing above gives the exact behaviour we need.
   Each case must be named in an ADR or spec.

### Mapping table (authoritative)

| Windows mechanism | Linux replacement | Kind | ADR |
|---|---|---|---|
| Layered always-on-top overlay windows | **wlr-layer-shell** (`zwlr_layer_shell_v1`, implemented by KWin) overlay surface | Protocol | 0004 |
| Click-through (`E0x20`) | `wl_surface.set_input_region` (empty, or only widget rects) | Protocol | 0004 |
| GUI toolkit (AHK `Gui`) | **egui** rendered with wgpu (Vulkan) | Crate | 0004 |
| `ahk_class POEWindowClass`, `WinGetPos`, `WinActive` | **EWMH on Xwayland** (`_NET_ACTIVE_WINDOW`, `_NET_CLIENT_LIST`, `WM_CLASS`, `_NET_WM_PID`) via x11rb. Fallback: **KWin scripting over D-Bus** | Protocol / Service | 0005 |
| `Hotkey` (blocking) | **X11 passive grabs** (`XGrabKey`/`XGrabButton`) on the Xwayland root | Protocol | 0005 |
| `Hotkey ~` (pass-through) | Synchronous grab + `XAllowEvents(ReplayKeyboard/ReplayPointer)` | Protocol | 0005 |
| `GetKeyState`, `KeyWait` | **XInput2 raw events** (`XI_RawKeyPress/Release`, `XI_RawButton*`) | Protocol | 0005 |
| `MouseGetPos` | `XQueryPointer` on Xwayland, plus overlay pointer events | Protocol | 0005 |
| `SendInput` | **Kernel uinput** virtual keyboard (`evdev` crate). Fallback: **XTEST** on Xwayland | Kernel / Protocol | 0006 |
| `Clipboard` / `ClipWait` | X11 `CLIPBOARD` selection on Xwayland (`arboard`, X11 backend) | Protocol / Crate | 0006 |
| `Gdip_BitmapFromHWND`, `PixelSearch`, `ImageSearch` | **xdg-desktop-portal ScreenCast + PipeWire** (window source). One-shot fallback: **KWin `org.kde.KWin.ScreenShot2`** | Service | 0007 |
| WinRT OCR | **Tesseract** (`tesseract` CLI, `tesseract-data-*` language packs) | System tool | 0008 |
| `WinHttp` COM | `reqwest` with rustls | Crate | — |
| `Run <url>` / `Run explore <dir>` | `xdg-open` (via the `open` crate) | System tool | — |
| `FileSelectFile` | **xdg-desktop-portal FileChooser** (via `ashpd`), giving the native KDE dialog | Service | — |
| Tray menu | **StatusNotifierItem** over D-Bus (`ksni`) | Service | — |
| `SoundBeep` | `canberra-gtk-play -i bell`, falling back to the terminal bell. Best effort | System tool | — |
| Toasts (if any) | `org.freedesktop.Notifications` (`notify-rust`) | Service | — |
| `IniRead/IniWrite` | TOML via serde, under the XDG config directory. Legacy `.ini` is import only | Crate | 0009 |
| `production_Config.ini` in *My Documents* | Same file inside the Proton/Wine prefix, found through Steam `libraryfolders.vdf` | Logic | 0009 |
| Secondary AHK threads + `WM_COPYDATA` | OS threads + `crossbeam-channel` | Crate | 0010 |
| `img\Recognition (####p)\` calibration snips | Same concept: PNG files under the XDG data directory | Logic | 0007 |

### Things that need new code (no existing tool fits exactly)

- **Overlay host glue**: smithay-client-toolkit layer surface + wgpu + egui input/output
  translation. No maintained crate does egui on layer-shell with dynamic input regions.
- **Context-sensitive hotkey engine**: conditional dispatch by game state, as with
  AHK's `Hotkey, If`. Grabs come from X11, but the condition logic is ours.
- **Screen-check engine**: pixel and template checks against user-calibrated snips.
  The `imageproc` crate provides template matching. The check logic and calibration UI are ours.

## Consequences

- Runtime dependencies are system packages, declared in packaging: `tesseract`,
  `tesseract-data-eng`, `xdg-desktop-portal-kde`, `pipewire`, `xorg-xwayland`, `xdg-utils`.
- Some capabilities need one-time user consent (portal ScreenCast) or a udev rule
  (uinput). Both are handled by a first-run wizard and the `eui-probe` diagnostic tool.
