// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Spelling in a text document (`doc/spelling.md`): where a block's words are, which runs are not
//! prose, and where a misspelling is reported. What a word is is `grind_core::spell`'s,
//! re-exported. Not prose: a code block, a link's text, a monospace run (`` `code` ``), a field
//! or a footnote.

use std::ops::Range;

pub use grind_core::spell::{GUESS_SAMPLE, Lexicon, known, normalise};

use crate::model::{Block, Run};
use crate::style::CharStyle;

/// One word a [`Lexicon`] does not know, and where. `offset` and `len` count characters, so
/// `p12+40` is where it starts and a shell selects `[offset, offset + len)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Misspelling {
    pub block: usize,
    pub offset: usize,
    pub len: usize,
    pub word: String,
    /// In a footnote or endnote, where the word starts in its text; `block` and `offset` are then
    /// its mark's.
    pub note: Option<crate::Caret>,
}

impl Misspelling {
    /// `p12+40`, or `p12+40/p1+3` in the note marked at `p12+40` — the address `grind text get`, a
    /// go-to box and a problems pane all take.
    #[must_use]
    pub fn address(&self) -> String {
        let at = crate::loc::format_offset(self.block, self.offset);
        match self.note {
            Some(place) => format!(
                "{at}/{}",
                crate::loc::format_offset(place.block, place.offset)
            ),
            None => at,
        }
    }

    /// Where the word starts, for [`crate::find::step`] to step between.
    #[must_use]
    pub fn caret(&self) -> crate::Caret {
        crate::Caret {
            block: self.block,
            offset: self.offset,
        }
    }

    /// Whether this is the word being typed — the caret at its end — which every shell leaves
    /// alone while nothing is selected.
    #[must_use]
    pub fn being_typed(&self, caret: crate::Caret) -> bool {
        caret.block == self.block && caret.offset == self.offset + self.len
    }
}

/// Whether a run is set as something other than prose: a link's text, or a monospace run.
fn prose_run(props: &CharStyle, href: Option<&str>) -> bool {
    if href.is_some() {
        return false;
    }
    let Some(family) = props.font_family.as_deref() else {
        return true;
    };
    let family = family.to_ascii_lowercase();
    !(family == crate::markdown::MONOSPACE
        || family.contains("mono")
        || family.contains("courier")
        || family.contains("code")
        || family.contains("consol"))
}

/// The character ranges of `block` that are not prose: a code block whole, runs [`prose_run`]
/// refuses, and runs that are not text (a field, a footnote).
pub(crate) fn skipped(block: &Block) -> Vec<Range<usize>> {
    if crate::markdown::is_literal(block.style.as_deref()) {
        return std::iter::once(0..block.len()).collect();
    }
    let mut out = Vec::new();
    let mut at = 0;
    for run in &block.runs {
        let len = run.len();
        let prose = match run {
            Run::Text { props, href, .. } => prose_run(props, href.as_deref()),
            Run::Kept { .. } | Run::Note(_) => false,
            _ => true,
        };
        if !prose {
            out.push(at..at + len);
        }
        at += len;
    }
    out
}

/// Every word of one block to check, as `(range, word)` — [`grind_core::spell::candidates`] less
/// the block's non-prose runs.
#[must_use]
pub(crate) fn candidates(block: &Block) -> Vec<(Range<usize>, String)> {
    grind_core::spell::candidates(&block.text(), &skipped(block))
}

/// Every word of `block` that `lexicon` does not know.
pub(crate) fn check_block(block: &Block, index: usize, lexicon: &dyn Lexicon) -> Vec<Misspelling> {
    candidates(block)
        .into_iter()
        .filter(|(_, word)| !known(lexicon, word))
        .map(|(range, word)| Misspelling {
            block: index,
            offset: range.start,
            len: range.len(),
            word,
            note: None,
        })
        .collect()
}

/// Every word of `doc`'s footnotes and endnotes that `lexicon` does not know, each placed by its
/// note's mark.
pub(crate) fn check_notes(doc: &crate::model::Document, lexicon: &dyn Lexicon) -> Vec<Misspelling> {
    let mut wrong = Vec::new();
    for (mark, paragraphs) in crate::note::read(doc) {
        for (index, paragraph) in paragraphs.iter().enumerate() {
            wrong.extend(
                check_block(paragraph, index, lexicon)
                    .into_iter()
                    .map(|word| Misspelling {
                        block: mark.block,
                        offset: mark.offset,
                        note: Some(word.caret()),
                        ..word
                    }),
            );
        }
    }
    wrong
}

