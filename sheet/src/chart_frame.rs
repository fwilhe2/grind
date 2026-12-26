// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Handling a chart on the grid — selecting, moving, resizing from any edge, deleting — the same
//! in every window (`doc/chart-handling.md`).
//!
//! A click selects a chart, and a selected chart wears an accent outline and eight handles for as
//! long as it is selected. Its body moves it, a handle resizes it with the opposite edge held
//! still, Shift on a corner keeps its proportions, arrows nudge it, Delete and Backspace delete
//! it, Escape lets go. Nothing is written during a drag; the release is one `App::reshape_chart`.
//! The handles and the drag are `grind_core::Frame`'s, which a picture on a page shares.

use grind_core::Frame;
use grind_core::tr;

/// How far an arrow key nudges a selected chart (Shift+arrow: further), in CSS pixels at 1×.
pub const NUDGE: f64 = 2.0;
pub(crate) const NUDGE_LARGE: f64 = 20.0;

/// What a key does to a selected chart — the same keys in every window.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    /// Delete or Backspace: the chart goes, one undo step.
    Delete,
    /// Escape: let go of the chart; the cells have the keyboard again.
    Deselect,
    /// An arrow: move it by this much, in the shell's unit.
    Nudge(f64, f64),
}

/// What an arrow does, `large` with Shift: `(dx, dy)` in CSS pixels at 1× for the shell to scale.
#[must_use]
pub fn nudge(dx: i8, dy: i8, large: bool) -> Key {
    let step = if large { NUDGE_LARGE } else { NUDGE };
    Key::Nudge(f64::from(dx) * step, f64::from(dy) * step)
}

/// A frame no further left or up than the sheet's corner, since `svg:x`/`svg:y` are offsets from
/// it.
#[must_use]
pub fn kept_on_sheet(frame: Frame) -> Frame {
    Frame::new(frame.x.max(0.0), frame.y.max(0.0), frame.w, frame.h)
}

/// The sentence a deletion says, naming how to get the chart back.
#[must_use]
pub fn deleted_sentence(undo_key: &str) -> String {
    tr!(
        "Chart deleted — {undo_key} brings it back",
        undo_key = undo_key
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_keys_and_the_corner() {
        assert_eq!(nudge(1, 0, false), Key::Nudge(NUDGE, 0.0));
        assert_eq!(nudge(0, -1, true), Key::Nudge(0.0, -NUDGE_LARGE));
        assert_eq!(
            kept_on_sheet(Frame::new(-5.0, 3.0, 10.0, 10.0)),
            Frame::new(0.0, 3.0, 10.0, 10.0)
        );
        assert!(deleted_sentence("Ctrl+Z").contains("Ctrl+Z"));
    }
}
