// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The word processor's lint rules (`doc/dsl.md` §4.3); [`grind_core::lint`] holds what a
//! diagnostic is (R8). [`RULES`] is checked against §4.3's table by `cli/tests/lint.rs`. Addresses
//! are `loc.rs`'s, so each can be typed back at `grind text get`.

pub use grind_core::lint::{Diagnostic, Options, Report, Rule, Severity};
/// The diagnostic vocabulary, `grind_core`'s, under this crate's path.
use grind_core::{tr, tr_later, tr_n};

use grind_core::style::{PALETTE, length_mm};

use crate::loc;
use crate::model::{Block, BlockKind, Document, Run};
use crate::paragraph::{self, ParagraphProps};
use crate::spell::{self, Lexicon};
use crate::style::CharStyle;

/// A heading more than one level past the heading before it (1 → 3). Only after a first heading: a
/// document starting at level 2 is as often a chapter file as a mistake.
pub(crate) const HEADING_SKIP: Rule = Rule {
    id: "heading-skip",
    severity: Severity::Warning,
    what: "a heading level skipped — 1 followed by 3",
};

/// A link to `#name` where no `text:bookmark` of that name exists. An error: the link does
/// nothing.
pub(crate) const UNKNOWN_BOOKMARK: Rule = Rule {
    id: "unknown-bookmark",
    severity: Severity::Error,
    what: "a bookmark referenced and never declared",
};

/// A `text:style-name` naming a style the document does not declare. A document this build created
/// declares no styles, so every name in it is reported — the file does refer to something it does
/// not define.
pub(crate) const UNDECLARED_STYLE: Rule = Rule {
    id: "undeclared-style",
    severity: Severity::Warning,
    what: "a style name used and never declared",
};

/// A colour that is not one of `grind_core::style::PALETTE`'s — a hint, off unless asked for,
/// since the palette is a default and never a limit.
pub const OFF_PALETTE: Rule = Rule {
    id: "off-palette",
    severity: Severity::Hint,
    what: "a colour outside the default palette",
};

/// Something the projection cannot spell — images (`doc/projection-text.md`) — so converting to a
/// `.grind` would lose exactly what this lists.
pub const UNSPELLABLE: Rule = Rule {
    id: "unspellable",
    severity: Severity::Warning,
    what: "a construct the projection cannot spell",
};

/// A word the dictionary does not know (`doc/spelling.md`). Runs only with a dictionary attached
/// ([`lint_with`]). A warning, never a reason for `grind lint` to fail.
pub const MISSPELT: Rule = Rule {
    id: "misspelt",
    severity: Severity::Warning,
    what: "a word the spelling dictionary does not know",
};

/// What a grammar checker finds that is not a matter of style (`doc/grammar.md`). Runs only with
/// a checker attached ([`grammar`]); a warning, like [`MISSPELT`].
pub const GRAMMAR: Rule = Rule {
    id: "grammar",
    severity: Severity::Warning,
    what: "a grammar, punctuation or typography finding",
};

/// What a grammar checker suggests as a matter of style — a hint, so only when asked for.
pub const STYLE: Rule = Rule {
    id: "style",
    severity: Severity::Hint,
    what: "a style suggestion",
};

/// A paragraph made to look like a heading by hand: the outline, a table of contents and a
/// template never see it. A hint, as a letter may well mean it.
pub(crate) const DIRECT_HEADING: Rule = Rule {
    id: "direct-heading",
    severity: Severity::Hint,
    what: "a paragraph formatted to look like a heading, and not one",
};

/// A paragraph whose direct formatting covers all of it, which a named style would say once.
pub(crate) const DIRECT_FORMATTING: Rule = Rule {
    id: "direct-formatting",
    severity: Severity::Hint,
    what: "a whole paragraph formatted by hand rather than by a named style",
};

/// Every rule this application has. The order is the order `grind text lint --rules` prints.
pub const RULES: [Rule; 10] = [
    HEADING_SKIP,
    UNKNOWN_BOOKMARK,
    UNDECLARED_STYLE,
    OFF_PALETTE,
    UNSPELLABLE,
    MISSPELT,
    GRAMMAR,
    STYLE,
    DIRECT_HEADING,
    DIRECT_FORMATTING,
];

/// Check a document against every rule `options` wants — all but [`MISSPELT`], which needs a
/// dictionary ([`lint_with`]).
#[must_use]
pub fn lint(doc: &Document, options: &Options) -> Report {
    lint_with(doc, options, None)
}

