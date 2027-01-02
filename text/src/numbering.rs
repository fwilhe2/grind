// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! List numbering, for `text:list-style` (rng:17558). The model keeps a list as blocks with a
//! depth and whether they are numbered; this derives the label a reader sees — `1.`, `2.a)`,
//! `(iv)`, the style's bullet — from the list styles, which list each item belongs to, and item
//! order. Never stored, so inserting an item renumbers the rest. An item in no list of the file's,
//! or turned from bullets to numbers or back, wears one of two styles of this suite's own
//! (`ours`), which the writer declares.
//!
//! As LibreOffice does it (measured, `doc/odt-format.md` §5c, fact 15): the level's prefix, the
//! numbers of the levels `text:display-levels` asks for each in its own format joined by `.`, then
//! the suffix; a `text:list-header` neither counts nor shows one; each top-level `text:list`
//! restarts unless it says `text:continue-numbering` or `text:continue-list`, and each nested one
//! always (fact 87); `text:start-value` on an item sets its number and on a level its first; a
//! list naming no style shows no mark.
//!
//! Headings are numbered the same way by the document's `text:outline-style` (rng:17530,
//! [`crate::Document::outline_style`]) — `1`, `1.1`, `2.1.1` — counted level by level across the
//! document, an `is-list-header` heading neither counting nor showing one, and an empty format
//! showing nothing (§5c fact 20).

use std::collections::{BTreeMap, HashMap};
use std::sync::LazyLock;

use crate::model::{Block, BlockId, BlockKind, Cell, Document};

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

impl ListStyle {
    /// Whether an item at `level` is numbered, rather than wearing a bullet or nothing.
    pub(crate) fn numbers(&self, level: u32) -> bool {
        matches!(self.levels.get(&level), Some(Level::Number { format, .. }) if !format.is_empty())
    }

    /// Give every level the file left out the one LibreOffice does: a plain `1.` where its own new
    /// list has it (`doc/odt-format.md` §5c fact 88).
    pub(crate) fn complete(&mut self) {
        let default = ours(true).1;
        for (&level, label) in &default.levels {
            if let std::collections::btree_map::Entry::Vacant(missing) = self.levels.entry(level) {
                missing.insert(label.clone());
                if let Some(indent) = default.indents.get(&level) {
                    self.indents.insert(level, indent.clone());
                }
            }
        }
    }

    /// The number the first item at `level` takes.
    pub(crate) fn start(&self, level: u32) -> u32 {
        match self.levels.get(&level) {
            Some(Level::Number { start, .. }) => *start,
            _ => 1,
        }
    }
}

/// The names the lists this suite makes are written under, bulleted and numbered.
pub(crate) const BULLETS: &str = "Lgrind1";
pub(crate) const NUMBERS: &str = "Lgrind2";

/// The style a list made here wears: LibreOffice's own new list, a quarter inch further in per
/// level and every level `1.` (`doc/odt-format.md` §5c fact 86), or the bullets of
/// [`crate::paint::bullet`].
pub(crate) fn ours(numbered: bool) -> (&'static str, &'static ListStyle) {
    static STYLES: LazyLock<[ListStyle; 2]> = LazyLock::new(|| {
        [false, true].map(|numbered| {
            let mut style = ListStyle::default();
            for level in 1..=10u32 {
                let margin = format!("{:.3}cm", 0.635 * f64::from(level + 1));
                style.indents.insert(
                    level,
                    LevelIndent {
                        margin_left: Some(margin.clone()),
                        text_indent: Some("-0.635cm".to_owned()),
                        tab: Some(margin),
                        followed_by: Some("listtab".to_owned()),
                        ..LevelIndent::default()
                    },
                );
                let label = if numbered {
                    Level::Number {
                        format: "1".to_owned(),
                        prefix: String::new(),
                        suffix: ".".to_owned(),
                        display: 1,
                        start: 1,
                        template: None,
                    }
                } else {
                    Level::Bullet(crate::paint::bullet(level).to_owned())
                };
                style.levels.insert(level, label);
            }
            style
        })
    });
    let name = if numbered { NUMBERS } else { BULLETS };
    (name, &STYLES[usize::from(numbered)])
}

