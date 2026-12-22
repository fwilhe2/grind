// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A page's header and footer — the master page's `style:header` and `style:footer` (rng:11962,
//! rng:10844) — read for printing and never written (`doc/pdf-export.md`); the envelope carries
//! `office:master-styles` out byte for byte. A paragraph is kept as text, with `text:page-number`
//! and `text:page-count` (rng:8696, rng:8751) as fields filled per page (`doc/odt-format.md` §5c,
//! fact 9).
//!
//! A list's paragraphs are kept as the header's own, in order; a table's know their cell, and the
//! table's look is the document's as a body table's is. A master's first-page variants
//! (`style:header-first`) are kept beside its own, and each piece's character formatting as a
//! body run's, and its pictures.

/// One piece of a header or footer paragraph.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Part {
    /// Text, a `text:tab` as `\t` and a `text:line-break` as `\n`, as in a body run.
    Text(String),
    /// `text:page-number`: the number of the page it is printed on, from 1, in its own
    /// `style:num-format` when it states one and else its page's.
    PageNumber(Option<String>),
    /// `text:page-count`: how many pages its numbering run has, in the format `PageNumber` would
    /// be in.
    PageCount(Option<String>),
    /// `text:chapter` (rng:8596): the heading of this outline level or above the page shows,
    /// as `display` says (`doc/odt-format.md` §5c facts 43 and 83).
    Chapter(u32, ChapterDisplay),
}

/// What of its heading a chapter field shows (`text:display`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChapterDisplay {
    Name,
    Number,
    NumberAndName,
    PlainNumber,
    PlainNumberAndName,
}

impl ChapterDisplay {
    /// `text:display`'s value; anything else, or none, is `number-and-name`.
    #[must_use]
    pub fn parse(value: Option<&str>) -> Self {
        match value {
            Some("name") => Self::Name,
            Some("number") => Self::Number,
            Some("plain-number") => Self::PlainNumber,
            Some("plain-number-and-name") => Self::PlainNumberAndName,
            _ => Self::NumberAndName,
        }
    }

    /// The field's text for `chapter`; a number with no name or a name with no number alone.
    #[must_use]
    pub fn show(self, chapter: &Chapter) -> String {
        let number = match self {
            Self::Name => return chapter.name.clone(),
            Self::Number => return chapter.number.clone(),
            Self::PlainNumber => return chapter.plain.clone(),
            Self::NumberAndName => &chapter.number,
            Self::PlainNumberAndName => &chapter.plain,
        };
        if number.is_empty() || chapter.name.is_empty() {
            return format!("{number}{}", chapter.name);
        }
        format!("{number} {}", chapter.name)
    }
}

/// A heading as chapter fields show it: its text, its outline label, and that label without the
/// level's prefix and suffix.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Chapter {
    pub name: String,
    pub number: String,
    pub plain: String,
}

impl Chapter {
    /// A heading's chapter from its text, its label and its level's prefix and suffix
    /// ([`crate::App::outline_affixes`]); a line break in the text shows as a space.
    #[must_use]
    pub fn new(text: &str, label: Option<&str>, (prefix, suffix): (&str, &str)) -> Self {
        let number = label.unwrap_or_default().to_owned();
        let plain = number
            .strip_prefix(prefix)
            .and_then(|rest| rest.strip_suffix(suffix))
            .unwrap_or(&number)
            .to_owned();
        Self {
            name: text.replace('\n', " "),
            number,
            plain,
        }
    }
}

/// How a piece looks, as a body run does: its named character styles, space-separated, under its
/// direct formatting (`crate::paragraph::shown`).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Look {
    pub names: Option<String>,
    pub props: crate::style::CharStyle,
}

/// One paragraph of a header or footer, and the paragraph style it names.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Paragraph {
    pub style: Option<String>,
    /// The table cell it is in, when it is in one; the table's look is the document's
    /// `table_looks` entry by its name.
    pub cell: Option<crate::model::Cell>,
    pub parts: Vec<Part>,
    /// Each part's look, one per part; a part without one is unformatted.
    pub looks: Vec<Look>,
    /// The pictures anchored to it, which take no room.
    pub pictures: Vec<Picture>,
    /// The lines anchored to it: fold marks, a rule.
    pub lines: Vec<Line>,
}

/// A picture anchored to a header or footer paragraph, placed by its graphic style
/// (`doc/odt-format.md` §5c fact 27). Lengths in millimetres.
#[derive(Clone, Debug, PartialEq)]
pub struct Picture {
    pub mime: String,
    pub data: std::sync::Arc<Vec<u8>>,
    pub width: f64,
    pub height: f64,
    pub across: Placed,
    pub down: Placed,
    /// Set as a character of its line (`text:anchor-type="as-char"`), where `across` and `down`
    /// say nothing.
    pub inline: bool,
    pub crop: Option<crate::picture::Crop>,
}

/// Where a picture goes along one axis: `style:horizontal-pos` or `style:vertical-pos`, the
/// `-rel` box it is measured in, both as spelled, and `svg:x` or `svg:y`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Placed {
    pub pos: String,
    pub rel: String,
    pub offset: f64,
}

