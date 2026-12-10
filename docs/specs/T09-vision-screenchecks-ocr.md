# T09 — `eui-vision`: screen checks, calibration, snipping, OCR

- Branch: `feature/T09-vision` (stacked on T07 and T06 if unmerged)
- Crates touched: `crates/eui-vision`, `tools/eui-probe` (`ocr`, `checks`)
- ADRs: **0008**, 0007
- Depends on: T06, T07
- AHK reference: `modules/screen-checks.ahk` (all), `OCR_Start` + `modules/_ocr thread.ahk`,
  `SnippingTool`, `SnipGuiClose`, `Screenchecks_*Recalibrate*`.

## Deliverables
1. `ScreenCheckRegistry`: the PoE1/PoE2 check lists and regions from `Init_screenchecks`
   (as data, functions of client w/h), pixel checks (`gamescreen`, `inventory`,
   `close_button`), and image checks (skilltree, betrayal, sanctum, exchange, async1/2,
   atlas, runeshaping, runeshaping2, tradesearch, stash). Black-bar offset applied.
2. `PixelChecker` (`variation` tolerance) and `TemplateChecker` (ADR-0008 search order,
   last-coordinates persistence).
3. Calibration: storage per ADR-0007. API for the settings page:
   `recalibrate_pixel(check, frame)` and `recalibrate_image(check, rect, frame)`.
   Snipping-tool **state machine** (UI drawn with `eui-ui`): drag a rect over the
   game → returns a `GameRect`. Port of `SnippingTool`/`Screenchecks_ImageRecalibrate`.
4. `Ocr` per ADR-0008 (tesseract CLI, preprocessing pipeline, language mapping, timeout,
   debug view data). Runs as a tokio job.
5. Background pixel-check poller (port of the secondary thread's pixel loop): ~4 Hz while
   focused. Publishes `PixelState { gamescreen, inventory, close_button }` as an event
   only on change.

## Acceptance criteria
- [ ] Unit tests with PNG fixtures (create small synthetic frames). Pixel tolerance edges.
      Template match finds a snip at an offset and rejects a near-miss. Last-coordinate fast path.
- [ ] OCR test (in the container, tesseract present): rendered text image → expected
      uppercase string.
- [ ] `eui-probe ocr --rect x,y,w,h` and `eui-probe checks` work live (manual steps for the owner).
