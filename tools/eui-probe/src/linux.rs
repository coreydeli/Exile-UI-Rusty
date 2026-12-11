//! The Linux subcommands.

use std::time::{Duration, Instant};

use anyhow::{Context, Result, bail};
use clap::{Parser, Subcommand};
use crossbeam_channel::{Receiver, RecvTimeoutError, unbounded};
use eui_core::event::{Event, GameWindowInfo, HotkeyId, HotkeyPhase, PlatformEvent};
use eui_core::geom::GameGeometry;
use eui_core::keys::{HotkeySpec, KeyCode, all_named_keys};
use eui_platform::x11::list_monitors;
use eui_platform::{GameMatch, X11Config, X11Platform};

/// Diagnostics for the Exile-UI platform backends.
#[derive(Debug, Parser)]
#[command(name = "eui-probe", version, about)]
struct Cli {
    /// More logging (-v debug, -vv trace). `RUST_LOG` overrides.
    #[arg(short, long, action = clap::ArgAction::Count, global = true)]
    verbose: u8,
    /// X display to talk to (default: `$DISPLAY`, i.e. Xwayland in a Wayland session).
    #[arg(long, global = true)]
    display: Option<String>,
    /// Exit after this many seconds (default: run until Ctrl-C).
    #[arg(long, global = true, value_name = "SECS")]
    timeout: Option<f64>,
    #[command(subcommand)]
    command: Cmd,
}

#[derive(Debug, Subcommand)]
enum Cmd {
    /// Wait for the game window, print its details and stream focus/geometry changes.
    Window {
        /// Treat whichever X11 window is active as the game (for testing without PoE).
        #[arg(long)]
        any: bool,
    },
    /// Install hotkey grabs while the game is focused and print every press/release.
    Hotkeys {
        /// A hotkey in AHK syntax (`*capslock`, `~f2`, `^!SC039`, `xbutton1`). Repeatable.
        #[arg(long = "key", required = true, value_name = "HOTKEY")]
        keys: Vec<String>,
        /// Grab while any X11 window is focused instead of only the game.
        #[arg(long)]
        any: bool,
    },
    /// Print the physically held keys and mouse buttons as they change.
    Keystate {
        /// Treat whichever X11 window is active as the game.
        #[arg(long)]
        any: bool,
    },
    /// Print the polled cursor position (X11 root and game coordinates) while the game is focused.
    Cursor {
        /// Treat whichever X11 window is active as the game.
        #[arg(long)]
        any: bool,
    },
    /// List the RandR monitors the X server reports.
    #[command(name = "outputs-x11")]
    OutputsX11,
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    init_tracing(cli.verbose);
    let timeout = cli.timeout.map(Duration::from_secs_f64);
    match &cli.command {
        Cmd::Window { any } => window(&cli, *any, timeout),
        Cmd::Hotkeys { keys, any } => hotkeys(&cli, keys, *any, timeout),
        Cmd::Keystate { any } => keystate(&cli, *any, timeout),
        Cmd::Cursor { any } => cursor(&cli, *any, timeout),
        Cmd::OutputsX11 => outputs(&cli),
    }
}

fn init_tracing(verbosity: u8) {
    let filter = eui_core::logging::build_filter(verbosity, std::env::var("RUST_LOG").ok().as_deref());
    // A second init (tests) is harmless.
    let _ = tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .try_init();
}

/// Prints `[  1.234s] text`.
struct Clock(Instant);

impl Clock {
    fn say(&self, text: impl std::fmt::Display) {
        println!("[{:>8.3}s] {text}", self.0.elapsed().as_secs_f64());
    }
}

fn start(cli: &Cli, any: bool) -> Result<(X11Platform, Receiver<Event>)> {
    let (tx, rx) = unbounded();
    let cfg = X11Config {
        game_match: if any {
            GameMatch::any_active()
        } else {
            GameMatch::default()
        },
        display: cli.display.clone(),
        ..X11Config::default()
    };
    let platform = X11Platform::start(cfg, tx)
        .context("starting the X11 platform (is DISPLAY set? Xwayland running?)")?;
    Ok((platform, rx))
}

