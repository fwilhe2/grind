// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a caret goes that is not a question about lines: one character on, one word on, the end
//! of the document, and which caret a click lands on. The vertical motions are [`App::caret_line`]
//! and [`App::caret_line_bounds`].
//!
//! Word motion differs by platform — Ctrl+Right on Windows stops at the start of the next word, ⌥→
//! on a Mac at the end of this one — so both rules are here, over [`crate::word`]'s definition of
//! a word: [`word`] is the GNOME window's and the Mac's, [`word_start`] Windows'.

use grind_core::layout::Layout;

use crate::flow::Flow;
use crate::{App, Caret};

mod editor;
mod keys;

pub use editor::{Composing, Editor, Lines, Motion, Unit};
pub use keys::{Intent, Key, intent_for};

/// How many characters the block at `index` holds, or zero for a block that is not there.
pub fn block_len(app: &App, index: usize) -> usize {
    app.input_text(index).map_or(0, |text| text.chars().count())
}

/// The first caret position in any document.
pub const START: Caret = Caret {
    block: 0,
    offset: 0,
};

/// The last caret position in the document: the end of its last block.
pub fn end(app: &App) -> Caret {
    let block = app.block_count().saturating_sub(1);
    Caret {
        block,
        offset: block_len(app, block),
    }
}

/// Two carets in document order.
#[must_use]
pub fn ordered(a: Caret, b: Caret) -> (Caret, Caret) {
    (a.min(b), a.max(b))
}

/// The selection from `anchor` to `caret`, in document order — `None` with no anchor or one where
/// the caret is, which is what "nothing selected" *is* rather than a second state to keep in step.
#[must_use]
pub fn selection(anchor: Option<Caret>, caret: Caret) -> Option<(Caret, Caret)> {
    anchor
        .filter(|&anchor| anchor != caret)
        .map(|anchor| ordered(anchor, caret))
}

/// One character left (`delta` negative) or right from `at`, rolling onto the neighbouring block
/// at either end, and staying put at the ends of the document.
pub fn step(app: &App, at: Caret, delta: i32) -> Caret {
    let mut caret = at;
    if delta.is_positive() {
        if caret.offset < block_len(app, caret.block) {
            caret.offset += 1;
        } else if caret.block + 1 < app.block_count() {
            caret = Caret {
                block: caret.block + 1,
                offset: 0,
            };
        }
    } else if caret.offset > 0 {
        caret.offset -= 1;
    } else if caret.block > 0 {
        caret = Caret {
            block: caret.block - 1,
            offset: block_len(app, caret.block - 1),
        };
    }
    caret
}

/// Erase between `at` and wherever a motion from it landed, in either order — Backspace and
/// Delete by a character, a word or a line — and return where the caret goes: the earlier of
/// the two. Across a block boundary the boundary goes too ([`App::erase`]). At the ends of the
/// document and at the edge of a table cell nothing is erased and `at` comes back.
pub fn erase_to(app: &App, at: Caret, other: Caret) -> crate::Result<Caret> {
    if other == at {
        return Ok(at);
    }
    let (from, to) = (at.min(other), at.max(other));
    let erased = app.erase(from, to)?;
    Ok(if erased == 0 { at } else { from })
}

/// One word right (`delta` positive) or left: the far edge of a word in this block — its end going
/// right, its start going left — or the end of this block, then the near end of the next.
pub fn word(app: &App, at: Caret, delta: i32) -> Caret {
    let text = app.input_text(at.block).unwrap_or_default();
    let len = text.chars().count();
    let forward = delta.is_positive();
    let within = if forward {
        crate::word::next_end(&text, at.offset)
    } else {
        crate::word::previous_start(&text, at.offset)
    };
    let here = |offset| Caret {
        block: at.block,
        offset,
    };
    match within {
        Some(offset) => here(offset),
        None if forward && at.offset < len => here(len),
        None if !forward && at.offset > 0 => here(0),
        None => step(app, at, delta),
    }
}

/// One word right (`delta` positive) or left as Windows moves: the start of the next word, or of
/// the word the caret is in or just past; at the block's edge, one character into the neighbour,
/// which is where its first word begins.
pub fn word_start(app: &App, at: Caret, delta: i32) -> Caret {
    let text = app.input_text(at.block).unwrap_or_default();
    let within = if delta.is_positive() {
        crate::word::next_start(&text, at.offset)
    } else {
        crate::word::start_before(&text, at.offset)
    };
    match within {
        Some(offset) => Caret {
            block: at.block,
            offset,
        },
        None => step(app, at, delta),
    }
}

