//! Implementation of the item clipboard parser.

use eui_i18n::{I18n, strutil};

use crate::GameVersion;
use crate::db::ItemBases;

/// Errors from [`ParsedItem::parse`].
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ItemParseError {
    /// The clipboard is empty.
    #[error("clipboard is empty")]
    Empty,
    /// The text has neither an `Item Class:` nor a `Rarity:` line, so it is not an item.
    #[error("clipboard text does not look like an item")]
    NotAnItem,
}

/// The rarity line of an item (`Rarity: X`), matched against the `items_*` translations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Rarity {
    /// Normal (white) item.
    Normal,
    /// Magic (blue) item.
    Magic,
    /// Rare (yellow) item.
    Rare,
    /// Unique (orange) item.
    Unique,
    /// Currency-like items (`Rarity: Currency`).
    Currency,
    /// Skill / support / spirit gems (`Rarity: Gem`).
    Gem,
    /// Anything else (`Divination Card`, `Quest Item`, ...), as written in the text.
    Other(String),
}

/// PoE2 item classes that poe.db knows (`vars.omnikey.poedb`): `1` = generic, `2` = armour pieces that
/// scale with attributes. `class` is the English item-class name.
pub fn poedb_kind(class: &str) -> Option<u8> {
    const TABLE: &[(&str, u8)] = &[
        ("Claws", 1),
        ("Daggers", 1),
        ("Wands", 1),
        ("One Hand Swords", 1),
        ("One Hand Axes", 1),
        ("One Hand Maces", 1),
        ("Sceptres", 1),
        ("Spears", 1),
        ("Flails", 1),
        ("Bows", 1),
        ("Staves", 1),
        ("Two Hand Swords", 1),
        ("Two Hand Axes", 1),
        ("Two Hand Maces", 1),
        ("Quarterstaves", 1),
        ("Crossbows", 1),
        ("Traps", 1),
        ("Talismans", 1),
        ("Amulets", 1),
        ("Rings", 1),
        ("Belts", 1),
        ("Gloves", 2),
        ("Boots", 2),
        ("Body Armours", 2),
        ("Helmets", 2),
        ("Quivers", 1),
        ("Foci", 1),
        ("Shields", 2),
        ("Bucklers", 1),
        ("Jewels", 1),
        ("Life Flasks", 1),
        ("Mana Flasks", 1),
        ("Charms", 1),
    ];
    TABLE
        .iter()
        .find(|(k, _)| k.eq_ignore_ascii_case(class))
        .map(|(_, v)| *v)
}

