// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A spreadsheet on paper (`doc/pdf-export.md` §9): what its file says it prints, as pages of the
//! display list the word processor's are, so the PDF and the raster are the same two backends.
//!
//! Lengths are twips while pages are cut ([`paging`]) and points once they are drawn; a page is
//! drawn at its own size and scaled whole ([`Op::placed`]).

mod body;
mod marginal;
mod paging;

use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use grind_core::layout::Metrics;
use grind_core::style::{TextStyle, length_mm};
use grind_sheet::{App, PageStyle, Pos, PrintScale as Scale, Printing, look};

use crate::ops::{self, Element, Page};
use crate::{Fonts, Options, Report, Typesetter};
use body::Body;
use paging::{Axis, paged, twips};

/// A column with no width, and a row with no height.
const COLUMN: u32 = 1280;
const ROW: u32 = 256;
/// What the column letters take above and the row numbers to the left.
const LETTERS: u32 = 256;
const NUMBERS: u32 = 567;
/// Between a cell's edge and its text, 0.35 mm, in points.
const PAD: f64 = 0.35 * 72.0 / 25.4;
/// How many cells are read at a time.
const CHUNK: u32 = 100_000;

fn points(twips: u32) -> f64 {
    f64::from(twips) / 20.0
}

/// A cell's text as it prints: in the sheet's one face, at sizes relative to the document's, in a
/// unit `per` of which make a point.
struct Face<'a> {
    setter: &'a Typesetter,
    default_pt: f64,
    per: f64,
}

impl Face<'_> {
    fn style(&self, style: &TextStyle) -> TextStyle {
        let size = look::font_scale(style.font_size.as_deref()).unwrap_or(1.0);
        TextStyle {
            font_family: Some(crate::chart::FAMILY.to_owned()),
            font_size: Some(format!("{}pt", size * self.default_pt)),
            ..style.clone()
        }
    }

    fn width(&self, text: &str, style: &TextStyle) -> f64 {
        let mut advances = Vec::new();
        self.advances(text, style, &mut advances);
        advances.last().copied().map_or(0.0, f64::from)
    }
}

impl Metrics for Face<'_> {
    fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
        let from = out.len();
        self.setter.advances(text, &self.style(style), out);
        for advance in &mut out[from..] {
            *advance *= self.per as f32;
        }
    }

    fn line_height(&self, style: &TextStyle) -> f32 {
        self.setter.line_height(&self.style(style)) * self.per as f32
    }

    fn ascent(&self, style: &TextStyle) -> f32 {
        self.setter.ascent(&self.style(style)) * self.per as f32
    }
}

/// The fonts to print `app` in: the bundled ones, and a face of the machine's for each character
/// they lack.
#[must_use]
pub fn fonts_for_sheets(app: &App) -> Fonts {
    #[cfg(feature = "system-fonts")]
    {
        let mut fonts = Fonts::bundled();
        let mut used = BTreeSet::new();
        for sheet in 0..app.sheet_count() {
            let _ = read(app, sheet, |cells| {
                for (row, col) in positions(&cells.rows, &cells.cols) {
                    used.extend(cells.text(row, col).unwrap_or_default().chars());
                }
            });
            for chart in app.charts(sheet).unwrap_or_default() {
                let words = [chart.title, chart.x_axis.label, chart.y_axis.label];
                used.extend(words.iter().flatten().flat_map(|text| text.chars()));
            }
        }
        used.retain(|c| !c.is_whitespace() && !c.is_control() && !fonts.has(*c));
        if !used.is_empty() {
            let used = Vec::from_iter(used);
            fonts.add_fallbacks(&Fonts::system_database(), &crate::fonts::FALLBACK, &used);
        }
        fonts
    }
    #[cfg(not(feature = "system-fonts"))]
    {
        let _ = app;
        Fonts::bundled()
    }
}

fn positions(rows: &Range<u32>, cols: &Range<u32>) -> impl Iterator<Item = (u32, u32)> + use<> {
    let cols = cols.clone();
    rows.clone()
        .flat_map(move |row| cols.clone().map(move |col| (row, col)))
}

/// Every row a sheet uses, some at a time.
fn read(
    app: &App,
    sheet: usize,
    mut each: impl FnMut(&grind_sheet::Viewport),
) -> grind_sheet::Result<()> {
    let (_, cols) = app.used_extent(sheet)?;
    let step = (CHUNK / cols.max(1)).max(1);
    for run in app.rows_in_use(sheet)? {
        for from in run.clone().step_by(step as usize) {
            each(&app.get_viewport_to_measure(sheet, from..run.end.min(from + step), 0..cols)?);
        }
    }
    Ok(())
}

/// The rows and columns of a sheet with their sizes on paper.
struct Tracks {
    rows: Axis,
    cols: Axis,
}

