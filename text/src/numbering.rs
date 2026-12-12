// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! List numbering, read for showing and never authored, for `text:list-style` (rng:17558). The
//! model keeps a list as blocks with a depth; this derives the label a reader sees — `1.`, `2.a)`,
//! `(iv)`, the style's bullet — from the list styles, which list each item belongs to, and item
//! order. Never stored, so inserting an item renumbers the rest.
//!
//! As LibreOffice does it (measured, `doc/odt-format.md` §5c, fact 15): the level's prefix, the
//! numbers of the levels `text:display-levels` asks for each in its own format joined by `.`, then
//! the suffix; a `text:list-header` neither counts nor shows one; each top-level `text:list`
//! restarts unless it says `text:continue-numbering` or `text:continue-list`; `text:start-value`
//! on an item sets its number and on a level its first; a list naming no style shows no mark.
//!
//! Headings are numbered the same way by the document's `text:outline-style` (rng:17530,
//! [`crate::Document::outline_style`]) — `1`, `1.1`, `2.1.1` — counted level by level across the
//! document, an `is-list-header` heading neither counting nor showing one, and an empty format
//! showing nothing (§5c fact 20).

use std::collections::{BTreeMap, HashMap};

use crate::model::{BlockId, BlockKind, Document};

/// One `text:list-style`: what each level's items wear, by level from 1, and where its label
/// and text go.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListStyle {
    pub levels: BTreeMap<u32, Level>,
    pub indents: BTreeMap<u32, LevelIndent>,
    /// Each `text:list-level-style-image` level's picture, which a printer draws for its label.
    pub pictures: BTreeMap<u32, LevelPicture>,
    /// Each level's `text:style-name`: the character style its label is set in.
    pub labels: BTreeMap<u32, String>,
}

/// One level's `style:list-level-label-alignment` (rng:13281), verbatim: the paragraph's left
/// margin and first-line indent at this level, the tab stop after the label, and what follows the
/// label — `listtab`, `space` or `nothing`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelIndent {
    pub margin_left: Option<String>,
    pub text_indent: Option<String>,
    pub tab: Option<String>,
    pub followed_by: Option<String>,
    /// `fo:text-align` on `style:list-level-properties`: how the label sits at its place —
    /// `start`, `end` or `center` (`doc/odt-format.md` §5c fact 48).
    pub label_align: Option<String>,
    /// The level's place in the older `label-width-and-position` mode, where the fields above
    /// are all `None` and the paragraph's own margins stay in force (§5c fact 60).
    pub width_and_position: Option<WidthAndPosition>,
}

/// `text:space-before`, `text:min-label-width` and `text:min-label-distance` on
/// `style:list-level-properties` (rng:13238), verbatim.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WidthAndPosition {
    pub space_before: Option<String>,
    pub min_label_width: Option<String>,
    pub min_label_distance: Option<String>,
}

/// A picture bullet (`text:list-level-style-image`, rng:17675): its bytes, sniffed type, and
/// `fo:width` and `fo:height` from its `style:list-level-properties`, verbatim.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelPicture {
    pub mime: String,
    pub data: std::sync::Arc<Vec<u8>>,
    pub width: Option<String>,
    pub height: Option<String>,
}

/// One `text:list-level-style-*`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Level {
    /// `text:list-level-style-bullet` (and `-image`, drawn as a bullet): the character.
    Bullet(String),
    /// `text:list-level-style-number`.
    Number {
        /// `style:num-format` — `1`, `a`, `A`, `i`, `I`, or empty for no number at all.
        format: String,
        prefix: String,
        suffix: String,
        /// `text:display-levels`: how many levels' numbers the label shows, this one last.
        display: u32,
        /// `text:start-value`: the level's first number.
        start: u32,
        /// `loext:num-list-format`, LibreOffice's template for the whole label (`%1%.%2%.`), which
        /// Writer shows instead of prefix, numbers and suffix where a level has one
        /// (`doc/odt-format.md` §5c fact 21).
        template: Option<String>,
    },
}