/// An item as the clipboard describes it.
///
/// Field names follow the AHK `vars.omnikey.item` keys in the docs of each field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ParsedItem {
    /// The clipboard text exactly as given.
    pub raw: String,
    /// Cleaned text (CRLF normalised, ` (unmet)`, `maelström` and ` — Unscalable Value` removed) the
    /// parser works on, as one string with `\n` line breaks.
    pub text: String,
    /// The text split on `--------` separator lines.
    pub sections: Vec<Vec<String>>,
    /// `item.class`: the English item class (`Body Armours`), possibly derived from the base database
    /// or the language files on non-English clients.
    pub item_class: Option<String>,
    /// `item.class_copy`: the class exactly as written in the `Item Class:` line.
    pub class_copy: Option<String>,
    /// PoE2 non-English clients: the localised class before translation (`item.class_loc`).
    pub class_loc: Option<String>,
    /// `item.rarity` text.
    pub rarity_text: Option<String>,
    /// Classified rarity.
    pub rarity: Option<Rarity>,
    /// `item.name` (`superior`, `exceptional` and `synthesised` removed).
    pub name: String,
    /// `item.itembase`: the base type (empty if it could not be determined).
    pub base: String,
    /// `item.name_copy` (English clients only: same as `name`).
    pub name_copy: Option<String>,
    /// `item.itembase_copy` (English clients only: same as `base`).
    pub base_copy: Option<String>,
    /// `item.lvl_req`: required character level (the AHK value is a zero-padded string).
    pub lvl_req: Option<u8>,
    /// `item.str`: strength requirement.
    pub str: Option<u16>,
    /// `item.dex`: dexterity requirement.
    pub dex: Option<u16>,
    /// `item.int`: intelligence requirement.
    pub int: Option<u16>,
    /// `item.ilvl`: item level (mercenary level for mercenary warrants).
    pub ilvl: Option<u16>,
    /// `item.sockets`: number of sockets.
    pub sockets: Option<u8>,
    /// `item.tier`: map / waystone tier.
    pub map_tier: Option<u8>,
    /// `item.stack`: current stack size.
    pub stack: Option<u32>,
    /// `item.cluster_enchant`: the enchant line of a cluster jewel.
    pub cluster_enchant: Option<String>,
    /// `item.attributes`: `_str`, `_dex`, `_int` combinations the base scales with (needs
    /// [`ItemBases`], see [`ParsedItem::parse_with_bases`]).
    pub attributes: String,
    /// `item.quality` in percent.
    pub quality: Option<u32>,
    /// Item shows `Corrupted`.
    pub corrupted: bool,
    /// Item shows `Mirrored`.
    pub mirrored: bool,
    /// `item.unid`: item shows `Unidentified`.
    pub unidentified: bool,
    /// Item shows `Unmodifiable`.
    pub unmodifiable: bool,
    /// Text of the `Note:` line (`~b/o 5 chaos`), if the item is priced.
    pub note: Option<String>,
}

fn is_digit_char(c: char) -> bool {
    c.is_ascii_digit()
}

fn leading_number(s: &str) -> Option<u32> {
    let d: String = s.trim().chars().take_while(|c| is_digit_char(*c)).collect();
    d.parse().ok()
}

fn all_digits(s: &str) -> Option<u32> {
    let d: String = s.chars().filter(|c| is_digit_char(*c)).collect();
    d.parse().ok()
}

fn trim_spaces(s: &str) -> &str {
    s.trim_matches(' ')
}

impl ParsedItem {
    /// Parses clipboard text without the item-bases database.
    ///
    /// The base type is taken from the header; if it is missing (normal/magic/unidentified items) it is
    /// derived as far as possible without the database. Use [`ParsedItem::parse_with_bases`] for the
    /// full `Omni_ItemInfo` behaviour (attributes, base lookup, localised classes).
    pub fn parse(clipboard: &str, i18n: &I18n, version: GameVersion) -> Result<ParsedItem, ItemParseError> {
        Self::parse_inner(clipboard, i18n, version, None)
    }

    /// Parses clipboard text with the item-bases database (see [`ParsedItem::parse`]).
    ///
    /// Port of `Iteminfo(2)` followed by `Omni_ItemInfo()`.
    pub fn parse_with_bases(
        clipboard: &str,
        i18n: &I18n,
        version: GameVersion,
        bases: &ItemBases,
    ) -> Result<ParsedItem, ItemParseError> {
        Self::parse_inner(clipboard, i18n, version, Some(bases))
    }

    /// Lines of the cleaned text (no `\r`).
    pub fn lines(&self) -> impl Iterator<Item = &str> {
        self.text.split('\n')
    }

    /// The price part of a `Note: ~b/o 5 chaos` / `~price 5 chaos` line (`5 chaos`).
    pub fn price_text(&self) -> Option<&str> {
        let note = self.note.as_deref()?;
        let lower = note.to_ascii_lowercase();
        ["~b/o ", "~price "]
            .iter()
            .find_map(|tag| lower.strip_prefix(tag).map(|_| note[tag.len()..].trim()))
    }

