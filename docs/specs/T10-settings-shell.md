# T10 — Settings menu shell + General, Hotkeys, Screen-checks pages

- Branch: `feature/T10-settings-shell` (stacked on T08/T09 if unmerged)
- Crates touched: `crates/eui-features` (`settings_menu/`), `crates/eui-app` (wiring)
- Depends on: T08, T09
- AHK reference: `modules/settings menu.ahk`: `Settings_menu`, `Settings_menu2`,
  `Settings_menuClose`, `Settings_general/2`, `Settings_hotkeys/2`, `Settings_screenchecks/2`,
  `Settings_ScreenChecks*`, `Settings_client/2`, `Settings_news`, `Settings_donations` (link only).

## Deliverables
- Settings window (egui `Window` inside the overlay, keyboard focus on demand) with the
  left section list exactly as AHK (sections appear only for features that are
  enabled/available for the current PoE version) and the right page content.
  Position and size are persisted.
- `SettingsPage` registry: each feature's `settings_ui()` contributes a page later.
  Feature toggles (`settings.features.*`) are in General.
- Pages implemented in this task: **General** (language, font offset, kill-timeout,
  feature toggles, character name, update-check toggle → GitHub releases of this fork),
  **Hotkeys** (omni-key, omni-key 2, C-rebound, move-key, emergency key, tab replacement,
  menu-widget key. Key capture widget: press a key → `HotkeySpec`), **Client** (game
  paths from discovery with manual override via FileChooser, black-bar compensation,
  input injector selection, capture mode), **Screen checks** (list with status, recalibrate
  buttons, snipping tool, "test" button showing the check result live).
- Help tooltips from `help tooltips.json` on every control, as in AHK.

## Acceptance criteria
- [ ] Opening via tray / menu widget / long-ESC works. Changes persist across restarts.
- [ ] Hotkey change takes effect without restart.
- [ ] Screen-check calibration round-trip works live (owner steps).