/// Which list a list item's block belongs to, as read — what its label is derived from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ListMark {
    /// The list style in effect: the `text:list`'s own, or the nearest enclosing one's.
    pub style: Option<String>,
    /// Which numbering this item counts in: one per top-level `text:list`, shared by a list
    /// continuing another.
    pub chain: usize,
    /// The item's own `text:start-value`.
    pub start: Option<u32>,
    /// A `text:list-header`, which is not numbered.
    pub header: bool,
    /// Whether this is the item's first block; a second paragraph in one item has no label.
    pub first: bool,
    /// For a heading read inside a list, the list's depth: the list numbers it there, and the
    /// outline neither numbers nor counts it (`doc/odt-format.md` §5c fact 23).
    pub in_list: Option<u32>,
}

/// `n` in a `style:num-format`: arabic, lower or upper letters (`z` then `aa`), lower or upper
/// roman, or zero-padded to two to five digits (`001, 002, 003, ...`, `doc/odt-format.md`
/// §5c fact 81). Anything else is arabic; an empty format shows no number.
#[must_use]
pub fn number(n: u32, format: &str) -> String {
    if let Some(width) = (2..=5).find(|&w| format == padded_format(w)) {
        return format!("{n:0width$}");
    }
    match format {
        "" => String::new(),
        "a" => letters(n, b'a'),
        "A" => letters(n, b'A'),
        "i" => roman(n).to_lowercase(),
        "I" => roman(n),
        _ => n.to_string(),
    }
}

/// The format string that pads to `width` digits: `001, 002, 003, ...` for three.
fn padded_format(width: usize) -> String {
    let items: Vec<String> = (1..=3).map(|i| format!("{i:0width$}")).collect();
    format!("{}, ...", items.join(", "))
}

/// `a`…`z`, then `aa`…`zz`, as LibreOffice and Writer count letters.
fn letters(n: u32, base: u8) -> String {
    if n == 0 {
        return "0".to_owned();
    }
    let letter = char::from(base + ((n - 1) % 26) as u8);
    std::iter::repeat_n(letter, ((n - 1) / 26 + 1) as usize).collect()
}

fn roman(mut n: u32) -> String {
    if n == 0 || n >= 4000 {
        return n.to_string();
    }
    const TABLE: [(u32, &str); 13] = [
        (1000, "M"),
        (900, "CM"),
        (500, "D"),
        (400, "CD"),
        (100, "C"),
        (90, "XC"),
        (50, "L"),
        (40, "XL"),
        (10, "X"),
        (9, "IX"),
        (5, "V"),
        (4, "IV"),
        (1, "I"),
    ];
    let mut out = String::new();
    for (value, spelling) in TABLE {
        while n >= value {
            out.push_str(spelling);
            n -= value;
        }
    }
    out
}

/// A bullet as drawable: a symbol font's private-use code point (Word's U+F0B7 from Symbol) is no
/// glyph in other faces, so it is drawn as the plain bullet it stands for.
fn drawable(bullet: &str) -> String {
    match bullet.chars().next() {
        None => "\u{2022}".to_owned(),
        Some(c) if ('\u{e000}'..='\u{f8ff}').contains(&c) => "\u{2022}".to_owned(),
        Some(_) => bullet.to_owned(),
    }
}

