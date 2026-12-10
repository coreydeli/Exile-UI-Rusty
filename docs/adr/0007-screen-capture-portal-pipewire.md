# ADR-0007: Screen capture via xdg-desktop-portal ScreenCast + PipeWire; KWin ScreenShot2 fallback

- Status: Accepted
- Date: 2026-12-10

## Context

Exile-UI reads screen content for:
- **Pixel checks** (`Screenchecks_PixelSearch`): is the game screen/inventory/close
  button visible? Polled continuously by the secondary thread.
- **Image checks** (`Screenchecks_ImageSearch`): template match of user-calibrated
  snips (skill tree, betrayal, sanctum, exchange, atlas, …) when the omni-key is pressed.
- **Cheat-sheet / search-string triggers**: template match on keypress.
- **OCR input**: a region bitmap (ADR-0008).
- **Clone-frames**: copies screen regions to other places at N FPS, continuously.
- Snipping / calibration tools.

On Wayland, screen content is available through the **ScreenCast portal** (PipeWire
stream, consent once, persistable with a `restore_token`) or the KDE-specific
**`org.kde.KWin.ScreenShot2`** D-Bus interface. ScreenShot2 is restricted to apps whose
`.desktop` file declares `X-KDE-DBUS-Restricted-Interfaces=org.kde.KWin.ScreenShot2`.
X11 `GetImage` on Xwayland does **not** reliably return the contents of a Vulkan/DXVK
game window and is not used.

## Decision

`eui-capture` crate with a `FrameSource` trait:

```rust
pub trait FrameSource: Send + Sync {
    /// Latest frame of the game window, in game space (physical px). Never blocks > 1 frame.
    fn latest(&self) -> Option<Arc<Frame>>;
    /// Request a frame newer than `after`, waiting up to `timeout`.
    fn fresh(&self, after: Instant, timeout: Duration) -> Option<Arc<Frame>>;
    fn set_target_fps(&self, fps: u32); // 0 = on-demand only
}
pub struct Frame { pub width: u32, pub height: u32, pub stride: u32, pub format: PixelFormat /*BGRx/RGBx*/, pub data: Bytes, pub at: Instant }
```

1. **`PortalStreamSource`** (primary): `ashpd` `Screencast` session with
   `SourceType::Window` (fallback: `Monitor`, then crop to the game rect),
   `CursorMode::Hidden`, `PersistMode::ExplicitlyRevoked`. The `restore_token` is stored
   in `state.toml` and reused on later sessions so the KDE dialog appears only once
   (per game window class).
   - The PipeWire stream is consumed with the `pipewire` crate. Negotiate
     **SHM/MemFd** buffers in BGRx/RGBx (we need CPU access). Accept DMA-BUF only if
     mmap-able. Keep only the latest buffer (copy into an `Arc<Frame>` ring of 2).
   - The frame rate follows demand: 5 FPS while game is focused (pixel checks run at
     ~4 Hz in AHK), `max(clone_frames_fps)` while clone-frames are active, paused while
     the game is unfocused or minimized.
   - **Window capture excludes our own overlay**, which avoids feedback in clone-frames
     and template checks. Monitor-source fallback must hide the overlay during
     `fresh()` grabs used for template/OCR, and must log that it is degraded.
2. **`KwinScreenshotSource`** (fallback, one-shot): `ScreenShot2.CaptureArea` /
   `CaptureActiveWindow` through `zbus`, with a pipe fd. It only works when the app is
   installed with the `.desktop` entry (packaging provides it). It is used when the
   portal is denied or unavailable. It cannot drive clone-frames.
3. **Calibration storage**: AHK `img\Recognition (<h>p)\GUI\<check>.bmp` becomes
   `$XDG_DATA_HOME/exile-ui-rusty/poe{1,2}/recognition/<h>p/<check>.png`, with
   `last coordinates` kept in `screen-checks-<h>p.toml`. Behaviour (search the last
   coordinates first, then the predefined region, then the whole client) follows
   `Screenchecks_ImageSearch`.

## Consequences

- One consent dialog the first time. `eui-probe capture` tests the full path and prints
  measured FPS and latency.
- CPU cost: a 1440p BGRx copy is ~15 MB/frame. At 5 FPS idle this is acceptable. Clone-frames
  at 30–60 FPS should copy only the source rects (crop during the buffer callback).
- Frames are game-space aligned, so all vision code (ADR-0008) uses game-space rects
  directly. With monitor fallback, crop by `CoordinateMapper`.
