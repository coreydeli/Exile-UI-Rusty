//! Locating the game on Linux and reading its configuration (ADR-0009, "Game file discovery").
//!
//! * [`discover`] finds Steam installs of PoE1/PoE2 (native Steam, `~/.steam/steam`, Flatpak), their
//!   `Client.txt`, Proton prefix and the Documents folder that holds `production_Config.ini`.
//! * [`GameConfig`] parses `production_Config.ini` like `Init_client()` (`Exile UI.ahk`).

mod config;
mod discover;

pub use config::{GameConfig, GameConfigError};
pub use discover::{GameInstall, POE1_APP_ID, POE2_APP_ID, discover};