/// One past the last row and column with anything drawn in it, text running out of its cell
/// counted as far as it reaches.
#[derive(Clone, Copy, Default)]
struct Extent {
    rows: u32,
    cols: u32,
}

/// A chart, where it is on the sheet in twips.
struct Placed {
    index: usize,
    at: [u32; 2],
    size: [u32; 2],
    title: Option<String>,
}

struct Sheet<'a> {
    app: &'a App,
    index: usize,
    name: String,
    printing: Printing,
    tracks: Tracks,
    /// The runs of rows with anything in them.
    in_use: Vec<Range<u32>>,
    charts: Vec<Placed>,
    face: Face<'a>,
}

impl<'a> Sheet<'a> {
    fn new(app: &'a App, index: usize, setter: &'a Typesetter) -> grind_sheet::Result<Self> {
        let printing = app.printing(index)?;
        let face = Face {
            setter,
            default_pt: app.default_font_pt(),
            per: 1.0,
        };
        let length = |text: &str| length_mm(text).filter(|mm| mm.is_finite()).unwrap_or(0.0);
        let charts: Vec<Placed> = (app.charts(index)?.into_iter().enumerate())
            .filter(|_| printing.page.shows.charts)
            .map(|(index, chart)| Placed {
                index,
                at: [&chart.x, &chart.y].map(|at| twips(length(at).max(0.0))),
                size: [&chart.width, &chart.height].map(|size| twips(length(size).max(0.0))),
                title: chart.title,
            })
            .collect();
        let tracks = tracks(app, index, &printing, &face, &charts)?;
        let mut in_use = app.rows_in_use(index)?;
        in_use.extend(charts.iter().map(|chart| {
            let [top, end] = [chart.at[1], chart.at[1] + chart.size[1]];
            tracks.rows.line_at(top)..tracks.rows.line_at(end) + 1
        }));
        Ok(Sheet {
            app,
            index,
            name: app.sheet_name(index)?,
            printing,
            tracks,
            in_use,
            charts,
            face,
        })
    }

    /// The rectangles that print: the ranges the file states, or everything there is.
    fn ranges(&self, extent: Extent) -> Vec<(Range<u32>, Range<u32>)> {
        let stated = &self.printing.print.ranges;
        if stated.is_empty() {
            return vec![(0..extent.rows, 0..extent.cols)];
        }
        // A whole column or row prints as far as there is something.
        let end = |last: u32, max: u32, used: u32| if last == max - 1 { used } else { last + 1 };
        stated
            .iter()
            .map(|(from, to)| {
                let rows = from.row..end(to.row, grind_sheet::MAX_ROWS, extent.rows);
                let cols = from.col..end(to.col, grind_sheet::MAX_COLS, extent.cols);
                (rows, cols)
            })
            .collect()
    }

    fn extent(&self) -> grind_sheet::Result<Extent> {
        let mut extent = Extent::default();
        let mut reach = |row: u32, col: u32| {
            extent.rows = extent.rows.max(row + 1);
            extent.cols = extent.cols.max(col + 1);
        };
        let Tracks { rows, cols } = &self.tracks;
        read(self.app, self.index, |cells| {
            for row in cells.rows.clone() {
                for col in cells.cols.clone().rev() {
                    let text = cells.text(row, col).unwrap_or_default();
                    let style = cells.style(row, col);
                    if text.is_empty() && !style.is_some_and(body::is_drawn) {
                        continue;
                    }
                    reach(row, col);
                    // Text running on past the last cell of its row.
                    let runs_on =
                        matches!(cells.get(row, col), Some(grind_sheet::CellValue::Text(_)))
                            && !look::wraps(style)
                            && !cells.merges().iter().any(|merge| merge.contains(row, col));
                    if !text.is_empty() && runs_on {
                        let value = cells.get(row, col).cloned().unwrap_or_default();
                        let share = match look::align(&value, style) {
                            look::Align::Left => 1.0,
                            look::Align::Center => 0.5,
                            look::Align::Right => 0.0,
                        };
                        let width = self.face.width(text, &look::text_style(style)) + 2.0 * PAD;
                        let own = points(cols.size(&(col..col + 1)));
                        let over = ((width - own) * share * 20.0) as u32;
                        if over > 0 {
                            reach(row, cols.line_at(cols.start(col + 1) + over).max(col));
                        }
                    }
                    break;
                }
            }
            for merge in cells.merges() {
                reach(merge.end.row, merge.end.col);
            }
            for &(at, _) in cells.checkboxes() {
                reach(at.row, at.col);
            }
        })?;
        for chart in &self.charts {
            let [x, y] = [0, 1].map(|i| chart.at[i] + chart.size[i].max(1) - 1);
            reach(rows.line_at(y), cols.line_at(x));
        }
        Ok(extent)
    }