    fn parse_inner(
        clipboard: &str,
        i18n: &I18n,
        version: GameVersion,
        bases: Option<&ItemBases>,
    ) -> Result<ParsedItem, ItemParseError> {
        if clipboard.trim().is_empty() {
            return Err(ItemParseError::Empty);
        }
        let mut item = ParsedItem {
            raw: clipboard.to_owned(),
            ..ParsedItem::default()
        };

        // --- Iteminfo(2): clean the text ---------------------------------------------------------
        let mut text = clipboard.replace("\r\n", "\n").replace('\r', "\n");
        let unequippable = i18n.tr("items_unequippable");
        text = strutil::replace_ci(&text, &format!("{unequippable}\n--------\n"), "", 0);
        text = strutil::replace_ci(&text, " (unmet)", "", 0);
        text = strutil::replace_ci(&text, "maelström", "maelstrom", 0);
        text = strutil::replace_ci(&text, &format!(" — {}", i18n.tr("items_unscalable")), "", 0);
        let text = text.trim_end_matches('\n').to_owned();
        item.text.clone_from(&text);

        let lines: Vec<&str> = text.split('\n').collect();
        item.sections = split_sections(&lines);

        let merc = i18n.tr("items_merc_warrant").into_owned();
        let class_label = i18n.tr("items_class").into_owned();
        let rarity_label = i18n.tr("items_rarity").into_owned();

        // --- header: class, rarity, name, base ----------------------------------------------------
        let mut class: Option<String> = None;
        let mut rarity_text: Option<String> = None;
        let mut name = String::new();
        let mut base = String::new();
        for (i, line) in lines.iter().enumerate() {
            let idx = i + 1;
            let name_is_merc = strutil::eq_ci(&name, &merc);
            if (line.contains("---") && !name_is_merc) || (name_is_merc && idx == 6) {
                break;
            }
            if line.contains(class_label.as_str()) {
                class = Some(strutil::replace_ci(line, &format!("{class_label} "), "", 0));
            }
            if line.contains(rarity_label.as_str()) {
                rarity_text = Some(strutil::replace_ci(line, &format!("{rarity_label} "), "", 0));
            }
            if idx == 3 || (class.is_none() && idx == 2) {
                name = ["exceptional ", "superior ", "synthesised "]
                    .iter()
                    .fold((*line).to_owned(), |acc, w| strutil::replace_ci(&acc, w, "", 0));
            }
            if idx == 4 || (class.is_none() && idx == 3) {
                base = strutil::replace_ci(line, "synthesised ", "", 0);
            }
            if idx == 5 && strutil::eq_ci(&name, &merc) {
                name = (*line).to_owned();
                base = merc.clone();
            }
        }
        if class.is_none() && rarity_text.is_none() {
            return Err(ItemParseError::NotAnItem);
        }
        item.class_copy.clone_from(&class);
        let mut name = trim_spaces(&name).to_owned();
        let mut base = trim_spaces(&base).to_owned();
        let english = i18n.is_english_client();

        let unidentified_label = i18n.tr("items_unidentified");
        item.unidentified = lines
            .iter()
            .any(|l| strutil::eq_ci(l.trim(), &unidentified_label));
        item.corrupted = has_line(&lines, &i18n.tr("items_corrupted"), true);
        item.mirrored = has_line(&lines, &i18n.tr("items_mirrored"), true);
        item.unmodifiable = has_line(&lines, &i18n.tr("items_unmodifiable"), true);

        item.quality = parse_quality(&item.text, i18n);

        // --- base type fallback -------------------------------------------------------------------
        let rarity = rarity_text.as_deref().map(|r| classify_rarity(r, i18n));
        if base.is_empty() {
            let waystone = i18n.tr("items_waystone");
            if item.unidentified || rarity == Some(Rarity::Normal) {
                base.clone_from(&name);
            } else if english && rarity == Some(Rarity::Magic) {
                base = magic_base(&lines, &name);
            } else if version.is_poe2() && strutil::contains(&name, &waystone, false) {
                base = waystone.into_owned();
            } else if let Some(found) = bases.and_then(|b| b.base_in_name(&name)) {
                base = found.to_owned();
            }
        }
        let waystone = i18n.tr("items_waystone");
        if waystone != "0000" && strutil::contains(&base, &waystone, false) {
            base = waystone.into_owned();
        }

        if english {
            item.name_copy = Some(name.clone());
            item.base_copy = Some(base.clone());
        }

        // --- class post-processing ------------------------------------------------------------------
        if let Some(b) = bases
            && !version.is_poe2()
            && !english
            && !base.is_empty()
        {
            class = b.class_of_base(&base).map(str::to_owned);
        }
        if version.is_poe2()
            && !english
            && let Some(c) = class.clone()
        {
            item.class_loc = Some(c.clone());
            for (key, parts) in i18n.with_prefix("items_class_") {
                if parts.iter().any(|p| strutil::eq_ci(p, &c)) {
                    class = Some(key.trim_start_matches("items_class_").to_owned());
                    break;
                }
            }
        }
        // classes that are not in the database (heist items) are resolved through the language file
        if let Some(copy) = item.class_copy.as_deref() {
            for (key, parts) in i18n.with_prefix("items_heist") {
                if parts.iter().any(|p| strutil::eq_ci(p, copy)) {
                    class = Some(strutil::title_case(key.trim_start_matches("items_")));
                }
            }
        }
        if strutil::contains(&name, "cluster jewel", false)
            || strutil::contains(&base, "cluster jewel", false)
        {
            class = Some("Cluster Jewels".to_owned());
        }

        // --- Omni_ItemInfo: attributes ------------------------------------------------------------------
        if let Some(b) = bases {
            if !version.is_poe2() && !base.is_empty() {
                item.attributes = b.attributes(class.as_deref().unwrap_or(""), &base);
            } else if version.is_poe2()
                && let Some(c) = class.as_deref()
                && poedb_kind(c) == Some(2)
            {
                item.attributes = b.attributes(c, &base);
            }
        }

        // --- Omni_ItemInfo: line scan ---------------------------------------------------------------------
        scan_lines(
            &mut item,
            &lines,
            i18n,
            version,
            class.as_deref(),
            &base,
            &mut name,
        );

        item.rarity_text = rarity_text;
        item.rarity = rarity;
        item.item_class = class;
        item.name = name;
        item.base = base;
        Ok(item)
    }
}

