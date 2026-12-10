//! Pure game-data parsing: Client.txt lines, item clipboard text, `data/**` loaders, Steam/Proton
//! discovery and the game's `production_Config.ini`. No platform or UI code.
//!
//! * [`log`]: `Client.txt` tailing and line parsing (port of `modules/client log.ahk`).
//! * [`item`]: item clipboard parser (port of the parsing part of `Omni_ItemInfo` / `Iteminfo`).
//! * [`db`]: lazy, cached loaders for the databases `DB_Load` builds (`modules/_functions.ahk`).
//! * [`gamefiles`]: Steam/Proton discovery and `production_Config.ini` (ADR-0009, `Init_client`).
//!
//! See docs/adr/0011-workspace-and-crate-layout.md for the layering rules.

pub mod db;
pub mod gamefiles;
pub mod item;
pub mod log;
mod text;
mod version;

pub use version::GameVersion;
