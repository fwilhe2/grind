// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Layout, each operation defined in terms of a line so that no shell does its own. The engine is
//! `grind_core::layout` (`doc/text-layout.md`). The caret operations take [`Faces`], since a
//! motion by line may end in a block set differently from where it started.

use crate::{
    App, Caret, CharStyle, Error, Faces, Layout, Metrics, Result, Run, block_at, caret_formatting,
    changes, lay_out, lay_out_kept, layout, loc, model, set_out,
};
use grind_core::tr;

impl App {
    /// Break one block into lines at `width`, in `metrics`' unit; zero or less means do not wrap.
    /// A plain value with the x of every caret position, for painting and discarding.
    pub fn layout_block(&self, index: usize, width: f32, metrics: &dyn Metrics) -> Result<Layout> {
        let state = self.state.read().unwrap();
        let block = state.doc.block(index).ok_or_else(|| {
            Error::Refused(tr!("no block {address}", address = loc::format(index)))
        })?;
        Ok(lay_out(block, width, metrics, &state.doc))
    }

    /// [`App::layout_block`], set as the block's paragraph style says ([`Faces::setting`]).
    pub fn layout_block_set(
        &self,
        index: usize,
        width: f32,
        metrics: &dyn Metrics,
        setting: &layout::Setting,
    ) -> Result<Layout> {
        let state = self.state.read().unwrap();
        let block = state.doc.block(index).ok_or_else(|| {
            Error::Refused(tr!("no block {address}", address = loc::format(index)))
        })?;
        Ok(lay_out_kept(
            block,
            width,
            metrics,
            setting,
            &state.doc,
            &self.layouts,
        ))
    }

    /// Set an input method's composition into the document at `at`, as typing it would —
    /// formatted as `resume` says, else by [`App::insert_text`]'s rule — so it is laid out,
    /// paginated and located like any text, and a caret inside it is `at.offset` plus its
    /// position in `text`. Not an edit: no undo step, never saved, and taken out again by the
    /// next change, the commit's typing among them. Empty `text` ends it.
    pub fn compose(&self, at: Caret, text: &str, resume: Option<&CharStyle>) -> Result<()> {
        self.mutate(|state| {
            if text.is_empty() {
                return Ok(());
            }
            let mut block = block_at(state, at.block)?;
            let (mut runs, tail) = model::split_runs(&block.runs, at.offset.min(block.len()));
            let (style, props, href) = match resume {
                Some(props) => (None, props.clone(), None),
                None => caret_formatting(&runs, &tail),
            };
            runs.push(Run::Text {
                text: text.to_owned(),
                style,
                props,
                href,
            });
            runs.extend(tail);
            model::coalesce(&mut runs);
            block.runs = runs;
            let Some(slot) = state.doc.blocks.get_mut(at.block) else {
                return Err(Error::Refused(tr!(
                    "no block {address}",
                    address = loc::format(at.block)
                )));
            };
            state.composing = Some((at.block, std::mem::replace(slot, block)));
            state.doc.changes.record(changes::Changed::set(at.block));
            Ok(())
        })
    }

    /// The x of a caret within its line — the goal column a shell keeps while Down is held, so
    /// walking through a short line returns to the starting column. Passed back into
    /// [`App::caret_line`] rather than stored, and measured through the same [`Faces`], so it
    /// survives a change of face: x is the screen's.
    pub fn caret_x(&self, at: Caret, faces: &dyn Faces) -> Result<f32> {
        let state = self.state.read().unwrap();
        let block = state.doc.block(at.block).ok_or_else(|| {
            Error::Refused(tr!("no block {address}", address = loc::format(at.block)))
        })?;
        Ok(set_out(block, at.block, faces, &state.doc, &self.layouts).x_at(at.offset))
    }

    /// Move a caret `delta` lines — Down and Up, and Page Down with a bigger number. Crosses block
    /// boundaries, and stops rather than erroring at the top or bottom of the document. The block
    /// it arrives in is measured in its own face ([`Faces`]): Down out of a heading lands in a
    /// paragraph set in another font.
    pub fn caret_line(
        &self,
        at: Caret,
        delta: isize,
        goal_x: f32,
        faces: &dyn Faces,
    ) -> Result<Caret> {
        let state = self.state.read().unwrap();
        let blocks = state.doc.blocks.len();
        let mut block = at.block;
        let mut layout = set_out(
            state.doc.block(block).ok_or_else(|| {
                Error::Refused(tr!("no block {address}", address = loc::format(block)))
            })?,
            block,
            faces,
            &state.doc,
            &self.layouts,
        );
        let mut offset = at.offset.min(layout.len());
        let up = delta.is_negative();
        let step = if up { -1 } else { 1 };

        for _ in 0..delta.unsigned_abs() {
            if let Some(next) = layout.step(offset, step, goal_x) {
                offset = next;
                continue;
            }
            // Off this block's lines: carry into the neighbour, on the line nearest the one left.
            let next = match up {
                false if block + 1 < blocks => block + 1,
                true if block > 0 => block - 1,
                // The document's own top or bottom. Stay put.
                _ => break,
            };
            block = next;
            layout = set_out(
                &state.doc.blocks[block],
                block,
                faces,
                &state.doc,
                &self.layouts,
            );
            let line = if up {
                layout.lines().len().saturating_sub(1)
            } else {
                0
            };
            offset = layout.offset_at(line, goal_x);
        }
        Ok(Caret { block, offset })
    }

    /// The two ends of the caret's own visual line — Home and End — as a pair.
    pub fn caret_line_bounds(&self, at: Caret, faces: &dyn Faces) -> Result<(Caret, Caret)> {
        let state = self.state.read().unwrap();
        let block = state.doc.block(at.block).ok_or_else(|| {
            Error::Refused(tr!("no block {address}", address = loc::format(at.block)))
        })?;
        let layout = set_out(block, at.block, faces, &state.doc, &self.layouts);
        let line = layout.lines()[layout.line_at(at.offset)];
        Ok((
            Caret {
                block: at.block,
                offset: line.start,
            },
            Caret {
                block: at.block,
                offset: line.end,
            },
        ))
    }
}