fn has_line(lines: &[&str], label: &str, case_sensitive: bool) -> bool {
    if label == "0000" {
        return false;
    }
    lines.iter().any(|l| {
        let l = l.trim();
        if case_sensitive {
            l == label
        } else {
            strutil::eq_ci(l, label)
        }
    })
}

fn split_sections(lines: &[&str]) -> Vec<Vec<String>> {
    let mut sections = vec![Vec::new()];
    for line in lines {
        if line.trim() == "--------" {
            sections.push(Vec::new());
        } else if let Some(last) = sections.last_mut() {
            last.push((*line).to_owned());
        }
    }
    sections
}

fn classify_rarity(text: &str, i18n: &I18n) -> Rarity {
    let is = |key: &str| strutil::eq_ci(text.trim(), &i18n.tr(key)) && i18n.tr(key) != "0000";
    if is("items_normal") {
        Rarity::Normal
    } else if is("items_magic") {
        Rarity::Magic
    } else if is("items_rare") {
        Rarity::Rare
    } else if is("items_unique") {
        Rarity::Unique
    } else if is("items_currency") {
        Rarity::Currency
    } else if i18n
        .parts_of("items_gem")
        .iter()
        .any(|g| strutil::eq_ci(text.trim(), g))
    {
        Rarity::Gem
    } else {
        Rarity::Other(text.trim().to_owned())
    }
}