/// Every list item's label among the first `upto` blocks, by index. Empty for a header or an
/// item's second paragraph; `None` for a block that is not a list item, or whose list states no
/// style, where a shell draws its own bullet (`crate::paint::bullet`). An item added by editing
/// takes the [`ListMark`] of the item before it at its depth, so Enter in a numbered list numbers
/// the new item.
#[must_use]
pub fn labels(doc: &Document, upto: usize) -> Vec<Option<String>> {
    let mut out = Vec::with_capacity(upto.min(doc.blocks.len()));
    // Per chain, the current number of each level from 1 (`None` where none has been seen).
    let mut counters: HashMap<usize, Vec<Option<u32>>> = HashMap::new();
    let mut previous: Vec<Option<ListMark>> = Vec::new();
    // The outline's own counters, one per heading level from 1.
    let mut outline: Vec<Option<u32>> = Vec::new();
    for block in doc.blocks.iter().take(upto) {
        if let BlockKind::Heading { level } = block.kind {
            previous.clear();
            let mark = doc.list_marks.get(&block.id);
            if let Some(mark) = mark.filter(|mark| mark.in_list.is_some()) {
                let style = mark.style.as_deref().and_then(|s| doc.list_styles.get(s));
                out.push(match style {
                    Some(_) if mark.header || !mark.first => Some(String::new()),
                    Some(style) => {
                        let level = mark.in_list.unwrap_or(1).max(1) as usize;
                        let chain = counters.entry(mark.chain).or_default();
                        Some(count(style, chain, level, Some(mark)))
                    }
                    None => Some(String::new()),
                });
                continue;
            }
            out.push(match &doc.outline_style {
                Some(_) if mark.is_some_and(|mark| mark.header) => Some(String::new()),
                Some(style) => {
                    let label = count(style, &mut outline, level.max(1) as usize, mark);
                    Some(label).filter(|label| !label.is_empty())
                }
                None => None,
            });
            continue;
        }
        let BlockKind::ListItem { depth } = block.kind else {
            previous.clear();
            out.push(None);
            continue;
        };
        let level = depth.max(1) as usize;
        let mark = match doc.list_marks.get(&block.id) {
            Some(mark) => mark.clone(),
            None => {
                if let Some(before) = previous.get(level - 1).cloned().flatten() {
                    ListMark {
                        start: None,
                        header: false,
                        first: true,
                        ..before
                    }
                } else {
                    out.push(None);
                    continue;
                }
            }
        };
        previous.resize(level, None);
        previous[level - 1] = Some(mark.clone());
        if mark.header || !mark.first {
            out.push(Some(String::new()));
            continue;
        }
        let Some(style) = mark.style.as_deref().and_then(|s| doc.list_styles.get(s)) else {
            out.push(None);
            continue;
        };
        let chain = counters.entry(mark.chain).or_default();
        out.push(Some(count(style, chain, level, Some(&mark))));
    }
    out
}

/// Count one item at `level` in `chain` — its own `start`, else one past the last at its level,
/// else the level's first — and return its label. Every deeper level restarts.
fn count(
    style: &ListStyle,
    chain: &mut Vec<Option<u32>>,
    level: usize,
    mark: Option<&ListMark>,
) -> String {
    let start_of = |level: usize| match style.levels.get(&(level as u32)) {
        Some(Level::Number { start, .. }) => *start,
        _ => 1,
    };
    chain.resize(level, None);
    chain[level - 1] = Some(match (mark.and_then(|mark| mark.start), chain[level - 1]) {
        (Some(start), _) => start,
        (None, Some(n)) => n + 1,
        (None, None) => start_of(level),
    });
    // A level shown above this one that no item opened counts as its first number.
    for (i, slot) in chain.iter_mut().enumerate().take(level - 1) {
        slot.get_or_insert(start_of(i + 1));
    }
    let label = compose(style, chain, level);
    chain.truncate(level);
    label
}

/// The label of an item at `level`, its own and the levels above it counted in `chain`.
fn compose(style: &ListStyle, chain: &[Option<u32>], level: usize) -> String {
    match style.levels.get(&(level as u32)) {
        Some(Level::Bullet(bullet)) => drawable(bullet),
        Some(Level::Number {
            template: Some(template),
            ..
        }) => fill(template, |l| {
            let format = match style.levels.get(&(l as u32)) {
                Some(Level::Number { format, .. }) => format.as_str(),
                _ => "1",
            };
            match chain.get(l - 1).copied().flatten() {
                Some(n) => number(n, format),
                None => String::new(),
            }
        }),
        Some(Level::Number {
            prefix,
            suffix,
            display,
            ..
        }) => {
            let first = level.saturating_sub((*display).max(1) as usize - 1).max(1);
            let numbers: Vec<String> = (first..=level)
                .map(|l| {
                    let format = match style.levels.get(&(l as u32)) {
                        Some(Level::Number { format, .. }) => format.as_str(),
                        _ => "1",
                    };
                    number(chain[l - 1].unwrap_or(1), format)
                })
                .filter(|n| !n.is_empty())
                .collect();
            format!("{prefix}{}{suffix}", numbers.join("."))
        }
        None => drawable(""),
    }
}

