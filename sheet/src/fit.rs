// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Fitting tracks to what is in them, gently: a column as wide as what it has to hold, which is
//! less than its widest text (`doc/fit.md`). A shell supplies the `Metrics` and its [`Room`];
//! this decides what each column needs and writes nothing — [`App::fit`] does, one undo step, a
//! row fitted by removing its own height. Every window's fit, `grind sheet fit` and `grind build`
//! go through [`plan`].

use std::ops::Range;

use grind_core::layout::{Fragment, Metrics, wrap};
use grind_core::style::TextStyle;

use crate::model::DEFAULT_COL_MM;
use crate::style::CellStyle;
use crate::{App, look};

/// The widest a label is fitted, five default columns: past it the label is cut.
const LABEL_CAP_MM: f64 = 5.0 * DEFAULT_COL_MM;

/// How many times the column's typical label a longer one counts for: the rest of a long note in a
/// column of names is cut rather than widening the column for everyone.
const OUTLIER: f64 = 2.0;

/// A shell's measure: its unit and the room a cell keeps beyond its text.
#[derive(Clone, Copy, Debug)]
pub struct Room {
    /// Millimetres in one of the `Metrics`' units across.
    pub mm_per_unit: f64,
    /// Kept beyond the text, in the same unit: the cell's padding either side and some slack.
    pub pad: f64,
    /// A factor on every measure, for a caller measuring in a face other than the one drawn.
    pub stretch: f64,
    /// Millimetres in one of the `Metrics`' units down, which is a terminal's line.
    pub mm_per_unit_down: f64,
    /// Kept above and below a row's text, in that unit.
    pub row_pad: f64,
}

impl Room {
    /// A measure in the same unit both ways, as every window's is.
    #[must_use]
    pub const fn new(mm_per_unit: f64, pad: f64, row_pad: f64) -> Self {
        Room {
            mm_per_unit,
            pad,
            stretch: 1.0,
            mm_per_unit_down: mm_per_unit,
            row_pad,
        }
    }

    fn units(self, mm: f64) -> f64 {
        mm / self.mm_per_unit
    }

    /// What a cell's indent takes of its width.
    fn indent(self, style: Option<&CellStyle>) -> f64 {
        style
            .and_then(CellStyle::indent_mm)
            .map_or(0.0, |mm| self.units(mm))
    }
}

/// What a fit writes, as [`App::fit`] takes it: each column's width (`None` for the default) and
/// the rows whose own height goes.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plan {
    pub widths: Vec<(u32, Option<String>)>,
    pub rows: Vec<u32>,
}

impl Plan {
    /// Every row of `rows` with a height of its own given it back, as a selection's *Fit Row
    /// Height* asks: no column, and no judging which heights are the document's choice.
    #[must_use]
    pub fn rows(app: &App, sheet: usize, rows: &Range<u32>) -> Self {
        Plan {
            widths: Vec::new(),
            rows: app
                .row_heights(sheet)
                .unwrap_or_default()
                .into_iter()
                .map(|(row, _)| row)
                .filter(|row| rows.contains(row))
                .collect(),
        }
    }
}

