# ADR-0008: OCR via Tesseract CLI; vision checks via `image` + `imageproc`

- Status: Accepted
- Date: 2026-12-10

## Context

The AHK version starts a second AHK process (`modules/_ocr thread.ahk`) that captures a
rect and runs WinRT `Windows.Media.Ocr` (`ocr_uwp`). The result goes back through a
window's text. OCR consumers are Statlas (PoE2 atlas), Rune-Ninja (PoE2 runeshaping)
and TLDR tooltips. All are triggered on keypress, so latency around 300 ms is acceptable.
The AHK process spawn already costs that much.

## Decision

### OCR (`eui-vision::ocr`)
- Use the **system `tesseract` binary** (packages `tesseract`, `tesseract-data-<lang>`).
  This follows ADR-0002 (native tool first) and needs no FFI build.
  - Invocation: `tesseract stdin stdout -l <lang> --psm 6 --oem 1 -c preserve_interword_spaces=1`.
    The PNG goes to stdin. Read UTF-8 from stdout, with a timeout of 3 s (kill on expiry).
  - Pre-processing (ported from the AHK OCR thread's intent and tuned for game fonts):
    crop → upscale ×2 (Lanczos3 if h < 40 px) → grayscale → optional invert for light
    text → Otsu threshold. Each step can be toggled per use case.
  - Output is upper-cased, like AHK (`StringUpper`), before matching.
  - `--psm` and the language come from the use case. The language maps the client
    language to a Tesseract code (`english→eng`, `german→deu`, …). Missing traineddata
    produces a clear error, with the package name to install.
- An `OcrEngine` trait lets us swap in `leptess` (libtesseract, model kept loaded) later
  if latency becomes a problem.
- The **OCR debug view** (AHK: hold the debug key and the captured bitmap plus text is
  shown) is ported as an egui window.

### Vision checks (`eui-vision::checks`)
- Pixel checks: compare the RGB at N calibrated game-space points with a per-channel
  tolerance (`variation`, AHK default 0 for pixels and 15 for images).
- Template checks: `imageproc::template_matching::match_template` with
  `SumOfSquaredErrorsNormalized`, searched only inside the check's region. Threshold
  derived from AHK variation 15, roughly ≤ 0.02 normalized SSE (tunable constant, with
  unit tests on reference snips). Order of search: last coordinates → predefined region → full frame.
- All checks run on `Frame`s from `eui-capture` (game space).

## Consequences

- Runtime dependency on `tesseract` plus language packs, declared by packaging.
- OCR accuracy differs from WinRT. The use cases match against known strings with fuzzy
  matching (`strsim` Jaro-Winkler ≥ 0.9). Port `StrMatch` / `LLK_PatternMatch`
  semantics, adding a fuzzy fallback.