/// [`lint`], and spelling as well when there is a `lexicon` to check it against.
#[must_use]
pub fn lint_with(doc: &Document, options: &Options, lexicon: Option<&dyn Lexicon>) -> Report {
    let mut report = Report::default();
    if options.wants(&HEADING_SKIP) {
        heading_skips(doc, &mut report);
    }
    if options.wants(&UNKNOWN_BOOKMARK) {
        unknown_bookmarks(doc, &mut report);
    }
    // A Markdown file declares no styles: its code and carried source are named by grind.
    if options.wants(&UNDECLARED_STYLE) && doc.markdown.is_none() {
        undeclared_styles(doc, &mut report);
    }
    if options.wants(&OFF_PALETTE) {
        off_palette(doc, &mut report);
    }
    if options.wants(&UNSPELLABLE) {
        unspellable(doc, &mut report);
    }
    if options.wants(&DIRECT_HEADING) || options.wants(&DIRECT_FORMATTING) {
        direct(doc, options, &mut report);
    }
    if let Some(lexicon) = lexicon
        && options.wants(&MISSPELT)
    {
        misspelt(doc, lexicon, &mut report);
    }
    report.sort();
    report
}

/// [`lint_with`] and [`grammar`], each finding with its line and column in the `.grind` file `doc`
/// was read from.
pub(crate) fn located(
    doc: &Document,
    options: &Options,
    lexicon: Option<&dyn Lexicon>,
    checker: Option<&dyn crate::grammar::Checker>,
    language: Option<&str>,
) -> Report {
    let mut report = lint_with(doc, options, lexicon);
    if let Some(checker) = checker {
        grammar(doc, options, checker, language, &mut report);
    }
    if let Some(source) = doc.projection_source.as_deref() {
        report.locate_in(source);
    }
    report
}

/// Add what `checker` finds to `report`: [`STYLE`] for style, [`GRAMMAR`] for the rest. Each block
/// is checked in `language`, the one the document states, or none for the checker to guess.
pub fn grammar(
    doc: &Document,
    options: &Options,
    checker: &dyn crate::grammar::Checker,
    language: Option<&str>,
    report: &mut Report,
) {
    let body = crate::grammar::check_blocks(doc.blocks.iter().enumerate(), language, checker);
    for flag in body
        .into_iter()
        .chain(crate::grammar::check_notes(doc, language, checker))
    {
        let rule = match flag.finding.kind {
            crate::grammar::Kind::Style => &STYLE,
            _ => &GRAMMAR,
        };
        if options.wants(rule)
            && !report.push(Diagnostic::new(rule, flag.address(), flag.finding.message))
        {
            break;
        }
    }
    report.sort();
}

/// `p12` — the address of a block, through `loc::format`, the one 0↔1 conversion.
fn at(index: usize) -> String {
    loc::format(index)
}

fn heading_skips(doc: &Document, report: &mut Report) {
    let mut previous: Option<u32> = None;
    for (index, level) in doc.outline() {
        if let Some(before) = previous
            && level > before + 1
        {
            let ok = report.push(Diagnostic::new(
                &HEADING_SKIP,
                at(index),
                tr!(
                    "heading level {level} follows level {before}",
                    level = level,
                    before = before
                ),
            ));
            if !ok {
                return;
            }
        }
        previous = Some(level);
    }
}

fn unknown_bookmarks(doc: &Document, report: &mut Report) {
    for (index, block) in doc.blocks.iter().enumerate() {
        for run in &block.runs {
            let Run::Text {
                href: Some(href), ..
            } = run
            else {
                continue;
            };
            let Some(target) = internal_target(href) else {
                continue;
            };
            if doc.bookmarks.contains_key(target) {
                continue;
            }
            if !report.push(Diagnostic::new(
                &UNKNOWN_BOOKMARK,
                at(index),
                tr!(
                    "links to #{target}, which nothing in this document declares",
                    target = target
                ),
            )) {
                return;
            }
        }
    }
}

/// The bookmark an `xlink:href` points at inside this document. LibreOffice writes
/// `#intro|outline` and `#intro|region`, and the part after the bar is not the name. A link into
/// another document answers `None`.
fn internal_target(href: &str) -> Option<&str> {
    let target = href.strip_prefix('#')?;
    let target = target.split('|').next().unwrap_or(target);
    (!target.is_empty()).then_some(target)
}

