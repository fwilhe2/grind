// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The Markdown file a document was read from, and saving back to it: every stretch of the file
//! whose blocks are untouched is written as its own bytes, the blank lines after it included,
//! and only what was edited, inserted or moved goes through the fold (`doc/markdown.md`). The
//! Markdown twin of the ODF splice (`crate::odf::source`), and like it a side table: the blocks
//! carry nothing of the file.

use std::collections::{HashMap, HashSet};
use std::ops::Range;

use super::{Exported, Out, Pictures, fold};
use crate::model::{Block, BlockId, BlockKind};

/// A Markdown file as read: its text, the stretches of it each block came from, and how it spells
/// what Markdown spells more than one way.
#[derive(Clone, Debug, Default)]
pub struct Source {
    pub(crate) text: String,
    /// Whether the file began with a byte order mark, which a save keeps.
    pub(crate) bom: bool,
    pub(crate) spans: Vec<Span>,
    pub(crate) spelling: Spelling,
    /// Blocks whose picture was replaced from a file: written again even when the new file holds
    /// the same picture, since its path differs.
    pub(crate) relinked: HashSet<BlockId>,
}

/// One stretch of the file — a paragraph, a heading, a top-level list item with what is nested in
/// it, a quote, a table, a fence, carried source — and the blocks it read as. Untouched while the
/// document still holds exactly those blocks, in that order.
#[derive(Clone, Debug)]
pub(crate) struct Span {
    /// Its bytes in [`Source::text`], without the blank lines after it.
    pub range: Range<usize>,
    pub blocks: Vec<Block>,
    /// Where each of them sat, for writing it again in the same place.
    pub lines: Vec<Line>,
    pub hints: Hints,
}

/// Where a block sat in the file: inside how many quotes and lists, a list item's marker as the
/// file spelled it (`*`, `3.`), and the column its marker or text started at inside the quotes.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Line {
    pub quote: u32,
    pub within: u32,
    pub marker: Option<String>,
    pub column: Option<usize>,
    /// For a later paragraph of a list item, the kind the document has it as: an item there, and a
    /// paragraph here for as long as it is that.
    pub later: Option<BlockKind>,
}

/// How a stretch spelled what the model does not keep: a fence's opening and closing lines
/// (with the info string), a table's rule (with its alignment).
#[derive(Clone, Debug, Default)]
pub(crate) struct Hints {
    pub fence: Option<(String, String)>,
    pub delimiter: Option<String>,
}

/// The file's habits, which an edited block follows: `*` or `_` for emphasis and for strong, the
/// bullet, the width paragraphs are wrapped at, the links it defines by reference, and where each
/// picture it shows lives.
#[derive(Clone, Debug)]
pub(crate) struct Spelling {
    pub italic: char,
    pub bold: char,
    pub bullet: char,
    pub wrap: Option<usize>,
    /// Address to the label the file defines it under.
    pub references: HashMap<String, String>,
    /// A picture's bytes, by [`super::fnv`], to the paths the file gives it: two files can hold
    /// the same picture.
    pub pictures: HashMap<u64, Vec<String>>,
    /// The same for the pictures inserted from a file since (`App::link_picture`).
    pub linked: HashMap<u64, String>,
}

impl Spelling {
    /// The path for the picture `bytes` in the stretch of the file that read `near`: the one it
    /// was inserted from, else one named there, else one the file names anywhere.
    pub(crate) fn picture(&self, bytes: u64, near: &str) -> Option<&str> {
        self.linked
            .get(&bytes)
            .or_else(|| {
                let paths = self.pictures.get(&bytes)?;
                paths
                    .iter()
                    .find(|path| near.contains(*path))
                    .or(paths.last())
            })
            .map(String::as_str)
    }
}

impl Default for Spelling {
    fn default() -> Self {
        Spelling {
            italic: '*',
            bold: '*',
            bullet: '-',
            wrap: None,
            references: HashMap::new(),
            pictures: HashMap::new(),
            linked: HashMap::new(),
        }
    }
}

/// The last list item seen at each depth, which a new item at that depth follows.
#[derive(Default)]
struct Recent(Vec<Line>);

impl Recent {
    fn see(&mut self, block: &Block, line: &Line) {
        match block.kind {
            BlockKind::ListItem { depth, .. } => {
                let depth = depth.max(1) as usize;
                self.0.truncate(depth - 1);
                while self.0.len() < depth - 1 {
                    self.0.push(Line::default());
                }
                self.0.push(line.clone());
            }
            _ if line.within == 0 => self.0.clear(),
            _ => {}
        }
    }

    /// The marker that goes on the list at `depth`, when its items are `numbered` as asked.
    fn next(&self, depth: u32, numbered: bool) -> Option<String> {
        self.0
            .get(depth.checked_sub(1)? as usize)?
            .marker
            .as_deref()
            .filter(|marker| super::is_number(marker) == numbered)
            .map(super::next_marker)
    }

