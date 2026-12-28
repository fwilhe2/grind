// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every change to a text document, and its inverse. [`Document::apply`] returns the action that
//! undoes it (rule 2). A block action carries an index, and indices move with insertions, so an
//! inverse is valid only applied in order against the document that produced it — what an undo
//! stack guarantees.

use crate::changes::Changed;
use crate::model::{Block, Document};
use crate::table_look::TableLook;
use grind_core::tr_later;

/// One change, carrying what it needs to be undone without the document, so a stack of inverses
/// survives being saved.
#[derive(Clone, Debug)]
pub enum Action {
    /// Replace a block wholesale — kind, style and runs — so a paragraph that becomes a heading
    /// and gains text in one keystroke undoes in one step.
    SetBlock { index: usize, block: Box<Block> },
    /// Insert a block, shifting everything at or after `index` down.
    InsertBlock { index: usize, block: Box<Block> },
    /// Remove the block at `index`.
    RemoveBlock { index: usize },
    /// Several changes that undo as one step.
    Batch(Vec<Action>),
    /// The page the document is set on (`doc/page-model.md`).
    SetPage {
        page: Option<grind_core::page::PageGeometry>,
    },
    /// Which rows of the table named `table` are heading rows, repeated on every page.
    SetHeaderRows {
        table: String,
        rows: std::collections::BTreeSet<u32>,
    },
    /// The shares of the table named `table`'s width its columns have
    /// ([`TableLook::columns`]).
    SetTableColumns { table: String, columns: Vec<f64> },
    /// What the table named `table` looks like, and where its lines are in its file; `name` is
    /// what the edit of the table this is part of is called.
    SetTable {
        table: String,
        look: Option<Box<TableLook>>,
        name: &'static str,
    },
    /// The properties set since the document was read ([`Document::meta`]), all of them.
    SetMeta { meta: grind_core::odf::MetaChanges },
}

/// The words of the notes cited in a block.
fn notes(block: &Block) -> Vec<String> {
    block
        .runs
        .iter()
        .filter_map(|run| match run {
            crate::model::Run::Note(note) => Some(note.paragraphs.iter().map(|p| p.text(1, 1))),
            _ => None,
        })
        .flatten()
        .collect()
}