fn undeclared_styles(doc: &Document, report: &mut Report) {
    for (index, block) in doc.blocks.iter().enumerate() {
        for name in used_styles(block) {
            if declares(doc, name) {
                continue;
            }
            if !report.push(Diagnostic::new(
                &UNDECLARED_STYLE,
                at(index),
                tr!(
                    "uses the style \"{name}\", which the document does not declare",
                    name = name
                ),
            )) {
                return;
            }
        }
    }
}

/// Every style name a block mentions — its own and its runs' — deduplicated in document order, so
/// forty runs in one style are one diagnostic.
fn used_styles(block: &Block) -> Vec<&str> {
    let mut names: Vec<&str> = Vec::new();
    let runs = block.runs.iter().map(|run| match run {
        Run::Text { style, .. } => style.as_deref(),
        _ => None,
    });
    for name in std::iter::once(block.style.as_deref()).chain(runs) {
        if let Some(name) = name.map(str::trim).filter(|n| !n.is_empty())
            && !names.contains(&name)
        {
            names.push(name);
        }
    }
    names
}

/// Whether the document declares this style name. A run's name may be a composition of nested
/// spans joined with spaces, so the whole string is tried before its pieces: `"List Paragraph"` is
/// one name.
fn declares(doc: &Document, name: &str) -> bool {
    doc.styles.contains(name)
        || (name.split_whitespace().count() > 1
            && name
                .split_whitespace()
                .all(|part| doc.styles.contains(part)))
}

fn off_palette(doc: &Document, report: &mut Report) {
    for (index, block) in doc.blocks.iter().enumerate() {
        for run in &block.runs {
            let Some(props) = run.props() else { continue };
            for colour in colours(props) {
                if !report.push(Diagnostic::new(
                    &OFF_PALETTE,
                    at(index),
                    tr!(
                        "{colour} is not one of the palette's colours",
                        colour = colour
                    ),
                )) {
                    return;
                }
            }
        }
    }
}

/// The colours a character style sets that the palette lacks; `transparent` is no background.
fn colours(props: &CharStyle) -> Vec<&str> {
    [props.color.as_deref(), props.background.as_deref()]
        .into_iter()
        .flatten()
        .filter(|colour| *colour != "transparent")
        .filter(|colour| {
            !PALETTE
                .iter()
                .any(|(_, hex)| hex.eq_ignore_ascii_case(colour))
        })
        .collect()
}

/// The longest text taken for a heading, in characters: about a line.
const HEADING_LENGTH: usize = 80;

/// How many times the body's size a paragraph is before size alone makes it look like a heading.
const HEADING_SIZE: f64 = 1.15;

/// [`DIRECT_HEADING`], and [`DIRECT_FORMATTING`] for what is not one: a finding per look, at the
/// first paragraph that has it, since the same look by hand forty times is one missing style.
fn direct(doc: &Document, options: &Options, report: &mut Report) {
    let looks: Vec<Option<Look>> = doc.blocks.iter().map(|block| look(doc, block)).collect();
    let body = body_size(doc, &looks);
    let heads: Vec<bool> = doc
        .blocks
        .iter()
        .zip(&looks)
        .map(|(block, look)| {
            look.as_ref()
                .is_some_and(|look| heading_like(block, look, body))
        })
        .collect();
    let mut found: Vec<(String, usize, usize)> = Vec::new();
    for (index, look) in looks.iter().enumerate() {
        let Some(look) = look else { continue };
        let says = look.says();
        if says.is_empty() {
            continue;
        }
        let says = says.join(", ");
        if heads[index] && introduces(doc, &heads, index) {
            if options.wants(&DIRECT_HEADING)
                && !report.push(Diagnostic::new(
                    &DIRECT_HEADING,
                    at(index),
                    tr!(
                        "looks like a heading ({look}) and is not one, so the outline and a table of contents leave it out",
                        look = says
                    ),
                ))
            {
                return;
            }
            continue;
        }
        match found.iter_mut().find(|(seen, ..)| *seen == says) {
            Some((_, _, count)) => *count += 1,
            None => found.push((says, index, 1)),
        }
    }
    if !options.wants(&DIRECT_FORMATTING) {
        return;
    }
    for (says, first, count) in found {
        let message = tr_n!(
            "this whole paragraph is formatted by hand ({look}): a named style would say it once",
            "{count} whole paragraphs are formatted by hand ({look}), this one first: a named style would say it once",
            count,
            look = says
        );
        if !report.push(Diagnostic::new(&DIRECT_FORMATTING, at(first), message)) {
            return;
        }
    }
}

