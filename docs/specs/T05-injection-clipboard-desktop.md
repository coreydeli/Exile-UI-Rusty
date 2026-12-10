# T05 — `eui-platform`: input injection, clipboard, desktop services

- Branch: `feature/T05-injection-clipboard-desktop` (stack on T03's branch if unmerged. It shares the x11 module)
- Crates touched: `crates/eui-platform`, `tools/eui-probe` (`inject`, `clipboard`, `open`, `notify`, `filechooser`, `tray`), `packaging/` (udev rule, .desktop)
- ADRs: **0006**, 0002, 0015
- Depends on: T01, T03

## Deliverables
1. **`UinputInjector`** (`evdev` crate, `VirtualDeviceBuilder`): created once with all
   `KEY_*` codes plus `BTN_LEFT/RIGHT/MIDDLE/SIDE/EXTRA` and `REL_WHEEL`. Implements
   `eui_core::platform_api::Injector`: `send(&KeySeq)`, `key_down/up`, `tap`, `click`.
   Emit `SYN_REPORT` after each key event. Default spacing between events is 0, except
   2 ms between a modifier press and the next key (tunable `inject.chord_delay_ms`).
2. **`XtestInjector`** (x11rb `xtest::fake_input`), reusing T03's connection thread through a command.
3. **Modifier hygiene**: per ADR-0006, using `InputStateApi` (from T03) to know which
   physical modifiers are held.
4. **`InjectorSelector`**: `auto|uinput|xtest` (config). `auto` tries `/dev/uinput`
   (open `O_WRONLY|O_NONBLOCK`). On `EACCES`, log the udev-rule hint and fall back to XTEST.
5. **`X11Clipboard`**: `arboard` (default features **off**, no `wayland-data-control`),
   implementing `ClipboardApi { get_text, set_text, clear, copy_from_game(timeout) }`.
   `copy_from_game` follows ADR-0006 exactly. It runs on a worker thread and returns
   through a oneshot/callback (never block core).
6. **`WaylandClipboard`** (native-Wayland game mode, ADR-0015): `wl-clipboard-rs`
   (data-control). Same trait.
7. **Desktop services** (traits in `eui-core::platform_api`, impls here):
   - `Opener`: `open` crate (`xdg-open`), for URLs and folders.
   - `FileChooserApi`: `ashpd` `OpenFileRequest`, async through tokio, with filters.
   - `NotifierApi`: `notify-rust` (zbus backend).
   - `Tray`: `ksni` StatusNotifierItem with the icon `img/GUI/tray.ico`, converted to
     PNG/ARGB at load time. Menu items: *Settings*, *Restart*, *Exit*. Clicks are
     delivered as `UiAction`s on the bus.
   - `Sound::beep()`: spawn `canberra-gtk-play -i bell`, and fall back to nothing (warn once).
8. **Packaging files**: `packaging/70-exile-ui-uinput.rules` (ADR-0006),
   `packaging/org.exileui.ExileUI.desktop` (with
   `X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2` for ADR-0007),
   `packaging/README.md` explaining manual installation of both files on CachyOS.
9. **Mocks**: `MockInjector` (records `KeyAction`s), `MockClipboard`.

## Probe subcommands
`inject --seq "^{a}" --delay 3` (gives you 3 s to focus a text field), `clipboard get|set|roundtrip`
(roundtrip: focus a text editor, select text, measure Ctrl+C → readable latency),
`open <url>`, `notify <text>`, `filechooser`, `tray`.

## Acceptance criteria
- [ ] Unit tests: KeySeq → evdev event sequence (with modifier hygiene), using a mock
      sink. Selector fallback logic.
- [ ] Xvfb integration (`EUI_X11_TESTS=1`): XTEST injection is received by a test
      window. Clipboard set/get round-trip between two connections.
- [ ] Manual CachyOS steps in the PR: in the game, `eui-probe clipboard roundtrip` over
      an item prints the item text and its latency. `inject --seq "{ENTER}"` opens chat.
- [ ] The udev rule and .desktop file are present and documented.
