# T04 — `eui-overlay`: layer-shell overlay host (sctk + wgpu + egui)

- Branch: `feature/T04-overlay-host` (from `feature/T01-core-foundation` if T01 is unmerged, else `Beta`)
- Crates touched: `crates/eui-overlay`, `tools/eui-probe` (subcommands `overlay-demo`, `outputs-wayland`)
- ADRs: **0004** (primary), 0010, 0011
- Depends on: T01 (geom types only)

## Goal
A reusable overlay host. Given UI closures, it draws them on a transparent,
click-through-except-widgets, always-on-top layer surface covering the output where
the game is, and reports interactions and outputs back.

## Public API
```rust
pub struct OverlayHost { /* thread handle */ }
pub struct OverlayConfig { pub ui_scale: f32 /*1.0*/, pub fonts: FontConfig /* Fontin path */, pub debug_input_region: bool }
pub enum OverlayCommand {
    SetTargetOutput(Option<String>),      // connector name; None = unmap surface
    SetGameOrigin { output_physical_offset: (i32,i32), px_per_game_px: f64 }, // game space → output physical
    SetFrameRate(Option<u32>),            // Some(fps) = continuous (clone-frames), None = on-demand
    Repaint,
    Shutdown,
}
pub enum OverlayEvent { Outputs(Vec<OutputInfo>), PointerInGameSpace(Option<GamePoint>), KeyboardFocus(bool), Error(String) }
impl OverlayHost {
    pub fn start(cfg: OverlayConfig, registry: Arc<UiRegistry>, events: Sender<OverlayEvent>) -> Result<(Self, Sender<OverlayCommand>), OverlayError>;
}
/// Shared, lock-free registry of UI closures (ADR-0010 "UI hand-off").
pub struct UiRegistry { /* ArcSwap<BTreeMap<PanelKey, PanelEntry>> */ }
pub struct PanelKey { pub feature: &'static str, pub panel: Cow<'static, str> }
pub struct PanelEntry { pub z: i32, pub interactive: bool, pub draw: Arc<dyn Fn(&egui::Context, &GameSpace) + Send + Sync> }
impl UiRegistry { pub fn set(&self, key: PanelKey, entry: PanelEntry); pub fn remove(&self, key: &PanelKey); pub fn clear_feature(&self, feature: &str); }
/// Given to draw closures so they can place things in game space.
pub struct GameSpace { /* game px → egui points conversion */ }
impl GameSpace { pub fn to_pos(&self, p: GamePoint) -> egui::Pos2; pub fn to_rect(&self, r: GameRect) -> egui::Rect; pub fn from_pos(&self, p: egui::Pos2) -> GamePoint; pub fn game_size(&self) -> egui::Vec2; }
```

## Integration with T01 (architect decision after T01)
`eui-core` type-erases UI: `UiPanel.draw` / `SettingsPage.body` are `Arc<dyn Any + Send + Sync>`
and are recovered with `UiPanel::draw_as::<T>()`. **`eui-overlay` defines the concrete type**:
`pub type DrawFn = Arc<dyn Fn(&egui::Context, &GameSpace) + Send + Sync>;`. Implement
core's `UiSink` for `UiRegistry`, so the core loop's panels flow into the registry
(`draw_as::<DrawFn>()`. A wrong type is logged and skipped).

## Implementation notes
1. **Wayland**: `smithay-client-toolkit` (sctk) with `LayerShell`, `CompositorState`,
   `OutputState` (wl_output v4 names + xdg-output), `SeatState` (pointer + keyboard),
   `wp_fractional_scale_v1` + `wp_viewporter` (fall back to integer `wl_surface.preferred_buffer_scale`).
   Event loop with `calloop` + a channel source for `OverlayCommand` and a timer source for frame pacing.
2. **Surface**: per ADR-0004 §1. Create it on `SetTargetOutput(Some)`, destroy it on
   `None` or after 2 s of an empty registry with no continuous frame rate.
3. **Rendering**: `wgpu` (Vulkan, `PresentMode::Mailbox` if available, else `Fifo`),
   `CompositeAlphaMode::PreMultiplied` (verify supported, else `Inherit`). `egui-wgpu`
   renderer. Clear to transparent. The surface size and scale follow `configure` +
   `preferred_scale`. Create the wgpu surface from raw wayland handles
   (`raw-window-handle` 0.6) with the `unsafe` block documented.
4. **egui integration**: translate sctk pointer events (motion, button, axis) and
   keyboard (xkbcommon keysyms → egui `Key`, text via utf8) into `egui::RawInput`. Map
   `ctx.wants_keyboard_input()` to `keyboard_interactivity` (`OnDemand` while true,
   `None` otherwise), with a commit in between.
5. **Input region**: after `ctx.end_pass()`, compute the union of rects of egui layers
   that belong to interactive panels. Each `PanelEntry` is drawn inside an
   `egui::Area`/`Window` with an id derived from `PanelKey`. Use
   `ctx.memory(|m| m.area_rect(id))` for each interactive panel. Convert to surface
   logical coords, round outward, and build a `wl_region`. **Only send it when it changes.**
   `debug_input_region` draws the region outline in magenta.
6. **Repaint policy**: idle = no frames. Repaint on input, on `OverlayCommand::Repaint`
   (sent by the app whenever the registry changes; also make `UiRegistry::set` wake the
   loop itself through a ping source), on `ctx.repaint_delay` and at the continuous FPS.
7. **Fonts**: load `Fontin-SmallCaps.ttf` (path from config) as the first proportional
   font, keeping egui's defaults as fallback (for symbols and CJK coverage).
8. **Threading**: everything on one dedicated thread. `start` returns once the first
   roundtrip has completed and outputs are known (or with an error, e.g. "compositor
   does not support zwlr_layer_shell_v1").

## Probe subcommands
- `eui-probe outputs-wayland`: list outputs (name, logical rect, scale, mode).
- `eui-probe overlay-demo [--output DP-1]`: shows a demo: a click-through
  semi-transparent tooltip following a fixed position, a draggable interactive panel
  with a button and a text field (keyboard focus toggling) and an FPS counter.
  The input-region debug outline is on by default. Clicking outside the panel must reach the window below.

## Tests
- Unit: input-region rect union and rounding, scale conversion (`GameSpace`) for scales
  1, 1.25, 1.5, 2 and non-zero game offsets, keysym → egui key table, registry ordering by z.
- Live (`#[ignore]`, `EUI_LIVE_TESTS=1`): start the host, list outputs, map/unmap the surface.

## Acceptance criteria
- [ ] The crate compiles and its unit tests pass in the container (no Wayland
      server there, so only build + unit tests run).
- [ ] `overlay-demo` works on KDE Plasma 6 Wayland: the owner verifies the manual test
      steps written in the PR. Over a fullscreen game or a fullscreen window: the overlay
      stays above it, clicks pass through except on the panel, typing in the text field
      works and then focus returns to the game, and idle CPU is ~0%.
- [ ] Fractional scaling (e.g. 125%) renders crisp text and correct positions.
- [ ] No feature-specific code in this crate.
