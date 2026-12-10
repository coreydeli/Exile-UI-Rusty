# ADR-0004: Overlay = one full-output layer-shell surface rendered with egui + wgpu

- Status: Accepted
- Date: 2026-12-10

## Context

Exile-UI creates and destroys dozens of small borderless, always-on-top, often
click-through windows: tooltips, panels, context menus, radial menus, clone-frames and
the settings menu. The AHK code typically *rebuilds the whole GUI* on every state
change (`Gui, New` … `Show NA`), which is effectively immediate-mode UI.

On Wayland a normal client cannot position its own windows globally or keep them above
a fullscreen window. The supported mechanism is **wlr-layer-shell**, which KWin implements.

Options considered:

| Option | Verdict |
|---|---|
| GTK4 + gtk4-layer-shell, one layer surface per AHK GUI | Mature, but retained-mode and verbose. Many surfaces means many round-trips. Exact positioning only through anchor margins. Rejected. |
| Qt/QML + layer-shell-qt (cxx-qt) | KDE-native, but heavy FFI and a C++ build. Hard for agents to iterate on. Rejected. |
| iced + iced_layershell | Workable, but the Elm architecture is a poor fit for the ad-hoc AHK GUI code. Rejected. |
| **egui on a single full-output layer surface, with dynamic input region** | Immediate mode matches the AHK patterns one-to-one. A single surface keeps positioning simple (game-space coordinates). The input region gives per-widget click-through. **Chosen.** |

## Decision

1. **`eui-overlay` crate**: an `OverlayHost` built on `smithay-client-toolkit` (sctk):
   - One `zwlr_layer_surface_v1` per output that currently holds the game window
     (normally one). Settings: `layer = overlay`, anchored to all four edges,
     `exclusive_zone = -1`, namespace `exile-ui`.
   - `keyboard_interactivity = none` by default. It switches to `on_demand` only while an
     egui text field (or the settings window) wants keyboard input, then switches back.
     This keeps the game focused, the equivalent of AHK `Show NA` / `+E0x08000000`.
   - **Input region**: after each egui frame, set the region to the union of the rects of
     *interactive* egui areas/windows (`Context::memory` layer rects with `interactable`).
     Pure tooltips are never part of it. An empty region gives a fully click-through overlay.
   - Rendering: `wgpu` (Vulkan backend) + `egui-wgpu`. Premultiplied-alpha transparent
     clear. Fractional scale through `wp_fractional_scale_v1` + `wp_viewporter`.
     `pixels_per_point = output_scale × ui_scale_setting`.
   - Redraw policy: render on events, on `ctx.request_repaint_after`, and at the
     clone-frame FPS while clone-frames are active. Idle CPU usage must be about 0%.
   - The host thread owns the Wayland connection and egui context. Features never touch
     Wayland directly. They submit UI through the `UiRegistry` (see spec 07).
2. **Coordinate model** (shared across the codebase, defined in `eui-core::geom`):
   - **Game space**: physical pixels, origin at the top-left of the game window's client
     area. This equals AHK `vars.client.x/y/w/h` minus the origin. All feature code uses
     game space.
   - The overlay host converts game space to surface-logical points using the game
     window's output-relative offset and the output scale (`CoordinateMapper`,
     ADR-0005). Capture frames (ADR-0007) are also in game space.
3. **Fonts and assets**: `data/Fontin-SmallCaps.ttf` is registered as the default
   proportional font. Images in `img/` load lazily into egui textures through an LRU
   `ImageCache` (port of `LLK_ImageCache`).
4. **Settings menu**: an `egui::Window` inside the overlay, not a separate toplevel.
   This keeps it above the fullscreen game.
5. **`OverlayHost` trait**, so an X11 implementation (winit + override-redirect +
   `_NET_WM_STATE_ABOVE` + XShape input region) can be added for Tier 2 without feature changes.

## Consequences

- Positioning, click-through and stacking are fully under our control.
- New code: the sctk ↔ egui glue (event translation, input-region diffing, scale
  handling), about 1–1.5k lines. This is listed as new code in ADR-0002.
- KWin turns off direct scanout while the overlay surface is mapped. To avoid permanent
  overhead, the host unmaps the layer surface (destroys it) when no feature has visible
  UI for more than 2 s and the clone-frames are off.
