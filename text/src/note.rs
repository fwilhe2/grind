// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A footnote's or endnote's text as blocks, so the body's actions edit it
//! (`issues/notes-in-the-core.md`, decision 1), and the blocks back as the note's paragraphs.

use crate::marginal::{Look, Note, Paragraph, Part};
use crate::model::{Block, BlockId, BlockKind, Document, Run};

impl Note {
    /// Its paragraphs as blocks with ids from `doc`, or `None` when one holds what a block cannot
    /// (a field, a picture, a link, a list), which an edit would lose.
    pub(crate) fn blocks(&self, doc: &mut Document) -> Option<Vec<Block>> {
        if !self.plain {
            return None;
        }
        self.blocks_with(&mut || doc.next_id())
    }

    /// The blocks of a note edited since it was read, which [`Note::with_blocks`] made: what
    /// writing it writes.
    pub(crate) fn edited_blocks(&self, id: &mut dyn FnMut() -> BlockId) -> Vec<Block> {
        self.blocks_with(id).unwrap_or_default()
    }

    fn blocks_with(&self, id: &mut dyn FnMut() -> BlockId) -> Option<Vec<Block>> {
        self.paragraphs
            .iter()
            .map(|paragraph| {
                if paragraph.cell.is_some()
                    || !paragraph.pictures.is_empty()
                    || !paragraph.lines.is_empty()
                {
                    return None;
                }
                let mut block = Block::new(id(), BlockKind::Paragraph);
                block.style.clone_from(&paragraph.style);
                for (at, part) in paragraph.parts.iter().enumerate() {
                    let Part::Text(text) = part else {
                        return None;
                    };
                    let look = paragraph.looks.get(at).cloned().unwrap_or_default();
                    runs_of(text, &look, &mut block.runs);
                }
                crate::model::coalesce(&mut block.runs);
                Some(block)
            })
            .collect()
    }

    /// This note holding `blocks` as its text: written from them from now on, not as its bytes.
    pub(crate) fn with_blocks(&self, blocks: &[Block]) -> Note {
        Note {
            xml: None,
            paragraphs: blocks.iter().map(paragraph_of).collect(),
            ..self.clone()
        }
    }
}

/// A paragraph's text as runs: a tab and a line break each their own.
fn runs_of(text: &str, look: &Look, runs: &mut Vec<Run>) {
    let mut rest = text;
    while !rest.is_empty() {
        let cut = rest.find(['\t', '\n']).unwrap_or(rest.len());
        if cut > 0 {
            runs.push(Run::Text {
                text: rest[..cut].to_owned(),
                style: look.names.clone(),
                props: look.props.clone(),
                href: None,
            });
        }
        match rest[cut..].chars().next() {
            Some('\t') => runs.push(Run::Tab),
            Some(_) => runs.push(Run::Break),
            None => break,
        }
        rest = &rest[cut + 1..];
    }
}

/// A block as a note's paragraph, a tab as `\t` and a break as `\n` in its look.
fn paragraph_of(block: &Block) -> Paragraph {
    let mut paragraph = Paragraph {
        style: block.style.clone(),
        ..Paragraph::default()
    };
    let mut look = Look::default();
    for run in &block.runs {
        if let Run::Text { style, props, .. } = run {
            look = Look {
                names: style.clone(),
                props: props.clone(),
            };
        }
        match run {
            Run::Text { text, .. } => paragraph.push_text(text, &look),
            Run::Tab => paragraph.push_text("\t", &look),
            Run::Break => paragraph.push_text("\n", &look),
            _ => {}
        }
    }
    paragraph
}
