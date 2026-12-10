# ADR-0005: Game window tracking, hotkeys, key state and cursor via X11 on Xwayland

- Status: Accepted (amended by ADR-0015: this is the *Xwayland-game* mode; the native-Wayland-game mode is also Tier 1)
- Date: 2026-12-10

## Context

Wayland gives clients no way to list or observe other clients' windows, grab global
keys, query global key state or read the global cursor position. However, the game
under Proton is an **X11 client of Xwayland** (ADR-0003). Inside Xwayland the classic
X11 mechanisms work for X11 windows. *They only work while an X11 window has focus or
the pointer*, and that is exactly the condition under which Exile-UI's hotkeys are
meant to be active (AHK `Hotkey, IfWinActive, ahk_group poe_window`).

Alternatives:
- **evdev** (`/dev/input/event*`): needs `input` group membership. It can observe but
  cannot block keys without `EVIOCGRAB` plus re-emission (a keyd-style remapper). It is
  invasive and a keylogger-class permission. Kept as the Tier 2 fallback only.
- **xdg-desktop-portal GlobalShortcuts / KGlobalAccel**: shortcuts are global, not
  conditional, they need a consent UI and there is no pass-through mode. Kept for Tier 2
  (native-Wayland game) only.

## Decision

Implement all of the following in `eui-platform::x11` with **x11rb** (pure Rust), using
one dedicated connection to `$DISPLAY` (Xwayland):

### Window tracking (`GameWindowTracker` trait)
- Watch `PropertyNotify` on the root for `_NET_ACTIVE_WINDOW` and `_NET_CLIENT_LIST`.
- **Game identification**: a window matches when any of these holds:
  - `WM_CLASS` instance or class matches `(?i)^(pathofexile(_x64)?(steam|_kg|_eglauncher)?\.exe|steam_app_(238960|2694490))$`
  - `/proc/<_NET_WM_PID>/cmdline` contains `PathOfExile` (case-insensitive).
- **PoE version** (port of `CheckClient()`): PoE 2 if `WM_CLASS == steam_app_2694490`,
  or if the window title or `/proc/<pid>/exe` / cmdline path contains `Path of Exile 2`.
  Otherwise PoE 1. Users can override this in config.
- More than one game window: emit `TrackerEvent::MultipleClients`. The app shows the
  same error as AHK.
- **Geometry**: `TranslateCoordinates(win, root, 0, 0)` + `GetGeometry` gives the
  client-area rect in X root coordinates. Listen to `ConfigureNotify`.
- Events: `GameAppeared{info}`, `GameClosed`, `FocusChanged{game_focused}`,
  `GeometryChanged{rect}`.

### Coordinate mapping (`CoordinateMapper`)
- Xwayland exposes outputs through **RandR 1.5** (`GetMonitors`) with names equal to
  the Wayland connector names (`DP-1`, `HDMI-A-1`).
- The overlay host reports Wayland outputs (name, logical position/size, scale, physical
  mode) using `wl_output` v4 `name` + `xdg-output`.
- Mapping: find the RandR monitor that contains the game rect, then pair it with the
  Wayland output of the same name. `scale_x = physical_mode_w / randr_w`. This handles
  both KWin "Legacy X11 app scaling" modes. The result is `GameGeometry { output,
  physical_rect, game_px_per_x11_px }`.

### Hotkeys (`HotkeyBackend` trait)
- `HotkeySpec { key: KeyCode (evdev code), mods: ModMask, passthrough: bool, wildcard: bool }`.
  This is parsed from and rendered to AHK-style strings (`^!F1`, `*~capslock`, `SC03A`, `xbutton1`).
- **Blocking hotkey**: `GrabKey(owner_events=false, root, keycode=evdev+8, mods,
  pointer_mode=Async, keyboard_mode=Async)`. It is registered for every combination of
  the lock modifiers (NumLock/CapsLock/ScrollLock masks). For `wildcard` (`*`), register
  with `AnyModifier`.
- **Pass-through hotkey** (`~`): the same with `keyboard_mode=Sync`. After dispatch,
  call `AllowEvents(ReplayKeyboard)` so the game also receives the key.
- Mouse buttons (`lbutton` … `xbutton2`, wheel): `GrabButton` with the same rules and `ReplayPointer`.
- **Conditional activation** (AHK `Hotkey, If`): the backend only maps raw grabs to
  `HotkeyId`s. The **hotkey engine** in `eui-core` evaluates the registered predicate on
  the app state and decides which handler runs. If no predicate matches for a blocking
  key, the engine re-emits the key through the injector (ADR-0006), so the game still
  sees it. Grabs are *installed* only while the game is focused and *removed* on focus
  loss, so other X11 apps are never affected.
- Key-repeat suppression (AHK `vars.omnikey.last`): handled in the engine. The press
  handler fires once until the release.

### Key/button state (`InputState` trait)
- Select **XInput2 raw events** (`XI_RawKeyPress/Release`, `XI_RawButtonPress/Release`)
  on the root through `XISelectEvents`. Maintain a `pressed: BitSet<KeyCode>`.
- `is_down(key)` gives AHK `GetKeyState(k, "P")`. `wait_release(key, timeout)` gives
  AHK `KeyWait`. On focus change the state is resynced with `QueryKeymap`.

### Cursor (`CursorTracker` trait)
- `QueryPointer(root)` on demand, and polled at 20 Hz while the game is focused (port of
  the 50 ms `MouseHover()` loop). The result is converted to game space through `CoordinateMapper`.
- When the pointer is over the overlay's input region, Xwayland does not see it. The
  overlay host then supplies the position from `wl_pointer` events (merged in `eui-app`).

### Native-Wayland game mode (Tier 1 per ADR-0015)
- `KwinTracker`: load a KWin script (`workspace.windowActivated`,
  `workspace.cursorPosChanged`, `frameGeometryChanged`) through
  `org.kde.KWin /Scripting loadScript`. The script calls back into our D-Bus service
  `org.exileui.Tracker`. Scheduled as backlog task T11. Hotkeys for this mode are T12 (evdev/uinput) and T13 (KGlobalAccel).

## Consequences

- No special permissions are needed for tracking, hotkeys, key state or cursor.
- Hotkeys only work while an X11 window (the game) is focused. This is intended.
- The `eui-probe` tool must verify on real hardware: grabs fire, replay delivers the key
  to the game, raw events arrive, and RandR names match the Wayland outputs.
