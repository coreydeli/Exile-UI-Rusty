//! `Client.txt` line parser. Ports of `Log_Parse` and `Log_CharacterInfo` (modules/client log.ahk).

use eui_i18n::{I18n, strutil};

use crate::GameVersion;

/// Level and class reported for a character (`Log_CharacterInfo`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterInfo {
    /// Character name, when the line names it (level-up lines do, `/whois` replies do not).
    pub name: Option<String>,
    /// Character level.
    pub level: u32,
    /// Lowercased class or ascendancy.
    pub class: String,
}

/// A structured event extracted from one `Client.txt` line.
///
/// Lines that features match on their own (kills, deaths, dialogue, notifications) are *not*
/// events: use [`LogLineView`] and [`I18n::matches`] for those.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LogEvent {
    /// `Generating level N area "ID" with seed S`: the player zoned into a new area instance.
    AreaGenerated {
        /// `YYYY/MM/DD HH:MM:SS` timestamp of the line.
        date_time: String,
        /// Internal area id (`areaID`), e.g. `MapAlpineRidge`, `1_1_town`, `g1_town`.
        area_id: String,
        /// Instance seed (kept as text).
        seed: String,
        /// Monster level of the area.
        area_level: u32,
        /// Map tier as AHK computes it: `level - 67` (PoE1) or `level - 64` (PoE2), zero-padded to two
        /// digits; for areas below tier 1 the plain level text.
        area_tier: String,
        /// Act number, from the act-tracker area database or (PoE2) the `gN_` id prefix.
        act: Option<u8>,
    },
    /// The client (re)connected: AHK stores `areaID := "login"`.
    Login,
    /// PoE1 `Set Source [Name]` line: the display name of the current area (lowercased).
    AreaName(String),
    /// A character level-up or `/whois` reply.
    CharacterLevel {
        /// Character name (level-up lines only).
        name: Option<String>,
        /// Character level.
        level: u32,
        /// Lowercased class or ascendancy.
        class: String,
    },
    /// A chat message (`[INFO Client N] #Name: text`).
    ChatLine {
        /// Channel prefix: `#` global, `$` trade, `%` party, `&` guild, `@From` / `@To` whispers,
        /// empty for local chat.
        channel: String,
        /// Sender (or whisper partner) name, without any guild tag.
        name: String,
        /// Message text.
        text: String,
    },
}

/// Resolves an area id to its act.
pub type ActLookup<'a> = dyn Fn(&str) -> Option<u8> + 'a;

/// Extra information the parser can use. All fields are optional.
#[derive(Default, Clone, Copy)]
pub struct LogContext<'a> {
    /// The active character's name (`settings.general.character`). Level-up lines of other characters are
    /// ignored when set; `/whois` replies are only recognised when it is set.
    pub character: Option<&'a str>,
    /// Resolves an area id to its act through the act-tracker areas database
    /// (e.g. `|id| db.leveltracker(&i18n).ok()?.act_of(id)`).
    pub act_of: Option<&'a ActLookup<'a>>,
}

/// A line split into the pieces features commonly need.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LogLineView<'a> {
    /// `YYYY/MM/DD HH:MM:SS` (the first two space-separated tokens).
    pub date_time: &'a str,
    /// The line without `\r` and without the language's full stop at both ends (AHK's `StrSplit`
    /// omit characters), ready for `I18n::matches`.
    pub raw: &'a str,
    /// Text after the first `]` (the `[INFO Client 123]` tag), left-trimmed.
    pub after_bracket: &'a str,
}

impl<'a> LogLineView<'a> {
    /// Splits `line`. The full stop is `system_fullstop` of the loaded language.
    pub fn new(line: &'a str, i18n: &I18n) -> LogLineView<'a> {
        let fullstop = i18n.tr("system_fullstop");
        let raw = trim_line(line, &fullstop);
        let date_time = nth_space(raw, 2).map_or(raw, |i| &raw[..i]);
        let after_bracket = raw.split_once(']').map_or("", |(_, rest)| rest.trim_start());
        LogLineView {
            date_time,
            raw,
            after_bracket,
        }
    }
}

/// `StrSplit(..., "`n", "`r" fullstop)`: trims `\r` and the full-stop characters at both ends.
fn trim_line<'a>(line: &'a str, fullstop: &str) -> &'a str {
    let fs = if fullstop == "0000" { "." } else { fullstop };
    line.trim_matches(|c: char| c == '\r' || fs.contains(c))
}

