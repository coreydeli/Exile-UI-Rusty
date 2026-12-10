# T07 — `eui-capture`: portal ScreenCast/PipeWire + KWin ScreenShot2

- Branch: `feature/T07-capture` (from `Beta`, or stacked on T01 if unmerged)
- Crates touched: `crates/eui-capture`, `tools/eui-probe` (`capture`)
- ADRs: **0007**, 0015
- Depends on: T01

## Deliverables
1. `FrameSource` trait + `Frame` type exactly as in ADR-0007. `Frame::crop(GameRect) -> Frame`
   (copy), `Frame::pixel(x,y) -> [u8;3]` (RGB regardless of BGRx/RGBx),
   `Frame::to_rgb_image(rect) -> image::RgbImage`, `Frame::from_png(path)` (used by mocks and tests).
2. `PortalStreamSource`:
   - `ashpd::desktop::screencast` (tokio) session: `SourceType::Window` (configurable
     `Monitor`), `CursorMode::Hidden`, `PersistMode::ExplicitlyRevoked`. Restore token
     load/save through a callback supplied by the app (core `StateStore`).
   - PipeWire consumer on its own thread (`pipewire` crate, `MainLoop`). Connect to the
     portal's PipeWire fd (`open_pipe_wire_remote`) and the node id. Negotiate
     `SPA_DATA_MemFd | SPA_DATA_MemPtr` with formats BGRx/RGBx/BGRA/RGBA, and accept the
     compositor's size. **Crop to the game client area** (window sources may include
     decorations: use `SPA_META_VideoCrop` when present, else the rect supplied through
     `set_crop(Option<Rect>)`).
   - Latest-frame slot `ArcSwapOption<Frame>`. `fresh()` waits on a `Condvar` / `parking_lot` notify.
   - FPS control: stream `framerate` param update, or drop frames on our side when
     renegotiation is unsupported (measure and pick).
   - Errors (portal denied, stream ended when the game closed) → `CaptureEvent::Lost{reason}`.
     The app re-requests on the next `GameAppeared`.
3. `KwinScreenshotSource`: `zbus` proxy for `org.kde.KWin.ScreenShot2`,
   `CaptureArea(x,y,w,h, options{native-resolution: true}, pipe_fd)` with an
   `os_pipe`. Parse the returned metadata (width, height, stride, format) and read the
   raw bytes. Detect "not authorized" and report it clearly (missing .desktop install).
4. `MockFrameSource`: serves PNGs from a list, or a scripted sequence.

## Probe
`eui-probe capture --mode portal|kwin [--monitor] [--seconds 5] [--save out.png]`:
prints negotiated format, size, achieved FPS, latency of `fresh()`, CPU usage estimate
(from `/proc/self/stat`), and saves one frame.

## Acceptance criteria
- [ ] Unit tests: pixel format conversions, crop maths, latest-slot semantics, mock source.
- [ ] Builds in the container (pipewire-dev present).
- [ ] Manual CachyOS steps: the first run shows the KDE dialog. Selecting the PoE window
      saves a correct PNG. The second run needs **no dialog** (restore token). KWin mode
      works after installing the .desktop file from T05.
- [ ] Idle (5 FPS) CPU cost at 1440p is reported in the PR.
