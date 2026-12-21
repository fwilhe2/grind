// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Editing a footnote's or endnote's text with the body's own actions
//! (`doc/text-core.md`, *Footnotes and endnotes*, decision 1).

use crate::{
    Action, App, BlockKind, Caret, Document, Error, Result, block_at, marginal, model, odf, sayable,
};

impl App {
    /// Run `edit` on the text of the note whose mark is at `mark`: an `App` holding the note's
    /// paragraphs as its blocks, so every action the body has works in a note. What it leaves
    /// becomes the note's text in one undo step. Refused, with nothing changed, for a note
    /// holding what a block cannot (a field, a picture, a link, a list), or when `edit` leaves
    /// something there a note's paragraph cannot hold, or fails.
    pub fn in_note<T>(&self, mark: Caret, edit: impl FnOnce(&App) -> Result<T>) -> Result<T> {
        self.mutate(|state| {
            let doc = &mut state.doc;
            let (index, note) = note_at(doc, mark)?;
            let blocks = note.blocks(doc).ok_or_else(|| {
                Error::Refused(
                    "that note holds more than text (a field, a picture, a link or a list), \
                     which editing it would lose"
                        .to_owned(),
                )
            })?;
            let scratch = App::new();
            scratch.state.write().unwrap().doc = text_of(doc, blocks);
            let out = edit(&scratch)?;
            let blocks = scratch.state.read().unwrap().committed().blocks.clone();
            if blocks.iter().flat_map(|block| &block.runs).any(|run| {
                !matches!(
                    run,
                    model::Run::Text { href: None, .. } | model::Run::Tab | model::Run::Break
                )
            }) || blocks
                .iter()
                .any(|block| block.cell.is_some() || !matches!(block.kind, BlockKind::Paragraph))
            {
                return Err(Error::Refused(
                    "a note's paragraphs hold text, tabs and line breaks only".to_owned(),
                ));
            }
            let edited = note.with_blocks(&blocks);
            if edited.paragraphs == note.paragraphs {
                return Ok(out);
            }
            let mut block = doc.blocks[mark.block].clone();
            block.runs[index] = model::Run::Note(Box::new(edited));
            Self::commit(
                state,
                Action::SetBlock {
                    index: mark.block,
                    block: Box::new(block),
                },
            )?;
            Ok(out)
        })
    }
}

impl App {
    /// Cite a new footnote at `at`, or with `endnote` an endnote, holding `text`; it is counted
    /// with the rest in the same undo step. Refused in a table cell, whose footnotes are not set
    /// on the page, in a Markdown document, and where its class is counted again on every page.
    pub fn insert_note(&self, at: Caret, endnote: bool, text: &str) -> Result<()> {
        self.mutate(|state| {
            let what = if endnote { "an endnote" } else { "a footnote" };
            sayable(state, Some(what))?;
            let mut block = block_at(state, at.block)?;
            if block.cell.is_some() {
                return Err(Error::Refused(format!(
                    "{what} in a table cell is not set on the page; cite it outside the table"
                )));
            }
            let look = &state.doc.note_look;
            if (if endnote {
                &look.endnote
            } else {
                &look.footnote
            })
            .restarts
            {
                return Err(Error::Refused(format!(
                    "this document counts its notes again on every page or chapter, which \
                     needs its pages; {what} is not inserted"
                )));
            }
            let note = marginal::Note::new(&state.doc, endnote, text);
            let (mut runs, tail) = model::split_runs(&block.runs, at.offset.min(block.len()));
            runs.push(model::Run::Note(Box::new(note)));
            runs.extend(tail);
            block.runs = runs;
            Self::commit(
                state,
                Action::SetBlock {
                    index: at.block,
                    block: Box::new(block),
                },
            )
        })
    }
}

impl App {
    /// The note cited at `at` or just before it, as its mark's place and its text, paragraphs
    /// separated by newlines: what an Edit Note command offers.
    #[must_use]
    pub fn note_near(&self, at: Caret) -> Option<(Caret, String)> {
        let state = self.state.read().unwrap();
        let doc = state.committed();
        std::iter::once(at.offset)
            .chain(at.offset.checked_sub(1))
            .find_map(|offset| {
                let mark = Caret {
                    block: at.block,
                    offset,
                };
                let (_, note) = note_at(&doc, mark).ok()?;
                let text: Vec<String> = note.read().iter().map(model::Block::text).collect();
                Some((mark, text.join("\n")))
            })
    }

    /// Make the text of the note cited at `mark` read `text`, a newline starting a paragraph.
    /// Only what differs is replaced, so the formatting of the rest stays.
    pub fn set_note_text(&self, mark: Caret, text: &str) -> Result<()> {
        self.in_note(mark, |note| {
            let old: Vec<char> = note
                .state
                .read()
                .unwrap()
                .committed()
                .text()
                .chars()
                .collect();
            let new: Vec<char> = text.chars().collect();
            let head = old.iter().zip(&new).take_while(|(a, b)| a == b).count();
            let tail = old[head..]
                .iter()
                .rev()
                .zip(new[head..].iter().rev())
                .take_while(|(a, b)| a == b)
                .count();
            let from = note.caret_at_char(head);
            note.erase(from, note.caret_at_char(old.len() - tail))?;
            let middle: String = new[head..new.len() - tail].iter().collect();
            let mut at = from;
            for (n, line) in middle.split('\n').enumerate() {
                if n > 0 {
                    note.split_block(at)?;
                    at = Caret {
                        block: at.block + 1,
                        offset: 0,
                    };
                }
                note.insert_text(at, line)?;
                at.offset += line.chars().count();
            }
            Ok(())
        })
    }

    /// The caret `n` characters into the document's text, each block boundary counting one.
    fn caret_at_char(&self, mut n: usize) -> Caret {
        let state = self.state.read().unwrap();
        let blocks = &state.committed().blocks;
        for (block, b) in blocks.iter().enumerate() {
            if n <= b.len() {
                return Caret { block, offset: n };
            }
            n -= b.len() + 1;
        }
        Caret {
            block: blocks.len().saturating_sub(1),
            offset: blocks.last().map_or(0, model::Block::len),
        }
    }
}

/// The run of the note whose mark is at `mark`, and its index in the block's runs.
fn note_at(doc: &Document, mark: Caret) -> Result<(usize, marginal::Note)> {
    let block = doc
        .blocks
        .get(mark.block)
        .ok_or_else(|| Error::Refused("that block is not in the document".to_owned()))?;
    let mut offset = 0;
    for (index, run) in block.runs.iter().enumerate() {
        if offset == mark.offset
            && let model::Run::Note(note) = run
        {
            return Ok((index, (**note).clone()));
        }
        offset += run.len();
        if offset > mark.offset {
            break;
        }
    }
    Err(Error::Refused(
        "no footnote or endnote is cited there".to_owned(),
    ))
}

/// A document holding `blocks` and what `doc` says of how text looks — its styles — and
/// nothing of the file it came from.
fn text_of(doc: &mut Document, blocks: Vec<model::Block>) -> Document {
    let body = std::mem::take(&mut doc.blocks);
    let source = doc.source.take();
    let projection = doc.projection_source.take();
    let markdown = doc.markdown.take();
    let mut text = doc.clone();
    doc.blocks = body;
    doc.source = source;
    doc.projection_source = projection;
    doc.markdown = markdown;
    text.blocks = blocks;
    text.sections.clear();
    text.edits = odf::source::Edits::default();
    text
}
