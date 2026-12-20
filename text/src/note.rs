// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A footnote's or endnote's text as blocks, so the body's actions edit it (`doc/text-core.md`,
//! *Footnotes and endnotes*, decision 1), and the blocks back as the note's paragraphs.

use crate::Caret;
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

    /// Its paragraphs as blocks to read, a field, a picture or a drawing left out.
    pub(crate) fn read(&self) -> Vec<Block> {
        self.paragraphs
            .iter()
            .map(|paragraph| {
                let mut read = Block::new(BlockId(0), BlockKind::Paragraph);
                read.style.clone_from(&paragraph.style);
                for (at, part) in paragraph.parts.iter().enumerate() {
                    if let Part::Text(text) = part {
                        let look = paragraph.looks.get(at).cloned().unwrap_or_default();
                        runs_of(text, &look, &mut read.runs);
                    }
                }
                read
            })
            .collect()
    }

    /// A new note holding `text` as one paragraph in Writer's style for its class (fact 94), with
    /// an id no note or kept element of `doc` has. Its mark is counted when it is cited.
    pub(crate) fn new(doc: &Document, endnote: bool, text: &str) -> Note {
        let id = unused_id(doc);
        let mut paragraph = Paragraph {
            style: Some(if endnote { "Endnote" } else { "Footnote" }.to_owned()),
            ..Paragraph::default()
        };
        paragraph.push_text(text, &Look::default());
        Note {
            xml: None,
            id: Some(id),
            citation: String::new(),
            label: None,
            endnote,
            paragraphs: vec![paragraph],
            plain: true,
        }
    }

    /// A note spelled in a projection: its paragraphs, each with its style when it is not its
    /// class's own, its mark when it has one of its own. Its id and number come when it is read.
    pub(crate) fn spelled(
        endnote: bool,
        label: Option<String>,
        paragraphs: &[(Option<String>, Vec<Run>)],
    ) -> Note {
        let own = if endnote { "Endnote" } else { "Footnote" };
        let blocks: Vec<Block> = paragraphs
            .iter()
            .map(|(style, runs)| {
                let mut block = Block::new(BlockId(0), BlockKind::Paragraph);
                block.style = Some(style.clone().unwrap_or_else(|| own.to_owned()));
                block.runs.clone_from(runs);
                block
            })
            .collect();
        Note {
            xml: None,
            id: None,
            citation: label.clone().unwrap_or_default(),
            label,
            endnote,
            paragraphs: blocks.iter().map(paragraph_of).collect(),
            plain: true,
        }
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
    for piece in text.split_inclusive(['\t', '\n']) {
        let body = piece.trim_end_matches(['\t', '\n']);
        if !body.is_empty() {
            runs.push(Run::Text {
                text: body.to_owned(),
                style: look.names.clone(),
                props: look.props.clone(),
                href: None,
            });
        }
        match piece.chars().next_back() {
            Some('\t') => runs.push(Run::Tab),
            Some('\n') => runs.push(Run::Break),
            _ => {}
        }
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

/// Each note's paragraphs as blocks to read, with its mark's place: what search and spelling
/// read. A field, a picture or a drawing in a note is left out, so it shows nothing here.
pub(crate) fn read(doc: &Document) -> Vec<(Caret, Vec<Block>)> {
    let mut notes = Vec::new();
    for (block, runs) in doc.blocks.iter().enumerate() {
        let mut offset = 0;
        for run in &runs.runs {
            if let Run::Note(note) = run {
                notes.push((Caret { block, offset }, note.read()));
            }
            offset += run.len();
        }
    }
    notes
}

/// `ftn1`, `ftn2`, …, as Writer names its notes: the first that no note of `doc` has and no kept
/// element's attributes hold.
fn unused_id(doc: &Document) -> String {
    let taken: Vec<&str> = doc
        .blocks
        .iter()
        .flat_map(|block| &block.runs)
        .filter_map(|run| match run {
            Run::Note(note) => note.id.as_deref(),
            Run::Kept { xml, .. } => Some(xml.as_str()),
            _ => None,
        })
        .collect();
    (1..=u32::MAX)
        .map(|n| format!("ftn{n}"))
        .find(|id| {
            let quoted = format!("\"{id}\"");
            !taken.iter().any(|t| *t == id || t.contains(&quoted))
        })
        .unwrap_or_default()
}

/// A document read from a projection, whose notes are spelled without an id or a number: each
/// given an id, and every mark counted (fact 92).
pub(crate) fn settle(doc: &mut Document) {
    for index in 0..doc.blocks.len() {
        for at in 0..doc.blocks[index].runs.len() {
            if matches!(&doc.blocks[index].runs[at], Run::Note(note) if note.id.is_none()) {
                let id = unused_id(doc);
                if let Run::Note(note) = &mut doc.blocks[index].runs[at] {
                    note.id = Some(id);
                }
            }
        }
    }
    for (index, block) in recounted(doc) {
        doc.blocks[index] = block;
    }
}

/// Each note's class and mark, in document order: what an edit is compared by, to tell whether
/// it moved, took out or added a note.
pub(crate) fn marks(doc: &Document) -> Vec<(bool, &str)> {
    doc.blocks
        .iter()
        .flat_map(|block| &block.runs)
        .filter_map(|run| match run {
            Run::Note(note) => Some((note.endnote, note.citation.as_str())),
            _ => None,
        })
        .collect()
}

/// The blocks whose notes are counted to marks other than theirs, with the marks Writer counts
/// (`doc/odt-format.md` §5c fact 92): per class in document order, in the configured format from
/// one past `text:start-value`. A note with a label of its own keeps it and takes no number, and
/// a class counted again on every page or chapter is left as it is. A `text:note-ref` showing a
/// counted note's number as text shows the new one.
pub(crate) fn recounted(doc: &Document) -> Vec<(usize, Block)> {
    let look = &doc.note_look;
    let mut counts = [look.footnote.start, look.endnote.start];
    let mut marks = Vec::new();
    let mut by_id = std::collections::HashMap::new();
    for (index, block) in doc.blocks.iter().enumerate() {
        if block.generated.is_some() {
            continue;
        }
        for (at, run) in block.runs.iter().enumerate() {
            let Run::Note(note) = run else {
                continue;
            };
            let citations = if note.endnote {
                &look.endnote
            } else {
                &look.footnote
            };
            if note.label.is_some() || citations.restarts {
                continue;
            }
            let count = &mut counts[usize::from(note.endnote)];
            *count += 1;
            let default = if note.endnote { "i" } else { "1" };
            let mark =
                crate::numbering::number(*count, citations.format.as_deref().unwrap_or(default));
            if let Some(id) = &note.id {
                by_id.insert(id.as_str(), mark.clone());
            }
            marks.push((index, at, mark));
        }
    }
    let mut marks = marks.into_iter().peekable();
    let mut changed = Vec::new();
    for (index, block) in doc.blocks.iter().enumerate() {
        if block.generated.is_some() {
            continue;
        }
        let mut runs = None;
        while let Some((_, at, mark)) = marks.next_if(|(i, ..)| *i == index) {
            if let Run::Note(note) = &block.runs[at]
                && mark != note.citation
                && let Some(marked) = note.marked(&mark)
            {
                runs.get_or_insert_with(|| block.runs.clone())[at] = Run::Note(Box::new(marked));
            }
        }
        for (at, run) in block.runs.iter().enumerate() {
            if let Run::Kept { xml, text } = run
                && let Some(id) = counted_ref(xml)
                && let Some(mark) = by_id.get(id)
                && mark != text
                && let Some(xml) = with_content(xml, "note-ref", mark)
            {
                runs.get_or_insert_with(|| block.runs.clone())[at] = Run::Kept {
                    xml,
                    text: mark.clone(),
                };
            }
        }
        if let Some(runs) = runs {
            changed.push((
                index,
                Block {
                    runs,
                    ..block.clone()
                },
            ));
        }
    }
    changed
}

/// The note a `text:note-ref` names, when it shows that note's number as text
/// (`text:reference-format="text"`, fact 92); any other reference format is not measured.
fn counted_ref(xml: &str) -> Option<&str> {
    let start = &xml[..xml.find('>')?];
    let local = start.split_whitespace().next()?;
    if !local.ends_with(":note-ref") && local != "<note-ref" {
        return None;
    }
    let attribute = |name: &str| {
        let at = start.find(&format!(":{name}=\""))? + name.len() + 3;
        start.get(at..).and_then(|rest| rest.split('"').next())
    };
    (attribute("reference-format")? == "text").then_some(())?;
    attribute("ref-name")
}

/// Whether two blocks differ in their notes' marks, and the references showing them, and
/// nothing else.
pub(crate) fn only_marks(a: &Block, b: &Block) -> bool {
    let unmarked = |block: &Block| {
        let mut block = block.clone();
        for run in &mut block.runs {
            match run {
                Run::Note(note) => {
                    note.citation.clear();
                    note.xml = None;
                }
                Run::Kept { xml, text } if counted_ref(xml).is_some() => {
                    if let Some(bare) = with_content(xml, "note-ref", "") {
                        *xml = bare;
                    }
                    text.clear();
                }
                _ => {}
            }
        }
        block
    };
    a != b && unmarked(a) == unmarked(b)
}

impl Note {
    /// This note shown as `mark`: an untouched one keeps its element's bytes with the citation's
    /// text spliced in. `None` when its element holds no citation to put it in.
    fn marked(&self, mark: &str) -> Option<Note> {
        let xml = match &self.xml {
            Some(xml) => Some(with_content(xml, "note-citation", mark)?),
            None => None,
        };
        Some(Note {
            xml,
            citation: mark.to_owned(),
            ..self.clone()
        })
    }
}

/// An element with the text of its first `local` element (in whatever prefix the file gives it)
/// replaced: a note's `text:note-citation`, which holds text only (rng:8481), or a
/// `text:note-ref` itself.
fn with_content(xml: &str, local: &str, mark: &str) -> Option<String> {
    let tag = xml.find(local)?;
    let open = xml[..tag].rfind('<')?;
    let name = &xml[open + 1..tag + local.len()];
    let end = tag + xml[tag..].find('>')?;
    let text = grind_core::odf::xml::esc(mark);
    if xml[..end].ends_with('/') {
        return Some(format!(
            "{}>{text}</{name}>{}",
            &xml[..end - 1],
            &xml[end + 1..]
        ));
    }
    let close = end + xml[end..].find(&format!("</{name}>"))?;
    Some(format!("{}{text}{}", &xml[..=end], &xml[close..]))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tab_and_a_line_break_are_runs_of_their_own() {
        let mut runs = Vec::new();
        runs_of("a\tb\n\ncd\t", &Look::default(), &mut runs);
        let plain = |text: &str| Run::Text {
            text: text.to_owned(),
            style: None,
            props: crate::style::CharStyle::default(),
            href: None,
        };
        assert_eq!(
            runs,
            [
                plain("a"),
                Run::Tab,
                plain("b"),
                Run::Break,
                Run::Break,
                plain("cd"),
                Run::Tab
            ]
        );
    }

    fn note(paragraph: Paragraph) -> Note {
        Note {
            xml: None,
            id: None,
            citation: "1".to_owned(),
            label: None,
            endnote: false,
            paragraphs: vec![paragraph],
            plain: true,
        }
    }

    fn text(part: &str) -> Paragraph {
        Paragraph {
            parts: vec![Part::Text(part.to_owned())],
            ..Paragraph::default()
        }
    }

    #[test]
    fn a_note_paragraph_in_a_table_cell_or_with_a_line_is_not_a_block() {
        let mut ids = 0..;
        let mut id = || BlockId(ids.next().unwrap_or(0));
        assert!(note(text("plain")).blocks_with(&mut id).is_some());
        let in_cell = Paragraph {
            cell: Some(crate::model::Cell {
                table: "T".to_owned(),
                row: 0,
                column: 0,
                columns_spanned: 1,
                rows_spanned: 1,
            }),
            ..text("in a cell")
        };
        assert!(note(in_cell).blocks_with(&mut id).is_none());
        let lined = Paragraph {
            lines: vec![crate::marginal::Line {
                from: (0.0, 0.0),
                to: (10.0, 0.0),
                rel: ("paragraph".to_owned(), "paragraph".to_owned()),
                width: 0.2,
                color: "#000000".to_owned(),
            }],
            ..text("over a rule")
        };
        assert!(note(lined).blocks_with(&mut id).is_none());
    }

    #[test]
    fn a_blocks_tab_and_break_are_a_note_paragraphs_text() {
        let mut block = Block::new(BlockId(0), BlockKind::Paragraph);
        block.runs = vec![Run::plain("a"), Run::Tab, Run::plain("b"), Run::Break];
        assert_eq!(paragraph_of(&block).parts, text("a\tb\n").parts);
    }

    #[test]
    fn a_new_note_takes_no_id_a_kept_element_names() {
        let mut doc = Document::default();
        doc.blocks[0].runs.push(Run::Kept {
            xml: r#"<text:note-ref text:ref-name="ftn1">1</text:note-ref>"#.to_owned(),
            text: "1".to_owned(),
        });
        assert_eq!(unused_id(&doc), "ftn2");
    }

    #[test]
    fn a_counted_reference_names_its_note_in_any_prefix() {
        let refers = |xml: &str| counted_ref(xml).map(str::to_owned);
        assert_eq!(
            refers(
                r#"<text:note-ref text:reference-format="text" text:ref-name="ftn1">1</text:note-ref>"#
            ),
            Some("ftn1".to_owned())
        );
        assert_eq!(
            refers(r#"<note-ref text:reference-format="text" text:ref-name="ftn2">2</note-ref>"#),
            Some("ftn2".to_owned())
        );
        assert_eq!(
            refers(
                r#"<text:note-ref text:reference-format="page" text:ref-name="ftn1">3</text:note-ref>"#
            ),
            None
        );
        assert_eq!(
            refers(
                r#"<text:bookmark-ref text:reference-format="text" text:ref-name="b">x</text:bookmark-ref>"#
            ),
            None
        );
    }

    #[test]
    fn blocks_differing_in_a_counted_reference_differ_only_in_marks() {
        let with = |xml: &str, shown: &str| {
            let mut block = Block::new(BlockId(0), BlockKind::Paragraph);
            block.runs = vec![
                Run::plain("see "),
                Run::Kept {
                    xml: xml.to_owned(),
                    text: shown.to_owned(),
                },
            ];
            block
        };
        let reference = |n: &str| {
            with(
                &format!(
                    r#"<text:note-ref text:reference-format="text" text:ref-name="ftn1">{n}</text:note-ref>"#
                ),
                n,
            )
        };
        assert!(only_marks(&reference("1"), &reference("2")));
        let field = |shown: &str| with("<text:page-number/>", shown);
        assert!(!only_marks(&field("1"), &field("2")));
    }
}