/// The first [`GUESS_SAMPLE`] checkable words of `blocks`, for a guess at the language.
pub(crate) fn sample<'a>(blocks: impl IntoIterator<Item = &'a Block>) -> Vec<String> {
    blocks
        .into_iter()
        .flat_map(|block| candidates(block).into_iter().map(|(_, word)| word))
        .take(GUESS_SAMPLE)
        .collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::model::{BlockId, BlockKind};

    /// A lexicon over a fixed list, lower-casing the way Hunspell accepts a capitalised word at
    /// the start of a sentence.
    pub(crate) struct List(pub &'static [&'static str]);

    impl Lexicon for List {
        fn knows(&self, word: &str) -> bool {
            self.0.contains(&word) || self.0.contains(&word.to_lowercase().as_str())
        }
        fn suggest(&self, word: &str) -> Vec<String> {
            self.0
                .iter()
                .filter(|w| w.len() == word.len() && w.chars().next() == word.chars().next())
                .map(|w| (*w).to_owned())
                .collect()
        }
        fn language(&self) -> &'static str {
            "en-US"
        }
    }

    fn block(runs: Vec<Run>) -> Block {
        let mut block = Block::new(BlockId(0), BlockKind::Paragraph);
        block.runs = runs;
        block
    }

    fn text(s: &str) -> Run {
        Run::Text {
            text: s.to_owned(),
            style: None,
            props: CharStyle::default(),
            href: None,
        }
    }

    fn found(b: &Block) -> Vec<String> {
        candidates(b).into_iter().map(|(_, w)| w).collect()
    }

    #[test]
    fn urls_addresses_paths_and_code_are_not_prose() {
        let b = block(vec![text(
            "see https://exmaple.org or me@exmaple.org in src/lib.rs, e.g. snake_case a=b ok",
        )]);
        assert_eq!(found(&b), ["see", "or", "in", "ok"]);
    }

    #[test]
    fn a_link_and_a_monospace_run_are_skipped_and_the_rest_of_the_block_is_not() {
        let code = CharStyle {
            font_family: Some(crate::markdown::MONOSPACE.to_owned()),
            ..CharStyle::default()
        };
        let b = block(vec![
            text("run "),
            Run::Text {
                text: "cargoo".to_owned(),
                style: None,
                props: code,
                href: None,
            },
            text(" and "),
            Run::Text {
                text: "clik".to_owned(),
                style: None,
                props: CharStyle::default(),
                href: Some("https://x.test".to_owned()),
            },
            Run::Tab,
            text("here"),
        ]);
        assert_eq!(found(&b), ["run", "and", "here"]);
    }

    #[test]
    fn a_misspelling_is_where_the_word_is_counted_in_characters() {
        let b = block(vec![text("Grüße, I recieve it")]);
        let list = List(&["i", "it", "receive", "grüße"]);
        let got = check_block(&b, 4, &list);
        assert_eq!(
            got,
            [Misspelling {
                block: 4,
                offset: 9,
                len: 7,
                word: "recieve".to_owned(),
                note: None,
            }]
        );
        assert_eq!(got[0].address(), "p5+9");
    }

    #[test]
    fn a_correction_keeps_the_words_formatting_and_is_one_undo() {
        let app = crate::App::new();
        app.insert(0, BlockKind::Paragraph, "I recieve it").unwrap();
        let at = crate::Caret {
            block: 0,
            offset: 2,
        };
        let bold = CharStyle {
            font_weight: Some("bold".to_owned()),
            ..CharStyle::default()
        };
        let end = crate::Caret { offset: 9, ..at };
        app.set_char_style(at, end, &bold).unwrap();
        assert!(
            app.correct(at, "recieved", "received").is_err(),
            "a stale word is refused"
        );
        app.correct(at, "recieve", "receive").unwrap();
        assert_eq!(app.input_text(0).unwrap(), "I receive it");
        assert_eq!(
            app.char_style(at, end).unwrap().font_weight.as_deref(),
            Some("bold")
        );
        app.undo();
        assert_eq!(app.input_text(0).unwrap(), "I recieve it");
    }

    #[test]
    fn a_word_is_being_typed_only_with_the_caret_at_its_end() {
        let word = Misspelling {
            block: 2,
            offset: 3,
            len: 4,
            word: "recu".into(),
            note: None,
        };
        let typed = |block, offset| word.being_typed(crate::Caret { block, offset });
        assert!(typed(2, 7));
        assert!(!typed(2, 6));
        assert!(!typed(1, 7));
    }

    #[test]
    fn a_monospace_family_by_any_name_is_not_prose() {
        let prose = |family: Option<&str>| {
            let props = CharStyle {
                font_family: family.map(str::to_owned),
                ..CharStyle::default()
            };
            prose_run(&props, None)
        };
        for family in [
            crate::markdown::MONOSPACE,
            "Liberation Mono",
            "Courier New",
            "Source Code Pro",
            "Consolas",
        ] {
            assert!(!prose(Some(family)), "{family}");
        }
        assert!(prose(Some("Liberation Serif")));
        assert!(prose(None));
        assert!(!prose_run(&CharStyle::default(), Some("https://x.org")));
    }

    #[test]
    fn a_sample_is_the_words_of_the_blocks_in_order() {
        let app = crate::App::new();
        app.set_text(0, "Guten Morgen").unwrap();
        app.insert(1, BlockKind::Paragraph, "allerseits").unwrap();
        let state = app.state.read().unwrap();
        assert_eq!(sample(&state.doc.blocks), ["Guten", "Morgen", "allerseits"]);
    }

    #[test]
    fn the_app_checks_only_once_a_lexicon_is_attached() {
        let app = crate::App::new();
        app.insert(0, BlockKind::Paragraph, "I recieve it").unwrap();
        assert!(
            app.misspellings(0..10).is_empty(),
            "{:?}",
            app.misspellings(0..10)
        );
        assert_eq!(app.spelling_language(), None);
        app.set_lexicon(Some(std::sync::Arc::new(List(&["i", "it", "receive"]))));
        assert_eq!(app.spelling_language().as_deref(), Some("en-US"));
        let found = app.misspellings(0..10);
        assert_eq!(found.len(), 1);
        app.insert(0, BlockKind::Paragraph, "it").unwrap();
        let later = app.misspellings(1..10);
        assert_eq!(later.len(), 1);
        assert_eq!(
            (later[0].block, later[0].offset),
            (1, 2),
            "counted from the document's start"
        );
        assert_eq!(app.suggest("recieve"), ["receive"]);
        assert_eq!(
            app.lint(&grind_core::lint::Options::default()).diagnostics[0].rule,
            "misspelt"
        );
    }

    #[test]
    fn the_stated_language_is_the_standard_styles_over_the_default() {
        let fodt = |styles: &str| {
            format!(
                r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:styles>{styles}</office:styles>
 <office:body><office:text><text:p>Hallo</text:p></office:text></office:body>
</office:document>"#
            )
        };
        let app = crate::App::new();
        app.open_bytes("a.fodt", fodt("").as_bytes()).unwrap();
        assert_eq!(app.language(), None);
        let default = r#"<style:default-style style:family="paragraph"><style:text-properties fo:language="de" fo:country="DE"/></style:default-style>"#;
        app.open_bytes("a.fodt", fodt(default).as_bytes()).unwrap();
        assert_eq!(app.language().as_deref(), Some("de-DE"));
        let standard = format!(
            r#"{default}<style:style style:name="Standard" style:family="paragraph"><style:text-properties fo:language="en" fo:country="GB"/></style:style>"#
        );
        app.open_bytes("a.fodt", fodt(&standard).as_bytes())
            .unwrap();
        assert_eq!(app.language().as_deref(), Some("en-GB"));
        let stated = |language: &str, country: &str| {
            let style = format!(
                r#"<style:style style:name="Standard" style:family="paragraph"><style:text-properties fo:language="{language}" fo:country="{country}"/></style:style>"#
            );
            app.open_bytes("a.fodt", fodt(&style).as_bytes()).unwrap();
            app.language()
        };
        assert_eq!(stated("en", "none").as_deref(), Some("en"));
        assert_eq!(stated("en", "").as_deref(), Some("en"));
        assert_eq!(stated("none", "DE"), None);
        assert_eq!(stated("", "DE"), None);
        assert_eq!(stated("zxx", "none").as_deref(), Some("zxx"));
    }
}