    /// Every page with something on it but fills, in the order they come.
    fn pages(
        &self,
        page: &PageStyle,
        structure: &mut Vec<Element>,
    ) -> grind_sheet::Result<Vec<Body>> {
        let room = marginal::Room::of(page, &self.face);
        let shows = page.shows;
        let (left, above) = if shows.headings {
            (NUMBERS, LETTERS)
        } else {
            (0, 0)
        };
        let space = |percent: u32| {
            let scale = f64::from(percent) / 100.0;
            let (across, down) = room.body(scale);
            let less = |all: f64, headings: u32| all * 20.0 - f64::from(headings) * scale;
            (less(across, left), less(down, above))
        };
        let mut out = Vec::new();
        let extent = self.extent()?;
        for (mut rows, cols) in self.ranges(extent) {
            // Only what is fitted leaves the empty rows below everything out of account.
            if !matches!(page.scale, Scale::Percent(_)) {
                rows.end = rows.end.min(extent.rows.max(rows.start));
            }
            let Tracks {
                rows: row_axis,
                cols: col_axis,
            } = &self.tracks;
            let (mut row_pages, col_pages, percent) =
                paged((rows, row_axis), (cols, col_axis), page.scale, space);
            // First, since a sheet with a cell in its last row and one in its last column is tens
            // of millions of pages with nothing on them.
            row_pages.retain(|rows| {
                let own = &rows.last().expect("a page has a run at least").lines;
                let holds = |run: &Range<u32>| run.start < own.end && own.start < run.end;
                self.in_use.iter().any(holds)
            });
            let order: Vec<_> = if page.across_first {
                let across = |rows| col_pages.iter().map(move |cols| (rows, cols));
                row_pages.iter().flat_map(across).collect()
            } else {
                let down = |cols| row_pages.iter().map(move |rows| (rows, cols));
                col_pages.iter().flat_map(down).collect()
            };
            let scale = f64::from(percent) / 100.0;
            for (rows, cols) in order {
                let body = body::draw(self, page, (rows, cols), (left, above), structure)?;
                out.extend(body.map(|ops| Body { scale, ..ops }));
            }
        }
        Ok(out)
    }
}

/// The sizes of a sheet's lines, of as many as anything printed is on.
fn tracks(
    app: &App,
    sheet: usize,
    printing: &Printing,
    face: &Face,
    charts: &[Placed],
) -> grind_sheet::Result<Tracks> {
    let print = &printing.print;
    let (used_rows, used_cols) = app.used_extent(sheet)?;
    let stated = |end: fn(&Pos) -> u32, max: u32| {
        let ends = print.ranges.iter().map(move |(_, to)| end(to) + 1);
        ends.filter(move |end| *end < max).max().unwrap_or(0)
    };
    let sized = |sizes: Vec<(u32, String)>| -> Vec<(u32, u32)> {
        let size = |(line, size): (u32, String)| Some((line, twips(length_mm(&size)?.max(0.0))));
        sizes.into_iter().filter_map(size).collect()
    };
    // Enough lines past the last for a chart, or text, to reach over.
    let beyond = |axis: usize, default: u32| {
        let ends = charts.iter().map(|chart| chart.at[axis] + chart.size[axis]);
        ends.max().unwrap_or(0) / default + 1
    };

    let mut widths = vec![
        COLUMN;
        used_cols
            .max(stated(|to| to.col, grind_sheet::MAX_COLS))
            .max(print.repeat_cols.map_or(0, |(_, last)| last + 1))
            .saturating_add(beyond(0, COLUMN).max(64))
            .min(grind_sheet::MAX_COLS) as usize
    ];
    for (col, width) in sized(app.col_widths(sheet)?) {
        if let Some(own) = widths.get_mut(col as usize) {
            *own = width;
        }
    }
    for col in app.hidden_cols(sheet)? {
        if let Some(own) = widths.get_mut(col as usize) {
            *own = 0;
        }
    }

    let mut heights = vec![
        ROW;
        used_rows
            .max(stated(|to| to.row, grind_sheet::MAX_ROWS))
            .max(print.repeat_rows.map_or(0, |(_, last)| last + 1))
            .saturating_add(beyond(1, ROW))
            .min(grind_sheet::MAX_ROWS) as usize
    ];
    let width = |col: u32| widths.get(col as usize).copied().unwrap_or(COLUMN);
    let twips_face = Face {
        setter: face.setter,
        default_pt: face.default_pt,
        per: 20.0,
    };
    let grown = grind_sheet::autoheight::grown_rows(
        app,
        sheet,
        &|col| f64::from(width(col)),
        PAD * 20.0,
        // A line of 10 pt text and this is a row with no height.
        26.0,
        f64::from(ROW),
        &twips_face,
    );
    let sizes = (sized(app.row_heights(sheet)?).into_iter())
        .map(|(row, height)| (row, f64::from(height)))
        .collect();
    let measured = app.measured_rows(sheet)?;
    for (row, height) in grind_sheet::autoheight::heights(grown, sizes, &measured, 0.0) {
        if let Some(own) = heights.get_mut(row as usize) {
            *own = height as u32;
        }
    }
    let by_hand = app.manually_hidden_rows(sheet)?;
    for row in app.hidden_rows(sheet)?.into_iter().chain(by_hand) {
        if let Some(own) = heights.get_mut(row as usize) {
            *own = 0;
        }
    }
    Ok(Tracks {
        rows: Axis::new(heights.into_iter(), print.repeat_rows, &print.row_breaks),
        cols: Axis::new(widths.into_iter(), print.repeat_cols, &print.col_breaks),
    })
}