/// What `col` has to hold, in `metrics`' unit before padding, or `None` when it shows nothing.
///
/// A number always fits, or it would be hashes. A label fits when a cell is in the way of where
/// it would run on, within reason (`doc/fit.md`); text that may wrap is a label too, and no word
/// of it is cut. Text free to spill, a merge and turned text ask for no width.
pub fn need(
    app: &App,
    sheet: usize,
    col: u32,
    metrics: &dyn Metrics,
    style: &dyn Fn(Option<&CellStyle>) -> TextStyle,
    room: Room,
) -> Option<f64> {
    let rows = app.used_extent(sheet).map_or(0, |(rows, _)| rows);
    let cap = room.units(LABEL_CAP_MM);
    let mut advances = Vec::new();
    let mut measure = |text: &str, face: &TextStyle| {
        text.split('\n')
            .map(|line| {
                advances.clear();
                metrics.advances(line, face, &mut advances);
                advances.last().copied().map_or(0.0, f64::from) * room.stretch
            })
            .fold(0.0, f64::max)
    };
    let (mut shown, mut numbers, mut words) = (false, 0.0_f64, 0.0_f64);
    let mut labels = Vec::new();
    let chunk = rows_at_once(3);
    for first in (0..rows).step_by(chunk as usize) {
        let last = rows.min(first.saturating_add(chunk));
        let viewport = app
            .get_viewport_to_measure(sheet, first..last, col.saturating_sub(1)..col + 2)
            .ok()?;
        let taken = |row: u32, at: Option<u32>| {
            at.is_none_or(|c| {
                viewport.get(row, c).is_some_and(|v| !v.is_empty())
                    || viewport.merge_at(row, c).is_some()
            })
        };
        for row in first..last {
            let cell_style = viewport.style(row, col);
            let (Some(value), Some(text)) = (viewport.get(row, col), viewport.text(row, col))
            else {
                continue;
            };
            if text.is_empty() {
                continue;
            }
            shown = true;
            if viewport.merge_at(row, col).is_some()
                || cell_style.is_some_and(|s| s.rotation_degrees().is_some())
            {
                continue;
            }
            let face = style(cell_style);
            let indent = room.indent(cell_style);
            if !matches!(value, crate::CellValue::Text(_)) {
                numbers = numbers.max(measure(text, &face) + indent);
            } else if look::wraps(cell_style) {
                let longest = text
                    .split_whitespace()
                    .map(|word| measure(word, &face))
                    .fold(0.0, f64::max);
                words = words.max((longest + indent).min(cap));
                labels.push((measure(text, &face) + indent, true));
            } else if match look::align(value, cell_style) {
                look::Align::Left => taken(row, Some(col + 1)),
                look::Align::Right => taken(row, col.checked_sub(1)),
                look::Align::Center => taken(row, col.checked_sub(1)) || taken(row, Some(col + 1)),
            } {
                labels.push((measure(text, &face) + indent, false));
            }
        }
    }
    shown.then(|| numbers.max(words).max(labels_need(&labels, cap, room)))
}

/// The width the labels ask for, given in order down the column with whether each may wrap. The
/// first is the header: one that may not wrap fits up to `cap`. Every other label, and a header
/// that may wrap, fits up to [`OUTLIER`] times the median of the labels below the header, or a
/// default column where that is wider.
fn labels_need(labels: &[(f64, bool)], cap: f64, room: Room) -> f64 {
    let Some((&(header, header_wraps), rest)) = labels.split_first() else {
        return 0.0;
    };
    let mut sorted: Vec<f64> = rest.iter().map(|(width, _)| *width).collect();
    sorted.sort_by(f64::total_cmp);
    let typical = sorted.get(sorted.len() / 2).copied().unwrap_or(0.0);
    let allowed = (OUTLIER * typical)
        .max(room.units(DEFAULT_COL_MM) - room.pad)
        .min(cap);
    let header = header.min(if header_wraps { allowed } else { cap });
    sorted
        .into_iter()
        .map(|label| label.min(allowed))
        .fold(header, f64::max)
}

/// How many rows, `cols` wide, one viewport holds.
fn rows_at_once(cols: usize) -> u32 {
    crate::MAX_ROWS / u32::try_from(cols).map_or(crate::MAX_ROWS, |cols| cols.max(1))
}

