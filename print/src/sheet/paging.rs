// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where a sheet's pages end (`doc/ods-format.md` §3.8), in whole twips as LibreOffice counts them.

use std::collections::BTreeSet;
use std::ops::Range;

use grind_sheet::PrintScale as Scale;

/// A length as LibreOffice holds it: to 1/100 mm, and that to a twip.
pub(super) fn twips(mm: f64) -> u32 {
    ((mm * 100.0).round() * 1440.0 / 2540.0).round() as u32
}

/// A sheet's rows or its columns: where each starts, hidden ones taking no room, and which of them
/// print again or start a page.
pub(super) struct Axis {
    /// The start of each line, and the end of the last.
    starts: Vec<u32>,
    pub repeat: Option<Range<u32>>,
    breaks: BTreeSet<u32>,
}

/// A run of lines next to each other on a page, and how far down or across it starts.
#[derive(Clone, Debug, PartialEq)]
pub(super) struct Run {
    pub lines: Range<u32>,
    pub at: u32,
}

impl Axis {
    pub(super) fn new(
        sizes: impl Iterator<Item = u32>,
        repeat: Option<(u32, u32)>,
        breaks: &BTreeSet<u32>,
    ) -> Self {
        let mut starts = vec![0u32];
        let mut end = 0u32;
        for size in sizes {
            end = end.saturating_add(size);
            starts.push(end);
        }
        Axis {
            starts,
            repeat: repeat.map(|(first, last)| first..last + 1),
            breaks: breaks.clone(),
        }
    }

    pub(super) fn count(&self) -> u32 {
        self.starts.len() as u32 - 1
    }

    /// Where line `line` starts, or the end of the last for one after it.
    pub(super) fn start(&self, line: u32) -> u32 {
        self.starts[(line as usize).min(self.starts.len() - 1)]
    }

    pub(super) fn size(&self, lines: &Range<u32>) -> u32 {
        self.start(lines.end) - self.start(lines.start)
    }

    /// The line `at` twips in, the last one for a place past them all.
    pub(super) fn line_at(&self, at: u32) -> u32 {
        let after = self.starts.partition_point(|start| *start <= at) as u32;
        after.saturating_sub(1).min(self.count().saturating_sub(1))
    }

    /// The repeated lines above, or left of, a page starting at `line`; none where they would
    /// leave that line itself no room.
    fn repeated(&self, line: u32, room: f64) -> Option<&Range<u32>> {
        self.repeat.as_ref().filter(|repeat| {
            let size = self.size(repeat);
            let own = self.size(&(line..line + 1));
            line >= repeat.end && size > 0 && f64::from(size.saturating_add(own)) <= room
        })
    }

    /// `lines` cut into pages that hold `room` twips each, at the breaks as well if they `hold`. A
    /// line too big for a page has one of its own.
    pub(super) fn cut(&self, lines: Range<u32>, room: f64, hold: bool) -> Vec<Range<u32>> {
        let mut pages = Vec::new();
        let mut from = None;
        let mut broken = false;
        for line in lines.clone() {
            let within = |repeat: &Range<u32>| line > repeat.start && line < repeat.end;
            broken |=
                hold && self.breaks.contains(&line) && !self.repeat.as_ref().is_some_and(within);
            if self.size(&(line..line + 1)) == 0 {
                continue;
            }
            let Some(first) = from else {
                from = Some(line);
                broken = false;
                continue;
            };
            let above = self
                .repeated(first, room)
                .map_or(0, |repeat| self.size(repeat));
            let full = f64::from(self.size(&(first..line + 1)) + above) > room;
            if full || broken {
                pages.push(first..line);
                from = Some(line);
            }
            broken = false;
        }
        pages.extend(from.map(|first| first..lines.end));
        pages
    }

    /// What a page of `lines` holds, the repeated lines first.
    fn runs(&self, lines: &Range<u32>, room: f64) -> Vec<Run> {
        let mut runs = Vec::new();
        let mut at = 0;
        if let Some(repeat) = self.repeated(lines.start, room) {
            runs.push(Run {
                lines: repeat.clone(),
                at,
            });
            at = self.size(repeat);
        }
        runs.push(Run {
            lines: lines.clone(),
            at,
        });
        runs
    }
}

