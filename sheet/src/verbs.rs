// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the grid's structural verbs act on, read off the selection: Fill Down and Fill Right,
//! hiding and showing tracks, a track's size, and a defined name's target are each one core call,
//! and the only decision is over what.

use grind_core::{tr, tr_later};
use std::ops::Range;

use crate::formula::display;
use crate::locale::Locale;
use crate::nav::Selection;
use crate::{App, CellValue, Comment, Pos};

/// What a window says when a sheet whose first row reads as headings scrolls past it.
pub const FREEZE_HEADER_OFFER: &str =
    tr_later!("Row 1 reads as headings — freeze it to keep it in view?");
/// The button beside [`FREEZE_HEADER_OFFER`].
pub const FREEZE_HEADER_BUTTON: &str = tr_later!("Freeze Row 1");
/// The terminal's status-line counterpart to [`FREEZE_HEADER_OFFER`].
pub const FREEZE_HEADER_TUI: &str =
    tr_later!("Row 1 reads as headings — :freeze 1 keeps it in view");

/// Whether scrolling past row 1 on `sheet` should offer to freeze it: row 1 reads as headings
/// and is not already frozen.
#[must_use]
pub fn should_offer_freeze_header(app: &App, sheet: usize) -> bool {
    app.frozen(sheet).is_ok_and(|(rows, _)| rows == 0) && app.first_row_is_header(sheet)
}

/// Freeze row 1 of `sheet` while keeping any frozen columns.
pub fn freeze_first_row(app: &App, sheet: usize) -> crate::Result<()> {
    let (_, cols) = app.frozen(sheet)?;
    app.set_frozen(sheet, 1, cols)
}

/// Fill Down (`down`) or Fill Right: each column's top cell copied into the rest of the selection's
/// column, or each row's first across it, on the rows that show. One undo step; how many cells were
/// filled, or what to select first.
pub fn fill(app: &App, sheet: usize, selection: Selection, down: bool) -> Result<usize, String> {
    let (start, end) = selection.rect();
    match app.fill_along(sheet, start, end, down) {
        Ok(0) if down => Err(tr!("Select more than one row to fill down.").to_owned()),
        Ok(0) => Err(tr!("Select more than one column to fill right.").to_owned()),
        Ok(cells) => Ok(cells),
        Err(error) => Err(error.to_string()),
    }
}

/// Freeze the rows above `at` and the columns left of it, or lift the freeze a sheet has: one
/// command, as in LibreOffice. The rows and columns frozen now, or why there is nothing to freeze.
pub fn toggle_freeze(app: &App, sheet: usize, at: Pos) -> Result<(u32, u32), String> {
    let said = |error: crate::Error| error.to_string();
    let frozen = match app.frozen(sheet).map_err(said)? {
        (0, 0) if at == Pos::new(0, 0) => {
            return Err(tr!(
                "Nothing to freeze: select a cell below the rows or right of the columns to keep in view"
            )
            .to_owned());
        }
        (0, 0) => (at.row, at.col),
        _ => (0, 0),
    };
    app.set_frozen(sheet, frozen.0, frozen.1).map_err(said)?;
    Ok(frozen)
}

/// Filter the selection, or the table from a single cell on, its first row the headings; on a sheet
/// with a filter, take it off. Whether there is one now, or why there is nothing to filter.
pub fn toggle_filter(app: &App, sheet: usize, selection: Selection) -> Result<bool, String> {
    let said = |error: crate::Error| error.to_string();
    let filter = if app.filter(sheet).map_err(said)?.is_some() {
        None
    } else {
        let (start, end) = selection.rect();
        let used = app.used_extent(sheet).map_err(said)?;
        Some(crate::Filter::over_selection(start, end, used)?)
    };
    let on = filter.is_some();
    app.set_filter(sheet, filter).map_err(said)?;
    Ok(on)
}

/// Print only the selection, or, on a sheet that prints ranges, the whole sheet again. What to say
/// about it.
pub fn toggle_print_range(app: &App, sheet: usize, selection: Selection) -> crate::Result<String> {
    if app.printing(sheet)?.print.ranges.is_empty() {
        let (start, end) = selection.rect();
        app.set_print_ranges(sheet, vec![(start, end)])?;
        Ok(tr!(
            "Only {cells} prints",
            cells = crate::a1::range(start, end)
        ))
    } else {
        app.set_print_ranges(sheet, Vec::new())?;
        Ok(tr!("The whole sheet prints").to_owned())
    }
}

/// Repeat the selection's rows, or its columns when whole columns are selected, on every printed
/// page; on a sheet that repeats some, repeat none. What to say about it.
pub fn toggle_print_repeat(app: &App, sheet: usize, selection: Selection) -> crate::Result<String> {
    let print = app.printing(sheet)?.print;
    let (start, end) = selection.rect();
    if print.repeat_rows.or(print.repeat_cols).is_some() {
        clear_print_repeat(app, sheet)?;
        Ok(tr!("No row or column repeats on every printed page").to_owned())
    } else if (start.row, end.row) == (0, crate::MAX_ROWS - 1) {
        app.set_repeated_cols(sheet, Some((start.col, end.col)))?;
        let cols = crate::a1::range(start, end);
        Ok(tr!(
            "Columns {cols} repeat on every printed page",
            cols = cols
        ))
    } else {
        app.set_repeated_rows(sheet, Some((start.row, end.row)))?;
        let last = Pos::new(end.row, crate::MAX_COLS - 1);
        let rows = crate::a1::range(Pos::new(start.row, 0), last);
        Ok(tr!("Rows {rows} repeat on every printed page", rows = rows))
    }
}