/// How the text of a paragraph looks: `named`, by its named style, and `direct`, what formatting
/// by hand changes about all of it.
struct Look {
    named: CharStyle,
    direct: CharStyle,
    indented: bool,
    aligned: Option<&'static str>,
}

/// `None` for anything but a paragraph of the document's own text outside a table, whose cells
/// are set apart by hand as a matter of course.
fn look(doc: &Document, block: &Block) -> Option<Look> {
    if block.kind != BlockKind::Paragraph || block.cell.is_some() || block.generated.is_some() {
        return None;
    }
    let styles = &doc.paragraph_styles;
    let style = block.style.as_deref();
    let named_style = paragraph::named(styles, style);
    let named = paragraph::resolve(styles, &doc.default_paragraph, named_style.as_deref());
    let by_hand = paragraph::direct(styles, style);
    let mut base = characters(&named);
    base.color.get_or_insert_with(|| "#000000".to_owned());
    let mut whole = base.clone();
    whole.layer(&characters(&by_hand));
    // What every run that shows agrees on.
    let direct = block
        .runs
        .iter()
        .filter_map(|run| match run {
            Run::Text { text, props, .. } if !text.trim().is_empty() => {
                let mut shown = whole.clone();
                shown.layer(props);
                Some(shown)
            }
            _ => None,
        })
        .reduce(|before, shown| before.common(&shown))?;
    let margin = |props: &ParagraphProps| {
        let margin = props.margin_left.as_deref();
        margin.and_then(length_mm)
    };
    Some(Look {
        indented: margin(&by_hand).is_some_and(|by| by > margin(&named).unwrap_or(0.0) + 0.1),
        aligned: by_hand
            .text_align
            .as_deref()
            .filter(|align| Some(*align) != named.text_align.as_deref())
            .and_then(|align| match align {
                "center" => Some(tr_later!("centred")),
                "end" | "right" => Some(tr_later!("right-aligned")),
                _ => None,
            }),
        direct: direct.without(&base),
        named: base,
    })
}

/// A paragraph's text properties as a run's.
fn characters(props: &ParagraphProps) -> CharStyle {
    CharStyle {
        font_family: props.font_family.clone(),
        font_size: props.font_size.clone(),
        font_weight: props.font_weight.clone(),
        font_style: props.font_style.clone(),
        color: props.color.clone(),
        ..CharStyle::default()
    }
}

impl Look {
    /// The size the text is set in, in millimetres.
    fn size(&self) -> Option<f64> {
        let direct = self.direct.font_size.as_deref();
        length_mm(direct.or(self.named.font_size.as_deref())?)
    }

