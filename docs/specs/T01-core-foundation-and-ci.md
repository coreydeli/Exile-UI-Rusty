# T01 — `eui-core` foundation + CI workflow

- Branch: `feature/T01-core-foundation` (from `Beta`)
- Crates touched: `crates/eui-core`, `.github/` (new files only), root `Cargo.toml` (`[workspace.dependencies]` lines only)
- ADRs: 0009, 0010, 0011, 0013
- Depends on: nothing. Runs in parallel with T02.

## Goal
Provide the shared vocabulary every other crate builds on: geometry, paths, config
store, events, the Feature/Cx traits, the hotkey/key-sequence models, timers, and job
spawning. Plus GitHub CI.

## Deliverables

### 1. `geom` module
- `GamePoint { x: i32, y: i32 }`, `GameRect { x, y, w, h: i32 }` (game space = physical
  px relative to the game client area origin, see ADR-0004 §2). Methods: `contains`,
  `intersect`, `union`, `center`, `scale(f32)`, `from_corners`.
- `ScreenRect`: the same shape, in X11 root coords. `OutputInfo { name: String,
  logical: Rect<f64>, scale: f64, physical_size: (u32, u32) }`.
- `GameGeometry { client: ScreenRect /*X11 root*/, output_name: String,
  game_px_per_x11_px: f64, physical_offset_in_output: (i32,i32), width: u32, height: u32 }`.
  Methods: `game_to_output_logical(GamePoint, &OutputInfo) -> (f64,f64)` and
  `x11_to_game(ScreenPoint) -> GamePoint`. Unit-test with scale 1.0, 1.25, 1.5, 2.0 and both
  Xwayland scaling modes (`game_px_per_x11_px` = 1.0 vs = scale).
- `ClientMetrics`: port of what `Init_client()` derives. `w0/h0` (raw client), `x/y/w/h`
  after **black-bar compensation** (`Init_screenchecks`: if `h0/w0 < 5/12` and enabled,
  `offset = round((w0 - h0/(5/12))/2)`). `blackbar_offset`. Ultrawide test cases.

### 2. `paths` module
- `Paths { config_dir, state_dir, data_dir, cache_dir, log_dir, assets_dir }`, resolved
  per ADR-0009 using the `directories` crate (`ProjectDirs::from("org", "", "exile-ui-rusty")`).
- `GameVersion { Poe1, Poe2 }` with `profile_dir_name() -> "poe1"|"poe2"` and
  `ahk_suffix() -> ""|" 2"` (used for `data/` file names such as `maps 2.json`).
- `Paths::asset(rel: &str) -> PathBuf`, `Paths::versioned_asset(stem, ext, GameVersion)`.
  Example: `("[leveltracker] areas", "json", Poe2)` gives `data/english/[leveltracker] areas 2.json`.
  Language-dependent variants take the language name.
- Assets-dir resolution order: env `EUI_ASSETS`, `<exe>/../share/exile-ui-rusty`,
  `/usr/share/exile-ui-rusty`, then walk up from the cwd to find a dir containing both
  `data/` and `img/` (dev mode). Unit-test the walk-up with a tempdir.
- `ensure_dirs()` creates the writable dirs.

### 3. `config` module: `ConfigStore`
- `trait Settings: Serialize + DeserializeOwned + Default + Clone + Send + 'static
  { const MODULE: &'static str; const SCOPE: Scope /* Common | PerGame */; }`
- `ConfigStore::new(paths, game_version)`, `get::<T>() -> T` (cached clone),
  `update::<T>(|&mut T|)`. Updates schedule a **debounced (250 ms) atomic save**
  (write `<file>.tmp`, fsync, rename) on a background thread. `flush()` saves now
  (called on shutdown). A corrupt TOML file is renamed to `<file>.corrupt-<unix_ts>`,
  defaults are used, and a `warn!` is logged.
- `StateStore`: same mechanism for `state.toml` (window positions, restore tokens,
  timers). API: `get_state::<T: StateSection>()`, `update_state`.