/// Byte index of the `n`-th space in `s`.
fn nth_space(s: &str, n: usize) -> Option<usize> {
    s.match_indices(' ').nth(n - 1).map(|(i, _)| i)
}

/// Parses one line. Shorthand for [`parse_line_with`] with an empty [`LogContext`].
pub fn parse_line(line: &str, i18n: &I18n, version: GameVersion) -> Option<LogEvent> {
    parse_line_with(line, i18n, version, &LogContext::default())
}

/// Port of the per-line logic of `Log_Parse`: returns the structured event of a line, if it has one.
///
/// Order of checks: area generation, login, PoE1 area name, character level, chat.
pub fn parse_line_with(
    line: &str,
    i18n: &I18n,
    version: GameVersion,
    ctx: &LogContext<'_>,
) -> Option<LogEvent> {
    let view = LogLineView::new(line, i18n);
    let raw = view.raw;
    if raw.is_empty() {
        return None;
    }

    if raw.contains("Generating level ") {
        return parse_area_generated(&view, version, ctx);
    }
    if (strutil::contains(raw, " connected to ", false) && strutil::contains(raw, ".login.", false))
        || raw.contains("*****")
    {
        return Some(LogEvent::Login);
    }
    if !version.is_poe2()
        && let Some(name) = parse_set_source(raw, &i18n.tr("log_act"))
    {
        return Some(LogEvent::AreaName(name));
    }
    let info = match ctx.character {
        Some(c) if !c.is_empty() => {
            if strutil::contains(raw, c, false) {
                character_info(raw, i18n, Some(c), false)
            } else {
                None
            }
        }
        _ => character_info(raw, i18n, None, true),
    };
    if let Some(info) = info {
        return Some(LogEvent::CharacterLevel {
            name: info.name,
            level: info.level,
            class: info.class,
        });
    }
    parse_chat(&view)
}

fn parse_area_generated(
    view: &LogLineView<'_>,
    version: GameVersion,
    ctx: &LogContext<'_>,
) -> Option<LogEvent> {
    let raw = view.raw;
    let (a_start, a_end) = strutil::find_ci(raw, "area \"")?;
    let after_area = &raw[a_end..];
    let mut area_id = after_area[..after_area.find('"')?].to_owned();
    let seed = match strutil::find_ci(raw, "with seed ") {
        Some((_, e)) => raw[e..].to_owned(),
        None => raw.to_owned(),
    };
    if area_id == "c_g2_9_2_" || area_id == "c_g3_16_" {
        // bugged PoE2 area ids carry a stray trailing underscore
        area_id.pop();
    }
    let (_, l_end) = strutil::find_ci(raw, "level ")?;
    let level_text = raw.get(l_end..a_start)?.trim();
    let area_level: u32 = level_text.parse().ok()?;
    let date_time = view.date_time.to_owned();

    let mut act = ctx.act_of.and_then(|f| f(&area_id));
    if act.is_none() && version.is_poe2() {
        act = poe2_act_from_id(&area_id);
    }

    let offset = if version.is_poe2() { 64 } else { 67 };
    let area_tier = match area_level.checked_sub(offset).filter(|t| *t > 0) {
        Some(t) => format!("{t:02}"),
        None => level_text.to_owned(),
    };
    Some(LogEvent::AreaGenerated {
        date_time,
        area_id,
        seed,
        area_level,
        area_tier,
        act,
    })
}

/// PoE2 fallback: ids like `g2_town` carry the act in their second character
/// (`RegexMatch(areaID, "i)^g\d_")` then `SubStr(areaID, 2, 1)`).
fn poe2_act_from_id(area_id: &str) -> Option<u8> {
    let b = area_id.as_bytes();
    if b.len() >= 3 && b[0].eq_ignore_ascii_case(&b'g') && b[1].is_ascii_digit() && b[2] == b'_' {
        Some(b[1] - b'0')
    } else {
        None
    }
}

