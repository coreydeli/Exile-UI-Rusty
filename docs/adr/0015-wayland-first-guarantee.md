# ADR-0015: Wayland-first guarantee

- Status: Accepted (amends ADR-0003 and ADR-0005)
- Date: 2026-12-10

## Context

The owner's requirement: **the application must function on Wayland.** The Tier 1
environment is a KDE Plasma 6 *Wayland* session. ADR-0005 uses X11 protocols, but only
against **Xwayland**, the compatibility server inside the Wayland session that hosts
the game when Proton uses Wine's (default) X11 driver. That is a valid and
permission-free path. However, it must not be the *only* path, because:
- Proton/Wine increasingly support a native Wayland driver (`PROTON_ENABLE_WAYLAND=1`).
  In that case the game is not visible to Xwayland at all.
- Xwayland grabs only see input while an Xwayland window is focused.

## Decision

1. **Every user-visible surface is native Wayland.** The overlay is `zwlr_layer_shell_v1`
   (ADR-0004), capture is the xdg-desktop-portal ScreenCast/PipeWire (ADR-0007),
   dialogs are portals, the tray is StatusNotifierItem, and notifications go over D-Bus.
   We never create X11 windows in a Wayland session.
2. **Two game-client modes are both Tier 1.** `GameClientMode` is detected at runtime:
   | Mode | Detection | Tracking | Hotkeys / key state | Cursor | Injection | Clipboard |
   |---|---|---|---|---|---|---|
   | **Xwayland game** (Proton default) | game window found on `$DISPLAY` | EWMH on Xwayland (ADR-0005) | X11 grabs + XI2 raw (ADR-0005) | `XQueryPointer` | uinput → XTEST | X11 selection |
   | **Native Wayland game** | not on Xwayland, but KWin reports it | **KWin script → D-Bus** (`KwinTracker`) | **evdev** passive read + **uinput re-emit with `EVIOCGRAB`** for blocking keys (`EvdevHotkeys`). Alternative when the user declines `input` group access: **KGlobalAccel** registration while the game is focused | KWin script `workspace.cursorPos` | uinput | `wl-clipboard-rs` data-control (KWin supports `ext_data_control_v1`) |
   The Xwayland mode stays the default because it needs no extra permissions.
   Native-Wayland mode backends are **scheduled in the Tier 1 backlog** (T11–T13), not deferred.
3. All of these sit behind the traits already defined (`GameWindowTracker`,
   `HotkeyBackend`, `InputStateApi`, `CursorTracker`, `Injector`, `ClipboardApi`).
   `eui-app` picks implementations through a `PlatformSelector` that probes at startup
   and on every `GameAppeared`. Feature code never knows which mode is active.
4. `eui-probe mode` reports which mode was detected and which backends are available
   (`input` group membership, `/dev/uinput` access, KWin scripting reachable,
   KGlobalAccel reachable, data-control available).
5. Acceptance testing of every platform-facing task happens in a **Plasma Wayland
   session**. "Works on Xvfb" covers unit/integration only, never acceptance.

## Consequences

- Extra backends (KWin script tracker, evdev/uinput hotkeys, KGlobalAccel, Wayland
  clipboard) are added to the backlog as Tier 1 tasks after the Xwayland path is proven.
- The evdev path needs `input` group membership (the first-run wizard explains why and
  offers the KGlobalAccel alternative). Packaging ships the uinput `uaccess` udev rule.