/// `Quality: +20%` or `Quality (Elemental Damage): +14%`.
fn parse_quality(text: &str, i18n: &I18n) -> Option<u32> {
    let q1 = format!("{} +", i18n.tr("items_quality"));
    if let Some((_, end)) = strutil::find_ci(text, &q1) {
        let rest = &text[end..];
        return leading_number(rest.split('%').next().unwrap_or(rest));
    }
    let q2 = i18n.tr("items_quality2");
    if let Some((start, _)) = strutil::find_ci(text, &q2) {
        let rest = &text[start..];
        let rest = rest.split_once('+').map_or("", |(_, r)| r);
        return leading_number(rest.split('%').next().unwrap_or(rest));
    }
    None
}

/// English magic items: strip the prefix/suffix names (from the advanced-description lines) off the name.
fn magic_base(lines: &[&str], name: &str) -> String {
    let (mut prefix, mut suffix) = (String::new(), String::new());
    for line in lines {
        if !is_affix_header(line) {
            continue;
        }
        let quoted = line.split('"').nth(1).unwrap_or("");
        if strutil::contains(line, "Prefix", false) {
            prefix = format!("{quoted} ");
        } else if strutil::contains(line, "Suffix", false) {
            suffix = format!(" {quoted}");
        }
    }
    strutil::replace_ci(&strutil::replace_ci(name, &prefix, "", 0), &suffix, "", 0)
}

/// `RegExMatch(line, "i)\{\s(master.crafted.|fractured.)*(prefix|suffix)")` without regex.
fn is_affix_header(line: &str) -> bool {
    let lower = line.to_ascii_lowercase();
    let mut from = 0;
    while let Some(i) = lower[from..].find('{') {
        let at = from + i;
        from = at + 1;
        let mut rest = &lower[at + 1..];
        match rest.chars().next() {
            Some(c) if c.is_whitespace() => rest = &rest[c.len_utf8()..],
            _ => continue,
        }
        loop {
            if let Some(r) = rest.strip_prefix("master")
                && let Some(r) = skip_one(r)
                && let Some(r) = r.strip_prefix("crafted")
                && let Some(r) = skip_one(r)
            {
                rest = r;
            } else if let Some(r) = rest.strip_prefix("fractured")
                && let Some(r) = skip_one(r)
            {
                rest = r;
            } else {
                break;
            }
        }
        if rest.starts_with("prefix") || rest.starts_with("suffix") {
            return true;
        }
    }
    false
}

fn skip_one(s: &str) -> Option<&str> {
    let mut it = s.chars();
    it.next()?;
    Some(it.as_str())
}

