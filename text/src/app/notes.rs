// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Editing a footnote's or endnote's text with the body's own actions
//! (`issues/notes-in-the-core.md`, decision 1).

use crate::*;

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
                Error::Xml(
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
                return Err(Error::Xml(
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

/// The run of the note whose mark is at `mark`, and its index in the block's runs.
fn note_at(doc: &Document, mark: Caret) -> Result<(usize, marginal::Note)> {
    let block = doc
        .blocks
        .get(mark.block)
        .ok_or_else(|| Error::Xml("that block is not in the document".to_owned()))?;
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
    Err(Error::Xml(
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
