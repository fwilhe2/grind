// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `word/numbering.xml` — what makes a paragraph a list item, and what its label looks like
//! (§17.9).
//!
//! Two levels of indirection: a paragraph names a **`w:num`** by `w:numId`, which names a
//! **`w:abstractNum`** holding up to nine `w:lvl` definitions, and the `w:num` may override a
//! level (`w:lvlOverride`) or restart its count (`w:startOverride`). The result is one [`List`]
//! per `numId`, levels resolved, which `emit.rs` writes as one `text:list-style` — so a numbered
//! list arrives numbered, in grind and in LibreOffice.

use std::collections::HashMap;

use crate::props::{self, Fonts, Props};
use crate::xml::{Handled, Reader, Word as _, WordAttrs as _};

/// The namespace of Word 2010's extensions (`w14`).
const W14: &str = "http://schemas.microsoft.com/office/word/2010/wordml";

/// One level of a list.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Level {
    /// `w:numFmt` — `decimal`, `bullet`, `lowerLetter`, … (§17.18.59).
    pub format: String,
    /// `w:lvlText` — `%1.`, `%1.%2.`, or the bullet character itself.
    pub text: String,
    pub start: i64,
    /// `w:ind` of the level, in twips: the text's left edge and how far the label hangs.
    pub left: Option<i64>,
    pub hanging: Option<i64>,
    /// The label's own formatting — a bullet's font, most often.
    pub props: Props,
    /// `w:pStyle` — the paragraph style this level belongs to, which is how a heading style
    /// that names a list but no level finds its level (§17.9.24).
    pub style: Option<String>,
}

/// One `numId`'s list: its nine levels.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct List {
    pub levels: Vec<Level>,
    /// The abstract definition it came from — two `numId`s sharing one are the same list to
    /// Word's eye, a fact recorded in `doc/docx-format.md` §4.2 and not yet acted on.
    pub abstract_id: i64,
}

impl List {
    #[must_use]
    pub(crate) fn level(&self, ilvl: usize) -> Option<&Level> {
        self.levels.get(ilvl)
    }