fn scan_lines(
    item: &mut ParsedItem,
    lines: &[&str],
    i18n: &I18n,
    version: GameVersion,
    class: Option<&str>,
    base: &str,
    name: &mut String,
) {
    let level_label = i18n.tr("items_level").into_owned();
    let ilevel_label = i18n.tr("items_ilevel").into_owned();
    let merc = i18n.tr("items_merc_warrant").into_owned();
    let merc_build = i18n.tr("items_merc_build").into_owned();
    let merc_level = i18n.tr("items_merc_level").into_owned();
    let cluster = i18n.tr("mods_cluster_passive").into_owned();
    let sockets_label = i18n.tr("items_sockets").into_owned();
    let tier_label = i18n.tr("items_maptier").into_owned();
    let stack_label = i18n.tr("items_stack").into_owned();
    let waystone = i18n.tr("items_waystone").into_owned();
    let is_merc = strutil::eq_ci(base, &merc);
    let no_sockets = class.is_some_and(|c| strutil::contains("rings,belts,amulets", c, false));

    for raw_line in lines {
        let line = raw_line.trim_matches([' ', '\r']);
        if line.contains(level_label.as_str()) && !strutil::contains(line, &ilevel_label, false) {
            let v = strutil::replace_ci(strutil::after_colon(line), " (unmet)", "", 0);
            if let Some(n) = leading_number(&v).and_then(|n| u8::try_from(n).ok()) {
                item.lvl_req = Some(n);
            }
        }
        for (key, slot) in [
            ("items_str", &mut item.str),
            ("items_dex", &mut item.dex),
            ("items_int", &mut item.int),
        ] {
            if i18n.parts_of(key).iter().any(|p| line.contains(p.as_str())) {
                let v = strutil::replace_ci(
                    &strutil::replace_ci(strutil::after_colon(line), " (augmented)", "", 0),
                    " (unmet)",
                    "",
                    0,
                );
                if let Some(n) = leading_number(&v).and_then(|n| u16::try_from(n).ok()) {
                    *slot = Some(n);
                }
            }
        }
        if is_merc {
            if strutil::contains(line, &merc_build, false) {
                name.push_str(&format!(" ({})", strutil::after_colon(line)));
            } else if strutil::contains(line, &merc_level, false) {
                item.ilvl = leading_number(strutil::after_colon(line)).and_then(|n| u16::try_from(n).ok());
            }
        }
        if strutil::contains(line, &ilevel_label, false) {
            item.ilvl = leading_number(strutil::after_colon(line)).and_then(|n| u16::try_from(n).ok());
        }
        if strutil::contains(line, &cluster, false) {
            let skipped: String = line.chars().skip(cluster.chars().count() + 1).collect();
            let v = strutil::replace_ci(&skipped.replace('+', ""), " (enchant)", "", 0);
            item.cluster_enchant = Some(v);
        }
        if !no_sockets && strutil::contains(line, &sockets_label, false) {
            let v: String = strutil::after_colon(line)
                .chars()
                .filter(|c| *c != ' ' && *c != '-')
                .collect();
            item.sockets = u8::try_from(v.chars().count()).ok();
        }
        if strutil::contains(line, &tier_label, false)
            || (version.is_poe2() && strutil::contains(line, &format!("{waystone} Tier:"), false))
        {
            item.map_tier = leading_number(strutil::after_colon(line)).and_then(|n| u8::try_from(n).ok());
        }
        if strutil::contains(line, &stack_label, false) {
            let v = strutil::after_colon(line);
            let before_slash = v.split('/').next().unwrap_or(v);
            item.stack = all_digits(before_slash);
        }
        if let Some(rest) = line
            .get(..5)
            .filter(|p| p.eq_ignore_ascii_case("note:"))
            .map(|_| &line[5..])
        {
            item.note = Some(rest.trim().to_owned());
        }
        if let Some(rest) = line
            .get(..9)
            .filter(|p| p.eq_ignore_ascii_case("requires:"))
            .map(|_| &line[9..])
        {
            parse_requires(item, rest, i18n);
        }
    }
}

/// PoE2 single-line requirements: `Requires: Level 65, 93 (augmented) Str, 54 Dex`.
fn parse_requires(item: &mut ParsedItem, rest: &str, i18n: &I18n) {
    let word = |key: &str| -> Vec<String> {
        i18n.parts_of(key)
            .iter()
            .map(|p| p.trim_end_matches(':').trim().to_lowercase())
            .collect()
    };
    let (strs, dexs, ints) = (word("items_str"), word("items_dex"), word("items_int"));
    let level = i18n.tr("items_level").trim_end_matches(':').to_lowercase();
    for token in rest.split(',') {
        let token = strutil::replace_ci(
            &strutil::replace_ci(token, " (augmented)", "", 0),
            " (unmet)",
            "",
            0,
        );
        let lower = token.trim().to_lowercase();
        let Some(n) = all_digits(&lower) else { continue };
        let label = lower.chars().filter(|c| !c.is_ascii_digit()).collect::<String>();
        let label = label.trim();
        if label == level {
            item.lvl_req = u8::try_from(n).ok();
        } else if strs.iter().any(|w| w == label) {
            item.str = u16::try_from(n).ok();
        } else if dexs.iter().any(|w| w == label) {
            item.dex = u16::try_from(n).ok();
        } else if ints.iter().any(|w| w == label) {
            item.int = u16::try_from(n).ok();
        }
    }
}