/// Repeat no row and no column of a sheet when it prints. Returns whether any did.
pub fn clear_print_repeat(app: &App, sheet: usize) -> crate::Result<bool> {
    let rows = app.set_repeated_rows(sheet, None)?;
    Ok(app.set_repeated_cols(sheet, None)? || rows)
}

/// What a selected error cell says on the status line — `B4 is text: "n/a"`, sheet-qualified
/// when the cause is on another sheet — and the cell to jump to.
#[must_use]
pub fn error_status(app: &App, sheet: usize, pos: Pos) -> Option<(String, usize, Pos)> {
    let cause = app.error_cause(sheet, pos)?;
    let name = (cause.sheet != sheet)
        .then(|| app.sheet_name(cause.sheet).ok())
        .flatten();
    let place = crate::a1::format(name.as_deref(), cause.pos);
    Some((format!("{place} {}", cause.reason), cause.sheet, cause.pos))
}

/// The comment on one cell.
#[must_use]
pub fn comment_at(app: &App, sheet: usize, pos: Pos) -> Option<Comment> {
    app.get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1)
        .ok()?
        .comment(pos.row, pos.col)
        .cloned()
}

/// A cell's comment given `text` from a field one line high, or with an empty one taken away:
/// who signed it stays, and its lines do when they come back as the spaces the field drew. What to
/// say about it.
pub fn comment_on(app: &App, sheet: usize, pos: Pos, text: &str) -> crate::Result<&'static str> {
    let text = text.trim();
    let was = comment_at(app, sheet, pos);
    match was {
        None if text.is_empty() => Ok(tr!("No comment here")),
        Some(_) if text.is_empty() => {
            app.set_comment(sheet, pos, None)?;
            Ok(tr!("Comment removed"))
        }
        Some(was) if one_line(&was.text) == one_line(text) => {
            Ok(tr!("The comment stays as it was"))
        }
        was => {
            let comment = Comment {
                text: text.to_owned(),
                ..was.unwrap_or_default()
            };
            app.set_comment(sheet, pos, Some(comment))?;
            Ok(tr!("Comment set"))
        }
    }
}

/// Where the first link of a cell's text goes, as a field shows it.
#[must_use]
pub fn link_at(app: &App, sheet: usize, pos: Pos) -> Option<String> {
    let cell = app.get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1);
    Some(cell.ok()?.links(pos.row, pos.col).first()?.href.clone())
}

/// A cell's text made a link to the address in a field, or with an empty one plain text again; the
/// address as it was changes nothing. What to say about it.
pub fn link_on(app: &App, sheet: usize, pos: Pos, address: &str) -> crate::Result<&'static str> {
    let address = address.trim();
    match link_at(app, sheet, pos) {
        None if address.is_empty() => Ok(tr!("No link here")),
        Some(_) if address.is_empty() => {
            app.set_link(sheet, pos, None, None)?;
            Ok(tr!("Link removed"))
        }
        Some(was) if was == address => Ok(tr!("The link stays as it was")),
        _ => {
            app.set_link(sheet, pos, Some(address), None)?;
            Ok(tr!("Link set"))
        }
    }
}