/// Each of `cols` with the width that holds what it [`need`]s, as a stored length; `None`, the
/// default, for a column whose text may all run on. A column that shows nothing is left out, and
/// keeps its width. A label running on over cells that share its fill, a title on a coloured
/// band, widens the band's columns evenly until the band holds it. Then the rows of `rows` whose
/// own height no longer suits their text are given it back: wrapped lines it cuts, or two spare.
pub fn plan(
    app: &App,
    sheet: usize,
    (cols, rows): (Range<u32>, Range<u32>),
    metrics: &dyn Metrics,
    style: &dyn Fn(Option<&CellStyle>) -> TextStyle,
    room: Room,
) -> Plan {
    let default = room.units(DEFAULT_COL_MM);
    // Each fitted column's width in units, padding included.
    let mut widths: Vec<(u32, f64)> = cols
        .clone()
        .filter_map(|col| {
            let need = need(app, sheet, col, metrics, style, room)?;
            Some((col, if need > 0.0 { need + room.pad } else { default }))
        })
        .collect();
    let sized = app.col_widths(sheet).unwrap_or_default();
    let now = |col: u32, widths: &[(u32, f64)]| {
        widths.iter().find(|(c, _)| *c == col).map_or_else(
            || {
                sized
                    .iter()
                    .find(|(c, _)| *c == col)
                    .and_then(|(_, w)| grind_core::style::length_mm(w))
                    .map_or(default, |mm| room.units(mm))
            },
            |(_, w)| *w,
        )
    };
    for (band, label) in bands(app, sheet, cols, metrics, style, room) {
        let short = label + room.pad - band.clone().map(|c| now(c, &widths)).sum::<f64>();
        let fitted: Vec<usize> = (0..widths.len())
            .filter(|&i| band.contains(&widths[i].0))
            .collect();
        let each = (short / fitted.len() as f64).max(0.0);
        for i in fitted {
            widths[i].1 += each;
        }
    }
    let rows = loose_or_cut(
        app,
        sheet,
        rows,
        &|col| now(col, &widths),
        metrics,
        style,
        room,
    );
    let unstated = crate::style::mm_length(DEFAULT_COL_MM);
    Plan {
        widths: widths
            .into_iter()
            .map(|(col, width)| {
                let width = crate::style::mm_length(width * room.mm_per_unit);
                (col, (width != unstated).then_some(width))
            })
            .collect(),
        rows,
    }
}

/// The rows of `rows` with a height of their own that no longer suits their text, once each
/// column is `width` wide (in units, padding included): a cell that wraps or breaks its line needs
/// more lines than the height holds, or two fewer. Lines rather than lengths, since every window
/// sets text at its own size. Every other height is the document's choice — a tall title row, a
/// tight one — and stays.
fn loose_or_cut(
    app: &App,
    sheet: usize,
    rows: Range<u32>,
    width: &dyn Fn(u32) -> f64,
    metrics: &dyn Metrics,
    style: &dyn Fn(Option<&CellStyle>) -> TextStyle,
    room: Room,
) -> Vec<u32> {
    let cols = app.used_extent(sheet).map_or(0, |(_, cols)| cols);
    let sized = app.row_heights(sheet).unwrap_or_default();
    sized
        .into_iter()
        .filter(|(row, _)| rows.contains(row))
        .filter_map(|(row, height)| {
            let room_for =
                grind_core::style::length_mm(&height)? / room.mm_per_unit_down - room.row_pad;
            let viewport = app
                .get_viewport_to_measure(sheet, row..row + 1, 0..cols)
                .ok()?;
            (0..cols)
                .any(|col| {
                    let cell_style = viewport.style(row, col);
                    let (Some(value), Some(text)) =
                        (viewport.get(row, col), viewport.text(row, col))
                    else {
                        return false;
                    };
                    let wraps = look::wraps(cell_style) && !crate::numfmt::is_number(value);
                    if text.is_empty()
                        || viewport.merge_at(row, col).is_some()
                        || !(wraps || text.contains('\n'))
                    {
                        return false;
                    }
                    let face = style(cell_style);
                    let fragment = Fragment { text, style: &face };
                    let across = if wraps {
                        let inside = width(col) - room.pad - room.indent(cell_style);
                        (inside / room.stretch).max(1.0) as f32
                    } else {
                        0.0
                    };
                    let laid = wrap(std::slice::from_ref(&fragment), across, metrics);
                    let lines = laid.lines().len().max(1);
                    let line = f64::from(laid.height()) / lines as f64;
                    let holds = ((room_for / line + 0.25).floor() as usize).max(1);
                    lines > holds || holds >= lines + 2
                })
                .then_some(row)
        })
        .collect()
}