/// Receives events until the deadline; calls `f` for each. `f` returns `false` to stop.
fn pump(rx: &Receiver<Event>, timeout: Option<Duration>, mut f: impl FnMut(Event) -> bool) -> Result<()> {
    let deadline = timeout.map(|t| Instant::now() + t);
    loop {
        let wait = deadline.map_or(Duration::from_secs(3600), |d| {
            d.saturating_duration_since(Instant::now())
        });
        match rx.recv_timeout(wait) {
            Ok(ev) => {
                if !f(ev) {
                    return Ok(());
                }
            }
            Err(RecvTimeoutError::Timeout) if deadline.is_some() => return Ok(()),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("the platform thread stopped"),
        }
    }
}

fn describe_geometry(g: &GameGeometry) -> String {
    format!(
        "client x={} y={} {}x{} (X11 px) -> {}x{} game px, output {:?}, offset in output {:?}, {:.3} game px per X11 px",
        g.client.x,
        g.client.y,
        g.client.w,
        g.client.h,
        g.width,
        g.height,
        g.output_name,
        g.physical_offset_in_output,
        g.game_px_per_x11_px
    )
}

fn describe_info(i: &GameWindowInfo) -> String {
    format!(
        "WM_CLASS={:?} title={:?} pid={} exe={} version={:?}",
        i.wm_class,
        i.title,
        i.pid,
        i.exe_path
            .as_ref()
            .map_or("<unreadable>".to_owned(), |p| p.display().to_string()),
        i.version
    )
}

fn print_monitors(clock: &Clock, display: Option<&str>) {
    match list_monitors(display) {
        Ok(ms) => {
            for m in ms {
                clock.say(format_args!(
                    "RandR monitor {:?}: x={} y={} {}x{} ({}x{} mm){}",
                    m.name,
                    m.rect.x,
                    m.rect.y,
                    m.rect.w,
                    m.rect.h,
                    m.size_mm.0,
                    m.size_mm.1,
                    if m.primary { " primary" } else { "" }
                ));
            }
        }
        Err(e) => clock.say(format_args!("RandR monitors unavailable: {e}")),
    }
}

fn window(cli: &Cli, any: bool, timeout: Option<Duration>) -> Result<()> {
    let clock = Clock(Instant::now());
    let (platform, rx) = start(cli, any)?;
    print_monitors(&clock, cli.display.as_deref());
    clock.say(if any {
        "tracking the active window (--any), switch windows to see events"
    } else {
        "waiting for the game (WM_CLASS steam_app_238960 / steam_app_2694490 / PathOfExile*.exe) ..."
    });
    pump(&rx, timeout, |ev| {
        if let Event::Platform(p) = ev {
            match p {
                PlatformEvent::GameAppeared { info } => {
                    clock.say(format_args!("GameAppeared  {}", describe_info(&info)))
                }
                PlatformEvent::GameClosed => clock.say("GameClosed"),
                PlatformEvent::FocusChanged(f) => clock.say(format_args!("FocusChanged  focused={f}")),
                PlatformEvent::GeometryChanged(g) => {
                    clock.say(format_args!("GeometryChanged  {}", describe_geometry(&g)));
                    if let Some(m) = platform.tracker().snapshot().monitor {
                        clock.say(format_args!(
                            "  monitor {:?} rect x={} y={} {}x{}{}",
                            m.name,
                            m.rect.x,
                            m.rect.y,
                            m.rect.w,
                            m.rect.h,
                            if m.primary { " (primary)" } else { "" }
                        ));
                    }
                }
                PlatformEvent::MultipleClients => {
                    clock.say("MultipleClients  more than one game client is open")
                }
                PlatformEvent::CursorMoved(_) | PlatformEvent::HotkeyConflict { .. } => {}
            }
        }
        true
    })?;
    platform.shutdown();
    Ok(())
}