/// PoE1: `RegExMatch(line, "i)set.source.\[(?!\(|<log_act>.\d)")` then the text after the last `[`.
fn parse_set_source(raw: &str, act_word: &str) -> Option<String> {
    let lower = raw.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let mut matched = false;
    let mut from = 0;
    while let Some(i) = lower[from..].find("set") {
        let at = from + i;
        from = at + 1;
        // set <any> source <any> [
        let rest = &bytes[at + 3..];
        if rest.len() < 1 + 6 + 1 + 1 {
            continue;
        }
        if &rest[1..7] != b"source" || rest[8] != b'[' {
            continue;
        }
        let Some(after) = lower.get(at + 3 + 9..) else {
            continue;
        };
        let act_lc = act_word.to_lowercase();
        let acts_follow = after.strip_prefix(act_lc.as_str()).is_some_and(|r| {
            let mut it = r.chars();
            it.next().is_some() && it.next().is_some_and(|c| c.is_ascii_digit())
        });
        if after.starts_with('(') || acts_follow {
            continue;
        }
        matched = true;
        break;
    }
    if !matched {
        return None;
    }
    let tail = &raw[raw.rfind('[')?..];
    Some(tail.trim_matches([' ', '[', ']', '\r', '\n']).to_lowercase())
}

/// Chat lines: `[INFO Client N] <channel><guild tag> Name: text`.
fn parse_chat(view: &LogLineView<'_>) -> Option<LogEvent> {
    if !strutil::contains(view.raw, "[info", false) {
        return None;
    }
    let after = view.after_bracket;
    if after.starts_with(':') {
        return None;
    }
    let (head, text) = after.split_once(':')?;
    let mut rest = head;
    let mut channel = String::new();
    if let Some(r) = rest.strip_prefix("@From ") {
        channel.push_str("@From");
        rest = r;
    } else if let Some(r) = rest.strip_prefix("@To ") {
        channel.push_str("@To");
        rest = r;
    } else if let Some(c) = rest.chars().next().filter(|c| "#$%&".contains(*c)) {
        channel.push(c);
        rest = &rest[c.len_utf8()..];
    }
    if rest.starts_with('<')
        && let Some(end) = rest.find('>')
    {
        rest = rest[end + 1..].trim_start();
    }
    let name = rest.trim();
    if name.is_empty()
        || name.chars().count() > 23
        || name
            .chars()
            .any(|c| c.is_whitespace() || ".@#%&$[]()<>/\\\"".contains(c))
    {
        return None;
    }
    Some(LogEvent::ChatLine {
        channel,
        name: name.to_owned(),
        text: text.trim_start().to_owned(),
    })
}

/// Port of `Log_CharacterInfo(line, any_character)`.
///
/// * Level-up (`log_level` parts all present): level from the digits after the closing parenthesis,
///   class between the parentheses (lowercased), name before the opening parenthesis. Accepted for
///   `character` (when the line names them) or any character if `any_character`.
/// * `/whois` reply (`log_whois` parts all present, and `character` followed by `log_whois.1`): level
///   after `log_whois.1`, class from `log_whois_class` (digits removed, lowercased).
///
/// Level and class must both be found.
///
/// Deviation from AHK: digits inside the *name* (e.g. `Foo2`) no longer leak into the level.
pub fn character_info(
    line: &str,
    i18n: &I18n,
    character: Option<&str>,
    any_character: bool,
) -> Option<CharacterInfo> {
    let paren_open = i18n.tr("system_parenthesis");
    let paren_close = i18n.tr_n("system_parenthesis", 2);
    let character = character.filter(|c| !c.is_empty());

    if i18n.matches(line, "log_level") {
        let parse = line.rsplit_once(':').map_or("", |(_, p)| p);
        let level_zone = parse.split_once(&*paren_close).map_or(parse, |(_, after)| after);
        let level = digits(level_zone).parse::<u32>().ok()?;
        let accepted = any_character
            || character.is_some_and(|c| {
                strutil::contains(line, &format!("{c} {paren_open}"), false)
                    || strutil::contains(line, &format!("{c}{paren_open}"), false)
            });
        if !accepted {
            return None;
        }
        let (_, open_end) = strutil::find_ci(line, &paren_open)?;
        let class_part = &line[open_end..];
        let class = class_part.split(&*paren_close).next()?.to_lowercase();
        let name = parse
            .split(&*paren_open)
            .next()
            .map(|n| n.trim_matches(' ').to_owned());
        return (!class.is_empty()).then_some(CharacterInfo { name, level, class });
    }

    if i18n.matches(line, "log_whois") {
        let name = character?;
        let whois = i18n.parts_of("log_whois");
        let first = whois.first()?;
        if !whois_name_matches(line, name, first) {
            return None;
        }
        let parse = line.rsplit_once(':').map_or("", |(_, p)| p);
        let level_zone = match strutil::find_ci(parse, first) {
            Some((_, e)) => &parse[e..],
            None => parse,
        };
        let level = digits_first_run(level_zone).parse::<u32>().ok()?;
        let class_parts = i18n.parts_of("log_whois_class");
        let (cp1, cp2) = (class_parts.first()?, class_parts.get(1)?);
        let (cs, _) = strutil::find_ci(parse, cp1)?;
        let mut class0 = &parse[cs..];
        if let Some((e, _)) = strutil::find_ci(class0, cp2) {
            class0 = &class0[..e];
        }
        let class0 = strutil::replace_ci(class0, cp1, "", 0);
        let mut class: String = class0
            .chars()
            .filter(|c| *c == ' ' || !c.is_ascii_digit())
            .collect();
        while class.contains("  ") {
            class = class.replace("  ", " ");
        }
        let class = class.trim_matches(' ').to_lowercase();
        return (!class.is_empty()).then_some(CharacterInfo {
            name: None,
            level,
            class,
        });
    }
    None
}