/// Labels in `cols` that run on over cells sharing their fill: the band's columns, and how wide the
/// label is.
fn bands(
    app: &App,
    sheet: usize,
    cols: Range<u32>,
    metrics: &dyn Metrics,
    style: &dyn Fn(Option<&CellStyle>) -> TextStyle,
    room: Room,
) -> Vec<(Range<u32>, f64)> {
    let (rows, used) = app.used_extent(sheet).unwrap_or((0, 0));
    let across = cols.start..used.max(cols.end);
    let chunk = rows_at_once(across.len());
    let mut advances = Vec::new();
    let mut found = Vec::new();
    for first in (0..rows).step_by(chunk as usize) {
        let last = rows.min(first.saturating_add(chunk));
        let Ok(viewport) = app.get_viewport_to_measure(sheet, first..last, across.clone()) else {
            break;
        };
        for row in first..last {
            for col in cols.clone() {
                let cell_style = viewport.style(row, col);
                let fill = cell_style
                    .and_then(|s| s.background.as_deref())
                    .filter(|fill| *fill != "transparent");
                let (Some(fill), Some(value @ crate::CellValue::Text(_)), Some(text)) =
                    (fill, viewport.get(row, col), viewport.text(row, col))
                else {
                    continue;
                };
                if text.is_empty()
                    || look::wraps(cell_style)
                    || viewport.merge_at(row, col).is_some()
                    || look::align(value, cell_style) != look::Align::Left
                {
                    continue;
                }
                let end = (col + 1..across.end)
                    .find(|&c| {
                        viewport.get(row, c).is_some_and(|v| !v.is_empty())
                            || viewport.merge_at(row, c).is_some()
                            || viewport.style(row, c).and_then(|s| s.background.as_deref())
                                != Some(fill)
                    })
                    .unwrap_or(across.end);
                if end > col + 1 {
                    advances.clear();
                    metrics.advances(text, &style(cell_style), &mut advances);
                    let width = advances.last().copied().map_or(0.0, f64::from) * room.stretch;
                    found.push((col..end, width + room.indent(cell_style)));
                }
            }
        }
    }
    found
}

/// [`plan`] in the face [`look::text_style`] gives each cell — what every window draws with.
pub fn plan_drawn(
    app: &App,
    sheet: usize,
    tracks: (Range<u32>, Range<u32>),
    metrics: &dyn Metrics,
    room: Room,
) -> Plan {
    plan(app, sheet, tracks, metrics, &look::text_style, room)
}

/// The columns of `cols` worth fitting: those up to the used extent, never none — a selection past
/// it fits its first column.
pub fn columns_in_use(app: &App, sheet: usize, cols: Range<u32>) -> Range<u32> {
    let used = app.used_extent(sheet).map_or(0, |(_, cols)| cols);
    cols.start..cols.end.min(used.max(cols.start + 1))
}

/// Every column in use on the sheet — what *Fit Content to Cells* fits.
pub fn all_columns(app: &App, sheet: usize) -> Range<u32> {
    0..app.used_extent(sheet).map_or(0, |(_, cols)| cols)
}

/// Show every sheet fitted, as a view ([`App::show_fit`]): what a window does on opening a
/// document when [`on_open`] says so. `plan` is the window's own fit of a sheet's tracks.
pub fn show_all(app: &App, plan: impl Fn(usize, (Range<u32>, Range<u32>)) -> Plan) {
    for sheet in 0..app.sheet_count() {
        let fitted = plan(sheet, (all_columns(app, sheet), 0..u32::MAX));
        if fitted != Plan::default() {
            let _ = app.show_fit(sheet, fitted);
        }
    }
}

/// The setting [`on_open`] reads.
pub const ON_OPEN: &str = "view.fit-on-open";

/// Whether a window fits every sheet as it opens it, shown and not written.
#[must_use]
pub fn on_open() -> bool {
    grind_core::Settings::here().on(ON_OPEN)
}

