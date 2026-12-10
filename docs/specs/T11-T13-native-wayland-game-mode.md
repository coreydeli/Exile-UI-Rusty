# T11–T13 — Native-Wayland game mode backends (ADR-0015)

These tasks make Exile-UI work when the game is a **native Wayland client**
(`PROTON_ENABLE_WAYLAND=1`). Schedule them after T08 has proven the Xwayland path.
Each is its own branch/PR. They can run in parallel with feature ports.

## T11 — `KwinTracker` (window tracking + cursor via KWin scripting)
- Branch `feature/T11-kwin-tracker`. Crate: `eui-platform::kwin`.
- Ship a KWin JS script (`assets/kwin/exile-ui-tracker.js`, embedded with `include_str!`,
  written to `$XDG_RUNTIME_DIR` at runtime) that:
  - On `workspace.windowAdded` / `windowActivated` / `frameGeometryChanged` /
    `outputChanged`, finds windows whose `resourceClass`/`resourceName`/`caption`/`pid`
    match the game (the ADR-0005 rules) and calls
    `callDBus("org.exileui.Tracker", "/Tracker", "org.exileui.Tracker", "Window", json)`.
  - Reports `workspace.cursorPos` on `workspace.cursorPosChanged`, throttled in the script to ≤ 30 Hz.
- Rust side: a `zbus` service `org.exileui.Tracker` receives the calls and maps them to
  `PlatformEvent`s (geometry is already in Wayland logical coords plus output name, so
  `CoordinateMapper` is trivial in this mode). It loads the script through
  `org.kde.KWin /Scripting org.kde.kwin.Scripting.loadScript(path, name)` + `start()`, and
  unloads it on exit (`unloadScript`).
- Probe: `eui-probe window --backend kwin`.
- Acceptance: with a native-Wayland window (e.g. `kate`, matched by `--any`) the probe
  reports focus, geometry, output and cursor. With PoE under `PROTON_ENABLE_WAYLAND=1` the
  game is detected.

## T12 — `EvdevHotkeys` + `EvdevInputState` (evdev read, EVIOCGRAB + uinput re-emit)
- Branch `feature/T12-evdev-hotkeys`. Crate: `eui-platform::evdev`.
- Enumerate keyboards and mice (`evdev::enumerate`, capability filter). Watch hot-plug
  with `udev` monitor or inotify on `/dev/input`.
- Passive mode (pass-through hotkeys + key state): read events, maintain the pressed set,
  emit `Hotkey` events for `passthrough` specs.
- Blocking mode: **only while the game is focused** (from T11), `EVIOCGRAB` the
  keyboard/mouse devices and forward every event 1:1 to a uinput clone device (T05's
  injector device or a dedicated mirror device), *except* events matching a blocking hotkey.
  Ungrab immediately on focus loss and on any error/panic (drop guard + `catch_unwind`
  + SIGTERM handler). Latency target: forwarded event < 1 ms added.
- Permission: the user must be in the `input` group. If not, return
  `PlatformError::Permission` with a guidance message.
- Acceptance: unit tests for filtering/forwarding logic with fake devices. Manual
  owner test: typing in other apps is unaffected, and the game does not receive a blocked omni-key.

## T13 — `KGlobalAccelHotkeys` (no-permission alternative)
- Branch `feature/T13-kglobalaccel`. Crate: `eui-platform::kglobalaccel`.
- `zbus` client for `org.kde.kglobalaccel` (`/kglobalaccel` `doRegister`,
  `setShortcutKeys`, component `exile-ui`, signals `globalShortcutPressed` /
  `globalShortcutReleased`). Register the blocking hotkeys **only while the game is
  focused** and unregister them on focus loss, so they never steal keys from other apps.
  Key state for "is held" is approximated from press/release pairs. Pass-through hotkeys
  are not supported in this backend (documented limitation: they are registered as blocking + re-emitted via uinput).
- Acceptance: manual owner test on Plasma 6. Unit tests for Qt key-code conversion
  (`HotkeySpec` → Qt `int` key + modifiers).