impl Placed {
    /// Where an extent `size` long starts, given the start and length of the box each `rel`
    /// names — `paper`, the text area or the body's (`content`) and the paragraph's — in a unit
    /// `scale` times a millimetre.
    #[must_use]
    pub fn start(
        &self,
        scale: f64,
        size: f64,
        paper: (f64, f64),
        content: (f64, f64),
        paragraph: (f64, f64),
    ) -> f64 {
        let (from, length) = match self.rel.as_str() {
            "page" => paper,
            "paragraph" => paragraph,
            _ => content,
        };
        match self.pos.as_str() {
            "left" | "top" => from,
            "right" | "bottom" => from + length - size,
            "center" | "middle" => from + (length - size) / 2.0,
            _ => from + self.offset * scale,
        }
    }
}

impl Paragraph {
    /// Its text as printed on page `page` (from 1) of `pages`.
    #[must_use]
    pub fn text(&self, page: usize, pages: usize) -> String {
        self.pieces(page, pages).map(|(text, _)| text).collect()
    }

    /// Each part's text on page `page` of `pages`, with its look; a chapter field is empty.
    pub fn pieces(
        &self,
        page: usize,
        pages: usize,
    ) -> impl Iterator<Item = (String, Option<&Look>)> {
        self.pieces_in(page, pages, &[], "1")
    }

    /// [`Paragraph::pieces`] with the page's chapters — the heading each outline level from 1
    /// shows there — and its page's number format (`style:num-format`).
    pub fn pieces_in<'a>(
        &'a self,
        page: usize,
        pages: usize,
        chapters: &'a [Chapter],
        format: &'a str,
    ) -> impl Iterator<Item = (String, Option<&'a Look>)> {
        let looks = self.looks.iter().map(Some).chain(std::iter::repeat(None));
        self.parts.iter().zip(looks).map(move |(part, look)| {
            let text = match part {
                Part::Text(text) => text.clone(),
                Part::PageNumber(own) => crate::numbering::number(
                    u32::try_from(page).unwrap_or(u32::MAX),
                    own.as_deref().unwrap_or(format),
                ),
                Part::PageCount(own) => crate::numbering::number(
                    u32::try_from(pages).unwrap_or(u32::MAX),
                    own.as_deref().unwrap_or(format),
                ),
                Part::Chapter(level, display) => chapters
                    .get((*level as usize).saturating_sub(1))
                    .map_or_default(|chapter| display.show(chapter)),
            };
            (text, look)
        })
    }

    /// Append a part that looks like `look`.
    pub(crate) fn push(&mut self, part: Part, look: &Look) {
        self.parts.push(part);
        self.looks.push(look.clone());
    }

    /// Append text, joining it to text already at the end that looks the same.
    pub(crate) fn push_text(&mut self, text: &str, look: &Look) {
        if let (Some(Part::Text(last)), Some(last_look)) =
            (self.parts.last_mut(), self.looks.last())
            && last_look.names == look.names
            && last_look.props.same(&look.props)
        {
            last.push_str(text);
            return;
        }
        self.push(Part::Text(text.to_owned()), look);
    }
}

/// A header or footer: its paragraphs and the room its page layout gives it, in millimetres —
/// `fo:min-height` or a fixed `svg:height`, and the space to the body (`fo:margin-bottom` for a
/// header, `fo:margin-top` for a footer).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Marginal {
    pub paragraphs: Vec<Paragraph>,
    pub min_height: f64,
    pub spacing: f64,
    /// `svg:height`: the room whatever the paragraphs need, spacing included.
    pub height: Option<f64>,
}

/// A footnote or endnote (`text:note`, rng:8465), as its [`crate::model::Run::Note`] holds it:
/// its class, the mark shown where it is cited, and its paragraphs.
#[derive(Clone, Debug, PartialEq)]
pub struct Note {
    /// The element as the file spelled it, written back as it is until the note is edited.
    pub(crate) xml: Option<String>,
    /// `text:id`, which a `text:note-ref` names.
    pub(crate) id: Option<String>,
    /// `text:note-citation`'s text — the number or mark shown in the paragraph.
    pub citation: String,
    /// `text:label` on the citation: a mark of the writer's own, not a number.
    pub label: Option<String>,
    /// `text:note-class="endnote"`: set at the end rather than at the foot of the page.
    pub endnote: bool,
    pub paragraphs: Vec<Paragraph>,
    /// Whether its paragraphs hold only what a block does — text, spans, tabs, line breaks — so
    /// it can be edited (`crate::note`).
    pub(crate) plain: bool,
}

/// How a document's notes look (`doc/odt-format.md` §5c fact 67): each class's citation styles,
/// and the rule drawn over a page's footnotes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct NoteLook {
    pub footnote: Citations,
    pub endnote: Citations,
    pub rule: Rule,
    /// `ContinuousEndnotes`: endnotes follow the body's last line rather than a page of their
    /// own, as Word sets them (`doc/odt-format.md` §5c fact 69).
    pub continuous: bool,
}

