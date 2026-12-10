//! Localisation: `UI.txt` / `client.txt` loader and translation lookup (port of `modules/languages.ahk`).
//!
//! * [`LangFile`] parses one language file with the exact `Lang_Load` rules.
//! * [`I18n`] layers the UI language, the English fallback and the client-language overlay and
//!   offers `Lang_Trans` / `Lang_Match` / `Lang_Trim` equivalents.
//! * [`strutil`] holds the AHK-flavoured string helpers (case-insensitive `InStr`/`StrReplace`)
//!   that other crates need to stay faithful to the original behaviour.
//!
//! See docs/adr/0011-workspace-and-crate-layout.md for the layering rules.

mod i18n;
mod langfile;
pub mod strutil;

pub use i18n::{I18n, I18nError, available_languages};
pub use langfile::{LangFile, ParseWarning};