- Tests: round-trip, debounce coalescing (10 updates → 1 write; use an injectable
  clock or a short debounce in tests), corrupt-file recovery, unknown-key tolerance.

### 4. `logging` module
- `init_logging(paths, verbosity)`: `tracing-subscriber` with env-filter (`EUI_LOG`
  overrides) to stderr plus a rolling daily file in `log_dir` (`tracing-appender`,
  keep 7). Returns a guard.

### 5. `keys` module: hotkey and key-sequence models (no platform code)
- `KeyCode(u16)`: Linux evdev code (`input-event-codes.h`). Constants module `key::`
  covering letters, digits, F1–F24, modifiers, navigation, numpad, OEM keys, CapsLock,
  Tab, Space, Enter, Esc, Backspace, and mouse buttons as pseudo-codes (`BTN_LEFT`=0x110,
  `BTN_RIGHT`, `BTN_MIDDLE`, `BTN_SIDE`(xbutton1), `BTN_EXTRA`(xbutton2)), plus
  `WHEEL_UP/DOWN` pseudo-codes (≥ 0x2000, documented).
- **AHK key-name table**: `KeyCode::from_ahk_name(&str)` / `to_ahk_name()`.
  Case-insensitive. Covers every AHK key name the Exile-UI settings can produce
  (`capslock`, `tab`, `space`, `lbutton`, `rbutton`, `mbutton`, `xbutton1/2`,
  `wheelup/down`, `f1..f24`, `a..z`, `0..9`, `numpad0..9`, `numpadadd`, `up/down/left/right`,
  `enter`, `esc`/`escape`, `lcontrol/rcontrol/ctrl`, `lshift/shift`, `lalt/alt`, `lwin`,
  `backspace`, `delete`, `insert`, `home`, `end`, `pgup/pgdn`, punctuation such as `` ` `` `-` `=` `[` `]` `;` `'` `,` `.` `/` `\`).
  Also **scan codes** `SC0xx` (AHK `Hotkeys_Convert` emits `SC0` + hex). Map PC set-1
  scancodes to evdev (for set-1 codes < 0x80, evdev code == scancode for the main block,
  plus the extended `E0` table for arrows and navigation; include the table explicitly).
- `ModMask` bitflags: `CTRL, SHIFT, ALT, SUPER`.
- `HotkeySpec { key: KeyCode, mods: ModMask, passthrough: bool /*~*/, wildcard: bool /**/ }`.
  `HotkeySpec::parse_ahk("*~^!F1")` and `Display` back to AHK syntax. Round-trip tests
  over a table of ≥ 30 strings, including every default in `modules/hotkeys.ahk`
  `Init_hotkeys()` and `Hotkeys_Convert()`.
- `KeySeq`: parse AHK `SendInput` strings used in the codebase. Grep `SendInput` in
  `modules/*.ahk` and support every form found:
  `^{c}`, `{ENTER}`, `^{a}^{v}{ENTER}`, `{LControl down}`, `{LControl up}`, `^{f}`,
  `{ESC}`, `{Tab}`, `{Space}`, `{BS}`, `{Del}`, `+{Click}`, `{Click}`, raw characters,
  and `{key N}` repeat if present. Output `Vec<KeyAction>`: `Down(KeyCode)`, `Up(KeyCode)`,
  `Tap{key, mods}`, `Click{button, mods}`. Unrecognised input is an error with position.
  Tests include every literal `SendInput` string in the AHK source (collect them with grep
  into a fixture file `tests/fixtures/sendinput_literals.txt`, skipping lines with `%`
  expressions).

### 6. `event`, `feature`, `timer`, `job` modules (ADR-0010)
- `Event` enum, `PlatformEvent` (`GameAppeared{info: GameWindowInfo}`, `GameClosed`,
  `FocusChanged(bool)`, `GeometryChanged(GameGeometry)`, `MultipleClients`, `CursorMoved(GamePoint)`),
  `HotkeyPhase`, `TimerId`, `JobId`, `UiAction`. `GameWindowInfo { pid, title, wm_class,
  version: GameVersion, exe_path: Option<PathBuf> }`.
- `LogEvent` is defined in `eui-gamedata` (T02), so core must not depend on it. Instead,
  `Event::Log(Arc<dyn Any + Send + Sync>)` is **not** allowed. Define
  `Event::Log(LogLine)` with `LogLine { raw: String, ts: Option<String> }` in core.
  Gamedata provides the richer parser that features call on `LogLine`. (Keeps layering clean.)
- `Feature` trait exactly as in ADR-0010, plus `FeatureId(&'static str)` and `Handled { Yes, No }`.
- `Cx` / `InitCx`: **traits or structs holding trait objects** so features can be
  unit-tested with fakes. Contents: `config: &ConfigStore`, `state: &mut AppState`,
  `timers: &mut Timers`, `jobs: &JobSpawner`, `bus: &Sender<Event>`, `ui: &mut UiInvalidation`,
  `platform: &dyn PlatformHandles`. `PlatformHandles` is a trait defined in core with
  accessor methods returning `&dyn Injector`, `&dyn ClipboardApi`, `&dyn Opener`,
  `&dyn InputStateApi`, `&dyn FileChooserApi`, `&dyn NotifierApi`. **Define these small
  traits in `eui-core::platform_api`** so `eui-platform` implements them without features
  depending on `eui-platform` internals.
- `AppState { game: Option<GameWindowInfo>, geometry: Option<GameGeometry>,
  metrics: Option<ClientMetrics>, game_focused: bool, cursor: Option<GamePoint>,
  area: AreaState { id, name, seed, level, tier, act, entered_at } , character: CharacterState { name, level, class }, poe_version: GameVersion }`.
- `Timers`: a min-heap of `(Instant, TimerId, Repeat)`. `poll(now) -> Vec<TimerId>`.
  `JobSpawner` wraps a tokio `Handle` and posts `Event::JobDone(id, Box<dyn Any + Send>)`.
- **`CoreLoop`**: `run(features: Vec<Box<dyn Feature>>, rx, …)`. A `crossbeam_channel::select!`
  over the bus with a 50 ms tick, dispatching to features (`Tick50`/`Tick1s` are
  delivered as `Event::Timer` with reserved ids to subscribers). Unit test: a fake
  feature counts events. Shutdown calls `shutdown` on every feature, then `config.flush()`.

### 7. `util` module
- Only what T01 needs plus obviously shared helpers: `fmt_seconds` (port of
  `FormatSeconds`) and `trim_decimals` (port of `LLK_TrimDecimals`), with tests. Do
  not pre-port speculative helpers.

### 8. CI + repo hygiene
- `.github/workflows/ci.yml` per ADR-0013: `runs-on: ubuntu-latest`, `container: archlinux:latest`,
  `pacman -Syu --noconfirm --needed base-devel rust clang pkgconf wayland libxkbcommon
  pipewire dbus systemd-libs tesseract tesseract-data-eng xorg-server-xvfb git`,
  `Swatinem/rust-cache@v2`, then fmt/clippy/test (same as `scripts/dev.sh check`).
  Triggers: `pull_request` to `Beta` and `main`, `push` to `Beta`. Concurrency group cancels superseded runs.
- `.github/pull_request_template.md` with the sections from ADR-0012.

## Acceptance criteria
- [ ] All modules above exist with tests. `cargo test -p eui-core` has ≥ 60 tests passing.
- [ ] `HotkeySpec` round-trips every hotkey default found in `modules/hotkeys.ahk`.
- [ ] `KeySeq` parses every literal `SendInput` string in `modules/*.ahk` (fixture file committed).
- [ ] `ConfigStore` debounce + atomic write + corrupt recovery tested.
- [ ] `eui-core` has **no** dependency on any other workspace crate and no Linux-only deps.
- [ ] CI workflow file present. The PR's CI run is green.
- [ ] `scripts/dev.sh check` green.

## Out of scope
Platform implementations, i18n, gamedata parsing, UI.