fn hotkeys(cli: &Cli, keys: &[String], any: bool, timeout: Option<Duration>) -> Result<()> {
    let clock = Clock(Instant::now());
    let mut specs = Vec::new();
    for (i, k) in keys.iter().enumerate() {
        let spec: HotkeySpec = k.parse().with_context(|| format!("invalid hotkey {k:?}"))?;
        specs.push((HotkeyId(i as u32 + 1), spec));
    }
    let (platform, rx) = start(cli, any)?;
    platform.hotkeys().set_hotkeys(specs.clone())?;
    for (id, spec) in &specs {
        clock.say(format_args!(
            "hotkey #{} = {spec}  ({})",
            id.0,
            if spec.passthrough {
                "pass-through: the game also receives it"
            } else {
                "blocking: the game does not receive it"
            }
        ));
    }
    clock.say(if any {
        "grabs are active while ANY X11 window is focused"
    } else {
        "grabs are active only while the game is focused; focus it now"
    });
    let input = platform.input_state();
    pump(&rx, timeout, |ev| {
        match ev {
            Event::Platform(PlatformEvent::FocusChanged(f)) => {
                platform.hotkeys().set_active(f);
                clock.say(format_args!(
                    "focus={f}  grabs {}",
                    if f { "installed" } else { "removed" }
                ));
            }
            Event::Platform(PlatformEvent::GameAppeared { info }) => {
                clock.say(format_args!("GameAppeared  {}", describe_info(&info)));
            }
            Event::Platform(PlatformEvent::GameClosed) => {
                platform.hotkeys().set_active(false);
                clock.say("GameClosed  grabs removed");
            }
            Event::Platform(PlatformEvent::HotkeyConflict { id }) => {
                clock.say(format_args!(
                    "CONFLICT  hotkey #{} is grabbed by another client",
                    id.0
                ));
            }
            Event::Hotkey { id, phase } => {
                let spec = specs
                    .iter()
                    .find(|(i, _)| *i == id)
                    .map(|(_, s)| s.to_string())
                    .unwrap_or_default();
                let word = match phase {
                    HotkeyPhase::Press => "PRESS  ",
                    HotkeyPhase::Release => "RELEASE",
                };
                clock.say(format_args!(
                    "{word} #{} {spec}  held modifiers: {:?}",
                    id.0,
                    input.held_modifiers()
                ));
            }
            _ => {}
        }
        true
    })?;
    platform.hotkeys().set_active(false);
    platform.shutdown();
    Ok(())
}

fn keystate(cli: &Cli, any: bool, timeout: Option<Duration>) -> Result<()> {
    let clock = Clock(Instant::now());
    let (platform, rx) = start(cli, any)?;
    let input = platform.input_state();
    clock.say("polling the XInput2 raw key state every 20 ms; press keys (Ctrl-C to quit)");
    let keys: Vec<(KeyCode, &'static str)> = all_named_keys().map(|(k, n, _)| (k, n)).collect();
    let mut last: Vec<&str> = Vec::new();
    let deadline = timeout.map(|t| Instant::now() + t);
    loop {
        let held: Vec<&str> = keys
            .iter()
            .filter(|(k, _)| input.is_down(*k))
            .map(|(_, n)| *n)
            .collect();
        if held != last {
            clock.say(format_args!(
                "held: [{}]  modifiers: {:?}",
                held.join(" "),
                input.held_modifiers()
            ));
            last = held;
        }
        // Drain events so the channel does not grow, and notice a dead thread.
        match rx.recv_timeout(Duration::from_millis(20)) {
            Ok(_) | Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => bail!("the platform thread stopped"),
        }
        if deadline.is_some_and(|d| Instant::now() >= d) {
            break;
        }
    }
    platform.shutdown();
    Ok(())
}

fn cursor(cli: &Cli, any: bool, timeout: Option<Duration>) -> Result<()> {
    let clock = Clock(Instant::now());
    let (platform, rx) = start(cli, any)?;
    clock.say("the cursor is polled at 20 Hz only while the game window is focused");
    pump(&rx, timeout, |ev| {
        match ev {
            Event::Platform(PlatformEvent::CursorMoved(p)) => {
                let root = platform.cursor().query();
                clock.say(format_args!("cursor game=({}, {})  x11 root={root:?}", p.x, p.y));
            }
            Event::Platform(PlatformEvent::FocusChanged(f)) => clock.say(format_args!("focus={f}")),
            Event::Platform(PlatformEvent::GeometryChanged(g)) => {
                clock.say(format_args!("GeometryChanged  {}", describe_geometry(&g)));
            }
            _ => {}
        }
        true
    })?;
    platform.shutdown();
    Ok(())
}

fn outputs(cli: &Cli) -> Result<()> {
    let clock = Clock(Instant::now());
    let monitors = list_monitors(cli.display.as_deref()).context("querying RandR monitors")?;
    clock.say(format_args!("{} RandR monitor(s):", monitors.len()));
    for m in monitors {
        println!(
            "  {:<12} x={:<6} y={:<6} {}x{}  {}x{} mm{}",
            m.name,
            m.rect.x,
            m.rect.y,
            m.rect.w,
            m.rect.h,
            m.size_mm.0,
            m.size_mm.1,
            if m.primary { "  primary" } else { "" }
        );
    }
    println!("The names should equal the Wayland connector names (see `kscreen-doctor -o` or `wlr-randr`).");
    Ok(())
}