    /// Whether a paragraph at `ilvl` shows a number or bullet: a level that formats as `none`,
    /// or whose text is empty, shows nothing.
    #[must_use]
    pub(crate) fn shows(&self, ilvl: usize) -> bool {
        self.level(ilvl)
            .is_some_and(|l| l.format != "none" && !l.text.is_empty())
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct Numbering {
    pub lists: HashMap<i64, List>,
}

/// A `w:num`'s `w:lvlOverride`s, by level: a replacement level, a restarted count, or both.
type Overrides = HashMap<usize, (Option<Level>, Option<i64>)>;

/// Read `word/numbering.xml`.
#[must_use]
pub(crate) fn read(bytes: &[u8], fonts: &Fonts) -> Numbering {
    let mut abstracts: HashMap<i64, Vec<Level>> = HashMap::new();
    // numId → (abstractNumId, overrides by level)
    let mut nums: Vec<(i64, i64, Overrides)> = Vec::new();
    // Word writes a custom number format as an `mc:Choice` requiring `w14`, and nothing else.
    let mut reader = Reader::new(bytes).understand(&[W14]);
    if !matches!(reader.root(), Ok(Some(_))) {
        return Numbering::default();
    }
    let _ = reader.children(|r, name, attrs| {
        if name.w("abstractNum") {
            let Some(id) = attrs.int("abstractNumId") else {
                return Ok(Handled::No);
            };
            let mut levels = vec![Level::default(); 9];
            r.children(|r, name, attrs| {
                if !name.w("lvl") {
                    return Ok(Handled::No);
                }
                let ilvl = attrs.int("ilvl").unwrap_or(0);
                let level = read_level(r, fonts)?;
                if let Some(slot) = usize::try_from(ilvl).ok().and_then(|i| levels.get_mut(i)) {
                    *slot = level;
                }
                Ok(Handled::Yes)
            })?;
            abstracts.insert(id, levels);
            Ok(Handled::Yes)
        } else if name.w("num") {
            let Some(id) = attrs.int("numId") else {
                return Ok(Handled::No);
            };
            let mut abstract_id = None;
            let mut overrides = HashMap::new();
            r.children(|r, name, attrs| {
                if name.w("abstractNumId") {
                    abstract_id = attrs.int("val");
                } else if name.w("lvlOverride") {
                    let ilvl = attrs.int("ilvl").unwrap_or(0) as usize;
                    let mut level = None;
                    let mut start = None;
                    r.children(|r, name, attrs| {
                        if name.w("startOverride") {
                            start = attrs.int("val");
                        } else if name.w("lvl") {
                            level = Some(read_level(r, fonts)?);
                        } else {
                            return Ok(Handled::No);
                        }
                        Ok(Handled::Yes)
                    })?;
                    overrides.insert(ilvl, (level, start));
                } else {
                    return Ok(Handled::No);
                }
                Ok(Handled::Yes)
            })?;
            if let Some(abstract_id) = abstract_id {
                nums.push((id, abstract_id, overrides));
            }
            Ok(Handled::Yes)
        } else {
            Ok(Handled::No)
        }
    });
    let mut lists = HashMap::new();
    for (id, abstract_id, overrides) in nums {
        let mut levels = abstracts.get(&abstract_id).cloned().unwrap_or_default();
        for (ilvl, (level, start)) in overrides {
            if let Some(slot) = levels.get_mut(ilvl) {
                if let Some(level) = level {
                    *slot = level;
                }
                if let Some(start) = start {
                    slot.start = start;
                }
            }
        }
        lists.insert(
            id,
            List {
                levels,
                abstract_id,
            },
        );
    }
    Numbering { lists }
}

fn read_level(r: &mut Reader, fonts: &Fonts) -> grind_ooxml::Result<Level> {
    let mut level = Level {
        format: "decimal".into(),
        start: 1,
        ..Level::default()
    };
    r.children(|r, name, attrs| {
        match name.local.as_str() {
            _ if name.ns != grind_ooxml::names::Ns::Word => return Ok(Handled::No),
            "start" => level.start = attrs.int("val").unwrap_or(1),
            // A custom format names itself in `w:format` (`doc/docx-format.md` §4.8).
            "numFmt" => match (attrs.val(), attrs.w("format")) {
                (Some("custom"), Some(format)) => format.clone_into(&mut level.format),
                (val, _) => val.unwrap_or("decimal").clone_into(&mut level.format),
            },
            "lvlText" => attrs.val().unwrap_or_default().clone_into(&mut level.text),
            "pPr" => {
                r.children(|_, name, attrs| {
                    if name.w("ind") {
                        level.left = attrs.int("left").or_else(|| attrs.int("start"));
                        level.hanging = attrs
                            .int("hanging")
                            .or_else(|| attrs.int("firstLine").map(|f| -f));
                    }
                    Ok(Handled::Yes)
                })?;
            }
            "rPr" => level.props = props::read_rpr(r, fonts)?.props,
            "pStyle" => level.style = attrs.val().map(str::to_owned),
            _ => return Ok(Handled::No),
        }
        Ok(Handled::Yes)
    })?;
    Ok(level)
}

/// A bullet as a character a reader without Word's symbol fonts can draw.
///
/// Word's bullets are very often a code point in the private-use area of the *Symbol* or
/// *Wingdings* font — `U+F0B7` is Symbol's round bullet — which in any other font is nothing at
/// all. The handful every document uses are mapped to their Unicode meaning
/// (`doc/docx-format.md` §4.3); anything else is the round bullet, which is what it most likely
/// was, rather than a missing glyph. In those fonts a character below `U+0100` is the same
/// glyph as the one `U+F000` above it: Wingdings' `§` is its square (§4.3).
#[must_use]
pub(crate) fn bullet(text: &str, font: Option<&str>) -> char {
    let symbolic = font.is_some_and(|font| {
        let font = font.trim_matches(['\'', '"']).to_ascii_lowercase();
        ["symbol", "wingdings", "webdings"]
            .iter()
            .any(|symbol| font.starts_with(symbol))
    });
    let first = text.chars().next().map(|c| match u32::from(c) {
        code @ 0x20..=0xFF if symbolic => char::from_u32(0xF000 + code).unwrap_or(c),
        _ => c,
    });
    match first {
        Some('\u{F0B7}' | '\u{F06C}' | '\u{2022}') | None => '•',
        Some('o') => '◦',
        Some('\u{F0A7}' | '\u{F06E}' | '\u{F0A8}') => '▪',
        Some('\u{F0D8}') => '➢',
        Some('\u{F0FC}') => '✓',
        Some('\u{F076}') => '❖',
        Some('\u{F0A1}') => '○',
        Some(c) if ('\u{F000}'..='\u{F0FF}').contains(&c) => '•',
        Some(c) => c,
    }
}

/// `w:numFmt` as ODF's `style:num-format` (rng:2163). Every format with no ODF spelling is
/// decimal, which is what it counts in even when it does not look like it; a custom zero-padded
/// one is its own spelling (`doc/docx-format.md` §4.8).
#[must_use]
pub(crate) fn num_format(format: &str) -> &str {
    match format {
        "lowerLetter" => "a",
        "upperLetter" => "A",
        "lowerRoman" => "i",
        "upperRoman" => "I",
        "none" => "",
        "decimalZero" => "01, 02, 03, ...",
        "001, 002, 003, ..." | "0001, 0002, 0003, ..." | "00001, 00002, 00003, ..." => format,
        _ => "1",
    }
}

/// `w:lvlText` (`%1.%2.`) as ODF's prefix, suffix and how many levels the label shows: what
/// comes before the first `%n`, what comes after the last, and how many `%n` there are.
#[must_use]
pub(crate) fn label_parts(text: &str) -> (String, String, usize) {
    let bytes: Vec<char> = text.chars().collect();
    let mut first = None;
    let mut last = None;
    let mut count = 0;
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == '%' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            first.get_or_insert(i);
            last = Some(i + 2);
            count += 1;
            i += 2;
        } else {
            i += 1;
        }
    }
    match (first, last) {
        (Some(first), Some(last)) => (
            bytes[..first].iter().collect(),
            bytes[last..].iter().collect(),
            count,
        ),
        _ => (text.to_owned(), String::new(), 0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const W: &str = grind_ooxml::names::WORD_T;

    #[test]
    fn a_level_shows_a_number_only_with_a_format_and_text() {
        let level = |format: &str, text: &str| Level {
            format: format.into(),
            text: text.into(),
            ..Level::default()
        };
        let list = List {
            levels: vec![
                level("decimal", "%1."),
                level("none", "%2."),
                level("decimal", ""),
            ],
            abstract_id: 0,
        };
        assert!(list.shows(0));
        assert!(!list.shows(1));
        assert!(!list.shows(2));
        assert!(!list.shows(3), "no such level");
    }

    /// Word's custom format is the `mc:Choice` requiring `w14`; its fallback is plain decimal.
    /// A format with no ODF spelling still counts in decimal (`doc/docx-format.md` §4.8).
    #[test]
    fn a_custom_format_is_read_from_its_w14_choice() {
        let level = |format: &str| {
            format!(
                r#"<w:abstractNum w:abstractNumId="0"><w:lvl w:ilvl="0"><mc:AlternateContent>
                     <mc:Choice Requires="w14"><w:numFmt w:val="custom" w:format="{format}"/></mc:Choice>
                     <mc:Fallback><w:numFmt w:val="decimal"/></mc:Fallback>
                   </mc:AlternateContent><w:lvlText w:val="%1."/></w:lvl></w:abstractNum>
                   <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>"#
            )
        };
        for (custom, odf) in [
            ("001, 002, 003, ...", "001, 002, 003, ..."),
            ("0001, 0002, 0003, ...", "0001, 0002, 0003, ..."),
            ("00001, 00002, 00003, ...", "00001, 00002, 00003, ..."),
            ("01, 02, 03, ...", "1"),
        ] {
            let xml = format!(
                r#"<w:numbering xmlns:w="{W}" xmlns:w14="{W14}" xmlns:mc="http://schemas.openxmlformats.org/markup-compatibility/2006">{}</w:numbering>"#,
                level(custom)
            );
            let n = read(xml.as_bytes(), &Fonts::default());
            let format = &n.lists[&1].levels[0].format;
            assert_eq!(format, custom);
            assert_eq!(num_format(format), odf);
        }
        assert_eq!(num_format("decimalZero"), "01, 02, 03, ...");
    }

    #[test]
    fn a_num_resolves_through_its_abstract_and_its_overrides() {
        let xml = format!(
            r#"<w:numbering xmlns:w="{W}">
                 <w:abstractNum w:abstractNumId="0">
                   <w:lvl w:ilvl="0"><w:start w:val="1"/><w:numFmt w:val="decimal"/><w:lvlText w:val="%1."/>
                     <w:pPr><w:ind w:left="720" w:hanging="360"/></w:pPr></w:lvl>
                   <w:lvl w:ilvl="1"><w:numFmt w:val="lowerLetter"/><w:lvlText w:val="%2)"/></w:lvl>
                 </w:abstractNum>
                 <w:abstractNum w:abstractNumId="1">
                   <w:lvl w:ilvl="0"><w:numFmt w:val="bullet"/><w:lvlText w:val=""/>
                     <w:rPr><w:rFonts w:ascii="Symbol" w:hAnsi="Symbol"/></w:rPr></w:lvl>
                 </w:abstractNum>
                 <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
                 <w:num w:numId="2"><w:abstractNumId w:val="1"/></w:num>
                 <w:num w:numId="3"><w:abstractNumId w:val="0"/>
                   <w:lvlOverride w:ilvl="0"><w:startOverride w:val="5"/></w:lvlOverride></w:num>
               </w:numbering>"#
        );
        let n = read(xml.as_bytes(), &Fonts::default());
        let one = &n.lists[&1];
        assert_eq!(one.level(0).unwrap().text, "%1.");
        assert_eq!(one.level(0).unwrap().left, Some(720));
        assert_eq!(one.level(0).unwrap().hanging, Some(360));
        assert_eq!(one.level(1).unwrap().format, "lowerLetter");
        assert_ne!(one.levels[0].format, "bullet");
        assert_eq!(n.lists[&2].levels[0].format, "bullet");
        assert_eq!(bullet(&n.lists[&2].level(0).unwrap().text, None), '•');
        assert_eq!(
            n.lists[&3].level(0).unwrap().start,
            5,
            "the override restarts"
        );
        assert_eq!(n.lists[&1].level(0).unwrap().start, 1, "and only there");
    }

    #[test]
    fn a_label_splits_around_its_numbers() {
        assert_eq!(label_parts("%1."), (String::new(), ".".into(), 1));
        assert_eq!(label_parts("(%1)"), ("(".into(), ")".into(), 1));
        assert_eq!(label_parts("%1.%2.%3"), (String::new(), String::new(), 3));
        assert_eq!(label_parts("Step %1:"), ("Step ".into(), ":".into(), 1));
        assert_eq!(label_parts("•"), ("•".into(), String::new(), 0));
        assert_eq!(label_parts("x%"), ("x%".into(), String::new(), 0));
        assert_eq!(label_parts("a1"), ("a1".into(), String::new(), 0));
    }

    #[test]
    fn a_format_odf_spells_is_spelled_so() {
        assert_eq!(num_format("lowerLetter"), "a");
        assert_eq!(num_format("upperLetter"), "A");
        assert_eq!(num_format("lowerRoman"), "i");
        assert_eq!(num_format("upperRoman"), "I");
        assert_eq!(num_format("none"), "");
        assert_eq!(num_format("decimal"), "1");
    }

    /// A level says only what it sets: decimal from 1 otherwise, an indent given as a first line
    /// is the hanging one's negative, and another vocabulary's element of the same name is not
    /// Word's.
    #[test]
    fn a_level_reads_what_it_sets_and_defaults_the_rest() {
        let xml = format!(
            r#"<w:numbering xmlns:w="{W}" xmlns:x="urn:example:x">
                 <w:abstractNum w:abstractNumId="0">
                   <w:lvl w:ilvl="0"><x:start w:val="7"/><w:pStyle w:val="Heading1"/>
                     <w:pPr><w:ind w:left="720" w:firstLine="360"/></w:pPr></w:lvl>
                 </w:abstractNum>
                 <w:num w:numId="1"><w:abstractNumId w:val="0"/></w:num>
               </w:numbering>"#
        );
        let n = read(xml.as_bytes(), &Fonts::default());
        let level = n.lists[&1].level(0).unwrap();
        assert_eq!((level.format.as_str(), level.start), ("decimal", 1));
        assert_eq!(level.style.as_deref(), Some("Heading1"));
        assert_eq!((level.left, level.hanging), (Some(720), Some(-360)));
    }

    /// A symbol font's bullet written as the low character, as Word's own lists often are, is
    /// the same glyph as its private-use twin: Wingdings' `§` is its square, `l` its round
    /// bullet, `Ø` its arrowhead; Symbol's `·` its round bullet (`doc/docx-format.md` §4.3).
    #[test]
    fn a_symbol_fonts_low_character_is_its_glyph() {
        assert_eq!(bullet("§", Some("Wingdings")), '▪');
        assert_eq!(bullet("l", Some("Wingdings")), '•');
        assert_eq!(bullet("n", Some("Wingdings")), '▪');
        assert_eq!(bullet("Ø", Some("'Wingdings 2'")), '➢');
        assert_eq!(bullet("ü", Some("Wingdings")), '✓');
        assert_eq!(bullet("·", Some("Symbol")), '•');
        // In a text font a character is itself, and a bullet with no font is read as text.
        assert_eq!(bullet("§", Some("Arial")), '§');
        assert_eq!(bullet("§", None), '§');
        assert_eq!(bullet("o", Some("'Courier New'")), '◦');
        assert_eq!(
            bullet("\u{F020}", None),
            '•',
            "a symbol font's glyph nothing maps"
        );
        assert_eq!(
            bullet("–", Some("Wingdings")),
            '–',
            "past U+00FF nothing moves"
        );
    }
}