/// The pages of `app`'s sheets, or of sheet `only`, which prints even when it is hidden or its
/// file withholds it.
pub fn typeset_sheets(
    app: &App,
    setter: &Typesetter,
    options: &Options,
    only: Option<usize>,
) -> grind_sheet::Result<ops::Document> {
    struct Made {
        body: Body,
        sheet: usize,
        number: u32,
        first: bool,
    }
    let mut structure = Vec::new();
    let mut sheets = Vec::new();
    let mut pages: Vec<Made> = Vec::new();
    let mut last: Option<(String, u32)> = None;
    let asked: Vec<usize> = only.map_or_else(|| (0..app.sheet_count()).collect(), |one| vec![one]);
    for &index in &asked {
        let mut sheet = Sheet::new(app, index, setter)?;
        if let Some(paper) = options.paper {
            let own = &mut sheet.printing.page.geometry;
            // The paper asked for, lying where the file's page does.
            let lying = own.width > own.height || paper.width > paper.height;
            *own = own.with_paper(paper).turned(lying);
        }
        let withheld = sheet.printing.print.withheld && sheet.printing.print.ranges.is_empty();
        let bodies = if only.is_none() && (withheld || app.sheet_hidden(index)?) {
            Vec::new()
        } else {
            sheet.pages(&sheet.printing.page, &mut structure)?
        };
        for body in bodies {
            let name = &sheet.printing.name;
            let (number, first) = match &last {
                Some((same, number)) if same == name => (number + 1, false),
                before => {
                    let on = before.as_ref().map_or(1, |(_, number)| number + 1);
                    (sheet.printing.page.first_page.unwrap_or(on), true)
                }
            };
            last = Some((name.clone(), number));
            pages.push(Made {
                body,
                sheet: sheets.len(),
                number,
                first,
            });
        }
        sheets.push(sheet);
    }
    if pages.is_empty() && !sheets.is_empty() {
        pages.push(Made {
            body: Body::EMPTY,
            sheet: 0,
            number: sheets[0].printing.page.first_page.unwrap_or(1),
            first: true,
        });
    }
    let title = app.meta().title.or_else(|| options.title.clone());
    let count = pages.len();
    let made = pages.into_iter().map(|made| {
        let sheet = &sheets[made.sheet];
        let page = &sheet.printing.page;
        let filled = marginal::Filled {
            sheet: &sheet.name,
            title: title.as_deref().unwrap_or_default(),
            number: made.number,
            count: count as u32,
            first: made.first,
        };
        let room = marginal::Room::of(page, &sheet.face);
        let mut ops = room.draw(page, &sheet.face, &filled, made.body.scale);
        ops.extend(made.body.placed(page, &room));
        Arc::new(Page {
            width: grind_core::page::pt(page.geometry.width) as f32,
            height: grind_core::page::pt(page.geometry.height) as f32,
            ops,
            lines: Vec::new(),
            columns: Vec::new(),
            cells: Vec::new(),
            start: None,
            end: None,
        })
    });
    Ok(ops::Document {
        pages: made.collect(),
        structure,
        ..ops::Document::default()
    })
}

/// `app`'s sheets, or sheet `only`, typeset and written as a PDF, in `fonts`.
/// [`Options::title`] is also what a header's title field says of a document with none.
pub fn export_sheets(
    app: &App,
    fonts: Fonts,
    options: &Options,
    only: Option<usize>,
) -> Result<(Vec<u8>, Report), String> {
    let setter = Typesetter::new(fonts);
    let doc = typeset_sheets(app, &setter, options, only).map_err(|e| e.to_string())?;
    let page = doc.pages.first().map(|page| page.paper());
    let metadata = crate::metadata(&app.meta(), options);
    crate::written(&doc, &setter, page.unwrap_or_default(), &metadata)
}
