// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Addressing a place in a text document — the `grind_sheet::a1` of this crate, and its only 0↔1
//! conversion. Text has no normative notation, so this one is invented:
//!
//! | Spelling | Means |
//! |---|---|
//! | `p12` | the 12th block, 1-based |
//! | `p12:p20` | a range of blocks |
//! | `#intro` | wherever the `text:bookmark` named `intro` is |
//! | `§2.1.3` | outline path — chapter 2, section 1, subsection 3 |
//! | `…+40` | character offset 40 into whichever of those it follows |
//!
//! `p12` is invalidated by any insertion above it; `#intro` and `§2.1.3` survive edits elsewhere,
//! so `grind text set report.fodt §3.2 "…"` still works next week. The offset is its own axis
//! ([`Loc`]), so `#intro+5` and `§3.2+0` are addresses too. An offset makes an address a caret, a
//! place between characters: `+0` is the front of the block, `+<len>` the back, and past the end
//! clamps ([`resolve_caret`]). `s` is accepted for `§`.

use crate::model::{Block, Document};
use grind_core::tr;

/// A place in the document: a block and a character offset in it — a caret, what a shell holds as
/// its cursor. Ordered by document position. Both 0-based; [`format_offset`] spells `p12+40`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Caret {
    pub block: usize,
    pub offset: usize,
}

/// What an address points *at*, before any offset into it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Target {
    /// `p12` — a block by position, 0-based here, 1-based in the spelling.
    Block(usize),
    /// `#intro` — a bookmark by name.
    Bookmark(String),
    /// `§2.1.3` — an outline path, each component 1-based; 0 is a level no heading above it has.
    Outline(Vec<u32>),
}

/// Where something is, before resolving: which block (three spellings with very different
/// lifetimes) and how far into it, as a separate field so `#intro+5` exists.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loc {
    pub target: Target,
    /// A character offset into the block, if given. `None` is unspecified, not 0:
    /// [`resolve_caret`] takes it as the front, [`resolve_caret_range`] as the front at a range's
    /// start and the back at its end, so a bare `p3` covers all of p3.
    pub offset: Option<usize>,
}

/// A span of blocks — `p12:p20`, or a single `Loc` standing for one block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Range {
    pub start: Loc,
    pub end: Loc,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ParseError(pub String);

impl std::fmt::Display for ParseError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}

impl std::error::Error for ParseError {}

fn bad(what: &str) -> ParseError {
    ParseError(tr!(
        "{what} is not a location — try p12, p12+40, p12:p20, #bookmark or §2.1.3",
        what = what
    ))
}

/// Parse one location.
pub fn parse(text: &str) -> Result<Loc, ParseError> {
    let text = text.trim();
    if text.is_empty() {
        return Err(bad(tr!("an empty address")));
    }
    let (text, offset) = split_offset(text);
    Ok(Loc {
        target: parse_target(text)?,
        offset,
    })
}

/// Peel a trailing `+<digits>` off an address. Only digits: a bookmark name is arbitrary text, so
/// `#a+b` names `a+b`. A bookmark whose name ends in `+12` is therefore not addressable.
fn split_offset(text: &str) -> (&str, Option<usize>) {
    match text.rsplit_once('+') {
        Some((head, tail)) if !head.is_empty() => match tail.parse::<usize>() {
            Ok(offset) => (head, Some(offset)),
            Err(_) => (text, None),
        },
        _ => (text, None),
    }
}

fn parse_target(text: &str) -> Result<Target, ParseError> {
    if let Some(name) = text.strip_prefix('#') {
        if name.is_empty() {
            return Err(bad(text));
        }
        return Ok(Target::Bookmark(name.to_owned()));
    }

    // `§2.1.3`, and `s2.1.3` for keyboards without the character.
    let outline = text
        .strip_prefix('\u{a7}')
        .or_else(|| text.strip_prefix('s').or_else(|| text.strip_prefix('S')));
    if let Some(rest) = outline
        && rest.starts_with(|c: char| c.is_ascii_digit())
    {
        let mut path = Vec::new();
        for part in rest.split('.') {
            path.push(part.parse().map_err(|_| bad(text))?);
        }
        // Headings are counted from 1; a 0 before the last is a level skipped on the way down.
        if path.last() == Some(&0) {
            return Err(bad(text));
        }
        return Ok(Target::Outline(path));
    }

    // `p12`.
    let number = text
        .strip_prefix('p')
        .or_else(|| text.strip_prefix('P'))
        .ok_or_else(|| bad(text))?;
    let number: usize = number.parse().map_err(|_| bad(text))?;
    if number == 0 {
        return Err(ParseError(
            tr!("blocks are numbered from 1, so there is no p0").to_owned(),
        ));
    }
    Ok(Target::Block(number - 1))
}

