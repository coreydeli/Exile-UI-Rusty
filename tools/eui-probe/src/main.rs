//! Diagnostics for every platform backend (attach output to bug reports).
//!
//! Subcommands implemented so far (T03, the Xwayland backend of ADR-0005):
//!
//! | Command | Purpose |
//! |---|---|
//! | `window` | wait for the game and stream focus / geometry changes |
//! | `hotkeys --key "*capslock" --key "~f2"` | install grabs while the game is focused and print press/release |
//! | `keystate` | live view of the physically held keys (XInput2 raw events) |
//! | `cursor` | the polled pointer position, in X11 root and game coordinates |
//! | `outputs-x11` | the RandR monitors Xwayland reports |

#[cfg(target_os = "linux")]
mod linux;

#[cfg(target_os = "linux")]
fn main() -> anyhow::Result<()> {
    linux::run()
}

#[cfg(not(target_os = "linux"))]
fn main() {
    eprintln!("eui-probe only supports Linux");
    std::process::exit(1);
}
