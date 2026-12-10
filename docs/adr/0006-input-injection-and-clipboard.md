# ADR-0006: Synthetic input via uinput (XTEST fallback); clipboard via X11 selection

- Status: Accepted
- Date: 2026-12-10

## Context

Exile-UI sends keystrokes to the game. The main uses are `Ctrl+C` (copy hovered item),
`Enter` / `Ctrl+A` / `Ctrl+V` / `Enter` (chat commands and macros), `Ctrl+F` + paste
(search strings), and holding/releasing `LControl`. It then reads the clipboard
(`ClipWait 0.1`) or writes text to it before pasting.

Arbitrary text is **never typed key by key**. It always goes through the clipboard and
`Ctrl+V`, so keyboard-layout problems do not arise.

## Decision

### Injection (`InputInjector` trait)
API: `key_down(KeyCode)`, `key_up(KeyCode)`, `tap(chord: &[KeyCode])`,
`send(seq: &KeySeq)`, where `KeySeq` is parsed from AHK `SendInput` syntax such as
`^{c}`, `{ENTER}`, `^{a}^{v}{ENTER}`, `{LControl down}`. Default inter-event delay is
0 ms. Callers can add explicit sleeps (AHK `Sleep, 50`).

1. **`UinputInjector`** (default when `/dev/uinput` is writable): the `evdev` crate
   creates one virtual keyboard+mouse device at startup (`Exile-UI virtual input`) and
   keeps it for the process lifetime, because the compositor needs ~100–300 ms to adopt a
   new device. It works for X11 and Wayland game clients alike. It needs a udev rule,
   shipped in packaging:
   `KERNEL=="uinput", SUBSYSTEM=="misc", TAG+="uaccess", OPTIONS+="static_node=uinput"`
   (file `packaging/70-exile-ui-uinput.rules`).
2. **`XtestInjector`** (fallback): `xtest::FakeInput` on the Xwayland connection. It
   reaches X11 clients only.
3. Selection: config `input.injector = "auto" | "uinput" | "xtest"`. With `auto`, use
   uinput if it can be opened, otherwise XTEST. Log a warning and show it in `eui-probe`.

Modifier hygiene: before `send()`, physically held modifiers that would corrupt the
chord are released virtually, then restored, using `InputState`. This mirrors AHK
`SendInput`. For example, with omni-key = `Ctrl+X`, sending `^c` must not become `^+c`.

### Clipboard (`Clipboard` trait)
- The game (Wine X11 driver) owns the X11 `CLIPBOARD` selection on Xwayland. We
  read and write that selection directly through **`arboard` built without the
  `wayland-data-control` feature**, which forces its X11 backend on `$DISPLAY`. arboard
  runs its own selection-serving thread, so pasting works after we set the content.
- API: `get_text()`, `set_text(s)`, `clear()`, and
  `copy_from_game(timeout: Duration) -> Option<String>`. The last one is the exact
  port of `Clipboard := "" / SendInput ^{c} / ClipWait 0.1`: clear, inject `Ctrl+C`,
  then poll `get_text` every 5 ms until non-empty or timeout. Default timeout is
  100 ms, configurable up to 500 ms (Wine's clipboard bridge can be slower than Windows).
- Tier 2 (native-Wayland game): `WaylandClipboard` using `wl-clipboard-rs` / data-control.

## Consequences

- One udev rule per machine for best reliability. Without it, XTEST still works for the Tier 1 setup.
- Clipboard timing is the most latency-sensitive path. `eui-probe clipboard` measures
  the round trip (copy → readable) on the user's machine.
