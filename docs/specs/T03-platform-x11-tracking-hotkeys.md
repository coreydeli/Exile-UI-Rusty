# T03 — `eui-platform::x11`: window tracking, hotkeys, input state, cursor, coordinate mapping

- Branch: `feature/T03-platform-x11` (from `feature/T01-core-foundation` if T01 is unmerged, else `Beta`)
- Crates touched: `crates/eui-platform`, `tools/eui-probe` (subcommands `window`, `hotkeys`, `keystate`, `cursor`, `outputs-x11`)
- ADRs: **0005** (primary), 0003, 0010, 0011
- Depends on: T01 (`eui-core` geom, keys, events, platform_api)

## Goal
Implement ADR-0005 with `x11rb` on one dedicated thread. Expose it through traits so
the app (T08) and the probe can use it, and so features can be tested with mocks.

## Public API (`eui_platform`)
```rust
pub struct X11Platform { /* owns thread + channel */ }
impl X11Platform {
    pub fn start(cfg: X11Config, events: crossbeam_channel::Sender<eui_core::Event>) -> Result<Self, PlatformError>;
    pub fn hotkeys(&self) -> &dyn HotkeyBackend;
    pub fn input_state(&self) -> Arc<dyn eui_core::platform_api::InputStateApi>;
    pub fn cursor(&self) -> &dyn CursorTracker;
    pub fn shutdown(self);
}
pub trait HotkeyBackend: Send + Sync {
    /// Replace the full set of grabs. Ids are opaque to the backend.
    fn set_hotkeys(&self, keys: Vec<(HotkeyId, HotkeySpec)>) -> Result<(), PlatformError>;
    /// Grabs are only active while `active == true` (game focused). The app toggles this.
    fn set_active(&self, active: bool);
}
pub trait CursorTracker: Send + Sync { fn query(&self) -> Option<ScreenPoint>; }
pub struct X11Config { pub game_match: GameMatch /* regexes from ADR-0005, overridable */, pub cursor_poll_hz: u32 /*20*/, pub game_px_per_x11_px: f64 /*1.0*/ }
```
Events emitted (`eui_core::Event::Platform` / `Event::Hotkey`): `GameAppeared`,
`GameClosed`, `FocusChanged`, `GeometryChanged(GameGeometry)` (**architect decision
after T01**: T03 fills `eui_core::geom::GameGeometry` itself. `client` = X11 root rect,
`output_name` = the RandR monitor name, `game_px_per_x11_px` from `X11Config` (default 1.0).
T08 refines the scale by pairing with Wayland outputs and re-emits), `MultipleClients`,
`CursorMoved` (only while focused, deduplicated), and `Hotkey{id, Press|Release}`.

## Implementation notes
1. **Connection & thread**: `x11rb::rust_connection::RustConnection::connect(None)`.
   One thread runs a `poll`-based loop over the X fd plus a wake pipe for commands
   (`set_hotkeys`, `set_active`, shutdown) and a 50 ms timer for cursor polling.
   No busy loops.
2. **Window tracking**: per ADR-0005. On start and on `_NET_CLIENT_LIST` change, scan
   the client list, match the game, `select_input(STRUCTURE_NOTIFY | PROPERTY_CHANGE)`
   on it, then read `WM_CLASS`, `_NET_WM_NAME` (UTF-8) / `WM_NAME`, `_NET_WM_PID`.
   Read `/proc/<pid>/cmdline` and the `exe` link (tolerate permission errors). Version
   detection: port `CheckClient()`. Geometry from `translate_coordinates` + `get_geometry`,
   re-read on `ConfigureNotify` of the game window and of its WM frame parent.
   The **RandR 1.5 monitor** (`get_monitors`) containing the client rect's center is
   reported with name, rect in root coords, and the primary flag.
