# ADR-0009: Configuration in TOML under XDG dirs; game file discovery inside Proton prefixes

- Status: Accepted
- Date: 2026-12-10

## Context

AHK stores settings in ~30 `.ini` files under `ini\` (PoE1) and `ini 2\` (PoE2), and
writes them constantly (504 `IniWrite`). It also reads the game's
`production_Config.ini` (Documents\My Games\Path of Exile[ 2]\) to detect the window
mode, and reads `Client.txt` from the game install directory.

## Decision

### Our files (`eui-core::paths`, `directories` crate, qualifier `org`, app `exile-ui-rusty`)
| Purpose | Location |
|---|---|
| Settings | `$XDG_CONFIG_HOME/exile-ui-rusty/{common,poe1,poe2}/<module>.toml` |
| Runtime state (window positions, restore tokens, timers) | `$XDG_STATE_HOME/exile-ui-rusty/{poe1,poe2}/state.toml` |
| User data (calibration snips, cheat sheets, map-tracker logs, exports) | `$XDG_DATA_HOME/exile-ui-rusty/{poe1,poe2}/…` |
| Caches (poe.ninja prices, leagues) | `$XDG_CACHE_HOME/exile-ui-rusty/…` |
| Logs | `$XDG_STATE_HOME/exile-ui-rusty/log/exile-ui.log` (rolling, `tracing-appender`) |
| Bundled read-only assets (`data/`, `img/`) | `$EUI_ASSETS` → `<exe_dir>/../share/exile-ui-rusty` → `/usr/share/exile-ui-rusty` → repo root (dev) |

- **One serde struct per module** (`#[serde(default)]` everywhere, unknown keys
  ignored), with a `Default` that reproduces the AHK defaults (`!Blank(check := ini.x) ? check : <default>`).
- Field names are snake_case Rust names. Each field carries a `///` doc comment giving
  the original AHK ini section/key, e.g. `/// ini: hotkeys.ini [hotkeys] omni-hotkey`.
  The legacy importer depends on this.
- Writes are **debounced** (250 ms) and **atomic** (write tmp + rename), done by a
  `ConfigStore` actor. Feature code calls `store.update::<HotkeySettings>(|s| s.omnikey = …)`.
- `poe1` and `poe2` profiles are separate, like `ini\` and `ini 2\`. `common` holds the
  settings AHK keeps in `ini\config.ini` regardless of version.
- **Legacy import** (`exile-ui --import-ahk <path to Exile-UI folder>`): reads the AHK
  `ini*/` folders with `rust-ini`, maps known keys and reports unknown ones. This is a
  later, low-priority task (T-IMPORT).

### Game file discovery (`eui-core::gamefiles`)
1. Steam roots: `~/.local/share/Steam`, `~/.steam/steam`, Flatpak
   `~/.var/app/com.valvesoftware.Steam/.local/share/Steam`. Parse
   `steamapps/libraryfolders.vdf` (`keyvalues-parser`) to find all libraries.
2. App IDs: PoE1 `238960`, PoE2 `2694490`.
   - Install dir: `<lib>/steamapps/common/Path of Exile[ 2]/`
   - **Client log**: `<install>/logs/Client.txt` (also accept `LatestClient.txt` if present; newest mtime wins).
   - **Prefix**: `<lib>/steamapps/compatdata/<appid>/pfx/`
   - **Documents**: `<pfx>/drive_c/users/steamuser/Documents/My Games/Path of Exile[ 2]/`
     (holds `production_Config.ini` / `poe2_production_Config.ini` and loot filters).
3. Non-Steam (Lutris/Heroic/standalone): the user sets `game_dir` and `documents_dir`
   in settings, chosen through the portal FileChooser. The process cmdline of the
   tracked window (ADR-0005) gives a hint: `/proc/<pid>/cwd` and the `WINEPREFIX` env from `/proc/<pid>/environ`.
4. `production_Config.ini` parsing follows `Init_client()`. If
   `[DISPLAY] fullscreen=true` (exclusive), show the same error. Read
   `borderless_windowed_fullscreen`, and also `language` (client language,
   used for `data/<lang>/client.txt`).

## Consequences

- Settings are human-readable and diffable.
- Each feature port must define its settings struct with AHK provenance comments. Reviewers check this.