/// `text:notes-configuration` for one class: a citation's character styles where it is cited
/// (`text:citation-body-style-name`) and in front of the note (`text:citation-style-name`), and
/// how the class is counted (`doc/odt-format.md` §5c fact 92).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Citations {
    pub body: Option<String>,
    pub note: Option<String>,
    /// `style:num-format`; `None` counts as the class does by default, `1` or `i`.
    pub(crate) format: Option<String>,
    /// `text:start-value`, counted from 0: the first note is one more.
    pub(crate) start: u32,
    /// `text:start-numbering-at` is `page` or `chapter`: counted again where this model does not
    /// know, so its marks are left as they are.
    pub(crate) restarts: bool,
}

/// `style:footnote-sep` (rng:12543), in millimetres: the rule's thickness, the room above and
/// below it, its share of the text area's width and where it stands in it, its colour, and
/// whether it is drawn at all. The default is LibreOffice's when a page states none.
#[derive(Clone, Debug, PartialEq)]
pub struct Rule {
    pub width: f64,
    pub before: f64,
    pub after: f64,
    pub share: f64,
    pub align: String,
    pub color: String,
    pub drawn: bool,
}

impl Default for Rule {
    fn default() -> Self {
        Rule {
            width: 0.18,
            before: 1.01,
            after: 1.01,
            share: 0.25,
            align: "left".into(),
            color: "#000000".into(),
            drawn: true,
        }
    }
}

impl Rule {
    /// The room it takes above a page's footnotes.
    #[must_use]
    pub fn room(&self) -> f64 {
        self.before + self.width + self.after
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fields_take_the_pages_own_values() {
        let paragraph = Paragraph {
            parts: vec![
                Part::Text("Page ".into()),
                Part::PageNumber(None),
                Part::Text(" of ".into()),
                Part::PageCount(None),
            ],
            ..Default::default()
        };
        assert_eq!(paragraph.text(2, 11), "Page 2 of 11");
    }

    #[test]
    fn a_chapter_field_shows_what_its_display_says() {
        let chapter = Chapter::new("Scope", Some("§2."), ("§", "."));
        for (display, shown) in [
            (Some("name"), "Scope"),
            (Some("number"), "§2."),
            (Some("plain-number"), "2"),
            (Some("plain-number-and-name"), "2 Scope"),
            (Some("number-and-name"), "§2. Scope"),
            (None, "§2. Scope"),
        ] {
            assert_eq!(ChapterDisplay::parse(display).show(&chapter), shown);
        }
        let both = ChapterDisplay::NumberAndName;
        assert_eq!(both.show(&Chapter::new("Scope", None, ("", ""))), "Scope");
        assert_eq!(both.show(&Chapter::new("", Some("2"), ("", ""))), "2");
    }

    #[test]
    fn a_picture_stands_in_the_box_its_style_names() {
        let start = |pos: &str, rel: &str| {
            Placed {
                pos: pos.into(),
                rel: rel.into(),
                offset: 3.0,
            }
            .start(2.0, 20.0, (5.0, 100.0), (10.0, 80.0), (15.0, 60.0))
        };
        assert_eq!(start("left", "page"), 5.0);
        assert_eq!(start("top", "paragraph"), 15.0);
        assert_eq!(start("left", "page-content"), 10.0);
        assert_eq!(start("right", "page"), 85.0);
        assert_eq!(start("bottom", "paragraph"), 55.0);
        assert_eq!(start("center", "page"), 45.0);
        assert_eq!(start("middle", "page-content"), 40.0);
        assert_eq!(start("from-left", "page"), 11.0);
    }

    #[test]
    fn a_rules_room_is_its_thickness_and_the_space_around_it() {
        let rule = Rule {
            width: 0.5,
            before: 1.0,
            after: 3.0,
            ..Rule::default()
        };
        assert_eq!(rule.room(), 4.5);
    }

    #[test]
    fn text_pushed_after_text_is_one_part() {
        let mut paragraph = Paragraph::default();
        let plain = Look::default();
        let named = Look {
            names: Some("Emphasis".into()),
            ..Default::default()
        };
        paragraph.push_text("a", &plain);
        paragraph.push_text("b", &plain);
        paragraph.push(Part::PageNumber(None), &plain);
        paragraph.push_text("c", &plain);
        paragraph.push_text("d", &named);
        assert_eq!(
            paragraph.parts,
            vec![
                Part::Text("ab".into()),
                Part::PageNumber(None),
                Part::Text("c".into()),
                Part::Text("d".into())
            ]
        );
        assert_eq!(paragraph.looks[3], named);
    }
}

/// A straight line in a header or footer — a `draw:line`: a DIN 5008 letter's fold and punch
/// marks, a rule under a letterhead. Read for printing. Its ends are millimetres (`svg:x1…y2`)
/// from the corner of the box its graphic style names (`doc/odt-format.md` §5c fact 49); the
/// stroke is that style's, or half a point of black.
#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub from: (f64, f64),
    pub to: (f64, f64),
    /// `style:horizontal-rel` and `style:vertical-rel`: `page`, `page-content` or `paragraph`,
    /// which is what a style stating neither means.
    pub rel: (String, String),
    /// In millimetres.
    pub width: f64,
    /// `#rrggbb`.
    pub color: String,
}