fn one_line(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// The rows the selection covers.
#[must_use]
pub fn rows(selection: Selection) -> Range<u32> {
    let (start, end) = selection.rect();
    start.row..end.row + 1
}

/// The columns the selection covers.
#[must_use]
pub fn cols(selection: Selection) -> Range<u32> {
    let (start, end) = selection.rect();
    start.col..end.col + 1
}

/// The address a name defined over the selection points at — `Sheet1.B2:C9`, sheet-qualified so it
/// means the same place from every sheet.
#[must_use]
pub fn name_target(sheet: &str, selection: Selection) -> String {
    let (start, end) = selection.rect();
    let one = crate::a1::format(Some(sheet), start);
    if start == end {
        one
    } else {
        format!("{one}:{}", crate::a1::format(None, end))
    }
}

/// Formula to Value: every formula in `start..=end` dropped, each cell keeping its last value
/// (`App::clear_formula`). Returns how many.
///
/// ponytail: one undo step per formula; the core has no range form yet.
pub fn formulas_to_values(app: &App, sheet: usize, start: Pos, end: Pos) -> crate::Result<usize> {
    let mut dropped = 0;
    for row in app.shown_rows(sheet, start.row, end.row)? {
        for col in start.col..=end.col {
            let pos = Pos::new(row, col);
            if app.formula(sheet, pos).is_ok_and(|f| f.is_some()) {
                app.clear_formula(sheet, pos)?;
                dropped += 1;
            }
        }
    }
    Ok(dropped)
}

/// A new chart's size — the GNOME window's — and its gap from the table it charts.
pub(crate) const CHART_WIDTH: &str = "12cm";
pub(crate) const CHART_HEIGHT: &str = "7.5cm";
pub const CHART_MARGIN_MM: f64 = 6.0;

/// What Insert Chart makes of a guess: the guessed spec, of `kind` if one was chosen, with a new
/// chart's legend — shared by [`insert_chart`] and [`preview_insert_chart`].
fn insert_spec(guessed: &crate::chart::Guess, kind: Option<crate::ChartKind>) -> crate::ChartSpec {
    let spec = crate::ChartSpec {
        kind: kind.unwrap_or(guessed.spec.kind),
        ..guessed.spec.clone()
    };
    crate::ChartSpec {
        legend: spec.default_legend(),
        ..spec
    }
}

/// Insert Chart without inserting: the chart [`insert_chart`] would make and its data
/// (`App::preview_chart`). Nothing is written.
pub fn preview_insert_chart(
    app: &App,
    sheet: usize,
    start: Pos,
    end: Pos,
    kind: Option<crate::ChartKind>,
) -> crate::Result<(crate::Chart, crate::ChartData)> {
    let guessed = app.suggest_chart(sheet, start, end, None)?;
    app.preview_chart(sheet, &insert_spec(&guessed, kind), None)
}

/// Insert Chart: a chart of the table the selection means (`App::suggest_chart`), placed beside
/// it, as one undo step. `kind` is the kind chosen, `None` the one the cells want. `place`
/// answers, from the shell's geometry, the `(x, y)` in millimetres of the column right of the
/// table at its first row. Returns the new chart's index.
pub fn insert_chart(
    app: &App,
    sheet: usize,
    start: Pos,
    end: Pos,
    kind: Option<crate::ChartKind>,
    place: impl Fn(u32, u32) -> (f64, f64),
) -> crate::Result<usize> {
    let guessed = app.suggest_chart(sheet, start, end, None)?;
    let spec = insert_spec(&guessed, kind);
    let (x, y) = place(guessed.end.col + 1, guessed.start.row);
    app.add_chart(
        sheet,
        &spec,
        &crate::style::mm_length(x + CHART_MARGIN_MM),
        &crate::style::mm_length(y),
        CHART_WIDTH,
        CHART_HEIGHT,
    )?;
    Ok(app.charts(sheet)?.len().saturating_sub(1))
}

/// Restyle the chart at `index` from a person's words ([`CHART_WORDS`]), keeping everything else.
/// A title runs to the end of the line, or between quotes. `range=` is read as Insert Chart
/// reads a selection; `colorN=` is the Nth series' colour, or a pie's Nth slice. For a window
/// with no chart dialog. Returns the sentence to say, or why not.
///
/// ponytail: a look, its colours and a size together are up to three undo steps (`edit_chart`,
/// `set_chart_style`, `reshape_chart`); one `Action::Batch` is the upgrade.
pub fn restyle_chart(
    app: &App,
    sheet: usize,
    index: usize,
    words: &str,
) -> std::result::Result<String, String> {
    let chart = app
        .charts(sheet)
        .map_err(|e| e.to_string())?
        .get(index)
        .cloned()
        .ok_or(tr!("there is no such chart"))?;
    let mut spec = crate::ChartSpec::of(&chart);
    let mut said = Vec::new();
    let (mut width, mut height) = (None, None);
    let mut colors = Vec::new();
    let mut rest = words.trim();
    while !rest.is_empty() {
        let (word, after) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
        rest = after.trim_start();
        match word {
            "bar" => spec.kind = crate::ChartKind::Bar,
            "line" => spec.kind = crate::ChartKind::Line,
            "pie" => spec.kind = crate::ChartKind::Pie,
            "area" => spec.kind = crate::ChartKind::Area,
            "no-title" => spec.title = None,
            "no-x-title" => spec.x_axis.label = None,
            "no-y-title" => spec.y_axis.label = None,
            "x-labels" | "no-x-labels" => spec.x_axis.tick_labels = !word.starts_with("no-"),
            "y-labels" | "no-y-labels" => spec.y_axis.tick_labels = !word.starts_with("no-"),
            "x-grid" | "no-x-grid" => spec.x_axis.gridlines = !word.starts_with("no-"),
            "y-grid" | "no-y-grid" => spec.y_axis.gridlines = !word.starts_with("no-"),
            "y-log" | "no-y-log" => spec.y_axis.scale.log = !word.starts_with("no-"),
            "clockwise" => spec.clockwise = true,
            "anticlockwise" => spec.clockwise = false,
            "reversed" | "no-reversed" => spec.reversed = !word.starts_with("no-"),
            "legend=none" => spec.legend = None,
            "legend=top" => spec.legend = Some(crate::ChartLegend::Top),
            "legend=bottom" => spec.legend = Some(crate::ChartLegend::Bottom),
            "legend=start" => spec.legend = Some(crate::ChartLegend::Start),
            "legend=end" => spec.legend = Some(crate::ChartLegend::End),
            _ if let Some((which @ ("width" | "height"), length)) = word.split_once('=') => {
                if !crate::style::length_mm(length).is_some_and(|mm| mm > 0.0) {
                    return Err(tr!(
                        "“{length}” is not a length — 12cm, 4in or 300pt",
                        length = length
                    ));
                }
                match which {
                    "width" => width = Some(length.to_owned()),
                    _ => height = Some(length.to_owned()),
                }
            }
            _ if let Some((which @ ("y-min" | "y-max"), end)) = word.split_once('=') => {
                let end = crate::ChartScale::parse(end)?;
                match which {
                    "y-min" => spec.y_axis.scale.min = end,
                    _ => spec.y_axis.scale.max = end,
                }
            }
            _ if let Some(text) = word.strip_prefix("range=") => {
                let reference = crate::a1::parse(text)
                    .map_err(|_| tr!("“{text}” is not a range — A1:C9", text = text))?;
                let (_, start, end) =
                    crate::a1::resolve_in(app, sheet, &reference).map_err(|e| e.to_string())?;
                let guessed = app
                    .suggest_chart(sheet, start, end, None)
                    .map_err(|e| e.to_string())?;
                spec.categories = guessed.spec.categories;
                spec.series = guessed.spec.series;
                spec.reversed = guessed.spec.reversed;
            }
            _ if let Some((which @ ("title" | "x-title" | "y-title"), first)) =
                word.split_once('=') =>
            {
                let title = quoted_or_rest(first, &mut rest)?;
                let title = Some(title).filter(|t| !t.is_empty());
                match which {
                    "title" => spec.title = title,
                    "x-title" => spec.x_axis.label = title,
                    _ => spec.y_axis.label = title,
                }
            }
            _ if let Some((n, value)) = word
                .strip_prefix("color")
                .and_then(|rest| rest.split_once('=')) =>
            {
                let n =
                    n.parse::<usize>().ok().filter(|n| *n > 0).ok_or_else(|| {
                        tr!("“{word}” — say which, from 1: color1=red", word = word)
                    })?;
                let color = match value {
                    "auto" => None,
                    _ => Some(grind_core::style::color(value)?),
                };
                colors.push((n - 1, color));
            }
            other => {
                return Err(tr!(
                    "“{word}” is not a chart word — {words}",
                    word = other,
                    words = CHART_WORDS
                ));
            }
        }
        said.push(word);
    }
    if said.is_empty() {
        return Err(tr!("say what to change — {words}", words = CHART_WORDS));
    }
    // Checked against the chart as it will be, before anything is written.
    let (mut edited, data) = app
        .preview_chart(sheet, &spec, Some(index))
        .map_err(|e| e.to_string())?;
    for (n, color) in &colors {
        let pie = edited.kind == crate::ChartKind::Pie;
        let missing = || {
            if pie {
                tr!("the chart has no slice {number}", number = n + 1)
            } else {
                tr!("the chart has no series {number}", number = n + 1)
            }
        };
        match edited.kind {
            crate::ChartKind::Pie => {
                let slices = data.series.first().map_or(0, |(_, values)| values.len());
                if *n >= slices {
                    return Err(missing());
                }
                let points = &mut edited.series[0].point_colors;
                if points.len() <= *n {
                    points.resize(n + 1, None);
                }
                points[*n].clone_from(color);
            }
            _ => match edited.series.get_mut(*n) {
                Some(series) => series.color.clone_from(color),
                None => return Err(missing()),
            },
        }
    }
    if spec != crate::ChartSpec::of(&chart) {
        app.edit_chart(sheet, index, &spec)
            .map_err(|e| e.to_string())?;
    }
    if !colors.is_empty() {
        app.set_chart_style(sheet, index, edited.x_axis, edited.y_axis, edited.series)
            .map_err(|e| e.to_string())?;
    }
    if width.is_some() || height.is_some() {
        app.reshape_chart(
            sheet,
            index,
            &chart.x,
            &chart.y,
            width.as_deref().unwrap_or(&chart.width),
            height.as_deref().unwrap_or(&chart.height),
        )
        .map_err(|e| e.to_string())?;
    }
    Ok(tr!("The chart is changed.").to_owned())
}

/// The chart at `index` turned into a `kind`, everything else kept, one undo step. Returns the
/// sentence to say; a chart already of that kind is left alone and says so.
pub fn set_chart_kind(
    app: &App,
    sheet: usize,
    index: usize,
    kind: crate::ChartKind,
) -> std::result::Result<String, String> {
    let chart = app
        .charts(sheet)
        .map_err(|e| e.to_string())?
        .get(index)
        .cloned()
        .ok_or(tr!("there is no such chart"))?;
    let name = match kind {
        crate::ChartKind::Bar => tr!("bar"),
        crate::ChartKind::Line => tr!("line"),
        crate::ChartKind::Pie => tr!("pie"),
        crate::ChartKind::Area => tr!("area"),
    };
    if chart.kind == kind {
        return Ok(tr!("The chart is already a {name} chart.", name = name));
    }
    let spec = crate::ChartSpec {
        kind,
        ..crate::ChartSpec::of(&chart)
    };
    app.edit_chart(sheet, index, &spec)
        .map_err(|e| e.to_string())?;
    Ok(tr!("The chart is a {name} chart now.", name = name))
}

/// A title word's value: between quotes, leaving the words after them, else the rest of the line.
/// `first` is what followed the `=`, `rest` the words after it.
fn quoted_or_rest(first: &str, rest: &mut &str) -> std::result::Result<String, String> {
    let Some(quoted) = first.strip_prefix('"') else {
        let title = format!("{first} {rest}").trim().to_owned();
        *rest = "";
        return Ok(title);
    };
    if let Some(title) = quoted.strip_suffix('"') {
        return Ok(title.trim().to_owned());
    }
    let (more, after) = rest
        .split_once('"')
        .ok_or(tr!("a title in quotes needs its closing quote"))?;
    let title = format!("{quoted} {more}").trim().to_owned();
    *rest = after.trim_start();
    Ok(title)
}

/// What a prompt for [`restyle_chart`] says: an example, since a word it does not know is answered
/// with all of them ([`CHART_WORDS`]).
pub const CHART_HINT: &str =
    "In words, e.g. pie title=\"Sales by month\" y-grid color1=red width=12cm";

/// Every word [`restyle_chart`] takes.
pub const CHART_WORDS: &str = "bar, line, pie, area, title=…, no-title, x-title=…, y-title=…, \
     legend=top|bottom|start|end|none, x-grid, y-grid, no-x-labels, y-min=90, y-max=auto, \
     y-log, no-y-log, color1=red|#0074d9|auto, \
     clockwise, anticlockwise, reversed, no-reversed, width=12cm, height=8cm, range=A1:C9";

/// Move the chart at `index` so its top-left corner is at the active cell's, keeping its size, one
/// undo step (`App::reshape_chart`). `place` is [`insert_chart`]'s. For a window that does not
/// hit-test charts.
pub fn move_chart(
    app: &App,
    sheet: usize,
    index: usize,
    at: Pos,
    place: impl Fn(u32, u32) -> (f64, f64),
) -> std::result::Result<String, String> {
    let chart = app
        .charts(sheet)
        .map_err(|e| e.to_string())?
        .get(index)
        .cloned()
        .ok_or(tr!("there is no such chart"))?;
    let (x, y) = place(at.col, at.row);
    app.reshape_chart(
        sheet,
        index,
        &crate::style::mm_length(x),
        &crate::style::mm_length(y),
        &chart.width,
        &chart.height,
    )
    .map_err(|e| e.to_string())?;
    Ok(tr!(
        "The chart now starts at {cell}.",
        cell = crate::a1::format(None, at)
    ))
}

/// What a formula typed in display syntax (with or without `=`) comes to at `at`, as a sentence,
/// or why it could not be worked out. Nothing is stored (`App::preview`).
pub fn evaluated(app: &App, sheet: usize, at: Pos, typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    let written = if typed.starts_with('=') {
        typed.to_owned()
    } else {
        format!("={typed}")
    };
    let canonical = display::from_display(&written).map_err(|error| {
        tr!(
            "{what} (at character {at})",
            what = error.message,
            at = error.at + 1
        )
    })?;
    let value = app
        .preview(sheet, at, &canonical)
        .map_err(|error| error.to_string())?;
    Ok(match value {
        CellValue::Empty => tr!("nothing").to_owned(),
        // Four decimals at most, in the document's own locale: an answer to read, not to store.
        CellValue::Number(n) => app.display_number((n * 1e4).round() / 1e4),
        CellValue::Text(text) => text,
        CellValue::Bool(true) => "TRUE".to_owned(),
        CellValue::Bool(false) => "FALSE".to_owned(),
    })
}

/// What [`locale`] says about text that is not a tag.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NotATag;

/// A locale as typed into Document Locale… — a tag (`de-DE`, `fr`), or nothing for none.
pub fn locale(typed: &str) -> Result<Option<Locale>, NotATag> {
    match typed.trim() {
        "" => Ok(None),
        tag => Locale::parse(tag).map(Some).ok_or(NotATag),
    }
}

/// A name's definition in display syntax for editing — `=$Sheet1.$A$1:$B$3`,
/// `=SUM($Sheet1.$A$1:$A$9)` — or as stored when it cannot be printed.
#[must_use]
pub fn shown_definition(expression: &str) -> String {
    display::to_display(&format!("={expression}")).unwrap_or_else(|_| expression.to_owned())
}

/// What was typed into Redefine… or Define Name… as the expression `App::set_name` stores: a
/// formula when it starts `=`, otherwise an address (`crate::a1::definition`).
pub fn definition(app: &App, typed: &str) -> Result<String, String> {
    let typed = typed.trim();
    if typed.starts_with('=') {
        display::from_display(typed)
            .map(|canonical| canonical.trim_start_matches('=').to_owned())
            .map_err(|error| error.message)
    } else {
        crate::a1::definition(app, typed).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn range(a: (u32, u32), b: (u32, u32)) -> Selection {
        Selection {
            anchor: Pos::new(a.0, a.1),
            active: Pos::new(b.0, b.1),
        }
    }

    #[test]
    fn a_fill_copies_each_lines_first_cell_in_one_step_and_asks_for_more_than_one_line() {
        let app = App::new();
        let typed = [
            ((0, 0), "2"),
            ((1, 0), "3"),
            ((0, 1), "=[.A1]*10"),
            ((0, 2), "x"),
        ];
        for ((row, col), text) in typed {
            app.enter(0, Pos::new(row, col), text, crate::RecalcMode::Document)
                .unwrap();
        }
        let shows = |row, col| app.value_text(0, Pos::new(row, col)).unwrap();
        assert_eq!(fill(&app, 0, range((0, 1), (2, 2)), true), Ok(4));
        assert_eq!(
            (shows(1, 1), shows(2, 2)),
            ("30".to_owned(), "x".to_owned())
        );
        app.undo();
        assert_eq!((shows(1, 1), shows(2, 2)), (String::new(), String::new()));
        assert_eq!(fill(&app, 0, range((0, 2), (1, 4)), false), Ok(4));
        assert_eq!((shows(0, 4), shows(1, 4)), ("x".to_owned(), String::new()));
        app.undo();

        let below = Pos::new(1, 0);
        assert!(fill(&app, 0, range((0, 0), (0, 0)), true).is_err());
        assert!(fill(&app, 0, range((0, 0), (0, 2)), true).is_err());
        assert!(fill(&app, 0, range((0, 0), (1, 0)), false).is_err());
        assert_eq!(app.value_text(0, below).unwrap(), "3", "left as it was");
    }

    #[test]
    fn freezing_is_undone_by_the_same_command_and_a1_has_nothing_to_freeze() {
        let app = App::new();
        assert!(toggle_freeze(&app, 0, Pos::new(0, 0)).is_err());
        assert_eq!(app.frozen(0).unwrap(), (0, 0));
        assert_eq!(toggle_freeze(&app, 0, Pos::new(2, 1)), Ok((2, 1)));
        assert_eq!(app.frozen(0).unwrap(), (2, 1));
        assert_eq!(toggle_freeze(&app, 0, Pos::new(0, 0)), Ok((0, 0)));
        assert_eq!(app.frozen(0).unwrap(), (0, 0));
    }

    #[test]
    fn a_filter_covers_the_selection_or_runs_from_one_cell_to_the_used_end() {
        let app = App::new();
        assert!(toggle_filter(&app, 0, range((0, 0), (0, 0))).is_err());
        app.enter(0, Pos::new(4, 2), "x", crate::RecalcMode::No)
            .unwrap();
        let covers = |app: &App| {
            app.filter(0)
                .unwrap()
                .map(|filter| (filter.start, filter.end))
        };
        assert_eq!(toggle_filter(&app, 0, range((0, 0), (0, 0))), Ok(true));
        assert_eq!(covers(&app), Some((Pos::new(0, 0), Pos::new(4, 2))));
        assert_eq!(toggle_filter(&app, 0, range((0, 0), (0, 0))), Ok(false));
        assert_eq!(covers(&app), None);
        assert_eq!(toggle_filter(&app, 0, range((3, 1), (0, 0))), Ok(true));
        assert_eq!(covers(&app), Some((Pos::new(0, 0), Pos::new(3, 1))));
        toggle_filter(&app, 0, range((0, 0), (0, 0))).unwrap();
        assert!(
            toggle_filter(&app, 0, range((0, 0), (0, 4))).is_err(),
            "no row under it"
        );
    }

    #[test]
    fn formula_to_value_keeps_what_the_cell_showed() {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "2", crate::RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(1, 0), "=[.A1]*3", crate::RecalcMode::Document)
            .unwrap();
        assert_eq!(
            formulas_to_values(&app, 0, Pos::new(0, 0), Pos::new(1, 0)).unwrap(),
            1,
            "only the formula is dropped"
        );
        assert_eq!(app.formula(0, Pos::new(1, 0)).unwrap(), None);
        assert_eq!(app.value_text(0, Pos::new(1, 0)).unwrap(), "6");
    }

    #[test]
    fn a_chart_goes_in_beside_the_table_it_charts() {
        let app = App::new();
        for (r, row) in [["Month", "Sales"], ["Jan", "5"], ["Feb", "7"]]
            .iter()
            .enumerate()
        {
            for (c, text) in row.iter().enumerate() {
                app.enter(
                    0,
                    Pos::new(r as u32, c as u32),
                    text,
                    crate::RecalcMode::Document,
                )
                .unwrap();
            }
        }
        let index = insert_chart(&app, 0, Pos::new(0, 0), Pos::new(2, 1), None, |col, row| {
            (f64::from(col) * 20.0, f64::from(row) * 5.0)
        })
        .unwrap();
        assert_eq!(index, 0);
        assert_eq!(app.charts(0).unwrap().len(), 1);
        // Right of column B, six millimetres clear of it.
        let chart = &app.charts(0).unwrap()[0];
        let mm = |length: &str| grind_core::style::length_mm(length).unwrap();
        assert_eq!((mm(&chart.x), mm(&chart.y)), (46.0, 0.0));
        assert!(
            insert_chart(&app, 0, Pos::new(0, 0), Pos::new(2, 1), None, |_, _| (
                0.0, 0.0
            ))
            .is_ok()
        );
        assert_eq!(app.charts(0).unwrap().len(), 2);
    }

    #[test]
    fn a_chart_goes_in_as_the_kind_asked_for_and_changes_kind() {
        let app = App::new();
        for (r, row) in [["Month", "Sales"], ["Jan", "5"], ["Feb", "7"]]
            .iter()
            .enumerate()
        {
            for (c, text) in row.iter().enumerate() {
                app.enter(
                    0,
                    Pos::new(r as u32, c as u32),
                    text,
                    crate::RecalcMode::Document,
                )
                .unwrap();
            }
        }
        let (start, end) = (Pos::new(0, 0), Pos::new(2, 1));
        let guessed = app.suggest_chart(0, start, end, None).unwrap().spec.kind;
        for kind in crate::ChartKind::ALL {
            let (shown, _) = preview_insert_chart(&app, 0, start, end, Some(kind)).unwrap();
            assert_eq!(shown.kind, kind, "the preview is of the kind asked for");
            // A pie names its slices; one bar or line series needs no legend.
            assert_eq!(shown.legend.is_some(), kind == crate::ChartKind::Pie);
        }
        let (shown, _) = preview_insert_chart(&app, 0, start, end, None).unwrap();
        assert_eq!(
            shown.kind, guessed,
            "no kind asked for is the one the cells want"
        );

        let index = insert_chart(&app, 0, start, end, Some(crate::ChartKind::Pie), |_, _| {
            (0.0, 0.0)
        })
        .unwrap();
        assert_eq!(app.charts(0).unwrap()[index].kind, crate::ChartKind::Pie);
        let said = set_chart_kind(&app, 0, index, crate::ChartKind::Line).unwrap();
        assert!(said.contains("line"), "{said}");
        assert_eq!(app.charts(0).unwrap()[index].kind, crate::ChartKind::Line);
        assert!(
            set_chart_kind(&app, 0, index, crate::ChartKind::Line)
                .unwrap()
                .contains("already")
        );
        assert!(app.undo());
        assert_eq!(app.charts(0).unwrap()[index].kind, crate::ChartKind::Pie);
        assert!(set_chart_kind(&app, 0, 9, crate::ChartKind::Bar).is_err());
    }

    #[test]
    fn a_chart_is_restyled_in_words() {
        let app = App::new();
        for (r, row) in [["Month", "Sales"], ["Jan", "5"], ["Feb", "7"]]
            .iter()
            .enumerate()
        {
            for (c, text) in row.iter().enumerate() {
                app.enter(
                    0,
                    Pos::new(r as u32, c as u32),
                    text,
                    crate::RecalcMode::Document,
                )
                .unwrap();
            }
        }
        insert_chart(&app, 0, Pos::new(0, 0), Pos::new(2, 1), None, |_, _| {
            (0.0, 0.0)
        })
        .unwrap();
        restyle_chart(&app, 0, 0, "pie legend=top title=Quarterly sales").unwrap();
        let chart = app.charts(0).unwrap()[0].clone();
        assert_eq!(chart.kind, crate::ChartKind::Pie);
        assert_eq!(chart.legend, Some(crate::ChartLegend::Top));
        assert_eq!(chart.title.as_deref(), Some("Quarterly sales"));
        restyle_chart(&app, 0, 0, "no-title legend=none line").unwrap();
        let chart = app.charts(0).unwrap()[0].clone();
        assert_eq!(
            (chart.kind, chart.legend, chart.title),
            (crate::ChartKind::Line, None, None)
        );
        assert!(restyle_chart(&app, 0, 0, "shout").is_err());
        assert!(restyle_chart(&app, 0, 0, "").is_err());
        assert!(restyle_chart(&app, 0, 5, "pie").is_err());
        // Every kind a picker offers is a word, area among them.
        assert!(crate::ChartKind::ALL.contains(&crate::ChartKind::Area));
        for kind in crate::ChartKind::ALL {
            restyle_chart(&app, 0, 0, &kind.name().to_lowercase()).unwrap();
            assert_eq!(app.charts(0).unwrap()[0].kind, kind);
        }
        restyle_chart(&app, 0, 0, "line").unwrap();

        // The value axis' scale, each end cleared by itself.
        restyle_chart(&app, 0, 0, "y-min=-1.5 y-max=90 y-log").unwrap();
        let scale = || app.charts(0).unwrap()[0].y_axis.scale;
        assert_eq!(scale().summary(), "from -1.5 to 90, logarithmic");
        restyle_chart(&app, 0, 0, "y-min=auto no-y-log").unwrap();
        assert_eq!(scale().summary(), "to 90");
        restyle_chart(&app, 0, 0, "y-max=").unwrap();
        assert_eq!(scale(), crate::ChartScale::default());
        assert!(restyle_chart(&app, 0, 0, "y-min=low").is_err());

        // A size is words too, the look untouched by it.
        restyle_chart(&app, 0, 0, "width=12cm height=8cm").unwrap();
        let sized = app.charts(0).unwrap()[0].clone();
        assert_eq!(
            (sized.width.as_str(), sized.height.as_str()),
            ("12cm", "8cm")
        );
        assert_eq!(sized.kind, crate::ChartKind::Line);
        assert!(restyle_chart(&app, 0, 0, "width=wide").is_err());

        // A range is read again as Insert Chart reads one; the look stays.
        restyle_chart(&app, 0, 0, "range=A1:B2").unwrap();
        let narrowed = crate::ChartSpec::of(&app.charts(0).unwrap()[0]);
        let values = &narrowed.series[0].0;
        assert!(values.contains("B2") && !values.contains("B3"), "{values}");
        assert_eq!(narrowed.kind, crate::ChartKind::Line);
        assert!(restyle_chart(&app, 0, 0, "range=nowhere").is_err());

        // The axes: titles quoted or to the end of the line, labels and gridlines on and off.
        restyle_chart(
            &app,
            0,
            0,
            r#"x-title="By month" y-grid no-x-labels y-title=In euro"#,
        )
        .unwrap();
        let chart = app.charts(0).unwrap()[0].clone();
        assert_eq!(chart.x_axis.label.as_deref(), Some("By month"));
        assert_eq!(chart.y_axis.label.as_deref(), Some("In euro"));
        assert!(chart.y_axis.gridlines && !chart.x_axis.tick_labels);
        restyle_chart(&app, 0, 0, r#"title="Sales" no-y-title x-labels"#).unwrap();
        let chart = app.charts(0).unwrap()[0].clone();
        assert_eq!(chart.title.as_deref(), Some("Sales"));
        assert_eq!(chart.y_axis.label, None);
        assert!(chart.x_axis.tick_labels);
        assert!(restyle_chart(&app, 0, 0, r#"title="Sales"#).is_err());

        // Colours: a series' own, and back to the cycle; a pie's are its slices'.
        restyle_chart(&app, 0, 0, "color1=red").unwrap();
        assert_eq!(
            app.charts(0).unwrap()[0].series[0].color.as_deref(),
            Some("#ff4136")
        );
        restyle_chart(&app, 0, 0, "color1=auto").unwrap();
        assert_eq!(app.charts(0).unwrap()[0].series[0].color, None);
        assert!(restyle_chart(&app, 0, 0, "color2=red").is_err());
        assert!(restyle_chart(&app, 0, 0, "color0=red").is_err());
        assert!(restyle_chart(&app, 0, 0, "color1=mauve").is_err());
        restyle_chart(&app, 0, 0, "reversed").unwrap();
        assert!(app.charts(0).unwrap()[0].reversed);
        restyle_chart(&app, 0, 0, "no-reversed").unwrap();
        assert!(!app.charts(0).unwrap()[0].reversed);
        restyle_chart(&app, 0, 0, "pie anticlockwise color1=#123456").unwrap();
        let pie = app.charts(0).unwrap()[0].clone();
        assert!(!pie.clockwise);
        assert_eq!(pie.series[0].point_colors[0].as_deref(), Some("#123456"));
        assert!(
            restyle_chart(&app, 0, 0, "color3=red").is_err(),
            "a pie of one slice"
        );

        // Every word on and off, and each place a legend has.
        let after = |words: &str| {
            restyle_chart(&app, 0, 0, words).unwrap();
            app.charts(0).unwrap()[0].clone()
        };
        assert!(after("clockwise").clockwise);
        assert!(after("line x-grid").x_axis.gridlines);
        assert!(!after("no-x-grid").x_axis.gridlines);
        assert!(!after("no-y-grid").y_axis.gridlines);
        assert!(!after("no-y-labels").y_axis.tick_labels);
        assert!(after("y-labels x-title=Month").y_axis.tick_labels);
        assert_eq!(after("no-x-title").x_axis.label, None);
        for (place, legend) in [
            ("bottom", crate::ChartLegend::Bottom),
            ("start", crate::ChartLegend::Start),
            ("end", crate::ChartLegend::End),
        ] {
            let chart = after(&format!("legend={place}"));
            assert_eq!(chart.legend, Some(legend));
        }
        assert_eq!(after("height=9cm").height, "9cm");
        assert_eq!(after("height=8cm").width, "12cm");
        assert!(restyle_chart(&app, 0, 0, "height=0cm").is_err());
        let missing = |words: &str| restyle_chart(&app, 0, 0, words).unwrap_err();
        assert_eq!(missing("color2=red"), "the chart has no series 2");
        assert_eq!(missing("pie color9=red"), "the chart has no slice 9");

        // Moved: the corner at the cell, the size kept, one undo step.
        let said = move_chart(&app, 0, 0, Pos::new(4, 2), |col, row| {
            (f64::from(col) * 20.0, f64::from(row) * 5.0)
        })
        .unwrap();
        assert!(said.contains("C5"), "{said}");
        let moved = app.charts(0).unwrap()[0].clone();
        assert_eq!(
            (
                grind_core::style::length_mm(&moved.x),
                grind_core::style::length_mm(&moved.y)
            ),
            (Some(40.0), Some(20.0))
        );
        assert_eq!(moved.width, "12cm");
        assert!(app.undo());
        assert_eq!(app.charts(0).unwrap()[0].x, sized.x);
        assert!(move_chart(&app, 0, 3, Pos::new(0, 0), |_, _| (0.0, 0.0)).is_err());
    }

    #[test]
    fn the_tracks_are_the_selections_whichever_way_it_was_made() {
        let backwards = range((5, 3), (2, 1));
        assert_eq!(rows(backwards), 2..6);
        assert_eq!(cols(backwards), 1..4);
    }

    #[test]
    fn a_name_points_at_the_selection_on_its_sheet() {
        let app = App::new();
        let target = name_target("Sheet1", range((1, 1), (8, 2)));
        assert_eq!(target, "Sheet1.B2:C9");
        assert_eq!(name_target("Sheet1", range((0, 0), (0, 0))), "Sheet1.A1");
        assert!(crate::a1::definition(&app, &target).is_ok(), "{target}");
    }

    #[test]
    fn a_formula_is_worked_out_where_the_cursor_is_and_nothing_is_stored() {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "2", crate::RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(1, 0), "3", crate::RecalcMode::Document)
            .unwrap();
        assert_eq!(
            evaluated(&app, 0, Pos::new(2, 0), "=SUM(A1:A2)"),
            Ok("5".into())
        );
        assert_eq!(
            evaluated(&app, 0, Pos::new(2, 0), "A1*10"),
            Ok("20".into()),
            "no = needed"
        );
        assert_eq!(
            evaluated(&app, 0, Pos::new(2, 0), "1/3"),
            Ok("0.3333".into())
        );
        assert!(evaluated(&app, 0, Pos::new(2, 0), "=SUM(").is_err());
        assert_eq!(app.used_extent(0).unwrap(), (2, 1), "nothing stored");
    }

    #[test]
    fn a_locale_is_a_tag_or_nothing() {
        assert_eq!(locale(" de-DE "), Ok(Locale::parse("de-DE")));
        assert_eq!(locale(""), Ok(None));
        assert_eq!(locale("not a tag"), Err(NotATag));
    }

    #[test]
    fn a_definition_is_shown_in_display_syntax_and_read_back_from_it() {
        let app = App::new();
        app.set_name("rate", "[$Sheet1.$B$1]").unwrap();
        let (_, stored) = app.names().into_iter().next().unwrap();
        let shown = shown_definition(&stored);
        assert!(shown.starts_with('=') && !shown.contains('['), "{shown}");
        assert_eq!(
            definition(&app, &shown),
            Ok(stored),
            "what is shown reads back"
        );
        let range = definition(&app, "A1:A3").unwrap();
        app.set_name("block", &range).unwrap();
        let sum = definition(&app, "=SUM(A1:A3)").unwrap();
        assert!(sum.starts_with("SUM(") && sum.contains("[."), "{sum}");
        assert!(definition(&app, "=SUM(").is_err());
    }

    #[test]
    fn a_link_is_set_kept_and_taken_away_from_a_field() {
        let app = App::new();
        let at = Pos::new(1, 1);
        assert_eq!(link_on(&app, 0, at, " ").unwrap(), "No link here");
        link_on(&app, 0, at, "https://e.org").unwrap();
        assert_eq!(link_at(&app, 0, at).as_deref(), Some("https://e.org"));
        let look = |app: &App| {
            app.get_viewport(0, 1..2, 1..2)
                .unwrap()
                .style(1, 1)
                .cloned()
        };
        let drawn = look(&app).unwrap();
        assert!(drawn.is_underlined() && drawn.color.as_deref() == Some(crate::view::LINK_INK));
        assert_eq!(app.style_at(0, at).unwrap(), None, "drawn, not formatted");
        link_on(&app, 0, at, "https://e.org").unwrap();
        link_on(&app, 0, at, "").unwrap();
        assert_eq!((link_at(&app, 0, at), look(&app)), (None, None));
        app.undo();
        assert!(link_at(&app, 0, at).is_some(), "one step");
    }

    /// A one-line field gives a comment's lines back as spaces: that changes nothing, other text
    /// keeps who signed it, and none takes the comment away.
    #[test]
    fn a_comment_edited_in_one_line_keeps_its_lines_and_its_author() {
        let app = App::new();
        let at = Pos::new(1, 1);
        assert_eq!(comment_on(&app, 0, at, " ").unwrap(), "No comment here");
        let signed = Comment {
            text: "two\nlines".to_owned(),
            author: Some("Ada".to_owned()),
            ..Default::default()
        };
        app.set_comment(0, at, Some(signed.clone())).unwrap();
        comment_on(&app, 0, at, "two lines").unwrap();
        assert_eq!(comment_at(&app, 0, at), Some(signed));
        comment_on(&app, 0, at, "other").unwrap();
        let now = comment_at(&app, 0, at).unwrap();
        assert_eq!(
            (now.text.as_str(), now.author.as_deref()),
            ("other", Some("Ada"))
        );
        comment_on(&app, 0, at, "").unwrap();
        assert_eq!(comment_at(&app, 0, at), None);
    }
}