/// `RegExMatch(line, "i)" character "(\s){0,1}" log_whois.1)` without regex.
fn whois_name_matches(line: &str, character: &str, whois_first: &str) -> bool {
    let mut search = line;
    while let Some((_, end)) = strutil::find_ci(search, character) {
        let after = &search[end..];
        let mut candidates = vec![after];
        let mut chars = after.chars();
        if chars.next().is_some_and(char::is_whitespace) {
            candidates.push(chars.as_str());
        }
        if candidates.iter().any(|c| {
            c.get(..whois_first.len())
                .is_some_and(|s| strutil::eq_ci(s, whois_first))
        }) {
            return true;
        }
        let step = search[..end].chars().next().map_or(1, char::len_utf8);
        search = &search[step..];
    }
    false
}

fn digits(s: &str) -> String {
    s.chars().filter(char::is_ascii_digit).collect()
}

/// Digits of the first run only (`level .= digit` until a non-digit follows).
fn digits_first_run(s: &str) -> String {
    s.chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect()
}

/// Port of the state `Log_Parse` accumulates in `vars.log`.
///
/// Feed events in file order with [`LogState::apply`].
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LogState {
    /// `areaID` (`login` after a reconnect).
    pub area_id: String,
    /// `areaname` (PoE1 `Set Source`, cleared when a new area is generated).
    pub area_name: String,
    /// `areaseed`.
    pub area_seed: String,
    /// `arealevel`.
    pub area_level: Option<u32>,
    /// `areatier`.
    pub area_tier: String,
    /// `act`.
    pub act: Option<u8>,
    /// `date_time` of the last generated area.
    pub date_time: String,
    /// Character level (0 = unknown).
    pub level: u32,
    /// Lowercased character class.
    pub character_class: String,
    /// Last character name seen on a level-up line.
    pub character: String,
}

impl LogState {
    /// Folds one event into the state.
    pub fn apply(&mut self, event: &LogEvent) {
        match event {
            LogEvent::AreaGenerated {
                date_time,
                area_id,
                seed,
                area_level,
                area_tier,
                act,
            } => {
                self.area_id.clone_from(area_id);
                self.area_name.clear();
                self.area_seed.clone_from(seed);
                self.area_level = Some(*area_level);
                self.area_tier.clone_from(area_tier);
                self.act = *act;
                self.date_time.clone_from(date_time);
            }
            LogEvent::Login => self.area_id = "login".to_owned(),
            LogEvent::AreaName(n) => self.area_name.clone_from(n),
            LogEvent::CharacterLevel { name, level, class } => {
                self.level = *level;
                self.character_class.clone_from(class);
                if let Some(n) = name {
                    self.character.clone_from(n);
                }
            }
            LogEvent::ChatLine { .. } => {}
        }
    }

    /// Parses `lines` in order and applies every event.
    pub fn apply_lines<'a>(
        &mut self,
        lines: impl IntoIterator<Item = &'a str>,
        i18n: &I18n,
        version: GameVersion,
        ctx: &LogContext<'_>,
    ) {
        for line in lines {
            if let Some(ev) = parse_line_with(line, i18n, version, ctx) {
                self.apply(&ev);
            }
        }
    }
}