/// The style called `name`: the document's, or one of [`ours`].
pub(crate) fn named<'a>(doc: &'a Document, name: &str) -> Option<&'a ListStyle> {
    doc.list_styles.get(name).or_else(|| match name {
        BULLETS => Some(ours(false).1),
        NUMBERS => Some(ours(true).1),
        _ => None,
    })
}

/// Whether the style called `name` numbers its items at `level`; a list naming none does not.
pub(crate) fn numbers(doc: &Document, name: Option<&str>, level: u32) -> bool {
    name.and_then(|name| named(doc, name))
        .is_some_and(|style| style.numbers(level))
}

/// Whether `block` still wears what the list it was read in gives it: `false` for an item turned
/// from bullets to numbers or back, and for one no file had. A heading read inside a list does
/// while it stays a heading.
pub(crate) fn as_read(doc: &Document, block: &Block) -> bool {
    match (&block.kind, doc.list_marks.get(&block.id)) {
        (BlockKind::ListItem { depth, numbered }, Some(mark)) => {
            numbers(doc, mark.style.as_deref(), *depth) == *numbered
        }
        (BlockKind::Heading { .. }, Some(mark)) => mark.in_list.is_some(),
        _ => false,
    }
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
/// `fo:width`, `fo:height`, `style:vertical-pos` and `style:vertical-rel` from its
/// `style:list-level-properties`, verbatim.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct LevelPicture {
    pub mime: String,
    pub data: std::sync::Arc<Vec<u8>>,
    pub width: Option<String>,
    pub height: Option<String>,
    pub vertical_pos: Option<String>,
    pub vertical_rel: Option<String>,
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
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ListMark {
    /// The list style in effect: the `text:list`'s own, or the nearest enclosing one's.
    pub style: Option<String>,
    /// Which numbering this item counts in: one per top-level `text:list`, from 1, shared by a
    /// list continuing another; 0 for an item no file had in a list.
    pub chain: usize,
    /// The item's own `text:start-value`.
    pub start: Option<u32>,
    /// A `text:list-header`, which is not numbered.
    pub header: bool,
    /// Whether this is the item's first block; a second paragraph in one item has no label.
    pub first: bool,
    /// How deep in lists it was read; an item moved since is its own, whatever `first` says.
    pub depth: u32,
    /// Whether a nested `text:list` opened between the block before and this one: its numbering
    /// starts over, whatever the list beside it counted (`doc/odt-format.md` §5c fact 87).
    pub nested: bool,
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

/// What a block wears in front of it, and where that comes from.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Place {
    /// The label; empty for a header or an item's second paragraph, `None` for a block that has
    /// none or whose list states no style, where a shell draws its own bullet.
    pub label: Option<String>,
    /// The list style the label comes from and the level in it; `None` outside a list, where a
    /// heading's is the outline's.
    pub style: Option<(String, u32)>,
    /// The number a numbered item counts as.
    pub number: Option<u32>,
    /// Which numbering an item counts in: items in different ones are in different lists.
    pub chain: usize,
}

/// One level of the list a block is in: the style its items wear, which numbering they count in,
/// and whether that numbers them.
#[derive(Clone)]
struct Open {
    style: Option<String>,
    chain: usize,
    numbered: bool,
    /// Opened for an item deeper still, and with none of its own yet.
    empty: bool,
    /// Opened that way again, after items of its own that it counts on from.
    reopened: bool,
}

/// Every block's [`Place`] among the first `upto`. An item the file had, unless turned from bullets
/// to numbers or back, takes the list it was read in; any other continues the list it is in at its
/// depth, nests in the one around it, or starts one — the lists the writer makes of them
/// (`odf::write`), so what is shown is what is saved.
pub(crate) fn places(doc: &Document, upto: usize) -> Vec<Place> {
    let mut out = Vec::with_capacity(upto.min(doc.blocks.len()));
    // Per chain, the current number of each level from 1 (`None` where none has been seen).
    let mut counters: HashMap<usize, Vec<Option<u32>>> = HashMap::new();
    let mut open: Vec<Option<Open>> = Vec::new();
    // The chains of lists made here, counted down from where no file's reaches.
    let mut made = usize::MAX;
    // The outline's own counters, one per heading level from 1.
    let mut outline: Vec<Option<u32>> = Vec::new();
    // How deep the block before was read, as an item of the file's: only two of those are in two
    // lists of it.
    let mut before = 0;
    let mut cell: Option<&Cell> = None;
    for block in doc.blocks.iter().take(upto) {
        // A list does not reach from one table cell into the next.
        if !Cell::same(cell, block.cell.as_ref()) {
            open.clear();
        }
        cell = block.cell.as_ref();
        let mark = doc.list_marks.get(&block.id);
        let (depth, numbered) = match block.kind {
            BlockKind::ListItem { depth, numbered } => (depth.max(1), numbered),
            BlockKind::Heading { level } => {
                open.clear();
                out.push(heading(doc, level, mark, &mut counters, &mut outline));
                continue;
            }
            BlockKind::Paragraph => {
                open.clear();
                out.push(Place::default());
                continue;
            }
        };
        let level = depth as usize;
        open.resize(level, None);
        let read = mark.filter(|_| as_read(doc, block));
        // An item of a list of the file's own continues and nests in none but that.
        if let Some(mark) = read {
            for list in &mut open[..level] {
                list.take_if(|list| list.chain != mark.chain);
            }
        }
        // The other kind of list stood here: it ends, and this one counts from the start.
        let sibling = open[level - 1].clone();
        let switched = sibling.as_ref().is_some_and(|sibling| {
            sibling.numbered != numbered && !(sibling.reopened && read.is_some())
        });
        let around = open[..level - 1].iter().rev().flatten().next().cloned();
        let (style, chain) = if let Some(mark) = read {
            (mark.style.clone(), mark.chain)
        } else if let Some(sibling) = sibling.clone().filter(|_| !switched) {
            (sibling.style, sibling.chain)
        } else {
            let style = match &around {
                Some(list) if numbers(doc, list.style.as_deref(), depth) == numbered => {
                    list.style.clone()
                }
                _ => Some(ours(numbered).0.to_owned()),
            };
            // Turned to the other kind, it is still where it was in the file, and so are the lists
            // nested in it.
            let chain = match (&around, mark) {
                (Some(list), _) => list.chain,
                (None, Some(mark)) if mark.chain != 0 => mark.chain,
                (None, _) => {
                    made -= 1;
                    made
                }
            };
            (style, chain)
        };
        // The levels between wear what the list around them does, or this one.
        let between = around.map_or_else(|| style.clone(), |list| list.style);
        let (here, above) = open.split_last_mut().expect("open holds `level` levels");
        let counted = counters.get(&chain);
        for (n, slot) in (1..).zip(above) {
            slot.get_or_insert_with(|| Open {
                reopened: counted
                    .and_then(|levels| *levels.get(n as usize - 1)?)
                    .is_some(),
                style: between.clone(),
                chain,
                numbered: numbers(doc, between.as_deref(), n),
                empty: true,
            });
        }
        *here = Some(Open {
            style: style.clone(),
            chain,
            numbered,
            empty: false,
            reopened: false,
        });
        let place = |label: Option<String>, number: Option<u32>| Place {
            label,
            style: style.clone().map(|style| (style, depth)),
            number,
            chain,
        };
        let silent = mark.is_some_and(|mark| {
            mark.header || !(mark.first || switched || sibling.is_none() || mark.depth != depth)
        });
        if silent {
            out.push(place(Some(String::new()), None));
            continue;
        }
        let Some(wears) = style.as_deref().and_then(|name| named(doc, name)) else {
            out.push(place(None, None));
            continue;
        };
        let chain = counters.entry(chain).or_default();
        // Straight after an item beside it, or the list was opened for an item deeper still.
        let nested = read.is_some_and(|mark| mark.nested && before >= mark.depth)
            && sibling.is_some_and(|sibling| !sibling.empty);
        before = read.map_or(0, |mark| mark.depth);
        if switched || nested && level > 1 {
            chain.truncate(level - 1);
        }
        let label = count(wears, chain, level, mark.and_then(|mark| mark.start));
        let number = chain.last().copied().flatten().filter(|_| numbered);
        out.push(place(Some(label), number));
    }
    out
}

/// A heading's place: in the list it was read in, or in the outline.
fn heading(
    doc: &Document,
    level: u32,
    mark: Option<&ListMark>,
    counters: &mut HashMap<usize, Vec<Option<u32>>>,
    outline: &mut Vec<Option<u32>>,
) -> Place {
    let start = mark.and_then(|mark| mark.start);
    if let Some((mark, depth)) = mark.and_then(|mark| Some((mark, mark.in_list?))) {
        let style = mark.style.as_deref().and_then(|name| named(doc, name));
        let label = match style {
            Some(style) if !mark.header && mark.first => {
                let chain = counters.entry(mark.chain).or_default();
                count(style, chain, depth.max(1) as usize, start)
            }
            _ => String::new(),
        };
        return Place {
            label: Some(label),
            // Named even when the list names none, or the outline would place it.
            style: Some((mark.style.clone().unwrap_or_default(), depth)),
            number: None,
            chain: mark.chain,
        };
    }
    let label = match &doc.outline_style {
        Some(_) if mark.is_some_and(|mark| mark.header) => Some(String::new()),
        Some(style) => {
            Some(count(style, outline, level.max(1) as usize, start)).filter(|l| !l.is_empty())
        }
        None => None,
    };
    Place {
        label,
        ..Place::default()
    }
}

/// Count one item at `level` in `chain` — its own `start`, else one past the last at its level,
/// else the level's first — and return its label. Every deeper level restarts.
fn count(
    style: &ListStyle,
    chain: &mut Vec<Option<u32>>,
    level: usize,
    start: Option<u32>,
) -> String {
    let start_of = |level: usize| style.start(level as u32);
    chain.resize(level, None);
    chain[level - 1] = Some(match (start, chain[level - 1]) {
        (Some(start), _) => start,
        (None, Some(n)) => n + 1,
        (None, None) => start_of(level),
    });
    // A level shown above this one that no item opened counts as its first number.
    if let Some((_, above)) = chain.split_last_mut() {
        for (n, slot) in (1..).zip(above) {
            slot.get_or_insert(start_of(n));
        }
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
        assert_eq!(number(26, "a"), "z");
        assert_eq!(number(27, "a"), "aa");
        assert_eq!(number(52, "a"), "zz");
        assert_eq!(number(28, "A"), "BB");
        assert_eq!(number(4, "I"), "IV");
        assert_eq!(number(1994, "i"), "mcmxciv");
        assert_eq!(number(3999, "I"), "MMMCMXCIX");
        assert_eq!(number(0, "I"), "0", "no Roman zero");
        assert_eq!(number(4000, "I"), "4000", "nor four thousand");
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
        assert_eq!(
            template_affixes("50%% off"),
            ("50%% off".into(), String::new()),
            "`%%` holds no level"
        );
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
        assert_eq!(fill("%0% %11%", level), "%0% %11%", "ten levels, from 1");
    }

    fn number_level(format: &str, start: u32, display: u32, template: Option<&str>) -> Level {
        Level::Number {
            format: format.to_owned(),
            prefix: String::new(),
            suffix: ")".to_owned(),
            display,
            start,
            template: template.map(str::to_owned),
        }
    }

    /// A template's `%N%` is level N's number in level N's own format.
    #[test]
    fn a_template_numbers_each_level_in_its_own_format() {
        let mut style = ListStyle::default();
        style.levels.insert(1, number_level("I", 1, 1, None));
        style
            .levels
            .insert(2, number_level("a", 1, 1, Some("%1%-%2%)")));
        assert_eq!(compose(&style, &[Some(2), Some(3)], 2), "II-c)");
    }

    /// A level shown above an item that no item opened counts as that level's first number.
    #[test]
    fn a_level_no_item_opened_shows_its_start() {
        let mut style = ListStyle::default();
        style.levels.insert(1, number_level("1", 4, 1, None));
        style.levels.insert(2, number_level("a", 1, 2, None));
        assert_eq!(count(&style, &mut Vec::new(), 2, None), "4.a)");
    }

    #[test]
    fn a_symbol_fonts_bullet_is_drawn_as_a_bullet() {
        assert_eq!(drawable("\u{f0b7}"), "\u{2022}");
        assert_eq!(drawable("–"), "–");
    }
}