/// Which caret a point lands on: `x` from the text column's left edge, `y` from the document's
/// top, in the unit `flow` was stacked in. `layout_of` lays a block out as it was drawn, through
/// the shell's [`crate::Faces`], so a click and Down-arrow agree. The nearest, never nothing
/// ([`Flow::at`]): beside a line lands at its near end, below the last block on its last line.
/// `None` only when nothing is laid out.
pub fn hit(
    flow: &Flow,
    x: f64,
    y: f64,
    layout_of: impl Fn(usize) -> Option<Layout>,
) -> Option<Caret> {
    let block = flow.at(x, y)?;
    let slot = *flow.slot(block)?;
    let layout = layout_of(block)?;
    let line = layout.line_at_y((y - slot.top) as f32);
    Some(Caret {
        block,
        offset: layout.offset_at(line, (x - slot.indent) as f32),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{BlockKind, Fixed, Uniform};

    #[test]
    fn a_selection_is_ordered_by_block_first() {
        let a = Caret {
            block: 1,
            offset: 90,
        };
        let b = Caret {
            block: 2,
            offset: 0,
        };
        assert_eq!(ordered(a, b), (a, b));
        assert_eq!(ordered(b, a), (a, b), "however long the earlier block is");
        assert_eq!(selection(Some(b), a), Some((a, b)));
        assert_eq!(
            selection(Some(a), a),
            None,
            "an anchor at the caret selects nothing"
        );
        assert_eq!(selection(None, a), None);
    }

    fn app(blocks: &[&str]) -> App {
        let app = App::new();
        for (index, text) in blocks.iter().enumerate() {
            app.insert(index, BlockKind::Paragraph, text).unwrap();
        }
        // `App::new` starts with one empty paragraph; the blocks above are before it.
        let last = app.block_count() - 1;
        app.delete(last..last + 1).unwrap();
        app
    }

    fn at(block: usize, offset: usize) -> Caret {
        Caret { block, offset }
    }

    #[test]
    fn a_character_step_rolls_across_a_block_boundary_and_stops_at_the_ends() {
        let app = app(&["ab", "", "c"]);
        assert_eq!(step(&app, at(0, 1), 1), at(0, 2));
        assert_eq!(
            step(&app, at(0, 2), 1),
            at(1, 0),
            "off the end, onto the next"
        );
        assert_eq!(
            step(&app, at(1, 0), 1),
            at(2, 0),
            "an empty block is one stop"
        );
        assert_eq!(step(&app, at(2, 1), 1), at(2, 1), "the document's end");
        assert_eq!(step(&app, at(2, 0), -1), at(1, 0));
        assert_eq!(
            step(&app, at(1, 0), -1),
            at(0, 2),
            "onto the previous block's end"
        );
        assert_eq!(step(&app, START, -1), START, "the document's start");
        assert_eq!(end(&app), at(2, 1));
    }

    /// Backspace and Delete as every shell does them: a step, then [`erase_to`].
    #[test]
    fn erasing_toward_a_step_takes_one_character_or_one_boundary() {
        let app = app(&["ab", "c"]);
        let back = |at: Caret| erase_to(&app, at, step(&app, at, -1)).unwrap();
        let forward = |at: Caret| erase_to(&app, at, step(&app, at, 1)).unwrap();

        assert_eq!(forward(at(0, 0)), at(0, 0), "Delete keeps the caret");
        assert_eq!(app.input_text(0).unwrap(), "b");
        assert_eq!(
            back(at(1, 0)),
            at(0, 1),
            "Backspace at a block's front joins it"
        );
        assert_eq!(app.block_count(), 1);
        assert_eq!(app.input_text(0).unwrap(), "bc");

        let before = app.can_redo();
        assert_eq!(back(START), START, "nothing before the start");
        assert_eq!(forward(end(&app)), end(&app), "nothing after the end");
        assert_eq!(app.input_text(0).unwrap(), "bc");
        assert_eq!(app.can_redo(), before);
        assert!(app.undo() && app.undo());
        assert_eq!(app.input_text(0).unwrap(), "ab", "one undo step each");
    }

    #[test]
    fn a_step_counts_characters_and_not_bytes() {
        let app = app(&["héllo"]);
        assert_eq!(block_len(&app, 0), 5);
        assert_eq!(step(&app, at(0, 4), 1), at(0, 5));
        assert_eq!(block_len(&app, 9), 0, "no such block");
    }

    /// Right to a word's end, left to its start; then the block's end, then the next block.
    #[test]
    fn a_word_step_goes_to_the_far_edge_then_the_block_edge_then_across() {
        let app = app(&["one two.", "three"]);
        assert_eq!(word(&app, at(0, 0), 1), at(0, 3));
        assert_eq!(word(&app, at(0, 3), 1), at(0, 7));
        assert_eq!(
            word(&app, at(0, 7), 1),
            at(0, 8),
            "the full stop, then the end"
        );
        assert_eq!(word(&app, at(0, 8), 1), at(1, 0), "then the next block");
        assert_eq!(word(&app, at(1, 0), -1), at(0, 8), "and back");
        assert_eq!(word(&app, at(0, 8), -1), at(0, 4));
        assert_eq!(word(&app, at(0, 2), -1), at(0, 0));
        assert_eq!(word(&app, START, -1), START);

        let app = self::app(&["ab  ", "  cd"]);
        assert_eq!(
            word(&app, at(0, 2), 1),
            at(0, 4),
            "past the last word, the block's end"
        );
        assert_eq!(
            word(&app, at(1, 2), -1),
            at(1, 0),
            "before the first, its start"
        );
        assert_eq!(step(&app, at(1, 3), -1), at(1, 2));
    }

    /// Windows' word motion: the start of the next word, or of this one, then into the neighbour.
    #[test]
    fn a_word_start_step_goes_to_starts_then_across() {
        let app = app(&["one two", "three"]);
        assert_eq!(word_start(&app, at(0, 0), 1), at(0, 4));
        assert_eq!(word_start(&app, at(0, 4), 1), at(0, 7));
        assert_eq!(word_start(&app, at(0, 7), 1), at(1, 0));
        assert_eq!(word_start(&app, at(1, 0), -1), at(0, 7));
        assert_eq!(word_start(&app, at(0, 6), -1), at(0, 4));
        assert_eq!(word_start(&app, at(0, 4), -1), at(0, 0));
    }

    /// The flow's block, then the line, then the offset — and a point outside every block lands
    /// somewhere.
    #[test]
    fn a_click_lands_on_the_nearest_caret() {
        let app = app(&["the cat sat on the mat", "end"]);
        let spacing = crate::flow::Spacing {
            top: 2.0,
            gap: 1.0,
            heading: 0.0,
            indent: 0.0,
            cell_pad: 0.0,
        };
        let faces = Uniform::new(10.0, &Fixed);
        let flow = crate::flow::lay_out(&app, &faces, 10.0, &spacing, &|_, _| None);
        let layout_of = |index| app.layout_block(index, 10.0, &Fixed).ok();
        // The first block's lines are "the cat ", "sat on ", "the mat", from y = 2.
        assert_eq!(hit(&flow, 0.0, 2.0, layout_of), Some(at(0, 0)));
        assert_eq!(hit(&flow, 3.2, 3.5, layout_of), Some(at(0, 11)), "line 2");
        assert_eq!(
            hit(&flow, 99.0, 2.0, layout_of),
            Some(at(0, 8)),
            "past the end"
        );
        assert_eq!(
            hit(&flow, 0.0, -9.0, layout_of),
            Some(at(0, 0)),
            "above it all"
        );
        assert_eq!(
            hit(&flow, 9.0, 99.0, layout_of),
            Some(at(1, 3)),
            "below it all"
        );
        let empty = Flow::default();
        assert_eq!(hit(&empty, 0.0, 0.0, layout_of), None);

        // A list item's text starts further in, and so does counting its characters.
        let app = self::app(&["item"]);
        app.set_kind(
            0,
            BlockKind::ListItem {
                depth: 1,
                numbered: false,
            },
        )
        .unwrap();
        let spacing = crate::flow::Spacing {
            indent: 5.0,
            ..spacing
        };
        let flow = crate::flow::lay_out(&app, &faces, 20.0, &spacing, &|_, _| None);
        let layout_of = |index| app.layout_block(index, 20.0, &Fixed).ok();
        assert_eq!(flow.slot(0).unwrap().indent, 5.0);
        assert_eq!(hit(&flow, 7.0, 2.0, layout_of), Some(at(0, 2)));
    }
}