/// Parse `p12:p20`, or a single location standing for one block.
pub fn parse_range(text: &str) -> Result<Range, ParseError> {
    if let Some((start, end)) = text.split_once(':') {
        Ok(Range {
            start: parse(start)?,
            end: parse(end)?,
        })
    } else {
        let one = parse(text)?;
        Ok(Range {
            start: one.clone(),
            end: one,
        })
    }
}

/// A block index back as the `p12` a person types — the 0→1 conversion.
#[must_use]
pub fn format(index: usize) -> String {
    format!("p{}", index + 1)
}

/// A block index and a character offset, as `p12+40`.
#[must_use]
pub fn format_offset(index: usize, offset: usize) -> String {
    format!("p{}+{}", index + 1, offset)
}

/// The body's part of an address: a place in a footnote or endnote, `p12+40/p1+3`, is where its
/// mark is, `p12+40`.
#[must_use]
pub fn in_body(address: &str) -> &str {
    address.split_once('/').map_or(address, |(mark, _)| mark)
}

/// An outline path back as `§2.1.3`.
pub(crate) fn format_outline(path: &[u32]) -> String {
    let parts: Vec<String> = path.iter().map(u32::to_string).collect();
    format!("\u{a7}{}", parts.join("."))
}

/// Resolve a location to a block index against the document as it is now, which is why `#intro`
/// and `§2.1.3` survive edits elsewhere.
pub fn resolve(doc: &Document, loc: &Loc) -> Result<usize, ParseError> {
    match &loc.target {
        Target::Block(index) => {
            if *index >= doc.blocks.len() {
                return Err(ParseError(tr!(
                    "{address} is past the end; the document has {count} block(s)",
                    address = format(*index),
                    count = doc.blocks.len()
                )));
            }
            Ok(*index)
        }
        Target::Bookmark(name) => {
            let id = doc
                .bookmarks
                .get(name)
                .ok_or_else(|| ParseError(tr!("no bookmark named {name}", name = name)))?;
            doc.index_of(*id)
                .ok_or_else(|| ParseError(tr!("bookmark {name} points nowhere", name = name)))
        }
        Target::Outline(path) => outline_index(doc, path)
            .ok_or_else(|| ParseError(tr!("no section {section}", section = format_outline(path)))),
    }
}

/// Walk the outline counting headings at each level and return the block the path names —
/// computed, since the outline is implied by `text:outline-level` (`doc/odt-format.md` §2). A
/// skipped level (a level-3 heading under a level-1) does not shift the count of the level
/// skipped, as LibreOffice's outline shows it.
fn outline_index(doc: &Document, path: &[u32]) -> Option<usize> {
    if path.is_empty() {
        return None;
    }
    // `counters[d]` is how many headings of level d+1 have been seen inside the current parent.
    let mut counters: Vec<u32> = Vec::new();
    for (index, level) in doc.outline() {
        let depth = level as usize;
        // A deeper level starts its count; a shallower one discards everything below.
        if depth > counters.len() {
            counters.resize(depth, 0);
        } else {
            counters.truncate(depth);
        }
        counters[depth - 1] += 1;

        if counters.len() >= path.len() && counters[..path.len()] == *path {
            return Some(index);
        }
    }
    None
}

/// The outline path of the heading at `index`, or `None` — the inverse of the walk, so `grind text
/// outline` prints typeable addresses.
#[must_use]
pub(crate) fn outline_path(doc: &Document, index: usize) -> Option<Vec<u32>> {
    let mut counters: Vec<u32> = Vec::new();
    for (i, level) in doc.outline() {
        let depth = level as usize;
        if depth > counters.len() {
            counters.resize(depth, 0);
        } else {
            counters.truncate(depth);
        }
        counters[depth - 1] += 1;
        if i == index {
            return Some(counters.clone());
        }
    }
    None
}

/// Resolve a range to the block indices it covers, inclusive of both ends.
pub fn resolve_range(doc: &Document, range: &Range) -> Result<std::ops::Range<usize>, ParseError> {
    let start = resolve(doc, &range.start)?;
    let end = resolve(doc, &range.end)?;
    if end < start {
        return Err(ParseError(tr!(
            "{start} comes after {end}",
            start = format(start),
            end = format(end)
        )));
    }
    Ok(start..end + 1)
}

/// Resolve a location to a [`Caret`]. An address without an offset names the start of its block.
/// An offset past the end is clamped: a document can shrink under an address computed earlier, and
/// the end of the text is where a person would expect the caret.
pub fn resolve_caret(doc: &Document, loc: &Loc) -> Result<Caret, ParseError> {
    let block = resolve(doc, loc)?;
    let len = doc.block(block).map_or(0, Block::len);
    Ok(Caret {
        block,
        offset: loc.offset.unwrap_or(0).min(len),
    })
}