3. **Grabs**: per ADR-0005, including the lock-mask permutations. Translate `KeyCode`
   (evdev) to X keycode `+8`. Mouse buttons map to X buttons (1 left, 2 middle, 3 right,
   8 xbutton1, 9 xbutton2, 4/5 wheel). Pass-through uses sync grab + `allow_events(ReplayKeyboard|ReplayPointer)`
   **immediately after emitting the event** (do not wait for core). This preserves the
   AHK `~` semantics, which never delay the native key. `wildcard` uses
   `ModMask::ANY`. Errors (`BadAccess`: another client grabbed the key) are reported per
   hotkey through `PlatformEvent::HotkeyConflict{id}` and logged. Never panic.
   - Press/Release: X key-release events for auto-repeat come as Release+Press pairs with
     the same timestamp. Detect them (peek the next event) and drop the synthetic
     release, so `Hotkey Release` fires once on physical release.
   - Grabs are installed on `set_active(true)` and fully removed on `set_active(false)`.
4. **Input state** (XInput2): `xinput::xi_query_version(2,2)`, then `xi_select_events`
   on the root for raw key/button press/release (master pointer/keyboard devices).
   Maintain `pressed` (a `Mutex<BitSet>` shared through `Arc`). `InputStateApi::is_down(KeyCode)`
   and `wait_release_deadline` (non-blocking check helper; blocking variants are not
   allowed on the core thread). Resync with `query_keymap` + `query_pointer`
   button mask on focus changes.
5. **Cursor**: `query_pointer(root)` at `cursor_poll_hz` only while the game is focused.
   Emit `CursorMoved` with root coords converted to game space using the current
   client rect (game-space conversion with scale is completed by T08. Here assume
   `game_px_per_x11_px` from config, default 1.0).
6. **Mocks** (`eui_platform::mock`, always compiled): `MockHotkeys` (records sets,
   lets tests fire presses), `MockInputState`, `MockCursor`, `MockTracker` (script of events).

## Probe subcommands (`tools/eui-probe`, clap)
- `eui-probe window`: wait for the game (or `--any` for the active window), print
  WM_CLASS/title/pid/exe/version/geometry/RandR monitor, and stream focus and geometry changes.
- `eui-probe hotkeys --key "*capslock" --key "~f2"`: install grabs (active only while the
  game or, with `--any`, any X11 window is focused) and print press/release with timestamps.
- `eui-probe keystate`: live print of held keys (XI2 raw).
- `eui-probe cursor`: print the polled cursor position.
- `eui-probe outputs-x11`: RandR monitors.

## Tests
- Unit: game matching (WM_CLASS/cmdline/title tables), version detection, lock-mask
  permutation generation, auto-repeat filtering logic (feed synthetic event sequences),
  ModMask ↔ X mask conversion.
- **Xvfb integration** (`#[ignore]`, `EUI_X11_TESTS=1`): create a fake "game" window
  with `WM_CLASS = steam_app_238960`, set `_NET_ACTIVE_WINDOW` yourself (no WM under
  Xvfb), and assert `GameAppeared` / `GeometryChanged`. Grab a key, inject with
  XTEST from a second connection, and assert `Hotkey Press/Release`. For pass-through,
  assert the fake window also receives the KeyPress.

## Acceptance criteria
- [ ] Traits and `X11Platform` are implemented per above. The mocks exist.
- [ ] Xvfb integration tests pass in the container:
      `scripts/dev.sh bash -c 'EUI_X11_TESTS=1 xvfb-run -a cargo test -p eui-platform -- --ignored'`.
- [ ] The probe subcommands work against Xvfb (document the commands in the PR).
- [ ] The PR includes **manual test steps for the owner on CachyOS** with PoE running:
      `eui-probe window`, `eui-probe hotkeys --key "*capslock"` while the game is focused
      (capslock must *not* toggle in game), `--key "~f2"` (it must reach the game).
- [ ] No blocking calls on callers' threads. Shutdown joins the thread within 200 ms.
