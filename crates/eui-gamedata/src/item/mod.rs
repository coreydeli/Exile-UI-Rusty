//! Item clipboard text parser (port of the parsing part of `Omni_ItemInfo` in modules/omni-key.ahk and
//! `Iteminfo(2)` in modules/item-checker.ahk).
//!
//! [`ParsedItem::parse`] understands the text copied with `Ctrl+C` / `Ctrl+Alt+C` from either game.
//! Features that need more than the common fields keep matching on [`ParsedItem::lines`].

mod parse;

pub use parse::{ItemParseError, ParsedItem, Rarity, poedb_kind};