/// Resolve a range of characters, as `grind text erase` takes it: an end without an offset means
/// the end of its block, so `p3` is all of p3, `p3+12:p3+20` eight characters, and `p3:p5` front
/// of p3 to back of p5. [`resolve_range`] is the block-range question, where `p3:p5` is three
/// blocks.
pub fn resolve_caret_range(doc: &Document, range: &Range) -> Result<(Caret, Caret), ParseError> {
    let start = resolve_caret(doc, &range.start)?;
    let block = resolve(doc, &range.end)?;
    let len = doc.block(block).map_or(0, Block::len);
    let end = Caret {
        block,
        offset: range.end.offset.unwrap_or(len).min(len),
    };
    if end < start {
        return Err(ParseError(tr!(
            "{start} comes after {end}",
            start = format_offset(start.block, start.offset),
            end = format_offset(end.block, end.offset)
        )));
    }
    Ok((start, end))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BlockKind, Run};

    fn doc(spec: &[(u32, &str)]) -> Document {
        // (0, text) is a paragraph; (n, text) is a heading at level n.
        let mut d = Document::empty();
        for (level, text) in spec {
            let id = d.next_id();
            let kind = match level {
                0 => BlockKind::Paragraph,
                n => BlockKind::Heading { level: *n },
            };
            let mut block = Block::new(id, kind);
            block.runs.push(Run::Text {
                text: (*text).to_owned(),
                style: None,
                props: crate::style::CharStyle::default(),
                href: None,
            });
            d.blocks.push(block);
        }
        d
    }

    fn loc(target: Target, offset: Option<usize>) -> Result<Loc, ParseError> {
        Ok(Loc { target, offset })
    }

    #[test]
    fn a_block_address_is_one_based_outside_and_zero_based_inside() {
        assert_eq!(parse("p1"), loc(Target::Block(0), None));
        assert_eq!(parse("p12+40"), loc(Target::Block(11), Some(40)));
        assert_eq!(format(0), "p1");
        assert_eq!(format_offset(11, 40), "p12+40");
        // The 1-based spelling has no zero, and saying so beats an off-by-one.
        assert!(parse("p0").is_err());
    }

    /// The offset composes with every way of naming a block.
    #[test]
    fn an_offset_composes_with_every_way_of_naming_a_block() {
        assert_eq!(
            parse("#intro+5"),
            loc(Target::Bookmark("intro".to_owned()), Some(5))
        );
        assert_eq!(
            parse("\u{a7}2.1+0"),
            loc(Target::Outline(vec![2, 1]), Some(0))
        );
        // A `+` not followed by a number is part of the name.
        assert_eq!(parse("#a+b"), loc(Target::Bookmark("a+b".to_owned()), None));
        // And an offset is still refused where the rest of the address is nonsense.
        assert!(
            parse("+3")
                .unwrap_err()
                .to_string()
                .starts_with("+3 is not a location"),
            "the message names what was typed"
        );
        assert!(parse("q1+3").is_err());
    }

    #[test]
    fn an_offset_resolves_against_any_spelling_of_the_block() {
        let mut d = doc(&[(1, "Chapter"), (0, "body text")]);
        d.blocks[1].runs.insert(
            0,
            Run::Bookmark {
                name: "here".to_owned(),
            },
        );
        d.reindex_bookmarks();

        let caret = |s: &str| resolve_caret(&d, &parse(s).unwrap()).unwrap();
        let want = Caret {
            block: 1,
            offset: 4,
        };
        assert_eq!(caret("p2+4"), want);
        assert_eq!(
            caret("#here+4"),
            want,
            "the address that survives an edit above"
        );
        // `§1` names the heading, so `+4` is four characters into the heading.
        assert_eq!(
            caret("\u{a7}1+4"),
            Caret {
                block: 0,
                offset: 4
            }
        );
    }

    #[test]
    fn the_spellings_that_are_not_addresses_are_refused() {
        for bad in [
            "", "12", "px", "p1+", "p1+x", "#", "\u{a7}", "\u{a7}0", "q1",
        ] {
            assert!(parse(bad).is_err(), "{bad:?} should not parse");
        }
    }

    #[test]
    fn a_bookmark_resolves_to_wherever_it_now_is() {
        let mut d = doc(&[(0, "one"), (0, "two")]);
        d.blocks[1].runs.push(Run::Bookmark {
            name: "here".to_owned(),
        });
        d.reindex_bookmarks();
        assert_eq!(resolve(&d, &parse("#here").unwrap()), Ok(1));

        // Insert above it: the *index* of the bookmark moved, and the address did not have to.
        let id = d.next_id();
        d.blocks.insert(0, Block::new(id, BlockKind::Paragraph));
        assert_eq!(
            resolve(&d, &parse("#here").unwrap()),
            Ok(2),
            "an anchor survives an edit above it; p2 would not have"
        );
        assert!(resolve(&d, &parse("#gone").unwrap()).is_err());
    }

    #[test]
    fn an_outline_path_counts_headings_within_their_parent() {
        let d = doc(&[
            (1, "One"),         // §1     idx 0
            (0, "text"),        //        idx 1
            (2, "One.One"),     // §1.1   idx 2
            (2, "One.Two"),     // §1.2   idx 3
            (3, "One.Two.One"), // §1.2.1 idx 4
            (1, "Two"),         // §2     idx 5
            (2, "Two.One"),     // §2.1   idx 6
        ]);
        for (spelling, index) in [
            ("\u{a7}1", 0),
            ("\u{a7}1.1", 2),
            ("\u{a7}1.2", 3),
            ("\u{a7}1.2.1", 4),
            ("\u{a7}2", 5),
            ("\u{a7}2.1", 6),
        ] {
            assert_eq!(
                resolve(&d, &parse(spelling).unwrap()),
                Ok(index),
                "{spelling}"
            );
        }
        // The count restarts inside each parent, which is the whole point.
        assert!(resolve(&d, &parse("\u{a7}2.2").unwrap()).is_err());
        assert!(resolve(&d, &parse("\u{a7}3").unwrap()).is_err());
    }

    #[test]
    fn an_outline_path_round_trips_through_its_own_index() {
        let d = doc(&[(1, "One"), (2, "A"), (2, "B"), (1, "Two")]);
        for index in [0usize, 1, 2, 3] {
            let path = outline_path(&d, index).expect("every block here is a heading");
            assert_eq!(
                resolve(&d, &parse(&format_outline(&path)).unwrap()),
                Ok(index),
                "{path:?}"
            );
        }
        // A paragraph has no outline path.
        let d = doc(&[(0, "just text")]);
        assert_eq!(outline_path(&d, 0), None);
    }

    #[test]
    fn s_is_accepted_where_the_section_sign_is_not_on_the_keyboard() {
        assert_eq!(parse("s2.1"), parse("\u{a7}2.1"));
        assert_eq!(parse("S2"), parse("\u{a7}2"));
        // But `s` alone is not an outline path, and must not swallow a bare word.
        assert!(parse("section").is_err());
    }

    #[test]
    fn an_address_without_an_offset_means_the_front_of_its_block() {
        let d = doc(&[(0, "hello"), (0, "world")]);
        let caret = |s: &str| resolve_caret(&d, &parse(s).unwrap()).unwrap();
        assert_eq!(
            caret("p2"),
            Caret {
                block: 1,
                offset: 0
            }
        );
        assert_eq!(
            caret("p2+3"),
            Caret {
                block: 1,
                offset: 3
            }
        );
        // Clamped, not refused: the document can shrink under an address.
        assert_eq!(
            caret("p2+99"),
            Caret {
                block: 1,
                offset: 5
            }
        );
    }

    #[test]
    fn a_character_range_with_no_offsets_is_the_whole_block() {
        let d = doc(&[(0, "hello"), (0, "world")]);
        let span = |s: &str| resolve_caret_range(&d, &parse_range(s).unwrap()).unwrap();
        // Unlike `resolve_range`, a bare end means the end of its block.
        assert_eq!(
            span("p1"),
            (
                Caret {
                    block: 0,
                    offset: 0
                },
                Caret {
                    block: 0,
                    offset: 5
                }
            )
        );
        assert_eq!(
            span("p1+1:p1+3"),
            (
                Caret {
                    block: 0,
                    offset: 1
                },
                Caret {
                    block: 0,
                    offset: 3
                }
            )
        );
        assert_eq!(
            span("p1+2:p2"),
            (
                Caret {
                    block: 0,
                    offset: 2
                },
                Caret {
                    block: 1,
                    offset: 5
                }
            )
        );
        // Backwards within one block is caught too, which a block-level range cannot see.
        assert!(resolve_caret_range(&d, &parse_range("p1+4:p1+2").unwrap()).is_err());
        assert!(resolve_caret_range(&d, &parse_range("p2:p1").unwrap()).is_err());
        // An empty range is a place, not a mistake.
        let here = Caret {
            block: 0,
            offset: 2,
        };
        assert_eq!(span("p1+2:p1+2"), (here, here));
    }

    #[test]
    fn a_range_covers_both_ends_and_refuses_to_run_backwards() {
        let d = doc(&[(0, "a"), (0, "b"), (0, "c"), (0, "d")]);
        assert_eq!(resolve_range(&d, &parse_range("p2:p3").unwrap()), Ok(1..3));
        // A single address is a range of one.
        assert_eq!(resolve_range(&d, &parse_range("p2").unwrap()), Ok(1..2));
        assert!(resolve_range(&d, &parse_range("p3:p2").unwrap()).is_err());
        assert!(resolve_range(&d, &parse_range("p1:p99").unwrap()).is_err());
    }
}
