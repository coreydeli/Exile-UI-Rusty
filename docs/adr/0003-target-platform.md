# ADR-0003: Target platform — CachyOS + KDE Plasma (Wayland), game under Proton/Xwayland

- Status: Accepted (amended by ADR-0015)
- Date: 2026-12-10

## Context

The owner's first test environment is **CachyOS (latest), KDE Plasma (latest, Plasma 6.x)**.
Plasma 6 defaults to a **Wayland** session. Path of Exile 1 (Steam app 238960) and
Path of Exile 2 (Steam app 2694490) are Windows games. On Linux they run under
**Proton** (Steam) or Wine (Lutris/Heroic, standalone client). By default Proton uses
Wine's X11 driver, so the game window is an **X11 client of Xwayland**.

## Decision

### Tier 1 (must work, CI-built, tested by the owner)
- CachyOS x86_64, current packages.
- KDE Plasma 6 **Wayland** session (KWin), Xwayland present.
- Game under Steam Proton (default Wine X11 driver), **windowed fullscreen (borderless)** or windowed.
  Exclusive fullscreen is not supported, the same as upstream Exile-UI.
- Single or multi-monitor, integer or fractional scaling.
- Game as a **native Wayland client** (`PROTON_ENABLE_WAYLAND=1`). Required by ADR-0015.
  Implemented after the Xwayland-game path is proven, through the KWin tracker and evdev/KGlobalAccel backends.

### Tier 2 (designed for, implemented after Tier 1 is stable)
- KDE Plasma 6 **X11** session. The same X11 backends work. The overlay host needs a
  winit/X11 implementation (`OverlayHost` trait, see ADR-0004).
- Other wlroots compositors (Hyprland, Sway): layer-shell works. Window tracking uses
  Xwayland EWMH, which works anywhere.

### Out of scope
- GNOME/Mutter: no layer-shell. Possibly later with an X11 override-redirect overlay.
- Windows/macOS, GeForce NOW, Steam Deck Gamescope sessions (Gamescope has its own overlay model).

## Consequences

- All platform code is behind traits in `eui-platform` (ADR-0011). Tier 1 implementations
  come first, Tier 2 implementations are added later without touching feature code.
- The development host is macOS (owner's Mac). Code is compiled and tested in a Linux
  container through Podman (ADR-0013). Runtime testing happens on the owner's CachyOS box.
- `eui-probe` (diagnostic binary) is a first-class deliverable. It reports which
  backends work on the user's machine and is attached to every bug report.