impl Action {
    /// This history entry as *Undo* or *Redo* goes on to name it — `Typing`, `Formatting`,
    /// `Delete Paragraph`. `undoing` says it sits on the undo stack, where it is the inverse of
    /// what was done; `doc` is the document as it stands, which tells typing from formatting.
    pub(crate) fn name(&self, doc: &Document, undoing: bool) -> &'static str {
        match self {
            // A block whose words, its notes' among them, are those it replaces was restyled, not
            // typed into.
            Self::SetBlock { index, block } => {
                match doc.blocks.get(*index) {
                    Some(now) => {
                        let block: &Block = block;
                        let (before, after) = if undoing { (block, now) } else { (now, block) };
                        let count = |block: &Block, endnote: bool| {
                            block
                            .runs
                            .iter()
                            .filter(|r| matches!(r, crate::model::Run::Note(n) if n.endnote == endnote))
                            .count()
                        };
                        if count(after, false) > count(before, false) {
                            tr_later!("Insert Footnote")
                        } else if count(after, true) > count(before, true) {
                            tr_later!("Insert Endnote")
                        } else if now.text() == block.text() && notes(now) == notes(block) {
                            tr_later!("Formatting")
                        } else {
                            tr_later!("Typing")
                        }
                    }
                    None => tr_later!("Typing"),
                }
            }
            Self::InsertBlock { .. } if undoing => tr_later!("Delete Paragraph"),
            Self::RemoveBlock { .. } if undoing => tr_later!("New Paragraph"),
            Self::InsertBlock { .. } => tr_later!("New Paragraph"),
            Self::RemoveBlock { .. } => tr_later!("Delete Paragraph"),
            Self::SetPage { .. } => tr_later!("Page Setup"),
            Self::SetHeaderRows { .. } => tr_later!("Header Row"),
            Self::SetTableColumns { .. } => tr_later!("Column Width"),
            Self::SetTable { name, .. } => name,
            Self::SetMeta { .. } => tr_later!("Properties"),
            Self::Batch(parts) => {
                // A note counted again with the edit that moved it is named for that edit.
                let recount = |part: &&Action| match part {
                    Self::SetBlock { index, block } => doc
                        .blocks
                        .get(*index)
                        .is_some_and(|now| crate::note::only_marks(now, block)),
                    _ => false,
                };
                if let Some(name) = parts.iter().find_map(Self::of_table) {
                    return name;
                }
                let names: Vec<&str> = parts
                    .iter()
                    .filter(|part| parts.len() == 1 || !recount(part))
                    .map(|part| part.name(doc, undoing))
                    .collect();
                let all = |name| names.iter().all(|n| *n == name);
                match names.first() {
                    Some(first) if all(*first) => first,
                    _ if names.contains(&"Page Setup") => tr_later!("Page Setup"),
                    _ => tr_later!("Typing"),
                }
            }
        }
    }

    /// What the edit of a table this is part of is called.
    fn of_table(&self) -> Option<&'static str> {
        match self {
            Self::SetTable { name, .. } => Some(name),
            _ => None,
        }
    }

    /// The blocks this inverse says were just written: where an undo or a redo landed, read off
    /// the entry it pushed. A block that was removed has nowhere left to show.
    pub(crate) fn landed(&self) -> Option<std::ops::Range<usize>> {
        match self {
            Self::SetBlock { index, .. } | Self::RemoveBlock { index } => Some(*index..*index + 1),
            Self::InsertBlock { .. }
            | Self::SetPage { .. }
            | Self::SetHeaderRows { .. }
            | Self::SetTableColumns { .. }
            | Self::SetTable { .. }
            | Self::SetMeta { .. } => None,
            Self::Batch(parts) => parts
                .iter()
                // In a table that changed shape, a cell set again only moved.
                .filter(|part| {
                    !parts.iter().any(|part| part.of_table().is_some())
                        || !matches!(part, Self::SetBlock { .. })
                })
                .filter_map(Self::landed)
                .reduce(|a, b| a.start.min(b.start)..a.end.max(b.end)),
        }
    }

    /// The end of the text that replacing one block changed, read off this inverse and the
    /// document as the step left it.
    pub(crate) fn caret(&self, doc: &Document) -> Option<crate::Caret> {
        let Self::SetBlock { index, block } = self else {
            return None;
        };
        let was: Vec<char> = block.text().chars().collect();
        let now: Vec<char> = doc.blocks.get(*index)?.text().chars().collect();
        if was == now {
            return None;
        }
        let alike = was.iter().zip(&now).take_while(|(a, b)| a == b).count();
        // A letter counts once: `aa` made of `a` grew at its end.
        let after = was[alike..]
            .iter()
            .rev()
            .zip(now[alike..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        Some(crate::Caret {
            block: *index,
            offset: now.len() - after,
        })
    }
}

impl Document {
    /// Apply an action, returning its inverse, or `None` when it does not apply (an index past the
    /// end, from replaying an inverse against another document). `App::undo` reports that as
    /// nothing happening.
    pub fn apply(&mut self, action: Action) -> Option<Action> {
        let inverse = match action {
            Action::SetBlock { index, block } => {
                let old = self.blocks.get(index)?.clone();
                // R6: this block's element can be replaced in place. Both ids are recorded, since
                // an edit changing the id retires the old element. One that only went to another
                // cell keeps its element, and the table around it is written again.
                let moved = old.cell != block.cell && {
                    let there = Block {
                        cell: block.cell.clone(),
                        ..old.clone()
                    };
                    there == *block
                };
                if moved {
                    self.edits.structural = true;
                } else {
                    self.edits.blocks.insert(old.id);
                    self.edits.blocks.insert(block.id);
                }
                self.blocks[index] = *block;
                self.changes.record(Changed::set(index));
                Action::SetBlock {
                    index,
                    block: Box::new(old),
                }
            }
            Action::InsertBlock { index, block } => {
                if index > self.blocks.len() {
                    return None;
                }
                // The sequence moved (`odf::source::Edits::structural`).
                self.edits.structural = true;
                self.blocks.insert(index, *block);
                self.changes.record(Changed {
                    blocks: index..index + 1,
                    before: 0,
                });
                Action::RemoveBlock { index }
            }
            Action::RemoveBlock { index } => {
                if index >= self.blocks.len() {
                    return None;
                }
                self.edits.structural = true;
                let old = self.blocks.remove(index);
                self.changes.record(Changed {
                    blocks: index..index,
                    before: 1,
                });
                Action::InsertBlock {
                    index,
                    block: Box::new(old),
                }
            }
            Action::SetPage { page } => {
                self.edits.page = true;
                let old = std::mem::replace(&mut self.page, page);
                self.changes.forget();
                Action::SetPage { page: old }
            }
            Action::SetHeaderRows { table, rows } => {
                // Rows are written where they stand in the table, which is written again whole.
                self.edits.structural = true;
                let look = self.table_looks.entry(table.clone()).or_default();
                let old = std::mem::replace(&mut look.header_rows, rows);
                self.changes.forget();
                Action::SetHeaderRows { table, rows: old }
            }
            Action::SetTableColumns { table, columns } => {
                self.edits.structural = true;
                let look = self.table_looks.entry(table.clone()).or_default();
                let old = std::mem::replace(&mut look.columns, columns);
                self.changes.forget();
                Action::SetTableColumns {
                    table,
                    columns: old,
                }
            }
            Action::SetTable { table, look, name } => {
                self.edits.structural = true;
                let old = match look {
                    Some(look) => self.table_looks.insert(table.clone(), *look),
                    None => self.table_looks.remove(&table),
                };
                self.changes.forget();
                Action::SetTable {
                    table,
                    look: old.map(Box::new),
                    name,
                }
            }
            Action::SetMeta { meta } => Action::SetMeta {
                meta: std::mem::replace(&mut self.meta, meta),
            },
            Action::Batch(actions) => {
                // A batch undoes in reverse: each edit was made against what the one before
                // produced.
                let mut inverses = Vec::with_capacity(actions.len());
                for action in actions {
                    if let Some(inverse) = self.apply(action) {
                        inverses.push(inverse);
                    } else {
                        // Half a batch would be a change with no inverse to undo it: take back
                        // what applied, so a failed batch leaves the blocks as they were.
                        for inverse in inverses.into_iter().rev() {
                            self.apply(inverse);
                        }
                        return None;
                    }
                }
                inverses.reverse();
                Action::Batch(inverses)
            }
        };
        // A bookmark may have moved, gone or arrived; rebuilt rather than tracked.
        self.reindex_bookmarks();
        Some(inverse)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{BlockKind, Run};

    fn para(doc: &mut Document, text: &str) -> Block {
        let id = doc.next_id();
        let mut block = Block::new(id, BlockKind::Paragraph);
        block.runs.push(Run::Text {
            text: text.to_owned(),
            style: None,
            props: crate::style::CharStyle::default(),
            href: None,
        });
        block
    }

    fn doc(texts: &[&str]) -> Document {
        let mut doc = Document::empty();
        for t in texts {
            let block = para(&mut doc, t);
            doc.blocks.push(block);
        }
        doc
    }

    #[test]
    fn a_paragraph_inserted_is_named_for_what_undo_and_redo_do() {
        let mut d = doc(&["a"]);
        let block = Box::new(para(&mut d, "b"));
        let insert = Action::InsertBlock { index: 1, block };
        let remove = Action::RemoveBlock { index: 0 };
        assert_eq!(insert.name(&d, false), "New Paragraph");
        assert_eq!(insert.name(&d, true), "Delete Paragraph");
        assert_eq!(remove.name(&d, false), "Delete Paragraph");
        assert_eq!(remove.name(&d, true), "New Paragraph");
        let mixed = Action::Batch(vec![insert.clone(), remove.clone()]);
        assert_eq!(mixed.name(&d, false), "Typing");
        let paged = Action::Batch(vec![insert, Action::SetPage { page: None }, remove]);
        assert_eq!(paged.name(&d, false), "Page Setup");
    }

    /// A batch whose later action does not apply leaves nothing of the earlier ones behind.
    #[test]
    fn a_batch_that_fails_partway_is_taken_back() {
        let before = doc(&["a", "b"]);
        let mut d = before.clone();
        let extra = para(&mut d, "new");
        let batch = Action::Batch(vec![
            Action::InsertBlock {
                index: 0,
                block: Box::new(extra.clone()),
            },
            Action::RemoveBlock { index: 0 },
            Action::SetBlock {
                index: 1,
                block: Box::new(extra),
            },
            Action::RemoveBlock { index: 9 },
        ]);
        assert!(d.apply(batch).is_none());
        assert_eq!(d.blocks, before.blocks);
    }

    /// Applying the inverse returns to the start, for every variant.
    #[test]
    fn every_action_round_trips_through_its_inverse() {
        let before = doc(&["a", "b", "c"]);

        let mut d = before.clone();
        let extra = para(&mut d, "new");
        let cases: Vec<Action> = vec![
            Action::SetBlock {
                index: 1,
                block: Box::new(extra.clone()),
            },
            Action::InsertBlock {
                index: 0,
                block: Box::new(extra.clone()),
            },
            Action::InsertBlock {
                index: 3,
                block: Box::new(extra.clone()),
            },
            Action::RemoveBlock { index: 2 },
            Action::Batch(vec![
                Action::RemoveBlock { index: 0 },
                Action::InsertBlock {
                    index: 2,
                    block: Box::new(extra),
                },
            ]),
        ];

        for action in cases {
            let mut d = before.clone();
            let inverse = d.apply(action.clone()).expect("applies");
            assert_ne!(d.text(), before.text(), "{action:?} changed nothing");
            d.apply(inverse).expect("undoes");
            assert_eq!(d.text(), before.text(), "{action:?} did not undo cleanly");
        }
    }

    #[test]
    fn a_batch_undoes_its_parts_in_reverse() {
        // Two removals of the same index: undoing them forwards would swap them.
        let mut d = doc(&["a", "b", "c"]);
        let inverse = d
            .apply(Action::Batch(vec![
                Action::RemoveBlock { index: 0 },
                Action::RemoveBlock { index: 0 },
            ]))
            .expect("applies");
        assert_eq!(d.text(), "c");
        d.apply(inverse).expect("undoes");
        assert_eq!(d.text(), "a\nb\nc");
    }

    #[test]
    fn an_action_past_the_end_fails_rather_than_panicking() {
        let mut d = doc(&["a"]);
        assert!(d.apply(Action::RemoveBlock { index: 9 }).is_none());
        let block = para(&mut d, "x");
        assert!(
            d.apply(Action::InsertBlock {
                index: 9,
                block: Box::new(block)
            })
            .is_none()
        );
        assert_eq!(d.text(), "a", "a failed action changes nothing");
    }

    #[test]
    fn removing_a_block_drops_the_bookmark_it_held() {
        let mut d = doc(&["a", "b"]);
        d.blocks[1].runs.push(Run::Bookmark {
            name: "here".to_owned(),
        });
        d.reindex_bookmarks();
        assert_eq!(d.bookmarks.len(), 1);

        let inverse = d.apply(Action::RemoveBlock { index: 1 }).expect("applies");
        assert!(d.bookmarks.is_empty(), "the index followed the block out");
        d.apply(inverse).expect("undoes");
        assert_eq!(d.bookmarks.len(), 1, "and back in again");
    }
}