    /// Where the text of the item at `depth` starts.
    fn text_column(&self, depth: u32) -> Option<usize> {
        let item = self.0.get(depth.checked_sub(1)? as usize)?;
        Some(item.column.unwrap_or(0) + item.marker.as_deref()?.chars().count() + 1)
    }

    /// Where a block that was not in the file sits, after one that sat at `previous`: in the
    /// same quote; an item continues its list (`3.` after `2.`) or nests under the item above;
    /// anything else after an item leaves the list.
    fn place(&self, block: &Block, previous: &Line) -> Line {
        match block.kind {
            BlockKind::ListItem { depth, numbered } => {
                let depth = depth.max(1) as usize;
                let quote = previous.quote;
                match (
                    self.0.get(depth - 1),
                    depth.checked_sub(2).and_then(|d| self.0.get(d)),
                ) {
                    (Some(sibling), _)
                        if sibling
                            .marker
                            .as_deref()
                            .is_some_and(|marker| super::is_number(marker) == numbered) =>
                    {
                        Line {
                            marker: sibling.marker.as_deref().map(super::next_marker),
                            ..sibling.clone()
                        }
                    }
                    (_, parent) => Line {
                        quote,
                        within: depth as u32,
                        marker: None,
                        later: None,
                        column: parent.and_then(|parent| {
                            Some(parent.column? + parent.marker.as_deref()?.chars().count() + 1)
                        }),
                    },
                }
            }
            _ if previous.marker.is_some() => Line {
                quote: previous.quote,
                ..Line::default()
            },
            _ => previous.clone(),
        }
    }
}

/// A stretch of the output: a span written as the file's bytes, or blocks written by the fold,
/// with the span they belong to (a new block belongs to the one before it).
enum Chunk {
    Kept(usize),
    Made {
        blocks: Range<usize>,
        span: Option<usize>,
    },
}

impl Source {
    /// The document as Markdown: untouched stretches as the file's bytes, the rest written in the
    /// file's habits, new pictures where `pictures` says.
    pub(crate) fn write(&self, blocks: &[Block], pictures: &Pictures) -> Exported {
        let mut sink = Out {
            mode: pictures,
            pictures: Vec::new(),
            near: "",
            cited: 0,
            labelled: 0,
        };
        let at: HashMap<BlockId, usize> =
            blocks.iter().enumerate().map(|(i, b)| (b.id, i)).collect();
        let owner: HashMap<BlockId, (usize, usize)> = self
            .spans
            .iter()
            .enumerate()
            .flat_map(|(s, span)| {
                span.blocks
                    .iter()
                    .enumerate()
                    .map(move |(k, b)| (b.id, (s, k)))
            })
            .collect();
        let blocks: Vec<Block> = blocks
            .iter()
            .map(|block| {
                let mut block = block.clone();
                let line = owner.get(&block.id);
                let line = line.and_then(|&(s, k)| self.spans[s].lines.get(k));
                if line.is_some_and(|line| line.later.as_ref() == Some(&block.kind)) {
                    block.kind = BlockKind::Paragraph;
                }
                block
            })
            .collect();
        let blocks = blocks.as_slice();
        let (placed, moved) = self.place(blocks, &owner);
        let kept: Vec<bool> = self
            .spans
            .iter()
            .enumerate()
            .map(|(s, span)| {
                if moved.contains(&s) || span.blocks.iter().any(|b| self.relinked.contains(&b.id)) {
                    return false;
                }
                let Some(first) = span.blocks.first() else {
                    return false;
                };
                at.get(&first.id).is_some_and(|&i| {
                    blocks.get(i..i + span.blocks.len()) == Some(span.blocks.as_slice())
                })
            })
            .collect();
        let starts_kept = |block: &Block| {
            owner
                .get(&block.id)
                .is_some_and(|&(s, k)| k == 0 && kept[s])
        };

        let mut chunks = Vec::new();
        let mut i = 0;
        let mut last_span = None;
        while i < blocks.len() {
            if starts_kept(&blocks[i]) {
                let (s, _) = owner[&blocks[i].id];
                chunks.push(Chunk::Kept(s));
                i += self.spans[s].blocks.len();
                last_span = Some(s);
                continue;
            }
            let span = owner.get(&blocks[i].id).map(|&(s, _)| s).or(last_span);
            let mut end = i;
            while end < blocks.len()
                && !starts_kept(&blocks[end])
                && owner.get(&blocks[end].id).map_or(span, |&(s, _)| Some(s)) == span
            {
                end += 1;
            }
            chunks.push(Chunk::Made {
                blocks: i..end,
                span,
            });
            last_span = span;
            i = end;
        }

        // Each chunk's text, and the span it stands for at either end.
        let mut pieces: Vec<(String, Option<usize>, &Block, &Block)> = Vec::new();
        for chunk in &chunks {
            match chunk {
                Chunk::Kept(s) => {
                    let span = &self.spans[*s];
                    pieces.push((
                        self.text[span.range.clone()].to_owned(),
                        Some(*s),
                        &span.blocks[0],
                        &span.blocks[span.blocks.len() - 1],
                    ));
                }
                Chunk::Made {
                    blocks: range,
                    span,
                } => {
                    let made = &blocks[range.clone()];
                    let lines = &placed[range.clone()];
                    let default = super::Hints::default();
                    let hints = span.map_or(&default, |s| &self.spans[s].hints);
                    sink.near = span.map_or("", |s| &self.text[self.spans[s].range.clone()]);
                    let text = fold(made, lines, hints, &self.spelling, &mut sink);
                    if !text.is_empty() {
                        pieces.push((text, *span, &made[0], &made[made.len() - 1]));
                    }
                }
            }
        }

        let mut out = String::new();
        if self.bom {
            out.push('\u{feff}');
        }
        let first = self.spans.first().map_or(0, |s| s.range.start);
        if pieces.first().is_some_and(|p| p.1 == Some(0)) {
            out.push_str(&self.text[..first]);
        }
        for (n, (text, ..)) in pieces.iter().enumerate() {
            if n > 0 {
                out.push_str(&self.between(&pieces[n - 1], &pieces[n]));
            }
            out.push_str(text);
        }
        let last = self.spans.len().checked_sub(1);
        match pieces.last() {
            Some((_, span, ..)) if *span == last && last.is_some() => {
                out.push_str(&self.text[self.spans[last.unwrap_or(0)].range.end..]);
            }
            Some(_) => out.push('\n'),
            None if self.spans.is_empty() => out.push_str(&self.text),
            None => {}
        }
        Exported {
            markdown: out,
            pictures: sink.pictures,
        }
    }

