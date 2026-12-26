// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The column store: run-length blocks of homogeneous type. A column is mostly empty, and where it
//! is not, long runs share one type, so it is a sequence of typed blocks: `Empty(1_000_000)` costs
//! four bytes and a million numbers one `Vec<f64>`.
//!
//! LibreOffice Calc arrived at the same design (`mdds::mtv::soa::multi_type_vector`, observed at
//! `sc/inc/mtvelements.hxx:141-153` and `sc/inc/column.hxx:164`); this was reached independently,
//! with no LibreOffice code (see CONTRIBUTING.md).
//!
//! ponytail: text and bool share one `Other` block; splitting it is a one-variant change if a
//! profile asks.
//!

use std::collections::VecDeque;

use crate::model::CellValue;

/// What kind of block a value belongs in. Two values of the same kind can share a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Empty,
    Number,
    Other,
}

fn kind_of(v: &CellValue) -> Kind {
    match v {
        CellValue::Empty => Kind::Empty,
        CellValue::Number(_) => Kind::Number,
        CellValue::Text(_) | CellValue::Bool(_) => Kind::Other,
    }
}

/// A run of cells of one kind, which gives up its first cell as cheaply as its last. Serialised only
/// inside a whole [`crate::Sheet`], for undoing a sheet deletion.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
enum Block {
    Empty(u32),
    Number(VecDeque<f64>),
    Other(VecDeque<CellValue>),
}

impl Block {
    fn len(&self) -> u32 {
        match self {
            Block::Empty(n) => *n,
            Block::Number(v) => v.len() as u32,
            Block::Other(v) => v.len() as u32,
        }
    }

    fn kind(&self) -> Kind {
        match self {
            Block::Empty(_) => Kind::Empty,
            Block::Number(_) => Kind::Number,
            Block::Other(_) => Kind::Other,
        }
    }

    fn get(&self, off: u32) -> CellValue {
        match self {
            Block::Empty(_) => CellValue::Empty,
            Block::Number(v) => CellValue::Number(v[off as usize]),
            Block::Other(v) => v[off as usize].clone(),
        }
    }

    /// A block holding exactly one value.
    fn one(v: CellValue) -> Block {
        match v {
            CellValue::Empty => Block::Empty(1),
            CellValue::Number(n) => Block::Number(VecDeque::from([n])),
            other => Block::Other(VecDeque::from([other])),
        }
    }

    /// Split at `at`, keeping `[0, at)` here and returning `[at, len)`.
    fn split_off(&mut self, at: u32) -> Block {
        match self {
            Block::Empty(n) => {
                let rest = *n - at;
                *n = at;
                Block::Empty(rest)
            }
            Block::Number(v) => Block::Number(v.split_off(at as usize)),
            Block::Other(v) => Block::Other(v.split_off(at as usize)),
        }
    }

    /// Drop the first cell.
    fn pop_front(&mut self) {
        match self {
            Block::Empty(n) => *n -= 1,
            Block::Number(v) => drop(v.pop_front()),
            Block::Other(v) => drop(v.pop_front()),
        }
    }

    /// Put `value`, which must be of this block's kind, in front.
    fn push_front(&mut self, value: CellValue) {
        match (self, value) {
            (Block::Empty(n), CellValue::Empty) => *n += 1,
            (Block::Number(v), CellValue::Number(n)) => v.push_front(n),
            (Block::Other(v), other) => v.push_front(other),
            _ => unreachable!("push across kinds"),
        }
    }

    /// Absorb `other`, which must be the same kind.
    fn append(&mut self, other: Block) {
        match (self, other) {
            (Block::Empty(a), Block::Empty(b)) => *a += b,
            (Block::Number(a), Block::Number(b)) => a.extend(b),
            (Block::Other(a), Block::Other(b)) => a.extend(b),
            _ => unreachable!("append across kinds"),
        }
    }
}

/// One column of one sheet. A column whose type alternates every row (dates mixed with dates
/// typed as text) is a block per row, so blocks are found by binary search over where each ends.
#[derive(Debug, Default, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(from = "Stored", into = "Stored")]
pub(crate) struct Column {
    blocks: Vec<Block>,
    /// One past the last row of each block, derived from `blocks`.
    ends: Vec<u32>,
}