/// A template's text before its first `%N%` and after its last.
pub(crate) fn template_affixes(template: &str) -> (String, String) {
    let placeholder = |at: usize| {
        let rest = template.get(at + 1..)?;
        let digits = rest.find(|c: char| !c.is_ascii_digit())?;
        (digits > 0 && rest[digits..].starts_with('%')).then_some(at + 1 + digits + 1)
    };
    let marks: Vec<(usize, usize)> = template
        .match_indices('%')
        .filter_map(|(at, _)| Some((at, placeholder(at)?)))
        .collect();
    match (marks.first(), marks.last()) {
        (Some(&(first, _)), Some(&(_, end))) => {
            (template[..first].to_owned(), template[end..].to_owned())
        }
        _ => (template.to_owned(), String::new()),
    }
}

/// `loext:num-list-format`'s template with every `%N%` replaced by `level(N)`; anything else, a
/// stray `%` included, kept.
fn fill(template: &str, level: impl Fn(usize) -> String) -> String {
    let mut out = String::new();
    let mut rest = template;
    while let Some(at) = rest.find('%') {
        out.push_str(&rest[..at]);
        let after = &rest[at + 1..];
        let digits = after.len() - after.trim_start_matches(|c: char| c.is_ascii_digit()).len();
        match (
            after[..digits].parse::<usize>(),
            after[digits..].starts_with('%'),
        ) {
            (Ok(n), true) if (1..=10).contains(&n) => {
                out.push_str(&level(n));
                rest = &after[digits + 1..];
            }
            _ => {
                out.push('%');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The marks of a document's list items, for the reader — a block id to the list it is in.
pub type Marks = HashMap<BlockId, ListMark>;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_in_every_format_odf_names() {
        assert_eq!(number(4, "1"), "4");
        assert_eq!(number(2, "a"), "b");
        assert_eq!(number(27, "a"), "aa");
        assert_eq!(number(28, "A"), "BB");
        assert_eq!(number(4, "I"), "IV");
        assert_eq!(number(1994, "i"), "mcmxciv");
        assert_eq!(number(9, "001, 002, 003, ..."), "009");
        assert_eq!(
            number(1000, "001, 002, 003, ..."),
            "1000",
            "past the width, nothing is cut"
        );
        assert_eq!(number(9, "0001, 0002, 0003, ..."), "0009");
        assert_eq!(number(9, "00001, 00002, 00003, ..."), "00009");
        assert_eq!(number(9, "01, 02, 03, ..."), "09");
        assert_eq!(number(100, "01, 02, 03, ..."), "100");
        assert_eq!(number(9, "1, 2, 3, ..."), "9", "nothing to pad");
        assert_eq!(number(3, ""), "");
        assert_eq!(
            template_affixes("Chapter %1%.%2%:"),
            ("Chapter ".into(), ":".into())
        );
        assert_eq!(template_affixes("%1%."), (String::new(), ".".into()));
        assert_eq!(template_affixes("100%"), ("100%".into(), String::new()));
        assert_eq!(number(3, "1st"), "3", "an unknown format is arabic");
    }

    /// `doc/odt-format.md` §5c fact 21, each case as Writer showed it.
    #[test]
    fn a_label_template_fills_every_level_it_names() {
        let level = |n: usize| ["I", "A", "1", "a", "1", "", "i"][n - 1].to_owned();
        assert_eq!(fill("%1%.%2%.", level), "I.A.");
        assert_eq!(fill("[%1%-%3%] x", level), "[I-1] x");
        assert_eq!(fill("%4%%4%", level), "aa");
        assert_eq!(fill("no number", level), "no number");
        assert_eq!(fill("%6%.", level), ".");
        assert_eq!(fill("%5%/%7%", level), "1/i");
        assert_eq!(fill("100% %x% %1", level), "100% %x% %1");
    }

    #[test]
    fn a_symbol_fonts_bullet_is_drawn_as_a_bullet() {
        assert_eq!(drawable("\u{f0b7}"), "\u{2022}");
        assert_eq!(drawable("–"), "–");
    }
}
