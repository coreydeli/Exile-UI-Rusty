# ADR-0010: Runtime architecture — app core actor, event bus, features as modules

- Status: Accepted
- Date: 2026-12-10

## Context

AHK runs one interpreter thread, with timers (`SetTimer Loop 1000`, `Loop_main 50`,
`Log_Loop 1000`), hotkey "threads" that interrupt each other (`#MaxThreads 255`,
`Critical`), a secondary AHK process for pixel checks and clone-frames, and an OCR
process. Global mutable `vars` / `settings` objects are shared everywhere.

## Decision

### Threads
| Thread | Owns | Notes |
|---|---|---|
| **core** (main) | `AppState` (all feature state + settings snapshot), feature dispatch | Single-threaded owner. No locks on feature state. |
| **overlay** | Wayland connection, egui `Context`, wgpu | Pulls UI from features through the `UiRegistry` (below) |
| **x11** | x11rb connection: tracker, grabs, XI2, cursor | Sends `PlatformEvent`s to core |
| **capture** | PipeWire main loop | Publishes `Arc<Frame>` to an `ArcSwap` |
| **tokio runtime** (2 workers) | HTTP (reqwest), D-Bus (zbus), file tailing (`notify`), OCR subprocesses | `Job` results go back to core as events |

### Event bus
- `crossbeam_channel::Receiver<Event>` into core. `Event` is an enum:
  `Platform(PlatformEvent)`, `Hotkey{id, phase: Press|Release}`, `Log(LogEvent)`
  (parsed Client.txt line), `Timer(TimerId)`, `JobDone(JobId, JobResult)`,
  `Ui(UiAction)` (clicks and edits coming back from the overlay), `ConfigChanged(ModuleId)`, `Shutdown`.
- Core loop: `select!` on events plus a 50 ms tick (replaces `Loop_main`) and a 1 s tick
  (replaces `Loop`). Ticks are only delivered to features that subscribed.

### UI hand-off (immediate-mode across threads)
- Each feature implements `fn ui(&self, ctx: &UiCtx, out: &mut UiFrame)`. It is called on
  the **core** thread whenever the feature's state changes (dirty flag), or when the
  feature asked for continuous redraw. It produces a **retained description**: an
  `Arc<dyn Fn(&egui::Context) + Send + Sync>` closure capturing an immutable snapshot of
  the data it needs.
- The overlay thread keeps the latest closure per `(FeatureId, PanelId)` in
  `UiRegistry: ArcSwap<…>` and runs all of them each egui frame.
- Widgets report interactions by sending `UiAction { feature, action: Box<dyn Any + Send> }`
  through the bus. The feature handles them on core. This keeps feature state
  single-owner, while egui stays immediate-mode on its own thread.
- Exception: **text-edit buffers** live overlay-side (egui `TextEdit` needs `&mut String`
  across frames) in `UiRegistry`'s `TextBuffers` map, keyed by `(FeatureId, field)`.
  Values are sent to core on change, debounced.

### Feature trait (`eui-core::feature`)
```rust
pub trait Feature: Send {
    fn id(&self) -> FeatureId;
    fn init(&mut self, cx: &mut InitCx) -> anyhow::Result<()>;   // load settings, register hotkeys/timers/log subscriptions
    fn on_event(&mut self, ev: &Event, cx: &mut Cx) -> Handled;     // Cx gives: state, settings store, platform handles, job spawner, ui invalidation
    fn ui(&self, cx: &UiCx, out: &mut UiFrame) {}                    // publish UI closures
    fn settings_ui(&self) -> Option<SettingsPage> { None }           // page for the settings menu
    fn shutdown(&mut self, cx: &mut Cx) {}                           // port of Exit() persistence
}
```
- Cross-feature calls (AHK calls such as `Maptracker_Save()` from anywhere) go through
  `cx.send(Command::…)` or explicit shared services in `Cx`. Features never hold
  references to each other.
- **Omni-key dispatch** (port of `Omnikey()` / `Omnikey2()`) is a core service, not a
  feature. It asks features in priority order through `fn omni_item(&mut self,
  item: &ParsedItem, cx) -> Handled` and `fn omni_blank(&mut self, checks: &ScreenChecks, cx) -> Handled`.

### Blocking-style AHK code
AHK code such as `While GetKeyState(k,"P") { … Sleep 1 }` or `KeyWait` must become
**state machines** driven by `Hotkey{Release}` and timer events. It must never block
the core thread. Long jobs (OCR, HTTP, big file parsing such as the legion CSVs) go to tokio.

## Consequences

- Deterministic single-owner state. Unit-testable features: drive `on_event` with synthetic events.
- Slight latency for UI updates (core → overlay hand-off). Target < 1 frame.
- Porting requires restructuring AHK control flow. Specs call out each blocking loop.
