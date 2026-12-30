// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Grammar in a text document (`doc/grammar.md`): each block checked as one paragraph, without
//! the runs spelling also leaves alone, and each finding addressed by block.

pub use grind_core::grammar::{Checker, Finding, Kind, Paragraph};

use crate::model::Block;

/// One finding in one block. The finding's range counts characters into the block's text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Flag {
    pub block: usize,
    pub finding: Finding,
    /// The text it covers, as the checker read it.
    pub covers: String,
    /// In a footnote or endnote, where its mark is; `block` is then the paragraph in the note.
    pub mark: Option<crate::Caret>,
}

impl Flag {
    /// `p12+40`, or `p12+40/p1+3` in the note marked at `p12+40` — where the finding starts, in
    /// the address every verb takes.
    #[must_use]
    pub fn address(&self) -> String {
        let at = crate::loc::format_offset(self.block, self.finding.range.start);
        match self.mark {
            Some(mark) => format!(
                "{}/{at}",
                crate::loc::format_offset(mark.block, mark.offset)
            ),
            None => at,
        }
    }

    /// Where the finding starts in the body, or the mark of the note it is in.
    #[must_use]
    pub fn caret(&self) -> crate::Caret {
        self.mark.unwrap_or(crate::Caret {
            block: self.block,
            offset: self.finding.range.start,
        })
    }
}

/// Every finding `checker` makes in `blocks` — `(index, block)` — in `language` when the document
/// states one.
pub(crate) fn check_blocks<'a>(
    blocks: impl IntoIterator<Item = (usize, &'a Block)>,
    language: Option<&str>,
    checker: &dyn Checker,
) -> Vec<Flag> {
    blocks
        .into_iter()
        .flat_map(|(index, block)| {
            let text = block.text();
            let skip = crate::spell::skipped(block);
            let findings = checker.check(&Paragraph {
                text: &text,
                skip: &skip,
                language,
            });
            grind_core::grammar::outside(findings, &skip)
                .into_iter()
                .map(|finding| Flag {
                    block: index,
                    covers: (text.chars())
                        .skip(finding.range.start)
                        .take(finding.range.len())
                        .collect(),
                    finding,
                    mark: None,
                })
                .collect::<Vec<_>>()
        })
        .collect()
}

/// [`check_blocks`] over `doc`'s footnotes and endnotes, each flag carrying its note's mark.
pub(crate) fn check_notes(
    doc: &crate::model::Document,
    language: Option<&str>,
    checker: &dyn Checker,
) -> Vec<Flag> {
    let mut flags = Vec::new();
    for (mark, paragraphs) in crate::note::read(doc) {
        flags.extend(
            check_blocks(paragraphs.iter().enumerate(), language, checker)
                .into_iter()
                .map(|flag| Flag {
                    mark: Some(mark),
                    ..flag
                }),
        );
    }
    flags
}