/// Remember [`on_open`]'s answer for every window.
///
/// # Errors
/// As [`grind_core::Settings::remember`], to be said as it is.
pub fn remember_on_open(on: bool) -> Result<(), String> {
    let value = if on { "on" } else { "off" };
    grind_core::Settings::remember(&[(ON_OPEN, Some(vec![value.to_owned()]))])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Pos, RecalcMode};
    use grind_core::layout::Fixed;

    fn app() -> App {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "short", RecalcMode::Document)
            .unwrap();
        app.enter(
            0,
            Pos::new(1, 0),
            "a much longer label",
            RecalcMode::Document,
        )
        .unwrap();
        app.enter(0, Pos::new(0, 2), "x", RecalcMode::Document)
            .unwrap();
        app
    }

    /// `Fixed` measures a character as one unit; a unit here is a millimetre, padded by two.
    const ROOM: Room = Room::new(1.0, 2.0, 0.0);

    fn need_of(app: &App, col: u32) -> Option<f64> {
        need(app, 0, col, &Fixed, &look::text_style, ROOM)
    }

    fn enter(app: &App, row: u32, col: u32, text: &str) {
        app.enter(0, Pos::new(row, col), text, RecalcMode::Document)
            .unwrap();
    }

    /// An indent is room the text does not have, whether it is a number, a label or may wrap.
    #[test]
    fn an_indent_is_made_room_for() {
        let app = App::new();
        enter(&app, 0, 0, "1234567");
        enter(&app, 0, 2, "label");
        enter(&app, 0, 3, "x");
        enter(&app, 0, 5, "one longest");
        let mut indented = CellStyle {
            indent: Some("4mm".to_owned()),
            ..Default::default()
        };
        app.set_style(0, Pos::new(0, 0), Pos::new(0, 2), Some(indented.clone()))
            .unwrap();
        assert_eq!(need_of(&app, 0), Some(7.0 + 4.0));
        assert_eq!(need_of(&app, 2), Some(5.0 + 4.0));
        indented.wrap = Some("wrap".to_owned());
        app.set_style(0, Pos::new(0, 5), Pos::new(0, 5), Some(indented))
            .unwrap();
        assert_eq!(need_of(&app, 5), Some(11.0 + 4.0));
        // A word past what a label may ask for still fits, and its indent with it.
        enter(&app, 0, 5, &"l".repeat(60));
        assert_eq!(need_of(&app, 5), Some(60.0 + 4.0));
    }

    #[test]
    fn a_column_holds_its_numbers_and_the_text_that_cannot_run_on() {
        let app = App::new();
        enter(&app, 0, 0, "a title free to run across the sheet");
        enter(&app, 1, 0, "label");
        enter(&app, 1, 1, "1234567");
        enter(&app, 2, 1, "text that spills");
        assert_eq!(
            need_of(&app, 0),
            Some(5.0),
            "the label has a number in its way"
        );
        assert_eq!(
            need_of(&app, 1),
            Some(7.0),
            "the number, not the text beside nothing"
        );
        assert_eq!(need_of(&app, 2), None, "C shows nothing");
    }

    #[test]
    fn a_long_note_among_short_labels_is_cut_and_the_header_is_not() {
        let app = App::new();
        enter(&app, 0, 0, "the header of this column");
        for (row, name) in ["Ann", "Bo", "Cyd", "Dee"].into_iter().enumerate() {
            enter(&app, row as u32 + 1, 0, name);
        }
        enter(&app, 5, 0, &"a note that goes on and on ".repeat(2));
        for row in 0..6 {
            enter(&app, row, 1, "1");
        }
        // The median label is 3 wide, so a later label counts up to a default column.
        let default = DEFAULT_COL_MM - ROOM.pad;
        assert_eq!(need_of(&app, 0), Some(default.max(25.0)));
        enter(&app, 0, 0, &"h".repeat(200));
        assert_eq!(
            need_of(&app, 0),
            Some(LABEL_CAP_MM),
            "even a header has a cap"
        );
    }

    #[test]
    fn text_that_may_wrap_keeps_a_line_when_short_and_wraps_when_long() {
        let app = App::new();
        let wrap = CellStyle {
            wrap: Some("wrap".into()),
            ..Default::default()
        };
        for (row, text) in ["Male and female", "Male", "Female", "All ages"]
            .into_iter()
            .enumerate()
        {
            enter(&app, row as u32, 0, text);
        }
        enter(&app, 4, 0, &"a long note that would rather wrap ".repeat(3));
        enter(&app, 5, 0, "Pneumonoultramicroscopicsilicovolcanoconiosis");
        app.set_style(0, Pos::new(0, 0), Pos::new(5, 0), Some(wrap))
            .unwrap();
        // Past twice the typical label, or a default column if wider, text wraps; no word is cut.
        assert_eq!(need_of(&app, 0), Some(45.0));
        enter(&app, 5, 0, "Pneumonia");
        assert_eq!(need_of(&app, 0), Some(DEFAULT_COL_MM - ROOM.pad));
    }

    #[test]
    fn a_plan_pads_leaves_out_empty_columns_and_defaults_spilling_ones() {
        let app = App::new();
        enter(&app, 0, 0, "a title free to run");
        enter(&app, 1, 2, "12345");
        let plan = plan_drawn(&app, 0, (0..4, 0..0), &Fixed, ROOM).widths;
        assert_eq!(
            plan,
            vec![(0, None), (2, Some("7.000mm".to_owned()))],
            "B and D show nothing and keep their widths"
        );
    }

    #[test]
    fn a_title_on_a_band_keeps_its_band_under_it() {
        let app = App::new();
        let title = "a title as wide as thirty units";
        enter(&app, 0, 0, title);
        for col in 0..3 {
            enter(&app, 1, col, "12345");
        }
        let band = CellStyle {
            background: Some("#008670".into()),
            ..Default::default()
        };
        for (indent, taken) in [(None, 0.0), (Some("4mm".to_owned()), 4.0)] {
            let band = CellStyle {
                indent,
                ..band.clone()
            };
            app.set_style(0, Pos::new(0, 0), Pos::new(0, 2), Some(band))
                .unwrap();
            let plan = plan_drawn(&app, 0, (0..3, 0..0), &Fixed, ROOM).widths;
            let total: f64 = plan
                .iter()
                .map(|(_, w)| grind_core::style::length_mm(w.as_deref().unwrap()).unwrap())
                .sum();
            assert!(
                (total - (title.len() as f64 + taken + ROOM.pad)).abs() < 0.01,
                "{plan:?}"
            );
        }
        app.set_style(0, Pos::new(0, 1), Pos::new(0, 2), None)
            .unwrap();
        assert_eq!(
            plan_drawn(&app, 0, (0..3, 0..0), &Fixed, ROOM).widths[0]
                .1
                .as_deref(),
            Some("7.000mm"),
            "with no band beside it the title runs on as it likes"
        );
    }

    /// Only a label running on over its band widens it: one that wraps, starts elsewhere or is
    /// merged across it does not run on.
    #[test]
    fn a_band_is_widened_only_by_text_that_runs_on() {
        let app = App::new();
        enter(&app, 0, 0, "a title as wide as thirty units");
        for col in 0..3 {
            enter(&app, 1, col, "12345");
        }
        let band = CellStyle {
            background: Some("#008670".into()),
            ..Default::default()
        };
        let (first, last) = (Pos::new(0, 0), Pos::new(0, 2));
        let width = |style: CellStyle| {
            app.set_style(0, first, last, Some(style)).unwrap();
            let plan = plan_drawn(&app, 0, (1..3, 0..0), &Fixed, ROOM);
            plan_drawn(&app, 0, (0..3, 0..0), &Fixed, ROOM).widths[1..] == plan.widths[..]
        };
        assert!(!width(band.clone()), "it runs on");
        assert!(width(CellStyle {
            wrap: Some("wrap".into()),
            ..band.clone()
        }));
        assert!(width(CellStyle {
            align: Some("end".into()),
            ..band.clone()
        }));
        app.merge(0, first, last).unwrap();
        assert!(width(band));
    }

    #[test]
    fn centred_text_runs_on_until_a_cell_either_side_is_in_its_way() {
        let need = |beside: Option<u32>| {
            let app = App::new();
            enter(&app, 0, 1, "centred");
            let centred = CellStyle {
                align: Some("center".into()),
                ..Default::default()
            };
            app.set_style(0, Pos::new(0, 1), Pos::new(0, 1), Some(centred))
                .unwrap();
            if let Some(col) = beside {
                enter(&app, 0, col, "x");
            }
            need_of(&app, 1)
        };
        assert_eq!(need(None), Some(0.0));
        assert_eq!(need(Some(0)), Some(7.0));
        assert_eq!(need(Some(2)), Some(7.0));
    }

    /// As many rows as a viewport takes, and not one more.
    #[test]
    fn a_long_sheet_is_read_a_viewport_at_a_time() {
        for cols in [1, 3, 7, 16_384] {
            let cells = |rows: u32| u64::from(rows) * cols as u64;
            assert!(cells(rows_at_once(cols)) <= crate::MAX_VIEWPORT_CELLS);
            assert!(cells(rows_at_once(cols) + 1) > crate::MAX_VIEWPORT_CELLS);
        }
        assert_eq!(rows_at_once(0), crate::MAX_ROWS);
        let app = App::new();
        enter(&app, crate::MAX_ROWS - 1, 0, "1234567");
        assert_eq!(need_of(&app, 0), Some(7.0));
    }

    #[test]
    fn a_selection_is_cut_to_the_columns_in_use() {
        let app = app();
        assert_eq!(columns_in_use(&app, 0, 0..16384), 0..3);
        assert_eq!(columns_in_use(&app, 0, 1..2), 1..2);
        assert_eq!(columns_in_use(&app, 0, 40..50), 40..41, "never none");
        assert_eq!(all_columns(&app, 0), 0..3);
    }

    #[test]
    fn a_row_gives_back_a_height_that_cuts_or_wastes_its_lines_and_keeps_any_other() {
        let app = App::new();
        let wrap = CellStyle {
            wrap: Some("wrap".into()),
            ..Default::default()
        };
        for row in 0..4 {
            enter(&app, row, 0, "one two three four five six");
        }
        enter(&app, 4, 0, "plain");
        app.set_style(0, Pos::new(0, 0), Pos::new(3, 0), Some(wrap.clone()))
            .unwrap();
        app.set_col_width(0, 0..1, Some("14mm".into())).unwrap();
        // 12 units of text a line: three lines each.
        for (row, height) in [(0, "1mm"), (1, "3mm"), (2, "5mm"), (3, "6mm"), (4, "9mm")] {
            app.set_row_height(0, row..row + 1, Some(height.into()))
                .unwrap();
        }
        let plan = plan_drawn(&app, 0, (1..1, 0..u32::MAX), &Fixed, ROOM);
        assert_eq!(
            plan.rows,
            vec![0, 2, 3],
            "0 cuts its lines and 2 and 3 waste two; 1 holds them, and one line may sit in a tall row"
        );
        // Indented by half the room, a word a line: only the tallest holds them.
        let indented = CellStyle {
            indent: Some("6mm".into()),
            ..wrap
        };
        app.set_style(0, Pos::new(0, 0), Pos::new(3, 0), Some(indented))
            .unwrap();
        let plan = plan_drawn(&app, 0, (1..1, 0..u32::MAX), &Fixed, ROOM);
        assert_eq!(plan.rows, vec![0, 1, 2]);
        // A unit down of half a millimetre is twice the lines: only the shortest cuts them now.
        let half = Room {
            mm_per_unit_down: 0.5,
            ..ROOM
        };
        let plan = plan_drawn(&app, 0, (1..1, 0..u32::MAX), &Fixed, half);
        assert_eq!(plan.rows, vec![0, 2, 3]);
    }

    #[test]
    fn a_fit_is_one_undo_step() {
        let app = app();
        app.set_row_height(0, 0..2, Some("1cm".into())).unwrap();
        app.set_row_height(0, 9..10, Some("1cm".into())).unwrap();
        let changed = app
            .fit(
                0,
                Plan {
                    widths: vec![
                        (0, Some("40.000mm".to_owned())),
                        (1, None),
                        (2, Some("5.000mm".to_owned())),
                    ],
                    ..Plan::rows(&app, 0, &(0..u32::MAX))
                },
            )
            .unwrap();
        assert_eq!(changed, 2 + 3, "B was already at the default");
        assert!(
            app.row_heights(0).unwrap().is_empty(),
            "{:?}",
            app.row_heights(0).unwrap()
        );
        assert_eq!(app.col_widths(0).unwrap().len(), 2);
        assert!(app.undo());
        assert_eq!(
            app.row_heights(0).unwrap().len(),
            3,
            "one ⌘Z takes it all back"
        );
        assert!(
            app.col_widths(0).unwrap().is_empty(),
            "{:?}",
            app.col_widths(0).unwrap()
        );
    }

    #[test]
    fn rows_outside_the_range_keep_their_height() {
        let app = app();
        app.set_row_height(0, 0..1, Some("1cm".into())).unwrap();
        app.set_row_height(0, 5..6, Some("1cm".into())).unwrap();
        app.fit(0, Plan::rows(&app, 0, &(4..8))).unwrap();
        assert_eq!(app.row_heights(0).unwrap(), vec![(0, "1cm".to_owned())]);
    }

    fn shown() -> Plan {
        Plan {
            widths: vec![(0, Some("40mm".to_owned())), (1, None)],
            rows: vec![0],
        }
    }

    #[test]
    fn a_shown_fit_is_seen_and_not_written() {
        let app = app();
        app.set_col_width(0, 1..2, Some("3cm".into())).unwrap();
        app.set_row_height(0, 0..1, Some("1cm".into())).unwrap();
        let saved = app.save_bytes(grind_core::Form::Flat).unwrap();
        let undo = app.can_undo();
        app.show_fit(0, shown()).unwrap();
        assert!(app.shows_fit(0));
        assert_eq!(app.col_widths(0).unwrap(), vec![(0, "40mm".to_owned())]);
        assert_eq!(app.row_heights(0).unwrap(), []);
        assert_eq!(app.save_bytes(grind_core::Form::Flat).unwrap(), saved);
        assert_eq!(app.can_undo(), undo);
        app.hide_fit(0);
        assert_eq!(app.col_widths(0).unwrap(), vec![(1, "3cm".to_owned())]);
        assert_eq!(app.row_heights(0).unwrap().len(), 1);
    }

    #[test]
    fn a_shown_fit_kept_is_one_undo_step() {
        let app = app();
        app.set_col_width(0, 1..2, Some("3cm".into())).unwrap();
        app.show_fit(0, shown()).unwrap();
        assert_eq!(app.keep_fit(0).unwrap(), 2);
        assert!(!app.shows_fit(0));
        assert_eq!(app.col_widths(0).unwrap(), vec![(0, "40mm".to_owned())]);
        assert!(app.undo());
        assert_eq!(app.col_widths(0).unwrap(), vec![(1, "3cm".to_owned())]);
        assert_eq!(app.keep_fit(0).unwrap(), 0, "nothing shows any more");
    }

    #[test]
    fn a_shown_fit_lasts_until_a_track_changes() {
        let app = app();
        app.show_fit(0, shown()).unwrap();
        enter(&app, 3, 0, "typing keeps it");
        assert!(app.shows_fit(0));
        app.set_col_width(0, 2..3, Some("1cm".into())).unwrap();
        assert!(!app.shows_fit(0), "a width set by hand ends it");
        assert_eq!(app.col_widths(0).unwrap(), vec![(2, "1cm".to_owned())]);

        app.show_fit(0, shown()).unwrap();
        app.insert_rows(0, 0, 1).unwrap();
        assert!(!app.shows_fit(0), "so does moving the rows under it");

        app.show_fit(0, shown()).unwrap();
        app.open_document(crate::Document::default()).unwrap();
        assert!(!app.shows_fit(0), "and opening another document");
    }
}