    /// What was done by hand, for a message.
    fn says(&self) -> Vec<&str> {
        let direct = &self.direct;
        let flag = |on: bool, what: &'static str| on.then_some(what);
        [
            flag(direct.is_bold(), tr!("bold")),
            flag(direct.is_italic(), tr!("italic")),
            flag(direct.is_underlined(), tr!("underlined")),
            direct.font_size.as_deref(),
            direct.font_family.as_deref(),
            direct.color.as_deref(),
            flag(self.indented, tr!("indented")),
            self.aligned.map(grind_core::said),
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// The size most of the document's text is set in, in millimetres; none is larger than a document
/// that states no size.
fn body_size(doc: &Document, looks: &[Option<Look>]) -> f64 {
    let mut sizes: Vec<(f64, usize)> = Vec::new();
    for (block, look) in doc.blocks.iter().zip(looks) {
        let Some(size) = look.as_ref().and_then(Look::size) else {
            continue;
        };
        match sizes
            .iter_mut()
            .find(|(seen, _)| (seen - size).abs() < 0.01)
        {
            Some((_, count)) => *count += block.len(),
            None => sizes.push((size, block.len())),
        }
    }
    let most = sizes.into_iter().max_by_key(|(_, count)| *count);
    most.map_or(f64::INFINITY, |(size, _)| size)
}

/// Whether a paragraph is one short line made bold or larger than the body by hand.
fn heading_like(block: &Block, look: &Look, body: f64) -> bool {
    let text = block.text();
    let text = text.trim();
    let line = text.chars().count() <= HEADING_LENGTH
        && text.chars().filter(|c| c.is_alphabetic()).nth(1).is_some()
        && !text.contains(['\t', '\n'])
        && !text.starts_with('(')
        && !text.ends_with(['.', ',', ';', ':']);
    let bold = look.direct.is_bold();
    let large = look.direct.font_size.is_some()
        && look.size().is_some_and(|size| size > body * HEADING_SIZE);
    line && (bold || large)
}

/// Whether the text after a block, past empty paragraphs, is what it would head: not a heading,
/// nor another line like it (an address, a title page).
fn introduces(doc: &Document, heads: &[bool], index: usize) -> bool {
    let mut after = doc.blocks.iter().zip(heads).skip(index + 1);
    after
        .find(|(block, _)| !block.text().trim().is_empty())
        .is_some_and(|(next, like)| !like && next.outline_level().is_none())
}

fn unspellable(doc: &Document, report: &mut Report) {
    for (index, block) in doc.blocks.iter().enumerate() {
        for run in &block.runs {
            let Run::Image { mime, data, .. } = run else {
                continue;
            };
            if !report.push(Diagnostic::new(
                &UNSPELLABLE,
                at(index),
                tr!(
                    "holds a {mime} image of {bytes} bytes, which the projection has no node for",
                    mime = if mime.is_empty() {
                        tr!("(untyped)")
                    } else {
                        mime.as_str()
                    },
                    bytes = data.len()
                ),
            )) {
                return;
            }
        }
    }
}

fn misspelt(doc: &Document, lexicon: &dyn Lexicon, report: &mut Report) {
    let body = doc
        .blocks
        .iter()
        .enumerate()
        .flat_map(|(index, block)| spell::check_block(block, index, lexicon));
    for wrong in body.chain(spell::check_notes(doc, lexicon)) {
        if !report.push(Diagnostic::new(
            &MISSPELT,
            wrong.address(),
            tr!(
                "\"{word}\" is not in the {language} dictionary",
                word = wrong.word,
                language = lexicon.language()
            ),
        )) {
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BlockId, BlockKind};

    fn empty() -> Document {
        // Empty: a new document's own paragraph would shift every index.
        Document::empty()
    }

    fn push(doc: &mut Document, kind: BlockKind, runs: Vec<Run>) -> usize {
        let id = doc.next_id();
        let mut block = Block::new(id, kind);
        block.runs = runs;
        doc.blocks.push(block);
        doc.blocks.len() - 1
    }

    fn ids(report: &Report) -> Vec<&str> {
        report.diagnostics.iter().map(|d| d.rule).collect()
    }

    fn loud() -> Options {
        Options {
            hints: true,
            off: Vec::new(),
        }
    }

    #[test]
    fn every_finding_is_reported_not_only_the_first() {
        let mut doc = empty();
        let odd = |text: &str, href: &str| Run::Text {
            text: text.to_owned(),
            style: None,
            props: CharStyle {
                color: Some("#123456".to_owned()),
                ..CharStyle::default()
            },
            href: Some(href.to_owned()),
        };
        let image = || Run::Image {
            mime: String::new(),
            data: vec![0; 3],
            width: None,
            height: None,
            anchor: None,
            title: None,
            description: None,
        };
        for _ in 0..2 {
            push(&mut doc, BlockKind::Heading { level: 1 }, vec![]);
            push(&mut doc, BlockKind::Heading { level: 3 }, vec![]);
            push(
                &mut doc,
                BlockKind::Paragraph,
                vec![odd("a", "#nowhere"), odd("b", "#gone"), image(), image()],
            );
        }
        let report = lint(&doc, &loud());
        let count = |rule: &str| ids(&report).iter().filter(|id| **id == rule).count();
        assert_eq!(count("heading-skip"), 2);
        assert_eq!(count("unknown-bookmark"), 4);
        assert_eq!(count("off-palette"), 4);
        assert_eq!(count("unspellable"), 4);
        assert!(
            report
                .diagnostics
                .iter()
                .any(|d| d.message.contains("(untyped)"))
        );
    }

    #[test]
    fn a_markdown_document_declares_no_styles_and_is_not_told_so() {
        let mut doc = crate::commonmark::read(b"`code`\n", &crate::commonmark::nowhere).unwrap();
        doc.blocks[0].style = Some("Nowhere".to_owned());
        assert!(lint(&doc, &Options::default()).is_empty());
        doc.markdown = None;
        assert_eq!(ids(&lint(&doc, &Options::default())), ["undeclared-style"]);
    }

    #[test]
    fn a_skipped_heading_level_is_reported_and_a_first_heading_is_not() {
        let mut doc = empty();
        push(&mut doc, BlockKind::Heading { level: 2 }, vec![]);
        push(&mut doc, BlockKind::Heading { level: 3 }, vec![]);
        push(&mut doc, BlockKind::Heading { level: 5 }, vec![]);
        let report = lint(&doc, &Options::default());
        assert_eq!(ids(&report), ["heading-skip"], "only the 3 → 5 jump");
        assert_eq!(report.diagnostics[0].at, "p3");
    }

    #[test]
    fn a_link_to_a_bookmark_that_exists_is_quiet_and_one_to_a_ghost_is_not() {
        let mut doc = empty();
        push(
            &mut doc,
            BlockKind::Paragraph,
            vec![Run::Bookmark {
                name: "intro".to_owned(),
            }],
        );
        let link = |target: &str| Run::Text {
            text: "see".to_owned(),
            style: None,
            props: CharStyle::default(),
            href: Some(target.to_owned()),
        };
        push(&mut doc, BlockKind::Paragraph, vec![link("#intro")]);
        // LibreOffice's own spelling of the same link, and an external one nobody here owns.
        push(&mut doc, BlockKind::Paragraph, vec![link("#intro|outline")]);
        push(&mut doc, BlockKind::Paragraph, vec![link("https://x.test")]);
        push(&mut doc, BlockKind::Paragraph, vec![link("#missing")]);
        doc.reindex_bookmarks();

        let report = lint(&doc, &Options::default());
        assert_eq!(ids(&report), ["unknown-bookmark"]);
        assert_eq!(report.diagnostics[0].at, "p5");
        assert!(report.diagnostics[0].message.contains("#missing"));
    }

    #[test]
    fn a_style_name_is_undeclared_until_the_document_declares_it() {
        let mut doc = empty();
        let index = push(
            &mut doc,
            BlockKind::Paragraph,
            vec![Run::Text {
                text: "x".to_owned(),
                style: Some("Emphasis".to_owned()),
                props: CharStyle::default(),
                href: None,
            }],
        );
        doc.blocks[index].style = Some("List Paragraph".to_owned());

        let report = lint(&doc, &Options::default());
        assert_eq!(
            ids(&report),
            ["undeclared-style", "undeclared-style"],
            "a document that declares nothing declares neither of them"
        );

        doc.styles.insert("Emphasis".to_owned());
        doc.styles.insert("List Paragraph".to_owned());
        assert!(
            lint(&doc, &Options::default()).is_empty(),
            "a name with a space in it is one name, not two"
        );

        // A composed run style is declared when each part is.
        doc.blocks[index].runs = vec![Run::Text {
            text: "x".to_owned(),
            style: Some("Emphasis Strong".to_owned()),
            props: CharStyle::default(),
            href: None,
        }];
        assert_eq!(ids(&lint(&doc, &Options::default())), ["undeclared-style"]);
        doc.styles.insert("Strong".to_owned());
        assert!(lint(&doc, &Options::default()).is_empty());
    }

    #[test]
    fn an_off_palette_colour_is_a_hint_and_therefore_silent_by_default() {
        let mut doc = empty();
        push(
            &mut doc,
            BlockKind::Paragraph,
            vec![Run::Text {
                text: "x".to_owned(),
                style: None,
                props: CharStyle {
                    color: Some("#123456".to_owned()),
                    background: Some("transparent".to_owned()),
                    ..CharStyle::default()
                },
                href: None,
            }],
        );
        assert!(lint(&doc, &Options::default()).is_empty());
        let only = Options {
            hints: true,
            off: vec!["direct-formatting".to_owned()],
        };
        let report = lint(&doc, &only);
        assert_eq!(ids(&report), ["off-palette"], "transparent is not a colour");
        assert!(report.diagnostics[0].message.starts_with("#123456"));

        // A palette colour is quiet however it is cased.
        doc.blocks[0].runs = vec![Run::Text {
            text: "x".to_owned(),
            style: None,
            props: CharStyle {
                color: Some("#FF4136".to_owned()),
                ..CharStyle::default()
            },
            href: None,
        }];
        assert!(lint(&doc, &only).is_empty());
    }

    /// A document of paragraphs in `styles`, 11pt unless they say otherwise.
    fn styled(paragraphs: &[(&str, &str, CharStyle)]) -> Document {
        use crate::paragraph::ParagraphStyle;
        let mut doc = empty();
        doc.default_paragraph.font_size = Some("11pt".to_owned());
        let mut style = |name: &str, automatic, parent: Option<&str>, props: ParagraphProps| {
            let parent = parent.map(str::to_owned);
            let style = ParagraphStyle {
                parent,
                props,
                automatic,
            };
            doc.paragraph_styles.insert(name.to_owned(), style);
        };
        let some = |value: &str| Some(value.to_owned());
        let bold = ParagraphProps {
            font_weight: some("bold"),
            ..ParagraphProps::default()
        };
        let quote = ParagraphProps {
            margin_left: some("1cm"),
            text_align: some("center"),
            ..ParagraphProps::default()
        };
        style("Body", false, None, ParagraphProps::default());
        style("Strong", false, None, bold.clone());
        style("P1", true, Some("Body"), bold.clone());
        style("P2", true, Some("Strong"), bold);
        style("P3", true, Some("Body"), quote);
        for (text, style, props) in paragraphs {
            let run = Run::Text {
                text: (*text).to_owned(),
                style: None,
                props: props.clone(),
                href: None,
            };
            let index = push(&mut doc, BlockKind::Paragraph, vec![run]);
            doc.blocks[index].style = Some((*style).to_owned());
        }
        for name in ["Body", "Strong", "P1", "P2", "P3"] {
            doc.styles.insert(name.to_owned());
        }
        doc
    }

    fn sized(size: &str) -> CharStyle {
        CharStyle {
            font_size: Some(size.to_owned()),
            ..CharStyle::default()
        }
    }

    const TEXT: &str = "Text long enough to be what most of this document is set in.";

    fn places(report: &Report) -> Vec<(&str, &str)> {
        let found = report.diagnostics.iter();
        found.map(|d| (d.rule, d.at.as_str())).collect()
    }

    #[test]
    fn a_line_made_bold_or_large_over_text_is_a_heading_by_hand() {
        let plain = CharStyle::default;
        let doc = styled(&[
            ("Bold", "P1", plain()),
            (TEXT, "Body", plain()),
            ("Large", "Body", sized("14pt")),
            ("  ", "Body", plain()),
            (TEXT, "Body", plain()),
        ]);
        assert!(lint(&doc, &Options::default()).is_empty(), "a hint");
        let report = lint(&doc, &loud());
        assert_eq!(
            places(&report),
            [("direct-heading", "p1"), ("direct-heading", "p3")]
        );
        assert!(report.diagnostics[0].message.contains("(bold)"));
        assert!(report.diagnostics[1].message.contains("(14pt)"));
        let off = Options {
            hints: true,
            off: vec!["direct-heading".to_owned()],
        };
        assert!(lint(&doc, &off).is_empty(), "silenced, not renamed");
    }

    #[test]
    fn what_only_resembles_a_heading_is_formatting() {
        let plain = CharStyle::default;
        let rules = |doc: &Document| {
            let found = lint(doc, &loud()).diagnostics.into_iter();
            found.map(|d| d.rule).collect::<Vec<_>>()
        };
        let long =
            "A bold sentence that goes on for longer than any line which stands over a text would";
        for text in [
            "A note.",
            "(optional)",
            "Dear all,",
            "Name:",
            "A",
            "one\ttwo",
            long,
        ] {
            let doc = styled(&[(text, "P1", plain()), (TEXT, "Body", plain())]);
            assert_eq!(rules(&doc), ["direct-formatting"], "{text:?}");
        }
        // An address: only its last line stands over text.
        let doc = styled(&[
            ("Town Hall", "P1", plain()),
            ("Main Street", "P1", plain()),
            (TEXT, "Body", plain()),
        ]);
        assert_eq!(
            places(&lint(&doc, &loud())),
            [("direct-formatting", "p1"), ("direct-heading", "p2")]
        );
        // Nothing under it, and a real heading under it.
        let mut doc = styled(&[(TEXT, "Body", plain()), ("End", "P1", plain())]);
        assert_eq!(rules(&doc), ["direct-formatting"]);
        push(
            &mut doc,
            BlockKind::Heading { level: 1 },
            vec![Run::Text {
                text: "Next".to_owned(),
                style: None,
                props: plain(),
                href: None,
            }],
        );
        assert_eq!(rules(&doc), ["direct-formatting"]);
        // Barely larger, and the size of the body when the body is set by hand.
        let doc = styled(&[("Note", "Body", sized("12pt")), (TEXT, "Body", plain())]);
        assert_eq!(rules(&doc), ["direct-formatting"]);
        let doc = styled(&[
            ("Note", "Body", sized("14pt")),
            (TEXT, "Body", sized("14pt")),
        ]);
        assert_eq!(rules(&doc), ["direct-formatting"]);
    }

    #[test]
    fn a_look_by_hand_is_reported_once_and_counted() {
        let plain = CharStyle::default;
        let doc = styled(&[
            (TEXT, "Body", plain()),
            (TEXT, "P3", plain()),
            (TEXT, "P3", plain()),
            (TEXT, "Body", sized("9pt")),
        ]);
        let report = lint(&doc, &loud());
        assert_eq!(
            places(&report),
            [("direct-formatting", "p2"), ("direct-formatting", "p4")]
        );
        let said = &report.diagnostics[0].message;
        assert!(said.starts_with("2 whole paragraphs"), "{said}");
        assert!(said.contains("(indented, centred)"), "{said}");
        let said = &report.diagnostics[1].message;
        assert!(said.starts_with("this whole paragraph"), "{said}");
    }

    #[test]
    fn formatting_that_says_nothing_new_or_not_of_all_is_quiet() {
        let doc = styled(&[
            (TEXT, "P2", CharStyle::default()),
            (TEXT, "Body", sized("11pt")),
            (TEXT, "Body", CharStyle::default()),
        ]);
        assert!(lint(&doc, &loud()).is_empty(), "as the named style has it");

        let mut doc = styled(&[(TEXT, "Body", CharStyle::default())]);
        let mut bold = CharStyle::default();
        bold.set_bold(true);
        doc.blocks[0].runs.push(Run::Text {
            text: "bold".to_owned(),
            style: None,
            props: bold,
            href: None,
        });
        assert!(lint(&doc, &loud()).is_empty(), "a word of it");

        let mut doc = styled(&[
            ("Total", "P1", CharStyle::default()),
            (TEXT, "Body", CharStyle::default()),
        ]);
        doc.blocks[0].cell = Some(crate::model::Cell::new("T", 0, 0));
        assert!(lint(&doc, &loud()).is_empty(), "a table's head");
    }

    #[test]
    fn an_image_is_named_as_what_the_projection_cannot_spell() {
        let mut doc = empty();
        push(
            &mut doc,
            BlockKind::Paragraph,
            vec![Run::Image {
                mime: "image/png".to_owned(),
                data: vec![0; 12],
                width: None,
                height: None,
                anchor: None,
                title: None,
                description: None,
            }],
        );
        let report = lint(&doc, &Options::default());
        assert_eq!(ids(&report), ["unspellable"]);
        assert!(report.diagnostics[0].message.contains("image/png"));
    }

    #[test]
    fn a_misspelling_is_reported_only_when_there_is_a_dictionary_to_ask() {
        let mut doc = empty();
        push(
            &mut doc,
            BlockKind::Paragraph,
            vec![Run::Text {
                text: "I recieve it".to_owned(),
                style: None,
                props: CharStyle::default(),
                href: None,
            }],
        );
        assert!(lint(&doc, &Options::default()).is_empty(), "no dictionary");
        let list = crate::spell::tests::List(&["i", "it", "receive"]);
        let report = lint_with(&doc, &Options::default(), Some(&list));
        assert_eq!(ids(&report), ["misspelt"]);
        assert_eq!(report.diagnostics[0].at, "p1+2");
        let off = Options {
            hints: false,
            off: vec!["misspelt".to_owned()],
        };
        assert!(lint_with(&doc, &off, Some(&list)).is_empty());
    }

    #[test]
    fn any_rule_can_be_silenced_by_id() {
        let mut doc = empty();
        push(&mut doc, BlockKind::Heading { level: 1 }, vec![]);
        push(&mut doc, BlockKind::Heading { level: 3 }, vec![]);
        let options = Options {
            hints: false,
            off: vec!["heading-skip".to_owned()],
        };
        assert!(lint(&doc, &options).is_empty());
    }

    #[test]
    fn every_rule_has_a_unique_id_and_a_description() {
        for (i, rule) in RULES.iter().enumerate() {
            assert!(!rule.what.is_empty(), "{} says what it checks", rule.id);
            assert!(
                RULES[..i].iter().all(|other| other.id != rule.id),
                "{} appears twice",
                rule.id
            );
        }
    }

    #[test]
    fn an_empty_document_is_clean() {
        assert!(lint(&empty(), &loud()).is_empty());
        let _ = BlockId(0);
    }
}
