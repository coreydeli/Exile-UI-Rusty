# T06 — `eui-ui`: Exile-UI widget kit on egui (port of `modules/GUI.ahk`)

- Branch: `feature/T06-ui-kit` (stack on T04 if unmerged)
- Crates touched: `crates/eui-ui`, `tools/eui-probe` (`ui-gallery`)
- ADRs: 0004, 0010
- Depends on: T01, T02 (i18n), T04 (for `GameSpace`, demo only)

## Goal
Reusable widgets that reproduce the **look and interaction** of the AHK GUI helpers,
so feature ports become mostly layout code. First read `modules/GUI.ahk` in full
(1.6k lines) and the README screenshots under `img/readme/`.

## Widgets (each = Rust fn/struct + gallery entry + AHK provenance)
| Rust | AHK reference | Notes |
|---|---|---|
| `Theme` | `LLK_FontDefault`, `LLK_FontDimensions`, `LLK_FontSizeGet`, `data/Resolutions.ini [font]` | Font size per client height (`720p→10 … 2160p→20`), user offset `settings.general.font_offset`. Colours: black panel, white/gray text, lime/red/yellow/aqua accents. Borders as in screenshots. |
| `Panel` | `Gui_BackgroundPanel`, `Gui_BackgroundWindow` | Rounded corners, border, translucency (AHK `WinSet Trans`) |
| `label_button` | `Gui_Label` | Clickable text cell with border/colour states |
| `tooltip` / `toast` | `LLK_ToolTip`, `ToolTip_Mouse` | Duration, colour, position (cursor / explicit / centered), name-based replacement |
| `help_tooltip` | `Gui_HelpToolTip` + `data/<lang>/help tooltips.json` | Hover any registered widget → help text panel |
| `dropdown` | `Gui_DropDownList` | Overlay list, ESC closes |
| `slider` | `Gui_Slider` | Integer slider with format |
| `hold_button` | `LLK_Progress` | Hold-to-confirm progress bar (destructive actions) |
| `rgb_picker` | `RGB_Picker`, `RGB_*` helpers | Palette + hex input |
| `msg_box` | `Gui_MsgBox` | Modal-in-overlay with choices; returns choice via `UiAction` |
| `radial_menu` | `Gui_RadialMenu`, `Gui_RadialMenu2` | Chat-wheel style selection, long-press variants |
| `menu_widget` | `Gui_MenuWidget` | The small always-available menu button / settings entry |
| `graph` | `Gui_CreateGraph`, `Exchange_CandleGraph` (layout only) | Line/candle mini-graphs drawn with egui painter |
| `ImageCache` | `LLK_ImageCache` | Load PNG/JPG/BMP from assets/data dirs → egui `TextureHandle`, LRU by bytes (64 MB default), resize option |
| `drag_handle` | `LLK_Drag`, `Gui_CheckBounds` | Draggable panel with bounds clamp to game area; reports final pos via `UiAction` for persistence |
| `panel_dimensions` | `LLK_PanelDimensions` | Text measurement helper (egui `Fonts::layout`) |
| `animate` | `Gui_Animate` | Fade in/out helper |

## Rules
- Widgets take data and `&mut egui::Ui` (or `&egui::Context` + `GameSpace` for
  floating panels). They return `Response`s or `Option<Action>`. No global state,
  except the `ImageCache` handle passed in.
- Colours and sizes only through `Theme`. No literals in feature code.

## Probe
`eui-probe ui-gallery`: an overlay (T04 host) showing every widget with sample data,
switchable between font sizes for 1080p, 1440p and 2160p.

## Acceptance criteria
- [ ] Every widget in the table is implemented and in the gallery.
- [ ] Unit tests for pure logic (font table, bounds clamp, colour conversions,
      `RGB_Middle/Max` ports, LRU eviction).
- [ ] Side-by-side screenshots in the PR (gallery vs. README images) for panel, tooltip
      and radial menu, taken by the owner, or marked "pending owner screenshot".