    /// Where each block goes, and the spans that cannot stay as they were: a list item whose marker
    /// no longer says what it is takes another, and what is nested in it moves to where that
    /// marker's text starts.
    fn place(
        &self,
        blocks: &[Block],
        owner: &HashMap<BlockId, (usize, usize)>,
    ) -> (Vec<Line>, HashSet<usize>) {
        let mut placed = Vec::with_capacity(blocks.len());
        let mut moved = HashSet::new();
        let mut previous = Line::default();
        let mut recent = Recent::default();
        // The outermost depth whose marker is not the file's, while inside that item.
        let mut respelled: Option<u32> = None;
        for block in blocks {
            let item = match block.kind {
                BlockKind::ListItem { depth, numbered } => Some((depth.max(1), numbered)),
                _ => None,
            };
            let at = owner.get(&block.id).copied();
            let own = at
                .and_then(|(s, k)| self.spans[s].lines.get(k))
                .filter(|line| item.is_none_or(|(depth, _)| line.within == depth));
            let mut line = own
                .cloned()
                .unwrap_or_else(|| recent.place(block, &previous));
            if let Some((depth, numbered)) = item
                && line
                    .marker
                    .as_deref()
                    .is_none_or(|marker| super::is_number(marker) != numbered)
            {
                line.marker = Some(recent.next(depth, numbered).unwrap_or_else(|| {
                    if numbered {
                        "1.".to_owned()
                    } else {
                        self.spelling.bullet.to_string()
                    }
                }));
            }
            let around = item.map_or(line.within, |(depth, _)| depth - 1);
            if respelled.is_some_and(|depth| depth <= around)
                && let Some(text) = recent.text_column(around)
            {
                line.column = Some(line.column.unwrap_or(0).max(text));
            }
            let stays = own == Some(&line);
            if let (Some((s, _)), false) = (at, stays) {
                moved.insert(s);
            }
            match item {
                Some((depth, _)) if !stays => {
                    respelled = Some(respelled.map_or(depth, |outer| outer.min(depth)));
                }
                Some((depth, _)) if respelled.is_some_and(|outer| depth <= outer) => {
                    respelled = None;
                }
                None if line.within == 0 => respelled = None,
                _ => {}
            }
            recent.see(block, &line);
            previous.clone_from(&line);
            placed.push(line);
        }
        (placed, moved)
    }

    /// What goes between two pieces: the file's own blank lines between two stretches that were
    /// next to each other, when they are a separator whatever the pieces became; otherwise a
    /// newline between two items and a blank line between anything else.
    fn between(
        &self,
        before: &(String, Option<usize>, &Block, &Block),
        after: &(String, Option<usize>, &Block, &Block),
    ) -> String {
        if let (Some(a), Some(b)) = (before.1, after.1)
            && b == a + 1
        {
            let gap = &self.text[self.spans[a].range.end..self.spans[b].range.start];
            let blank = gap.matches('\n').count() >= 2;
            let kept = |block: &Block, s: usize| self.spans[s].blocks.iter().any(|b| b == block);
            if blank || (kept(before.3, a) && kept(after.2, b)) {
                return gap.to_owned();
            }
        }
        let item = |b: &Block| matches!(b.kind, BlockKind::ListItem { .. }) && b.cell.is_none();
        if item(before.3) && item(after.2) {
            "\n".to_owned()
        } else {
            "\n\n".to_owned()
        }
    }
}