#[derive(serde::Serialize, serde::Deserialize)]
struct Stored {
    blocks: Vec<Block>,
}

impl From<Stored> for Column {
    fn from(stored: Stored) -> Self {
        let mut column = Column::default();
        for block in stored.blocks {
            column.push(block);
        }
        column.trim();
        column
    }
}

impl From<Column> for Stored {
    fn from(column: Column) -> Self {
        Stored {
            blocks: column.blocks,
        }
    }
}

impl Column {
    /// One past the last row holding a value; trailing empties are never stored.
    #[must_use]
    pub(crate) fn len(&self) -> u32 {
        self.ends.last().copied().unwrap_or(0)
    }

    #[must_use]
    pub(crate) fn is_empty(&self) -> bool {
        self.blocks.is_empty()
    }

    /// The rows holding a value, one range per non-empty block, in order — one step per block,
    /// where a million empty rows are one block.
    pub(crate) fn occupied(&self) -> impl Iterator<Item = std::ops::Range<u32>> + '_ {
        self.blocks
            .iter()
            .enumerate()
            .filter(|(_, block)| block.kind() != Kind::Empty)
            .map(|(i, _)| self.start(i)..self.ends[i])
    }

    #[must_use]
    pub(crate) fn get(&self, row: u32) -> CellValue {
        match self.find(row) {
            Some((bi, off)) => self.blocks[bi].get(off),
            None => CellValue::Empty,
        }
    }

    pub(crate) fn set(&mut self, row: u32, value: CellValue) {
        let Some((bi, off)) = self.find(row) else {
            // Past the end: clearing writes nothing; otherwise pad with one empty run and append.
            if value.is_empty() {
                return;
            }
            self.push(Block::Empty(row - self.len()));
            self.push(Block::one(value));
            return;
        };

        // Same kind as the block it lands in: overwrite in place, no reshaping.
        let kind = kind_of(&value);
        if self.blocks[bi].kind() == kind {
            match (&mut self.blocks[bi], value) {
                (Block::Empty(_), _) => {}
                (Block::Number(v), CellValue::Number(n)) => v[off as usize] = n,
                (Block::Other(v), other) => v[off as usize] = other,
                _ => unreachable!("kind matched but variants did not"),
            }
            return;
        }

        // At the edge of its block and of its neighbour's kind, the cell changes sides: a run
        // rewritten cell by cell is not copied once for each.
        let last = self.blocks[bi].len() - 1;
        if off == 0 && last > 0 && bi > 0 && self.blocks[bi - 1].kind() == kind {
            self.blocks[bi].pop_front();
            self.blocks[bi - 1].append(Block::one(value));
            self.ends[bi - 1] += 1;
            return;
        }
        if off == last && last > 0 && (self.blocks.get(bi + 1)).is_some_and(|b| b.kind() == kind) {
            drop(self.blocks[bi].split_off(last));
            self.blocks[bi + 1].push_front(value);
            self.ends[bi] -= 1;
            return;
        }

        // Different kind: split the block around the target and splice the new one in. Every
        // other block keeps its rows, so only the neighbourhood needs normalising.
        let start = self.start(bi);
        let mut head = self.blocks.remove(bi);
        self.ends.remove(bi);
        let tail = head.split_off(off + 1); // rows after the target
        let _target = head.split_off(off); // the target itself, discarded
        let mut at = bi;
        let mut end = start;
        for block in [head, Block::one(value), tail] {
            if block.len() > 0 {
                end += block.len();
                self.blocks.insert(at, block);
                self.ends.insert(at, end);
                at += 1;
            }
        }
        let mut i = bi.saturating_sub(1);
        while i + 1 < self.blocks.len() && i <= at {
            if self.blocks[i].kind() == self.blocks[i + 1].kind() {
                let next = self.blocks.remove(i + 1);
                self.blocks[i].append(next);
                self.ends.remove(i);
            } else {
                i += 1;
            }
        }
        self.trim();
    }

    /// `count` empty rows before row `at`, everything from there down moved. One block split, not
    /// a move per cell.
    pub(crate) fn insert_rows(&mut self, at: u32, count: u32) {
        if at >= self.len() {
            return;
        }
        let tail = self.split_off(at);
        self.push(Block::Empty(count));
        self.extend(tail);
    }

    /// Rows `at..at + count` taken out, everything after them moved up.
    pub(crate) fn remove_rows(&mut self, at: u32, count: u32) {
        if at >= self.len() {
            return;
        }
        let mut gone = self.split_off(at);
        let rest = gone.split_off(count.min(gone.len()));
        self.extend(rest);
        self.trim();
    }

    /// Everything from row `at` on, taken out as a column of its own starting at row 0. `at`
    /// is within the column.
    fn split_off(&mut self, at: u32) -> Column {
        let mut tail = Column::default();
        let Some((bi, off)) = self.find(at) else {
            return tail;
        };
        let mut moved = self.blocks.split_off(bi);
        self.ends.truncate(bi);
        let first = moved[0].split_off(off);
        let head = std::mem::replace(&mut moved[0], first);
        self.push(head);
        for block in moved {
            tail.push(block);
        }
        tail
    }

    /// `other`'s blocks after this column's.
    fn extend(&mut self, other: Column) {
        for block in other.blocks {
            self.push(block);
        }
        self.trim();
    }

    /// The first row of block `i`.
    fn start(&self, i: usize) -> u32 {
        i.checked_sub(1).map_or(0, |before| self.ends[before])
    }

    /// Locate `row`: which block holds it, and how far into that block it sits.
    fn find(&self, row: u32) -> Option<(usize, u32)> {
        let i = self.ends.partition_point(|&end| end <= row);
        (i < self.blocks.len()).then(|| (i, row - self.start(i)))
    }

    /// Add a block at the end, into the last one when they are the same kind.
    fn push(&mut self, block: Block) {
        if block.len() == 0 {
            return;
        }
        let end = self.len() + block.len();
        match self.blocks.last_mut() {
            Some(last) if last.kind() == block.kind() => {
                last.append(block);
                *self.ends.last_mut().unwrap() = end;
            }
            _ => {
                self.blocks.push(block);
                self.ends.push(end);
            }
        }
    }

    /// Drop a trailing empty run, which is never stored.
    fn trim(&mut self) {
        while matches!(self.blocks.last(), Some(Block::Empty(_))) {
            self.blocks.pop();
            self.ends.pop();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every invariant a column keeps after a write.
    #[track_caller]
    fn check(c: &Column) {
        let mut end = 0;
        let ends: Vec<u32> = c
            .blocks
            .iter()
            .map(|b| {
                end += b.len();
                end
            })
            .collect();
        assert_eq!(c.ends, ends, "stale ends for {:?}", c.blocks);
        assert!(
            c.blocks.iter().all(|b| b.len() > 0),
            "zero-length block: {:?}",
            c.blocks
        );
        assert!(
            c.blocks
                .array_windows()
                .all(|[prev, next]| prev.kind() != next.kind()),
            "adjacent blocks of the same kind: {:?}",
            c.blocks
        );
        assert!(
            !matches!(c.blocks.last(), Some(Block::Empty(_))),
            "trailing empty run: {:?}",
            c.blocks
        );
    }

    fn block_count(c: &Column) -> usize {
        c.blocks.len()
    }

    #[test]
    fn empty_column_reads_empty_everywhere() {
        let c = Column::default();
        assert_eq!(c.len(), 0);
        assert!(c.is_empty());
        assert_eq!(c.get(0), CellValue::Empty);
        assert_eq!(c.get(999_999), CellValue::Empty);
        check(&c);
    }

    #[test]
    fn a_far_cell_costs_one_empty_run_not_a_million_cells() {
        let mut c = Column::default();
        c.set(1_000_000, 42.0.into());
        assert_eq!(c.len(), 1_000_001);
        assert_eq!(c.get(1_000_000), CellValue::Number(42.0));
        assert_eq!(c.get(0), CellValue::Empty);
        // One padding run plus one value block — not a million entries.
        assert_eq!(block_count(&c), 2);
        check(&c);
    }

    #[test]
    fn a_run_of_one_type_stays_one_block() {
        let mut c = Column::default();
        for row in 0..1000 {
            c.set(row, f64::from(row).into());
        }
        assert_eq!(block_count(&c), 1);
        assert_eq!(c.len(), 1000);
        assert_eq!(c.get(500), CellValue::Number(500.0));
        check(&c);
    }

    #[test]
    fn overwriting_within_a_block_does_not_reshape_it() {
        let mut c = Column::default();
        for row in 0..100 {
            c.set(row, 1.0.into());
        }
        assert_eq!(block_count(&c), 1);
        c.set(50, 2.0.into());
        assert_eq!(block_count(&c), 1, "same-kind overwrite must not split");
        assert_eq!(c.get(50), CellValue::Number(2.0));
        check(&c);
    }

    #[test]
    fn a_foreign_type_splits_a_block_in_three() {
        let mut c = Column::default();
        for row in 0..100 {
            c.set(row, 1.0.into());
        }
        c.set(50, "hello".into());
        assert_eq!(block_count(&c), 3, "expected number | other | number");
        assert_eq!(c.get(49), CellValue::Number(1.0));
        assert_eq!(c.get(50), CellValue::Text("hello".into()));
        assert_eq!(c.get(51), CellValue::Number(1.0));
        assert_eq!(c.len(), 100);
        check(&c);
    }

    #[test]
    fn splitting_at_a_block_edge_makes_two_blocks_not_three() {
        let mut c = Column::default();
        for row in 0..10 {
            c.set(row, 1.0.into());
        }
        c.set(0, "first".into());
        assert_eq!(block_count(&c), 2);
        check(&c);

        let mut c = Column::default();
        for row in 0..10 {
            c.set(row, 1.0.into());
        }
        c.set(9, "last".into());
        assert_eq!(block_count(&c), 2);
        check(&c);
    }

    #[test]
    fn healing_a_split_merges_the_neighbours_back() {
        let mut c = Column::default();
        for row in 0..100 {
            c.set(row, 1.0.into());
        }
        c.set(50, "hole".into());
        assert_eq!(block_count(&c), 3);
        c.set(50, 7.0.into());
        assert_eq!(
            block_count(&c),
            1,
            "the three blocks must merge back into one"
        );
        assert_eq!(c.get(50), CellValue::Number(7.0));
        check(&c);
    }

    #[test]
    fn clearing_the_last_cell_shrinks_the_column() {
        let mut c = Column::default();
        c.set(0, 1.0.into());
        c.set(5, 2.0.into());
        assert_eq!(c.len(), 6);
        c.set(5, CellValue::Empty);
        assert_eq!(c.len(), 1, "trailing empties must not be stored");
        check(&c);
        c.set(0, CellValue::Empty);
        assert!(c.is_empty());
        check(&c);
    }

    #[test]
    fn clearing_a_middle_cell_leaves_a_hole_not_a_shift() {
        let mut c = Column::default();
        for row in 0..10 {
            c.set(row, 1.0.into());
        }
        c.set(4, CellValue::Empty);
        assert_eq!(c.get(3), CellValue::Number(1.0));
        assert_eq!(c.get(4), CellValue::Empty);
        assert_eq!(c.get(5), CellValue::Number(1.0));
        assert_eq!(c.len(), 10, "clearing must not move other cells");
        check(&c);
    }

    #[test]
    fn clearing_a_cell_that_was_never_set_is_a_no_op() {
        let mut c = Column::default();
        c.set(100, CellValue::Empty);
        assert!(c.is_empty());
        check(&c);
    }

    #[test]
    fn text_and_bool_share_a_block_but_numbers_do_not() {
        let mut c = Column::default();
        c.set(0, "a".into());
        c.set(1, true.into());
        assert_eq!(block_count(&c), 1);
        c.set(2, 1.0.into());
        assert_eq!(block_count(&c), 2);
        assert_eq!(c.get(0), CellValue::Text("a".into()));
        assert_eq!(c.get(1), CellValue::Bool(true));
        assert_eq!(c.get(2), CellValue::Number(1.0));
        check(&c);
    }

    /// Rewriting a run from either end moves its edge, one cell a step.
    #[test]
    fn a_run_rewritten_in_order_is_two_blocks_throughout() {
        let numbers = || {
            let mut c = Column::default();
            (0..100).for_each(|row| c.set(row, 1.0.into()));
            c
        };
        for value in [CellValue::Empty, "text".into()] {
            let mut down = numbers();
            for row in 0..99 {
                down.set(row, value.clone());
                assert_eq!(block_count(&down), 2);
                assert_eq!(down.get(row), value);
                assert_eq!(down.get(row + 1), CellValue::Number(1.0));
                check(&down);
            }
        }
        let mut up = numbers();
        for row in (1..100).rev() {
            up.set(row, "text".into());
            assert_eq!(block_count(&up), 2);
            assert_eq!(up.get(row - 1), CellValue::Number(1.0));
            check(&up);
        }
    }

    /// A deterministic pseudo-random write sequence, checking the invariants and the values
    /// against a reference model after every step.
    #[test]
    fn random_writes_agree_with_a_dumb_reference_model() {
        const ROWS: u32 = 40;
        let mut c = Column::default();
        let mut reference = vec![CellValue::Empty; ROWS as usize];
        let mut seed = 0x2545_F491_4F6C_DD1Du64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };

        for step in 0..4000 {
            let row = (next() % u64::from(ROWS)) as u32;
            let value = match next() % 4 {
                0 => CellValue::Empty,
                1 => CellValue::Number((next() % 100) as f64),
                2 => CellValue::Text(format!("t{}", next() % 10)),
                _ => CellValue::Bool(next() % 2 == 0),
            };
            c.set(row, value.clone());
            reference[row as usize] = value;

            check(&c);
            if step % 500 == 0 {
                let json = serde_json::to_string(&c).unwrap();
                let back: Column = serde_json::from_str(&json).unwrap();
                check(&back);
                assert_eq!(back, c, "serde round trip at step {step}");
            }
            for (row, want) in reference.iter().enumerate() {
                assert_eq!(
                    &c.get(row as u32),
                    want,
                    "row {row} diverged at step {step}"
                );
            }
            let want_len = reference
                .iter()
                .rposition(|v| !v.is_empty())
                .map_or(0, |i| i as u32 + 1);
            assert_eq!(c.len(), want_len, "len diverged at step {step}");
        }
    }

    /// Rows made and taken away agree with the same edits to a `Vec`, blocks normalised.
    #[test]
    fn inserting_and_removing_rows_agree_with_a_dumb_reference_model() {
        let mut c = Column::default();
        let mut reference: Vec<CellValue> = Vec::new();
        let mut seed = 0x9E37_79B9_7F4A_7C15u64;
        let mut next = move || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for step in 0..3000 {
            let row = (next() % 30) as u32;
            let count = (next() % 4) as u32 + 1;
            match next() % 3 {
                0 => {
                    let value = match next() % 3 {
                        0 => CellValue::Number((next() % 9) as f64),
                        1 => CellValue::Text("t".into()),
                        _ => CellValue::Empty,
                    };
                    c.set(row, value.clone());
                    if reference.len() <= row as usize {
                        reference.resize(row as usize + 1, CellValue::Empty);
                    }
                    reference[row as usize] = value;
                }
                1 => {
                    c.insert_rows(row, count);
                    if (row as usize) < reference.len() {
                        for _ in 0..count {
                            reference.insert(row as usize, CellValue::Empty);
                        }
                    }
                }
                _ => {
                    c.remove_rows(row, count);
                    let from = (row as usize).min(reference.len());
                    let to = (row as usize + count as usize).min(reference.len());
                    reference.drain(from..to);
                }
            }
            check(&c);
            for (r, want) in reference.iter().enumerate() {
                assert_eq!(&c.get(r as u32), want, "row {r} diverged at step {step}");
            }
            let len = reference
                .iter()
                .rposition(|v| !v.is_empty())
                .map_or(0, |i| i as u32 + 1);
            assert_eq!(c.len(), len, "length at step {step}");
        }
    }
}
