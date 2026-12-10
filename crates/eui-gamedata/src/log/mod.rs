//! `Client.txt` handling (port of `modules/client log.ahk`): a polling tailer, the start-up scan,
//! the line parser and the area display names.
//!
//! The parser is stateless per line: [`parse_line`] turns a line into a [`LogEvent`] and
//! [`LogState`] folds events the way `Log_Parse` fills `vars.log`. Features that match raw text
//! (kills, deaths, dialogue, notifications) use [`LogLineView`] together with [`eui_i18n::I18n::matches`].

mod area_name;
mod parse;
mod tailer;

pub use area_name::display_area_name;
pub use parse::{
    ActLookup, CharacterInfo, LogContext, LogEvent, LogLineView, LogState, character_info, parse_line,
    parse_line_with,
};
pub use tailer::{InitialScan, LogTailer, SeekStart, initial_scan};