/// What each page down and each page across of a print range of `rows` and `cols` holds, and the
/// percentage it prints at. `room` is what a page has across and down at a percentage, in twips of
/// the page.
pub(super) fn paged(
    (rows, row_axis): (Range<u32>, &Axis),
    (cols, col_axis): (Range<u32>, &Axis),
    scale: Scale,
    room: impl Fn(u32) -> (f64, f64),
) -> (Vec<Vec<Run>>, Vec<Vec<Run>>, u32) {
    let at = |percent: u32, (hold_rows, hold_cols): (bool, bool)| {
        let (across, down) = room(percent);
        let unscaled = |room: f64| room * 100.0 / f64::from(percent) + 1e-6;
        let runs = |axis: &Axis, lines: &Range<u32>, room, hold| {
            let pages = axis.cut(lines.clone(), room, hold);
            pages.iter().map(|page| axis.runs(page, room)).collect()
        };
        (
            runs(row_axis, &rows, unscaled(down), hold_rows),
            runs(col_axis, &cols, unscaled(across), hold_cols),
            percent,
        )
    };
    let hold = match scale {
        Scale::Percent(percent) => return at(percent, (true, true)),
        Scale::Pages(_) => (false, false),
        Scale::Across(across, down) => (down.is_none(), across.is_none()),
    };
    let fits = |rows: usize, cols: usize| {
        let within =
            |pages: usize, most: Option<u32>| most.is_none_or(|most| pages <= most as usize);
        match scale {
            Scale::Percent(_) => true,
            Scale::Pages(most) => rows * cols <= most as usize,
            Scale::Across(across, down) => within(cols, across) && within(rows, down),
        }
    };
    (LEAST..=100)
        .rev()
        .map(|percent| at(percent, hold))
        .find(|(rows, cols, percent): &(Vec<_>, Vec<_>, u32)| {
            fits(rows.len(), cols.len()) || *percent == LEAST
        })
        .unwrap_or_else(|| at(100, hold))
}

/// The smallest percentage a sheet is fitted at.
const LEAST: u32 = 10;

#[cfg(test)]
mod tests {
    use super::*;

    fn axis(sizes: &[u32], repeat: Option<(u32, u32)>, breaks: &[u32]) -> Axis {
        let breaks = breaks.iter().copied().collect();
        Axis::new(sizes.iter().copied(), repeat, &breaks)
    }

    #[test]
    fn a_length_is_whole_hundredths_and_then_whole_twips() {
        assert_eq!(twips(21.25), 1205);
        assert_eq!(twips(170.0), 9638);
        assert_eq!(11 * twips(15.455), 9636);
    }

    #[test]
    fn a_page_ends_before_the_line_that_does_not_fit() {
        let lines = axis(&[10; 7], None, &[]);
        assert_eq!(lines.cut(0..7, 30.0, true), [0..3, 3..6, 6..7]);
        assert_eq!(lines.cut(2..7, 29.0, true), [2..4, 4..6, 6..7]);
        let lines = axis(&[10, 50, 10, 0, 10], None, &[]);
        assert_eq!(lines.cut(0..5, 30.0, true), [0..1, 1..2, 2..5]);
        assert_eq!(axis(&[0, 0], None, &[]).cut(0..2, 30.0, true), []);
    }

    #[test]
    fn a_break_at_a_hidden_line_is_at_the_next_shown() {
        let lines = axis(&[10, 0, 0, 10, 10], None, &[1, 0]);
        assert_eq!(lines.cut(0..5, 100.0, true), [0..3, 3..5]);
        assert_eq!(lines.cut(0..5, 100.0, false), vec![0..5]);
    }

    #[test]
    fn repeated_lines_take_their_room_on_the_pages_after_them() {
        let lines = axis(&[10; 9], Some((1, 2)), &[2]);
        assert_eq!(lines.cut(0..9, 40.0, true), [0..4, 4..6, 6..8, 8..9]);
        assert_eq!(
            lines.runs(&(4..6), 40.0),
            [
                Run { lines: 1..3, at: 0 },
                Run {
                    lines: 4..6,
                    at: 20
                }
            ]
        );
        assert_eq!(lines.runs(&(0..4), 40.0).len(), 1);
        assert_eq!(
            lines.runs(&(5..6), 40.0).len(),
            2,
            "a range starting below them"
        );
        let big = lines.cut(0..9, 29.0, true);
        assert_eq!(big, [0..2, 2..4, 4..6, 6..8, 8..9], "too big to repeat");
    }

    #[test]
    fn a_scale_is_the_largest_that_fits() {
        let (rows, cols) = (axis(&[100; 20], None, &[5]), axis(&[100; 10], None, &[]));
        let paged = |scale| {
            let room = |_| (500.0, 1000.0);
            let (r, c, percent) = paged((0..20, &rows), (0..10, &cols), scale, room);
            (r.len(), c.len(), percent)
        };
        assert_eq!(paged(Scale::Percent(100)), (3, 2, 100));
        assert_eq!(paged(Scale::Pages(1)), (1, 1, 50));
        assert_eq!(paged(Scale::Pages(3)), (1, 1, 50));
        assert_eq!(paged(Scale::Pages(4)), (2, 2, 100));
        assert_eq!(paged(Scale::Across(Some(1), None)), (2, 1, 50));
        assert_eq!(paged(Scale::Across(None, Some(1))), (1, 1, 50));
        assert_eq!(paged(Scale::Across(None, Some(4))), (2, 2, 100));
    }
}
