// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A frame of the grid as a list of [`Op`]s — every decision about what goes where and in which
//! colour, with **no CoreGraphics**. `render.rs` executes it into a `CGContext`, a view's
//! `drawRect:` or `--render-to`'s bitmap alike (decision 9), so the arithmetic a user would notice
//! — where a number sits, when it becomes `###`, which rows a hidden one closes up — is tested on
//! Linux against [`grind_core::layout::Fixed`]. Text is measured through
//! [`grind_core::layout::Metrics`], so the width that decides `###` and the width CoreText draws
//! are one engine's (decision 4).

use grind_core::color::{self, Rgb};
use grind_core::layout::Metrics;
use grind_core::style::TextStyle;
use grind_sheet::formula::eval::Area;
use grind_sheet::graph::Mark;
use grind_sheet::nav::Selection;
use grind_sheet::style::CellStyle;
use grind_sheet::view::{CellRole, Hue, NameAnchor, Overlays};
use grind_sheet::{App, Pos, look, numfmt};

use super::geom::{self, Grid, HEADER_H, HEADER_W, Rect};
pub use crate::ops::Op;
use crate::text::pages::SPELL_DOT;

/// How far a cell's text stands off its edges, across and down.
pub const PAD_X: f64 = 4.0;
/// The least a number keeps either side when its column is tight (`look::number_pad`).
const MIN_PAD_X: f64 = 1.0;
pub const PAD_Y: f64 = 2.0;

/// How thick the selection's outline is.
pub const OUTLINE: f64 = 2.0;

/// The colours a frame is drawn in, already resolved.
///
/// The live view fills this from `NSColor`'s semantic colours in the view's own appearance at
/// draw time (decision 8), so dark mode, high contrast and the user's accent follow the system;
/// a render fills it the same way under a named appearance. [`Palette::LIGHT`] and
/// [`Palette::DARK`] are fixed stand-ins for tests and for a host with no AppKit to ask.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Palette {
    /// The sheet's own ground — `textBackgroundColor`.
    pub page: Rgb,
    /// Text the document gave no colour — `textColor`.
    pub ink: Rgb,
    /// The lines between cells — `gridColor`.
    pub grid: Rgb,
    /// The header bands' ground and their labels — `controlBackgroundColor`,
    /// `secondaryLabelColor`.
    pub header: Rgb,
    pub header_ink: Rgb,
    /// The selection's outline and wash — `controlAccentColor`, the user's own accent.
    pub accent: Rgb,
    /// Whether the page is dark, which is what lifts a document's own colours along their hue
    /// (`grind_core::color::document_ink`).
    pub dark: bool,
    /// A misspelt word's dots — `systemRedColor`, as on the page.
    pub misspelt: Rgb,
}

impl Palette {
    pub const LIGHT: Palette = Palette {
        page: (0xff, 0xff, 0xff),
        ink: (0x00, 0x00, 0x00),
        grid: (0xe6, 0xe6, 0xe6),
        header: (0xf5, 0xf5, 0xf5),
        header_ink: (0x6e, 0x6e, 0x73),
        accent: (0x00, 0x7a, 0xff),
        dark: false,
        misspelt: (0xff, 0x3b, 0x30),
    };
    pub const DARK: Palette = Palette {
        page: (0x1e, 0x1e, 0x1e),
        ink: (0xff, 0xff, 0xff),
        grid: (0x38, 0x38, 0x38),
        header: (0x2a, 0x2a, 0x2a),
        header_ink: (0x98, 0x98, 0x9d),
        accent: (0x0a, 0x84, 0xff),
        dark: true,
        misspelt: (0xff, 0x45, 0x3a),
    };
}

/// What a frame is drawn with: the colours, the fonts' measurements, and how thin a line is — one
/// device pixel in points, half a point on a Retina screen.
pub struct Look<'a> {
    pub palette: &'a Palette,
    pub metrics: &'a dyn Metrics,
    pub hairline: f64,
    /// Which of `doc/view-modes.md`'s overlays are on — View ▸ Cell Roles and Names.
    pub overlays: Overlays,
    /// View ▸ Formulas: a cell holding a formula shows it, in display syntax, rather than what it
    /// came to — `grind sheet view --formulas`.
    pub formulas: bool,
    /// Data ▸ Trace Dependencies: the areas the trace marks on the sheet showing.
    pub trace: &'a [(Area, Mark)],
}

/// A `Rect` kept only when there is something of it left inside `view`.
fn within(rect: Rect, view: &Rect) -> Option<Rect> {
    let rect = rect.intersection(view);
    (!rect.is_empty()).then_some(rect)
}

/// The rectangle a selection covers on the grid, clamped to the shown part of the sheet — a whole
/// column is a million rows, and the grid stops long before that.
fn selection_rect(grid: &Grid, selection: Selection) -> Rect {
    let (start, end) = selection.rect();
    let end = Pos::new(
        end.row.min(grid.shown_rows.saturating_sub(1)),
        end.col.min(grid.shown_cols.saturating_sub(1)),
    );
    let first = grid.cell(start.row, start.col);
    let last = grid.cell(end.row, end.col);
    Rect::new(
        first.x,
        first.y,
        last.right() - first.x,
        last.bottom() - first.y,
    )
}

/// The selection's wash: the whole range **but the active cell**, so that reads as the cursor's
/// cell. A single cell has no wash.
fn selection_wash(grid: &Grid, view: &Rect, selection: Selection, color: Rgb) -> Vec<Op> {
    if selection.is_single() {
        return Vec::new();
    }
    let range = selection_rect(grid, selection);
    let active = grid.cell(selection.active.row, selection.active.col);
    [
        Rect::new(range.x, range.y, range.w, active.y - range.y),
        Rect::new(
            range.x,
            active.bottom(),
            range.w,
            range.bottom() - active.bottom(),
        ),
        Rect::new(range.x, active.y, active.x - range.x, active.h),
        Rect::new(
            active.right(),
            active.y,
            range.right() - active.right(),
            active.h,
        ),
    ]
    .into_iter()
    .filter_map(|rect| within(rect, view))
    .map(|rect| Op::Wash {
        rect,
        color,
        strength: 1.0,
    })
    .collect()
}

/// The wash over what an undo or a redo just changed, `strength` fading from 1 to 0.
pub fn flash(
    grid: &Grid,
    view: &Rect,
    footprint: grind_sheet::Footprint,
    strength: f64,
    color: Rgb,
) -> Vec<Op> {
    let selection = Selection {
        anchor: footprint.start,
        active: footprint.end,
    };
    within(selection_rect(grid, selection), view)
        .map(|rect| Op::Wash {
            rect,
            color,
            strength: 2.0 * strength,
        })
        .into_iter()
        .collect()
}

/// The selection's outline, [`OUTLINE`] thick and straddling the range's edge.
pub fn selection_outline(grid: &Grid, view: &Rect, selection: Selection, color: Rgb) -> Vec<Op> {
    let range = selection_rect(grid, selection);
    let half = OUTLINE / 2.0;
    [
        Rect::new(range.x - half, range.y - half, range.w + OUTLINE, OUTLINE),
        Rect::new(
            range.x - half,
            range.bottom() - half,
            range.w + OUTLINE,
            OUTLINE,
        ),
        Rect::new(range.x - half, range.y - half, OUTLINE, range.h + OUTLINE),
        Rect::new(
            range.right() - half,
            range.y - half,
            OUTLINE,
            range.h + OUTLINE,
        ),
    ]
    .into_iter()
    .filter_map(|rect| within(rect, view))
    .map(|rect| Op::Fill { rect, color })
    .collect()
}

/// The fill handle: a small square on the selection's bottom-right corner, where a drag
/// continues it and a double-click fills down beside it.
pub fn fill_handle(grid: &Grid, selection: Selection) -> Rect {
    let range = selection_rect(grid, selection);
    let side = 6.0;
    Rect::new(
        range.right() - side / 2.0,
        range.bottom() - side / 2.0,
        side,
        side,
    )
}

/// Whether `(x, y)` on the sheet is on the fill handle, with a little slack round it.
pub fn on_fill_handle(grid: &Grid, selection: Selection, x: f64, y: f64) -> bool {
    let handle = fill_handle(grid, selection);
    let slack = 3.0;
    (handle.x - slack..=handle.right() + slack).contains(&x)
        && (handle.y - slack..=handle.bottom() + slack).contains(&y)
}

/// How wide `text` is set in `style` — the last cumulative advance.
pub fn width(metrics: &dyn Metrics, text: &str, style: &TextStyle) -> f64 {
    let mut advances = Vec::new();
    metrics.advances(text, style, &mut advances);
    advances.last().copied().map_or(0.0, f64::from)
}

/// The cells of `sheet` that meet `view` — a rectangle in the sheet's own coordinates, as a
/// view's dirty rectangle is — in those same coordinates.
///
/// Grounds first, then the grid lines, then the selection's wash, then the text, then the
/// selection's outline — so a document's fill never covers a line, a line never crosses a word,
/// and the outline is over everything it frames.
pub fn cells(
    app: &App,
    sheet: usize,
    grid: &Grid,
    view: Rect,
    selection: Selection,
    look: &Look,
) -> Vec<Op> {
    let (palette, metrics, hairline) = (look.palette, look.metrics, look.hairline);
    let mut ops = vec![Op::Fill {
        rect: view,
        color: palette.page,
    }];
    let rows = grid.rows_in(view.y, view.h);
    let cols = grid.cols_in(view.x, view.w);
    // Read wider than the view, so a label anchored off to one side still spills into it.
    let fetch = cols.start.saturating_sub(SPILL_MARGIN)
        ..cols.end.saturating_add(SPILL_MARGIN).min(grid.shown_cols);
    let Ok(viewport) = app.get_viewport_with(sheet, rows.clone(), fetch.clone(), look.overlays)
    else {
        return ops;
    };

    // A merge's whole area, from its top-left cell's corner to its bottom-right cell's.
    let merged = |m: &grind_sheet::Merged| {
        let first = grid.cell(m.anchor.row, m.anchor.col);
        let last = grid.cell(m.end.row, m.end.col);
        Rect::new(
            first.x,
            first.y,
            last.right() - first.x,
            last.bottom() - first.y,
        )
    };
    let merge_fill = |m: &grind_sheet::Merged| {
        m.style
            .as_ref()
            .and_then(|style| style.background.as_deref())
            .and_then(color::parse)
            .map(|fill| color::display_fill(fill, palette.page, palette.dark))
    };

    // Grounds the document chose. `transparent` is a real value and means no fill.
    for row in rows.clone() {
        for col in cols.clone() {
            // A merge is filled whole, after the grid lines, which covers the ones inside it.
            if viewport.merge_at(row, col).is_some() {
                continue;
            }
            let fill = viewport
                .style(row, col)
                .and_then(|style| style.background.as_deref())
                .and_then(color::parse);
            if let Some(fill) = fill {
                let rect = grid.cell(row, col).intersection(&view);
                if !rect.is_empty() {
                    ops.push(Op::Fill { rect, color: fill });
                }
            }
        }
    }

    // The document's colours give way to the roles', and a formula's own text has no bar.
    let plain = !look.overlays.roles && !look.formulas;
    let bar_in = |cell: Rect, fill, style: Option<&CellStyle>, bar: Option<&grind_sheet::Bar>| {
        let own = style.and_then(|style| color::parse(style.color.as_deref()?));
        let ink = color::document_ink(own, fill, palette.page, palette.ink, palette.dark);
        let ground = fill.unwrap_or(palette.page);
        let bar = bar.filter(|_| plain && !cell.intersection(&view).is_empty());
        let paint = bar.map(|bar| bar.paint([cell.x, cell.y, cell.w, cell.h], ground, ink, 1.0));
        let fills = paint.map_or_default(|paint| paint.fills(1.0));
        fills.into_iter().filter_map(move |([x, y, w, h], color)| {
            let rect = within(Rect::new(x, y, w, h), &view)?;
            Some(Op::Fill { rect, color })
        })
    };
    for row in rows.clone() {
        for col in cols.clone() {
            if viewport.merge_at(row, col).is_none() {
                let style = viewport.style(row, col);
                let fill = style
                    .and_then(|style| color::parse(style.background.as_deref()?))
                    .map(|fill| color::display_fill(fill, palette.page, palette.dark));
                let bar = viewport.bar(row, col);
                ops.extend(bar_in(grid.cell(row, col), fill, style, bar));
            }
        }
    }

    // The grid lines, along each shown track's far edge. A hidden track has no edge of its own:
    // its neighbour's line is the one line where it was.
    for col in cols.clone() {
        let cell = grid.cell(0, col);
        if cell.w > 0.0 {
            ops.push(Op::Fill {
                rect: Rect::new(cell.right() - hairline, view.y, hairline, view.h),
                color: palette.grid,
            });
        }
    }
    for row in rows.clone() {
        let cell = grid.cell(row, 0);
        if cell.h > 0.0 {
            ops.push(Op::Fill {
                rect: Rect::new(view.x, cell.bottom() - hairline, view.w, hairline),
                color: palette.grid,
            });
        }
    }

    // A merge is one cell: its ground over the whole of it but its own far edges, so no grid
    // line runs through it and the lines round it stay.
    for m in viewport.merges() {
        let area = merged(m);
        let inside = Rect::new(area.x, area.y, area.w - hairline, area.h - hairline);
        if let Some(rect) = within(inside, &view) {
            ops.push(Op::Fill {
                rect,
                color: merge_fill(m).unwrap_or(palette.page),
            });
        }
        ops.extend(bar_in(
            area,
            merge_fill(m),
            m.style.as_ref(),
            m.bar.as_ref(),
        ));
    }

    // The borders the document drew, over the grid lines they replace — a merge's are its
    // top-left cell's, round the whole of it.
    for row in rows.clone() {
        for col in cols.clone() {
            if viewport.merge_at(row, col).is_some() {
                continue;
            }
            if let Some(style) = viewport.style(row, col) {
                ops.extend(borders(grid.cell(row, col), style, palette, hairline));
            }
        }
    }
    for m in viewport.merges() {
        if let Some(style) = &m.style {
            ops.extend(borders(merged(m), style, palette, hairline));
        }
    }

    ops.extend(selection_wash(grid, &view, selection, palette.accent));

    // The text — read over the wider columns, and drawn where it reaches the view.
    for row in rows {
        for col in fetch.clone() {
            // A merge's text is drawn whole, below.
            if viewport.merge_at(row, col).is_some() {
                continue;
            }
            // With formulas shown, a formula's own text — set as text, so it reads from the left.
            let formula = look
                .formulas
                .then(|| app.formula(sheet, Pos::new(row, col)).ok().flatten())
                .flatten()
                .and_then(|_| app.input_text(sheet, Pos::new(row, col)).ok());
            let alone = (viewport.bar(row, col)).is_some_and(|bar| !bar.show_value);
            if alone && formula.is_none() {
                continue;
            }
            let Some(text) = formula
                .as_deref()
                .or_else(|| viewport.text(row, col))
                .filter(|text| !text.is_empty())
            else {
                continue;
            };
            let mut cell = grid.cell(row, col);
            if cell.is_empty() {
                continue;
            }
            // The role overlay reserves a margin at the cell's leading edge for its marker,
            // rather than drawing over what the cell shows — a label is left-aligned text and
            // the two would collide. `role` is `None` whenever the read did not ask for roles.
            let role = viewport
                .role(row, col)
                .filter(|role| !role.marker().is_empty());
            if let (Some(role), Some(ink)) = (role, role.and_then(|role| role_color(role, palette)))
            {
                ops.push(marker(role, cell, ink, metrics));
                cell = Rect::new(
                    cell.x + MARKER_W,
                    cell.y,
                    (cell.w - MARKER_W).max(0.0),
                    cell.h,
                );
            }
            let value = match &formula {
                Some(formula) => grind_sheet::CellValue::Text(formula.clone()),
                None => viewport.get(row, col).cloned().unwrap_or_default(),
            };
            let style = viewport.style(row, col);
            let fill = style
                .and_then(|style| style.background.as_deref())
                .and_then(color::parse)
                .map(|fill| color::display_fill(fill, palette.page, palette.dark));
            let ink = color::document_ink(
                style
                    .and_then(|style| style.color.as_deref())
                    .and_then(color::parse),
                fill,
                palette.page,
                palette.ink,
                palette.dark,
            );
            // The words the core found misspelt — only in the text it checked, never in a
            // formula shown in its place (`Viewport::misspelt`).
            let misspelt = match formula {
                None => viewport.misspelt(row, col),
                Some(_) => &[],
            };
            if look::wraps(style) && !numfmt::is_number(&value) {
                if !cell.intersection(&view).is_empty() {
                    ops.extend(wrapped_text(
                        text,
                        &value,
                        style,
                        cell,
                        (ink, misspelt, palette.misspelt),
                        metrics,
                    ));
                }
                continue;
            }
            let text = one_line(text);
            // Text wider than its cell runs on over the empty cells it is aligned towards, as in
            // every spreadsheet; a number never does — it shows `###` instead (`cell_text`).
            let reach = if numfmt::is_number(&value) {
                cell
            } else {
                let needed = width(metrics, &text, &look::text_style(style)) + 2.0 * PAD_X;
                let empty = |col: u32| {
                    fetch.contains(&col)
                        && viewport.merge_at(row, col).is_none()
                        && viewport.text(row, col).is_none_or(str::is_empty)
                        && app
                            .formula(sheet, Pos::new(row, col))
                            .ok()
                            .flatten()
                            .is_none()
                };
                spill(grid, row, col, needed, look::align(&value, style), &empty)
            };
            if reach.intersection(&view).is_empty() {
                continue;
            }
            // The grid lines the text crosses are covered, where neither side has a ground of
            // its own to show through.
            if reach != cell {
                for boundary in grid.cols_in(reach.x, reach.w) {
                    let edge = grid.cell(row, boundary).right();
                    if edge >= reach.right() - 0.5 {
                        continue;
                    }
                    let filled = |col: u32| {
                        viewport
                            .style(row, col)
                            .and_then(|style| style.background.as_deref())
                            .and_then(color::parse)
                            .is_some()
                    };
                    if !filled(boundary) && !filled(boundary + 1) {
                        ops.push(Op::Fill {
                            rect: Rect::new(edge - hairline, cell.y, hairline, cell.h - hairline),
                            color: palette.page,
                        });
                    }
                }
            }
            // Turned text is turned about the cell's middle and kept inside it.
            if let Some(degrees) = style.and_then(grind_sheet::style::CellStyle::rotation_degrees) {
                let text_style = look::text_style(style);
                ops.push(Op::Turned {
                    centre: (cell.x + cell.w / 2.0, cell.y + cell.h / 2.0),
                    degrees,
                    w: width(metrics, &text, &text_style),
                    h: f64::from(metrics.line_height(&text_style)),
                    text,
                    style: text_style,
                    color: ink,
                    clip: cell,
                });
                continue;
            }
            let narrower = viewport.narrower(row, col);
            let mut op = cell_text(text, &narrower, &value, style, cell, ink, metrics);
            if let Op::Text { clip, .. } = &mut op {
                *clip = reach;
            }
            let lines = lines(&op, style, metrics);
            let dots = dots(&op, misspelt, metrics, palette.misspelt);
            ops.push(op);
            ops.extend(lines);
            ops.extend(dots);
        }
    }
    // Each merge's text, across the whole merge, whether or not its top-left cell is in view.
    for m in viewport.merges() {
        let area = merged(m);
        if area.intersection(&view).is_empty() {
            continue;
        }
        let formula = look
            .formulas
            .then(|| app.formula(sheet, m.anchor).ok().flatten())
            .flatten()
            .and_then(|_| app.input_text(sheet, m.anchor).ok());
        let text = formula.as_deref().unwrap_or(&m.text);
        let alone = (m.bar.as_ref()).is_some_and(|bar| !bar.show_value);
        if text.is_empty() || alone && formula.is_none() {
            continue;
        }
        let value = match &formula {
            Some(formula) => grind_sheet::CellValue::Text(formula.clone()),
            None => m.value.clone(),
        };
        let style = m.style.as_ref();
        let ink = color::document_ink(
            style
                .and_then(|style| style.color.as_deref())
                .and_then(color::parse),
            merge_fill(m),
            palette.page,
            palette.ink,
            palette.dark,
        );
        let misspelt = match formula {
            None => viewport.misspelt(m.anchor.row, m.anchor.col),
            Some(_) => &[],
        };
        if look::wraps(style) && !numfmt::is_number(&value) {
            ops.extend(wrapped_text(
                text,
                &value,
                style,
                area,
                (ink, misspelt, palette.misspelt),
                metrics,
            ));
            continue;
        }
        let op = cell_text(one_line(text), &[], &value, style, area, ink, metrics);
        let dots = dots(&op, misspelt, metrics, palette.misspelt);
        ops.push(op);
        ops.extend(dots);
    }
    // Each checkbox: a box in the ink, filled with the accent and ticked when its linked cell
    // says so.
    for &(pos, ticked) in viewport.checkboxes() {
        let b = checkbox_box(grid.cell(pos.row, pos.col));
        if b.w < 4.0 || b.intersection(&view).is_empty() {
            continue;
        }
        ops.push(Op::Fill {
            rect: b,
            color: palette.ink,
        });
        let inner = Rect::new(b.x + 1.0, b.y + 1.0, b.w - 2.0, b.h - 2.0);
        ops.push(Op::Fill {
            rect: inner,
            color: if ticked { palette.accent } else { palette.page },
        });
        if ticked {
            ops.push(Op::Path {
                points: vec![
                    (b.x + b.w * 0.22, b.y + b.h * 0.52),
                    (b.x + b.w * 0.42, b.y + b.h * 0.72),
                    (b.x + b.w * 0.78, b.y + b.h * 0.30),
                ],
                fill: None,
                stroke: Some((palette.page, (b.w / 7.0).max(1.0))),
            });
        }
    }
    ops.extend(finding_marks(grid, &view, &viewport, palette));
    if let Some(color) = hue_color(grind_sheet::view::COMMENT_HUE, palette) {
        for (pos, merge) in viewport.comment_marks() {
            let cell = merge.map_or_else(|| grid.cell(pos.row, pos.col), merged);
            ops.extend(comment_mark(cell, &view, color));
        }
    }
    ops.extend(name_outlines(grid, &view, viewport.names(), palette));
    ops.extend(trace_outlines(grid, &view, look.trace, palette.accent));
    // A single cell that is a merge is outlined round the whole of it.
    let outlined = match viewport.merge_at(selection.active.row, selection.active.col) {
        Some(m) if selection.is_single() => Selection {
            anchor: m.anchor,
            active: m.end,
        },
        _ => selection,
    };
    ops.extend(selection_outline(grid, &view, outlined, palette.accent));
    if let Some(rect) = within(fill_handle(grid, selection), &view) {
        ops.push(Op::Fill {
            rect,
            color: palette.accent,
        });
    }
    ops
}

/// The box of a checkbox drawn in `cell`: a square at its leading edge, [`CHECKBOX`] points
/// where the cell has room and smaller where it has not, centred down it — what is drawn, and
/// what a click has to land in to tick it (`select::checkbox_click`).
pub fn checkbox_box(cell: Rect) -> Rect {
    let side = CHECKBOX
        .min(cell.h - 2.0)
        .min(cell.w - 2.0 * PAD_X)
        .max(0.0);
    Rect::new(cell.x + PAD_X, cell.y + (cell.h - side) / 2.0, side, side)
}

/// A checkbox's box, in points.
const CHECKBOX: f64 = 12.0;

/// A cell's own borders, each centred on its grid line, so a right border and the neighbour's left
/// one are one line covering the hairline. ODF's three parts (`grind_sheet::style::border_parts`):
/// never thinner than a device pixel, the document's colour lifted to read on a dark page,
/// `double` as two thin lines with a gap, `dashed` and `dotted` as runs of fills. `none`, `hidden`
/// and anything that will not parse draw nothing (R5).
pub fn borders(cell: Rect, style: &CellStyle, palette: &Palette, hairline: f64) -> Vec<Op> {
    grind_sheet::look::border_strokes(
        (cell.x, cell.y, cell.w, cell.h),
        style,
        palette.page,
        palette.dark,
        hairline,
    )
    .into_iter()
    .map(|stroke| Op::Fill {
        rect: Rect::new(stroke.rect.0, stroke.rect.1, stroke.rect.2, stroke.rect.3),
        color: stroke.color,
    })
    .collect()
}

/// How many columns either side of the view are read for text that may spill into it — the
/// GNOME window's margin.
const SPILL_MARGIN: u32 = 12;

/// The rectangle a cell's text of `needed` width may be drawn in: its own cell, widened over the
/// neighbouring cells `empty` says hold nothing — rightward for text aligned left, leftward for
/// text aligned right, both ways for centred — until it is wide enough or meets one that is not.
fn spill(
    grid: &Grid,
    row: u32,
    col: u32,
    needed: f64,
    align: look::Align,
    empty: &dyn Fn(u32) -> bool,
) -> Rect {
    let mut reach = grid.cell(row, col);
    if reach.w >= needed {
        return reach;
    }
    let (mut left, mut right) = (col, col);
    let (rightward, leftward) = match align {
        look::Align::Left => (true, false),
        look::Align::Right => (false, true),
        look::Align::Center => (true, true),
    };
    let (mut more_right, mut more_left) = (rightward, leftward);
    while reach.w < needed && (more_right || more_left) {
        if more_right {
            match right
                .checked_add(1)
                .filter(|next| *next < grid.shown_cols && empty(*next))
            {
                Some(next) => {
                    right = next;
                    let cell = grid.cell(row, next);
                    reach.w = cell.right() - reach.x;
                }
                None => more_right = false,
            }
        }
        if more_left && reach.w < needed {
            match left.checked_sub(1).filter(|next| empty(*next)) {
                Some(next) => {
                    left = next;
                    let cell = grid.cell(row, next);
                    reach.w += reach.x - cell.x;
                    reach.x = cell.x;
                }
                None => more_left = false,
            }
        }
    }
    reach
}

/// How wide the margin is that the role overlay reserves at a cell's leading edge.
pub const MARKER_W: f64 = 12.0;

/// The colour a role's marker is drawn in: `CellRole::hue`, with a palette colour lifted to be
/// legible on a dark page the way a document's own colour is (`color::document_ink`), the ink
/// as the page's own, and a quieter ink for a label.
pub fn role_color(role: CellRole, palette: &Palette) -> Option<Rgb> {
    hue_color(role.hue(), palette)
}

/// A core [`Hue`] on this page, lifted to be legible as [`role_color`] says.
fn hue_color(hue: Hue, palette: &Palette) -> Option<Rgb> {
    match hue {
        Hue::None => None,
        Hue::Palette(name) => grind_core::style::palette(name)
            .and_then(color::parse)
            .map(|hue| {
                color::document_ink(Some(hue), None, palette.page, palette.ink, palette.dark)
            }),
        Hue::Ink => Some(palette.ink),
        Hue::Quiet => Some(color::mix(palette.ink, palette.page, 0.4)),
    }
}

/// A role's marker in the margin it reserves — `CellRole::marker`, the core's glyph, so no shell
/// invents a table of its own; a glyph ships with every colour, since a mode whose whole output
/// is colour excludes anyone who cannot tell colours apart.
fn marker(role: CellRole, cell: Rect, ink: Rgb, metrics: &dyn Metrics) -> Op {
    let style = header_style();
    let line_h = f64::from(metrics.line_height(&style));
    Op::Text {
        x: cell.x + 2.0,
        top: cell.y + (cell.h - line_h) / 2.0,
        text: role.marker().to_owned(),
        style,
        color: ink,
        clip: Rect::new(cell.x, cell.y, MARKER_W.min(cell.w), cell.h),
    }
}

/// A triangle in the top-left corner of each cell `App::lint` finds something wrong with, in the
/// colour of its worst finding. Empty whenever the read did not ask for findings.
fn finding_marks(
    grid: &Grid,
    view: &Rect,
    viewport: &grind_sheet::Viewport,
    palette: &Palette,
) -> Vec<Op> {
    let mut ops = Vec::new();
    for row in viewport.rows.clone() {
        for col in viewport.cols.clone() {
            let Some(worst) = viewport.findings(row, col).first() else {
                continue;
            };
            let cell = grid.cell(row, col);
            let size = 6.0_f64.min(cell.h / 2.0);
            if cell.is_empty() || within(Rect::new(cell.x, cell.y, size, size), view).is_none() {
                continue;
            }
            let Some(color) = hue_color(grind_sheet::view::finding_hue(worst.severity), palette)
            else {
                continue;
            };
            ops.push(Op::Path {
                points: vec![
                    (cell.x, cell.y),
                    (cell.x + size, cell.y),
                    (cell.x, cell.y + size),
                ],
                fill: Some(color),
                stroke: None,
            });
        }
    }
    ops
}

/// The triangle in the top-right corner of a cell with a comment.
fn comment_mark(cell: Rect, view: &Rect, color: Rgb) -> Option<Op> {
    let size = 6.0_f64.min(cell.h / 2.0);
    let corner = Rect::new(cell.right() - size, cell.y, size, size);
    if cell.is_empty() || within(corner, view).is_none() {
        return None;
    }
    Some(Op::Path {
        points: vec![
            (corner.x, corner.y),
            (corner.right(), corner.y),
            (corner.right(), corner.bottom()),
        ],
        fill: Some(color),
        stroke: None,
    })
}

/// The name overlay: an outline round every defined name's range, in the ink moved most of the
/// way to the page — a label on the document's own structure, quieter than the selection, which
/// is a thing to act on. `names` is empty whenever the read did not ask for them.
fn name_outlines(grid: &Grid, view: &Rect, names: &[NameAnchor], palette: &Palette) -> Vec<Op> {
    let muted = color::mix(palette.ink, palette.page, 0.55);
    let mut ops = Vec::new();
    for anchor in names {
        let (Some(last_row), Some(last_col)) = (
            anchor.rows.end.checked_sub(1),
            anchor.cols.end.checked_sub(1),
        ) else {
            continue;
        };
        let first = grid.cell(anchor.rows.start, anchor.cols.start);
        let last = grid.cell(last_row, last_col);
        let (l, t, r, b) = (first.x, first.y, last.right(), last.bottom());
        for rect in [
            Rect::new(l, t, r - l, 1.0),
            Rect::new(l, b - 1.0, r - l, 1.0),
            Rect::new(l, t, 1.0, b - t),
            Rect::new(r - 1.0, t, 1.0, b - t),
        ] {
            if let Some(rect) = within(rect, view) {
                ops.push(Op::Fill { rect, color: muted });
            }
        }
    }
    ops
}

/// A trace's marks, outlined in the accent: solid round what the cell reads, dashed round what
/// reads it (`look::trace_outline`). An area past the shown part of the sheet stops where it does.
fn trace_outlines(grid: &Grid, view: &Rect, trace: &[(Area, Mark)], color: Rgb) -> Vec<Op> {
    let mut ops = Vec::new();
    for (area, mark) in trace {
        let last_row = area
            .rows
            .end
            .saturating_sub(1)
            .min(grid.shown_rows.saturating_sub(1));
        let last_col = area
            .cols
            .end
            .saturating_sub(1)
            .min(grid.shown_cols.saturating_sub(1));
        let (first_row, first_col) = (area.rows.start, area.cols.start);
        if first_row > last_row || first_col > last_col {
            continue;
        }
        let first = grid.cell(first_row, first_col);
        let last = grid.cell(last_row, last_col);
        let outline = look::trace_outline(
            (
                first.x,
                first.y,
                last.right() - first.x,
                last.bottom() - first.y,
            ),
            *mark,
            1.0,
        );
        for (x, y, w, h) in outline {
            if let Some(rect) = within(Rect::new(x, y, w, h), view) {
                ops.push(Op::Fill { rect, color });
            }
        }
    }
    ops
}

/// One cell's text, placed: aligned by `grind_sheet::look`, and a number too wide for its column
/// narrowed to the first of `narrower` that fits (`Viewport::narrower`, the General format's
/// fewer decimals) or else drawn as `numfmt::overflow`'s hashes rather than as part of itself.
fn cell_text(
    text: String,
    narrower: &[String],
    value: &grind_sheet::model::CellValue,
    style: Option<&grind_sheet::style::CellStyle>,
    cell: Rect,
    ink: Rgb,
    metrics: &dyn Metrics,
) -> Op {
    let text_style = look::text_style(style);
    let mut text = text;
    let mut text_w = width(metrics, &text, &text_style);
    let mut pad = PAD_X;
    if numfmt::is_number(value) {
        let least = (cell.w - 2.0 * MIN_PAD_X).max(0.0);
        if text_w > least {
            text = narrower
                .iter()
                .find(|shorter| width(metrics, shorter, &text_style) <= least)
                .cloned()
                .unwrap_or_else(|| numfmt::overflow(least, width(metrics, "#", &text_style)));
            text_w = width(metrics, &text, &text_style);
        }
        pad = look::number_pad(text_w, cell.w, PAD_X, MIN_PAD_X);
    }
    let line_h = f64::from(metrics.line_height(&text_style));
    // An indent (`fo:margin-left`), in points, from the leading edge of text not set against
    // the right one.
    let indent = style
        .and_then(grind_sheet::style::CellStyle::indent_mm)
        .map_or(0.0, |mm| mm * 72.0 / 25.4);
    let x = match look::align(value, style) {
        look::Align::Left => cell.x + pad + indent,
        look::Align::Center => cell.x + indent + (cell.w - indent - text_w) / 2.0,
        look::Align::Right => cell.right() - pad - text_w,
    };
    let top = match look::valign(style) {
        look::VAlign::Top => cell.y + PAD_Y,
        look::VAlign::Middle => cell.y + (cell.h - line_h) / 2.0,
        look::VAlign::Bottom => cell.bottom() - PAD_Y - line_h,
    };
    Op::Text {
        x,
        top,
        text,
        style: text_style,
        color: ink,
        clip: cell,
    }
}

/// The underline and line-through a cell's text asks for, as fills under and across its text op —
/// its colour, clipped as it is, one point thick — placed from the portable metrics so a frame
/// stays a list of `Op`s decided here. A page's run takes CoreText's own underline metrics
/// (`render.rs`).
fn lines(op: &Op, style: Option<&grind_sheet::style::CellStyle>, metrics: &dyn Metrics) -> Vec<Op> {
    let Op::Text {
        x,
        top,
        text,
        style: text_style,
        color,
        clip,
    } = op
    else {
        return Vec::new();
    };
    let (under, through) = style.map_or((false, false), |s| (s.is_underlined(), s.is_struck()));
    if !under && !through {
        return Vec::new();
    }
    let w = width(metrics, text, text_style);
    let ascent = f64::from(metrics.ascent(text_style));
    let thickness = 1.0;
    let mut out = Vec::new();
    for (on, y) in [(under, top + ascent + 1.5), (through, top + ascent * 0.65)] {
        if !on {
            continue;
        }
        let rect = Rect::new(*x, y - thickness / 2.0, w, thickness).intersection(clip);
        if !rect.is_empty() {
            out.push(Op::Fill {
                rect,
                color: *color,
            });
        }
    }
    out
}

/// A misspelt word's dots under a cell's text op — the page's own mark ([`SPELL_DOT`] apart,
/// along the bottom of the line, `doc/spelling.md`), placed from the portable metrics as
/// [`lines`] places an underline, and clipped where the text is. `ranges` count characters of
/// the op's text.
fn dots(op: &Op, ranges: &[std::ops::Range<usize>], metrics: &dyn Metrics, color: Rgb) -> Vec<Op> {
    let Op::Text {
        x,
        top,
        text,
        style,
        clip,
        ..
    } = op
    else {
        return Vec::new();
    };
    if ranges.is_empty() {
        return Vec::new();
    }
    let mut advances = Vec::new();
    metrics.advances(text, style, &mut advances);
    let at = |chars: usize| match chars {
        0 => 0.0,
        n => advances
            .get(n - 1)
            .or(advances.last())
            .copied()
            .map_or(0.0, f64::from),
    };
    let y = top + f64::from(metrics.line_height(style)) - SPELL_DOT;
    let mut out = Vec::new();
    for range in ranges {
        let (left, right) = (x + at(range.start), x + at(range.end));
        let mut dot = left;
        while dot < right {
            let rect = Rect::new(dot, y, SPELL_DOT, SPELL_DOT).intersection(clip);
            if !rect.is_empty() {
                out.push(Op::Fill { rect, color });
            }
            dot += 2.0 * SPELL_DOT;
        }
    }
    out
}

/// A wrapping cell's text, broken at its column's width by `grind_core::layout::wrap`, one line an
/// op, aligned across as a line is and placed down the cell as one block. What exceeds the row's
/// height is cut; an unsized row was grown to hold it (`Grid::measured`).
fn wrapped_text(
    text: &str,
    value: &grind_sheet::model::CellValue,
    style: Option<&grind_sheet::style::CellStyle>,
    cell: Rect,
    (ink, misspelt, misspelt_ink): (Rgb, &[std::ops::Range<usize>], Rgb),
    metrics: &dyn Metrics,
) -> Vec<Op> {
    let text_style = look::text_style(style);
    let room = (cell.w - 2.0 * PAD_X).max(1.0);
    let layout = grind_core::layout::wrap(
        &[grind_core::layout::Fragment {
            text,
            style: &text_style,
        }],
        room as f32,
        metrics,
    );
    let block_h = f64::from(layout.height());
    let top = match look::valign(style) {
        look::VAlign::Top => cell.y + PAD_Y,
        look::VAlign::Middle => cell.y + (cell.h - block_h) / 2.0,
        look::VAlign::Bottom => cell.bottom() - PAD_Y - block_h,
    };
    layout
        .lines()
        .iter()
        .flat_map(|line| {
            let piece: String = text
                .chars()
                .skip(line.start)
                .take(line.end.saturating_sub(line.start))
                .collect::<String>()
                .trim_end()
                .to_owned();
            let piece = one_line(&piece);
            let piece_w = width(metrics, &piece, &text_style);
            let x = match look::align(value, style) {
                look::Align::Left => cell.x + PAD_X,
                look::Align::Center => cell.x + (cell.w - piece_w) / 2.0,
                look::Align::Right => cell.right() - PAD_X - piece_w,
            };
            let op = Op::Text {
                x,
                top: top + f64::from(line.top),
                text: piece,
                style: text_style.clone(),
                color: ink,
                clip: cell,
            };
            // Each misspelt word's part on this line, counted from the line's own start.
            let here: Vec<std::ops::Range<usize>> = misspelt
                .iter()
                .filter_map(|m| {
                    let (start, end) = (m.start.max(line.start), m.end.min(line.end));
                    (start < end).then(|| start - line.start..end - line.start)
                })
                .collect();
            let dots = dots(&op, &here, metrics, misspelt_ink);
            std::iter::once(op).chain(dots)
        })
        .collect()
}

/// A cell's text as the one line a grid draws: a line break the document kept (`text:line-break`
/// is a `\n` in the model) or any other control character becomes a space, so the two sides stay
/// two words. Where a second line would *go* is row auto-height's question, and a named gap here.
fn one_line(text: &str) -> String {
    text.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect()
}

/// The size a header label is set in — smaller than a cell's, the way every spreadsheet's are.
fn header_style() -> TextStyle {
    TextStyle {
        font_size: Some("9pt".to_owned()),
        ..TextStyle::default()
    }
}

/// The column header band for the part of the sheet `x..x + w`, `x` in the sheet's coordinates
/// and the band [`HEADER_H`] tall from zero.
///
/// The selection's columns are tinted, so where the cursor is can be read off the band.
pub fn column_header(grid: &Grid, x: f64, w: f64, selection: Selection, look: &Look) -> Vec<Op> {
    let (palette, metrics, hairline) = (look.palette, look.metrics, look.hairline);
    let (start, end) = selection.rect();
    let band = Rect::new(x, 0.0, w, HEADER_H);
    let mut ops = vec![
        Op::Fill {
            rect: band,
            color: palette.header,
        },
        Op::Fill {
            rect: Rect::new(x, HEADER_H - hairline, w, hairline),
            color: palette.grid,
        },
    ];
    let style = header_style();
    let line_h = f64::from(metrics.line_height(&style));
    for col in grid.cols_in(x, w) {
        let cell = grid.cell(0, col);
        if cell.w <= 0.0 {
            continue;
        }
        let label = geom::column_label(col);
        let label_w = width(metrics, &label, &style);
        let clip = Rect::new(cell.x, 0.0, cell.w, HEADER_H);
        if (start.col..=end.col).contains(&col) {
            ops.push(Op::Wash {
                rect: clip,
                color: palette.accent,
                strength: 1.0,
            });
        }
        ops.push(Op::Fill {
            rect: Rect::new(cell.right() - hairline, 0.0, hairline, HEADER_H),
            color: palette.grid,
        });
        ops.push(Op::Text {
            x: cell.x + (cell.w - label_w) / 2.0,
            top: (HEADER_H - line_h) / 2.0,
            text: label,
            style: style.clone(),
            color: palette.header_ink,
            clip,
        });
    }
    ops
}

/// The row header band for the part of the sheet `y..y + h`, [`HEADER_W`] wide from zero.
///
/// The selection's rows are tinted, as the columns are.
pub fn row_header(grid: &Grid, y: f64, h: f64, selection: Selection, look: &Look) -> Vec<Op> {
    let (palette, metrics, hairline) = (look.palette, look.metrics, look.hairline);
    let (start, end) = selection.rect();
    let band = Rect::new(0.0, y, HEADER_W, h);
    let mut ops = vec![
        Op::Fill {
            rect: band,
            color: palette.header,
        },
        Op::Fill {
            rect: Rect::new(HEADER_W - hairline, y, hairline, h),
            color: palette.grid,
        },
    ];
    let style = header_style();
    let line_h = f64::from(metrics.line_height(&style));
    for row in grid.rows_in(y, h) {
        let cell = grid.cell(row, 0);
        if cell.h <= 0.0 {
            continue;
        }
        let label = geom::row_label(row);
        let label_w = width(metrics, &label, &style);
        if (start.row..=end.row).contains(&row) {
            ops.push(Op::Wash {
                rect: Rect::new(0.0, cell.y, HEADER_W, cell.h),
                color: palette.accent,
                strength: 1.0,
            });
        }
        ops.push(Op::Fill {
            rect: Rect::new(0.0, cell.bottom() - hairline, HEADER_W, hairline),
            color: palette.grid,
        });
        ops.push(Op::Text {
            x: HEADER_W - PAD_X - label_w,
            top: cell.y + (cell.h - line_h) / 2.0,
            text: label,
            style: style.clone(),
            color: palette.header_ink,
            clip: Rect::new(0.0, cell.y, HEADER_W, cell.h),
        });
    }
    ops
}

/// A whole frame `width` by `height`, scrolled to `(scroll_x, scroll_y)` — the corner, both
/// header bands and the cells, placed where the window has them. What `--render-to` draws.
pub fn frame(
    app: &App,
    sheet: usize,
    grid: &Grid,
    (width, height): (f64, f64),
    (scroll_x, scroll_y): (f64, f64),
    selection: Selection,
    look: &Look,
) -> Vec<Op> {
    let (palette, hairline) = (look.palette, look.hairline);
    let body_w = (width - HEADER_W).max(0.0);
    let body_h = (height - HEADER_H).max(0.0);
    let body = Rect::new(HEADER_W, HEADER_H, body_w, body_h);
    let top = Rect::new(HEADER_W, 0.0, body_w, HEADER_H);
    let left = Rect::new(0.0, HEADER_H, HEADER_W, body_h);

    let mut ops = Vec::new();
    let view = Rect::new(scroll_x, scroll_y, body_w, body_h);
    let (dx, dy) = (HEADER_W - scroll_x, HEADER_H - scroll_y);
    let charts = |view: &Rect| {
        super::chart::charts(
            app,
            sheet,
            view,
            palette,
            look.metrics,
            super::chart::Held::default(),
        )
    };
    for op in cells(app, sheet, grid, view, selection, look)
        .into_iter()
        .chain(charts(&view))
    {
        ops.extend(op.placed(dx, dy, &body));
    }
    for op in column_header(grid, scroll_x, body_w, selection, look) {
        ops.extend(op.placed(dx, 0.0, &top));
    }
    for op in row_header(grid, scroll_y, body_h, selection, look) {
        ops.extend(op.placed(0.0, dy, &left));
    }
    ops.extend(frozen(
        app,
        sheet,
        grid,
        (body_w, body_h),
        (scroll_x, scroll_y),
        selection,
        look,
        &charts,
    ));
    // The corner, over the two bands' ends, with the lines that finish both.
    ops.push(Op::Fill {
        rect: Rect::new(0.0, 0.0, HEADER_W, HEADER_H),
        color: palette.header,
    });
    ops.push(Op::Fill {
        rect: Rect::new(0.0, HEADER_H - hairline, HEADER_W, hairline),
        color: palette.grid,
    });
    ops.push(Op::Fill {
        rect: Rect::new(HEADER_W - hairline, 0.0, hairline, HEADER_H),
        color: palette.grid,
    });
    ops
}

/// The frozen rows and columns over a frame scrolled to `(scroll_x, scroll_y)`: the frozen
/// columns down the left of the body at the rows in view, the frozen rows along its top at the
/// columns in view, their corner, the stretch of each header band they own, and a line where they
/// end. Nothing without a freeze. `over` is what floats over a piece's cells — the filter's
/// buttons, the charts — given the part of the sheet the piece shows.
#[expect(
    clippy::too_many_arguments,
    reason = "each is one thing a frozen piece is drawn from"
)]
pub fn frozen(
    app: &App,
    sheet: usize,
    grid: &Grid,
    (body_w, body_h): (f64, f64),
    (scroll_x, scroll_y): (f64, f64),
    selection: Selection,
    look: &Look,
    over: &dyn Fn(&Rect) -> Vec<Op>,
) -> Vec<Op> {
    let (frozen_w, frozen_h) = grid.frozen_size();
    let (frozen_w, frozen_h) = (frozen_w.min(body_w), frozen_h.min(body_h));
    if frozen_w <= 0.0 && frozen_h <= 0.0 {
        return Vec::new();
    }
    let mut ops = Vec::new();
    // Each piece: what of the sheet it shows, and where in the frame that goes.
    let pieces = [
        (
            Rect::new(0.0, scroll_y + frozen_h, frozen_w, body_h - frozen_h),
            (HEADER_W, HEADER_H + frozen_h),
        ),
        (
            Rect::new(scroll_x + frozen_w, 0.0, body_w - frozen_w, frozen_h),
            (HEADER_W + frozen_w, HEADER_H),
        ),
        (
            Rect::new(0.0, 0.0, frozen_w, frozen_h),
            (HEADER_W, HEADER_H),
        ),
    ];
    for (shown, (x, y)) in pieces {
        if shown.w <= 0.0 || shown.h <= 0.0 {
            continue;
        }
        let at = Rect::new(x, y, shown.w, shown.h);
        for op in cells(app, sheet, grid, shown, selection, look)
            .into_iter()
            .chain(over(&shown))
        {
            ops.extend(op.placed(x - shown.x, y - shown.y, &at));
        }
    }
    if frozen_w > 0.0 {
        let band = Rect::new(HEADER_W, 0.0, frozen_w, HEADER_H);
        for op in column_header(grid, 0.0, frozen_w, selection, look) {
            ops.extend(op.placed(HEADER_W, 0.0, &band));
        }
        ops.push(Op::Fill {
            rect: Rect::new(
                HEADER_W + frozen_w - look.hairline * 2.0,
                0.0,
                look.hairline * 2.0,
                HEADER_H + body_h,
            ),
            color: look.palette.header_ink,
        });
    }
    if frozen_h > 0.0 {
        let band = Rect::new(0.0, HEADER_H, HEADER_W, frozen_h);
        for op in row_header(grid, 0.0, frozen_h, selection, look) {
            ops.extend(op.placed(0.0, HEADER_H, &band));
        }
        ops.push(Op::Fill {
            rect: Rect::new(
                0.0,
                HEADER_H + frozen_h - look.hairline * 2.0,
                HEADER_W + body_w,
                look.hairline * 2.0,
            ),
            color: look.palette.header_ink,
        });
    }
    ops
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_core::layout::Fixed;
    use grind_sheet::style::CellStyle;
    use grind_sheet::{Pos, RecalcMode};
    use std::assert_matches;

    /// `Fixed` is one unit per character and one unit tall — so a sheet measured with it has
    /// every width assertable, if tiny.
    const HAIR: f64 = 0.5;

    fn texts(ops: &[Op]) -> Vec<(&str, f64, f64)> {
        ops.iter()
            .filter_map(|op| match op {
                Op::Text { text, x, top, .. } => Some((text.as_str(), *x, *top)),
                Op::Fill { .. }
                | Op::Wash { .. }
                | Op::Turned { .. }
                | Op::Run { .. }
                | Op::Pixels { .. }
                | Op::Path { .. } => None,
            })
            .collect()
    }

    fn sheet() -> App {
        let app = App::new();
        for (row, col, input) in [
            (0, 0, "Rent"),
            (0, 1, "1250"),
            (1, 1, "=[.B1]*2"),
            (2, 0, "TRUE"),
        ] {
            app.enter(0, Pos::new(row, col), input, RecalcMode::Document)
                .unwrap();
        }
        app
    }

    const LOOK: Look = Look {
        palette: &Palette::LIGHT,
        metrics: &Fixed,
        hairline: HAIR,
        overlays: Overlays::NONE,
        formulas: false,
        trace: &[],
    };

    fn drawn(app: &App) -> Vec<Op> {
        drawn_with(app, Selection::default())
    }

    fn drawn_with(app: &App, selection: Selection) -> Vec<Op> {
        let grid = Grid::of(app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        cells(app, 0, &grid, view, selection, &LOOK)
    }

    fn washes(ops: &[Op]) -> Vec<Rect> {
        ops.iter()
            .filter_map(|op| match op {
                Op::Wash { rect, .. } => Some(*rect),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_data_bar_is_filled_before_its_number_is_written() {
        let app = sheet();
        let bar = grind_sheet::DataBar::over(Pos::new(0, 1), Pos::new(1, 1), "#4a86c8");
        let alone = grind_sheet::DataBar {
            show_value: false,
            ..bar.clone()
        };
        let border = |op: &Op| matches!(op, Op::Fill { color, .. } if *color == (0x4a, 0x86, 0xc8));
        app.set_bars(0, vec![bar]).unwrap();
        let ops = drawn(&app);
        assert_eq!(ops.iter().filter(|op| border(op)).count(), 8);
        let text = |ops: &[Op], what: &str| {
            (ops.iter()).position(|op| matches!(op, Op::Text { text, .. } if text == what))
        };
        assert!(ops.iter().rposition(border) < text(&ops, "1250"));
        app.set_bars(0, vec![alone]).unwrap();
        let ops = drawn(&app);
        assert_eq!(ops.iter().filter(|op| border(op)).count(), 8);
        assert_eq!(text(&ops, "1250"), None);
        assert!(text(&ops, "Rent").is_some());
    }

    /// An undo's light covers the cells it changed, whole rows clamped to the grid, and fades
    /// with the strength it is given.
    #[test]
    fn a_flash_washes_what_an_undo_changed() {
        let app = sheet();
        app.set_cell(0, Pos::new(1, 0), 5.0).unwrap();
        assert!(app.undo());
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        let footprint = app.touched().unwrap();
        let ops = flash(&grid, &view, footprint, 0.5, Palette::LIGHT.accent);
        assert_eq!(washes(&ops), [grid.cell(1, 0)]);
        assert!(matches!(ops[0], Op::Wash { strength, .. } if (strength - 1.0).abs() < 1e-9));

        app.insert_rows(0, 1, 1).unwrap();
        assert!(app.undo());
        let row = flash(
            &grid,
            &view,
            app.touched().unwrap(),
            1.0,
            Palette::LIGHT.accent,
        );
        let wash = washes(&row)[0];
        assert_eq!((wash.x, wash.y), (0.0, grid.cell(1, 0).y));
        assert!(wash.right() <= view.right(), "clamped to the view");
    }

    /// A lexicon over a fixed list — enough to make the core report a misspelling.
    struct List(&'static [&'static str]);

    impl grind_sheet::Lexicon for List {
        fn knows(&self, word: &str) -> bool {
            self.0.contains(&word.to_lowercase().as_str())
        }
        fn suggest(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn language(&self) -> &'static str {
            "en-US"
        }
    }

    /// The page's dotted red mark under a misspelt word in a cell — from where the word starts to
    /// where it ends in `Fixed`'s one unit a character, and nothing at all with spelling off.
    #[test]
    fn a_misspelt_word_in_a_cell_is_dotted_where_it_is() {
        let app = sheet();
        app.enter(0, Pos::new(3, 0), "Pay teh rent", RecalcMode::Document)
            .unwrap();
        let red = |ops: &[Op]| -> Vec<Rect> {
            ops.iter()
                .filter_map(|op| match op {
                    Op::Fill { rect, color } if *color == Palette::LIGHT.misspelt => Some(*rect),
                    _ => None,
                })
                .collect()
        };
        assert!(red(&drawn(&app)).is_empty(), "nothing is checked yet");
        app.set_lexicon(Some(std::sync::Arc::new(List(&["pay", "rent", "the"]))));
        let dots = red(&drawn(&app));
        assert!(!dots.is_empty(), "no misspelling is marked");
        let row = Grid::of(&app, 0).cell(3, 0);
        let start = row.x + PAD_X + 4.0;
        assert_eq!(dots[0].x, start, "from the start of “teh”");
        assert!(
            dots.iter()
                .all(|d| d.x >= start && d.right() <= start + 3.0 + SPELL_DOT)
        );
        app.set_lexicon(None);
        assert!(red(&drawn(&app)).is_empty(), "off is off");
    }

    #[test]
    fn a_label_sits_left_a_number_right_and_a_boolean_in_the_middle() {
        let ops = drawn(&sheet());
        let texts = texts(&ops);
        let find = |label: &str| *texts.iter().find(|(t, ..)| *t == label).unwrap();
        assert_eq!(find("Rent").1, PAD_X, "left, inside the padding");
        let (_, x, _) = find("1250");
        assert_eq!(
            x,
            2.0 * geom::COL_W - PAD_X - 4.0,
            "right: four characters wide"
        );
        let (_, x, _) = find("TRUE");
        assert_eq!(x, (geom::COL_W - 4.0) / 2.0, "centred");
        assert!(
            texts.iter().any(|(t, ..)| *t == "2500"),
            "a formula draws its value"
        );
    }

    /// A merge is one cell: its text centred across all of it, nothing drawn from the cells it
    /// covers, and its ground laid over the grid lines inside it.
    #[test]
    fn a_merge_is_one_cell_across_its_columns() {
        let app = App::new();
        app.enter(0, Pos::new(4, 0), "Title", RecalcMode::No)
            .unwrap();
        app.enter(0, Pos::new(4, 1), "under", RecalcMode::No)
            .unwrap();
        app.set_style(
            0,
            Pos::new(4, 0),
            Pos::new(4, 0),
            Some(CellStyle {
                align: Some("center".into()),
                ..CellStyle::default()
            }),
        )
        .unwrap();
        app.merge(0, Pos::new(4, 0), Pos::new(4, 2)).unwrap();
        let ops = drawn(&app);
        let texts = texts(&ops);
        assert!(!texts.iter().any(|(t, ..)| *t == "under"), "{texts:?}");
        let (_, x, _) = *texts.iter().find(|(t, ..)| *t == "Title").unwrap();
        assert_eq!(
            x,
            (3.0 * geom::COL_W - 5.0) / 2.0,
            "centred on three columns"
        );
        let y = 4.0 * geom::ROW_H;
        assert!(
            ops.iter().any(|op| matches!(op, Op::Fill { rect, color }
                if *color == Palette::LIGHT.page
                    && rect.x == 0.0
                    && rect.y == y
                    && rect.w == 3.0 * geom::COL_W - HAIR)),
            "the inside of the merge is painted over its grid lines"
        );
    }

    /// A checkbox is a box in its cell, and a ticked one is filled and checked.
    #[test]
    fn a_checkbox_is_drawn_ticked_by_its_linked_cell() {
        let app = App::new();
        app.set_checkbox(
            0,
            Pos::new(1, 0),
            Some(grind_sheet::Checkbox {
                link: Some(grind_sheet::Link {
                    sheet: None,
                    pos: Pos::new(1, 2),
                }),
                ..Default::default()
            }),
        )
        .unwrap();
        let ticks = |ops: &[Op]| {
            ops.iter()
                .filter(|op| matches!(op, Op::Path { .. }))
                .count()
        };
        assert_eq!(ticks(&drawn(&app)), 0);
        app.toggle_checkbox(0, Pos::new(1, 0)).unwrap();
        let ops = drawn(&app);
        assert_eq!(ticks(&ops), 1);
        let b = checkbox_box(Grid::of(&app, 0).cell(1, 0));
        assert!(ops.iter().any(|op| matches!(op, Op::Fill { rect, color }
            if *color == Palette::LIGHT.accent && rect.x == b.x + 1.0)));
    }

    #[test]
    fn text_sits_at_the_bottom_of_its_row_unless_the_cell_says() {
        let app = sheet();
        let ops = drawn(&app);
        let (_, _, top) = *texts(&ops).iter().find(|(t, ..)| *t == "Rent").unwrap();
        assert_eq!(top, geom::ROW_H - PAD_Y - 1.0, "Fixed is one unit tall");
        app.set_style(
            0,
            Pos::new(0, 0),
            Pos::new(0, 0),
            Some(CellStyle {
                vertical_align: Some("top".into()),
                ..CellStyle::default()
            }),
        )
        .unwrap();
        let (_, _, top) = *texts(&drawn(&app))
            .iter()
            .find(|(t, ..)| *t == "Rent")
            .unwrap();
        assert_eq!(top, PAD_Y);
    }

    /// A number that does not fit is `###`, never part of itself; text is only clipped.
    #[test]
    fn a_number_too_wide_for_its_column_is_hashes() {
        let app = sheet();
        app.set_col_width(0, 1..2, Some("0.05in".into())).unwrap();
        app.set_col_width(0, 0..1, Some("0.05in".into())).unwrap();
        let ops = drawn(&app);
        let texts = texts(&ops);
        // 0.05in is 3.6pt, snapped to a whole point.
        let room = 4.0 - 2.0 * MIN_PAD_X;
        assert!(
            texts
                .iter()
                .any(|(t, ..)| *t == numfmt::overflow(room, 1.0)),
            "{texts:?}"
        );
        assert!(
            !texts.iter().any(|(t, ..)| *t == "1250"),
            "never a piece of it"
        );
        assert!(
            texts.iter().any(|(t, ..)| *t == "Rent"),
            "text keeps its words"
        );
    }

    #[test]
    fn turned_text_is_one_turned_op_about_the_cells_middle() {
        let app = sheet();
        let up = grind_sheet::format::rotated(&CellStyle::default(), Some(90));
        app.set_style(0, Pos::new(0, 0), Pos::new(0, 0), up)
            .unwrap();
        let ops = drawn(&app);
        assert!(ops.iter().any(|op| matches!(
            op,
            Op::Turned { text, degrees, .. } if text == "Rent" && *degrees == 90.0
        )));
        assert!(!texts(&ops).iter().any(|(t, ..)| *t == "Rent"));
    }

    #[test]
    fn a_documents_fill_is_drawn_and_its_ink_reads_on_it() {
        let app = sheet();
        app.set_style(
            0,
            Pos::new(0, 0),
            Pos::new(0, 0),
            Some(CellStyle {
                background: Some("#001f3f".into()),
                ..CellStyle::default()
            }),
        )
        .unwrap();
        let ops = drawn(&app);
        assert!(ops.iter().any(|op| matches!(
            op,
            Op::Fill { color: (0x00, 0x1f, 0x3f), rect } if rect.x == 0.0 && rect.y == 0.0
        )));
        let ink = ops.iter().find_map(|op| match op {
            Op::Text { text, color, .. } if text == "Rent" => Some(*color),
            _ => None,
        });
        assert_eq!(ink, Some((0xff, 0xff, 0xff)), "automatic: white on navy");
    }

    /// A hidden row draws nothing and has no line of its own.
    #[test]
    fn a_hidden_row_closes_up() {
        let app = sheet();
        app.set_row_hidden(0, 1..2, true).unwrap();
        let ops = drawn(&app);
        assert!(
            !texts(&ops).iter().any(|(t, ..)| *t == "2500"),
            "row 2 is hidden"
        );
        let (_, _, top) = *texts(&ops).iter().find(|(t, ..)| *t == "TRUE").unwrap();
        assert_eq!(
            top,
            geom::ROW_H + geom::ROW_H - PAD_Y - 1.0,
            "row 3 moved up"
        );
    }

    #[test]
    fn the_fill_handle_is_on_the_selections_last_corner() {
        let grid = Grid::of(&sheet(), 0);
        let selection = Selection {
            anchor: Pos::new(0, 0),
            active: Pos::new(1, 1),
        };
        let corner = grid.cell(1, 1);
        assert!(on_fill_handle(
            &grid,
            selection,
            corner.right(),
            corner.bottom()
        ));
        assert!(on_fill_handle(
            &grid,
            selection,
            corner.right() - 4.0,
            corner.bottom() + 4.0
        ));
        assert!(!on_fill_handle(
            &grid,
            selection,
            corner.x + 2.0,
            corner.y + 2.0
        ));
    }

    #[test]
    fn the_headers_are_labelled_and_centred_on_their_tracks() {
        let grid = Grid::of(&sheet(), 0);
        let ops = column_header(&grid, 0.0, 2.0 * geom::COL_W, Selection::default(), &LOOK);
        let labels: Vec<&str> = texts(&ops).iter().map(|(t, ..)| *t).collect();
        assert_eq!(labels, ["A", "B"]);
        let ops = row_header(&grid, 0.0, 2.0 * geom::ROW_H, Selection::default(), &LOOK);
        let labels: Vec<&str> = texts(&ops).iter().map(|(t, ..)| *t).collect();
        assert_eq!(labels, ["1", "2"]);
    }

    /// The frame puts the cells under and beside the two bands, and nothing of the cells spills
    /// into them.
    #[test]
    fn a_frozen_cell_is_drawn_where_it_is_however_far_the_frame_scrolled() {
        let app = sheet();
        app.set_frozen(0, 1, 1).unwrap();
        let grid = Grid::of(&app, 0);
        let scrolled = frame(
            &app,
            0,
            &grid,
            (400.0, 300.0),
            (3.0 * geom::COL_W, 6.0 * geom::ROW_H),
            Selection::default(),
            &LOOK,
        );
        let (_, x, top) = *texts(&scrolled)
            .iter()
            .find(|(t, ..)| *t == "Rent")
            .expect("A1 stays in the frame");
        assert_eq!(x, HEADER_W + PAD_X);
        assert!(top > HEADER_H && top < HEADER_H + geom::ROW_H);
        assert!(
            texts(&scrolled).iter().any(|(t, ..)| *t == "A"),
            "its letter too"
        );
    }

    /// What floats over the cells — a filter's button, a chart — floats over the frozen ones too,
    /// where they are drawn rather than where they would be scrolled to.
    #[test]
    fn a_frozen_piece_draws_what_floats_over_its_cells() {
        let app = sheet();
        app.set_frozen(0, 1, 0).unwrap();
        let grid = Grid::of(&app, 0);
        let marker: Rgb = (1, 2, 3);
        let over = |view: &Rect| {
            let a1 = grid.cell(0, 0);
            if a1.intersection(view).is_empty() {
                return Vec::new();
            }
            vec![Op::Fill {
                rect: a1,
                color: marker,
            }]
        };
        let ops = frozen(
            &app,
            0,
            &grid,
            (400.0, 300.0),
            (0.0, 6.0 * geom::ROW_H),
            Selection::default(),
            &LOOK,
            &over,
        );
        let drawn = ops
            .iter()
            .find_map(|op| match op {
                Op::Fill { rect, color } if *color == marker => Some(*rect),
                _ => None,
            })
            .expect("the frozen row's overlay is drawn");
        assert_eq!(drawn.y, HEADER_H, "at the frozen row, not scrolled away");
    }

    #[test]
    fn a_frame_places_the_cells_inside_the_headers() {
        let app = sheet();
        let grid = Grid::of(&app, 0);
        let ops = frame(
            &app,
            0,
            &grid,
            (400.0, 300.0),
            (0.0, 0.0),
            Selection::default(),
            &LOOK,
        );
        let (_, x, top) = *texts(&ops).iter().find(|(t, ..)| *t == "Rent").unwrap();
        assert_eq!(x, HEADER_W + PAD_X);
        assert!(top > HEADER_H);
        for op in &ops {
            if let Op::Text { text, clip, .. } = op
                && text == "Rent"
            {
                assert!(clip.x >= HEADER_W && clip.y >= HEADER_H, "{clip:?}");
            }
        }
        // Scrolled one column right, B is where A was.
        let ops = frame(
            &app,
            0,
            &grid,
            (400.0, 300.0),
            (geom::COL_W, 0.0),
            Selection::default(),
            &LOOK,
        );
        assert!(
            !texts(&ops).iter().any(|(t, ..)| *t == "Rent"),
            "off screen"
        );
        let labels: Vec<&str> = texts(&ops).iter().map(|(t, ..)| *t).collect();
        assert!(
            labels.contains(&"B") && !labels.contains(&"A"),
            "{labels:?}"
        );
    }

    /// One cell has an outline and no wash; a range is washed everywhere but its active cell.
    #[test]
    fn a_selection_is_washed_but_for_its_active_cell_and_outlined() {
        let app = sheet();
        assert!(washes(&drawn(&app)).is_empty(), "a single cell has no wash");
        let outline = |ops: &[Op]| {
            ops.iter()
                .filter(
                    |op| matches!(op, Op::Fill { color, .. } if *color == Palette::LIGHT.accent),
                )
                .count()
        };
        assert_eq!(outline(&drawn(&app)), 5, "four sides and the fill handle");

        // B2:C3, with the cursor in B2.
        let range = Selection {
            anchor: Pos::new(2, 2),
            active: Pos::new(1, 1),
        };
        let ops = drawn_with(&app, range);
        let washed = washes(&ops);
        let area: f64 = washed.iter().map(|rect| rect.w * rect.h).sum();
        let cell = geom::COL_W * geom::ROW_H;
        assert!(
            (area - 3.0 * cell).abs() < 1e-9,
            "three of the four cells: {washed:?}"
        );
        let active = Grid::of(&app, 0).cell(1, 1);
        for rect in &washed {
            assert!(
                rect.intersection(&active).is_empty(),
                "the active cell is left out"
            );
        }
        // The wash is under the text, and the outline over it.
        let first_text = ops
            .iter()
            .position(|op| matches!(op, Op::Text { .. }))
            .unwrap();
        let last_wash = ops
            .iter()
            .rposition(|op| matches!(op, Op::Wash { .. }))
            .unwrap();
        assert!(last_wash < first_text);
        assert_matches!(ops.last(), Some(Op::Fill { color, .. }) if *color == Palette::LIGHT.accent
        );
    }

    /// A whole column is a million rows, and the outline stops where the grid does.
    #[test]
    fn a_whole_column_is_outlined_as_far_as_the_grid_goes() {
        let app = sheet();
        let grid = Grid::of(&app, 0);
        let rect = selection_rect(&grid, Selection::whole_col(1));
        assert_eq!(rect.y, 0.0);
        assert_eq!(rect.bottom(), grid.size().1);
    }

    /// The selection's tracks are tinted in the header bands.
    #[test]
    fn the_headers_tint_the_selections_tracks() {
        let grid = Grid::of(&sheet(), 0);
        let range = Selection {
            anchor: Pos::new(0, 1),
            active: Pos::new(1, 2),
        };
        let columns = column_header(&grid, 0.0, 4.0 * geom::COL_W, range, &LOOK);
        let tinted: Vec<f64> = washes(&columns).iter().map(|rect| rect.x).collect();
        assert_eq!(tinted, [geom::COL_W, 2.0 * geom::COL_W], "B and C");
        let rows = row_header(&grid, 0.0, 4.0 * geom::ROW_H, range, &LOOK);
        assert_eq!(washes(&rows).len(), 2, "rows 1 and 2");
    }

    #[test]
    fn a_line_break_in_a_cell_is_a_space_on_one_line() {
        assert_eq!(one_line("rent\nincrease"), "rent increase");
    }

    /// View ▸ Cell Roles: a marker in the role's colour at the cell's leading edge, and the
    /// cell's own text moved clear of it; with the overlay off, neither.
    #[test]
    fn a_role_marker_takes_its_margin_and_the_text_moves_over() {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "Rent", RecalcMode::Document)
            .unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        let plain_ops = cells(&app, 0, &grid, view, Selection::default(), &LOOK);
        let plain = texts(&plain_ops);
        let roles = Look {
            overlays: Overlays::ROLES,
            ..LOOK
        };
        let marked_ops = cells(&app, 0, &grid, view, Selection::default(), &roles);
        let marked = texts(&marked_ops);
        let label = CellRole::Label.marker();
        assert!(plain.iter().all(|(text, ..)| *text != label));
        let at = |texts: &[(&str, f64, f64)], what: &str| {
            texts
                .iter()
                .find(|(text, ..)| *text == what)
                .map(|(_, x, _)| *x)
        };
        assert!(at(&marked, label).is_some(), "{marked:?}");
        assert_eq!(
            at(&marked, "Rent").unwrap() - at(&plain, "Rent").unwrap(),
            MARKER_W
        );
    }

    #[test]
    fn a_defined_name_is_outlined_only_when_asked() {
        let app = App::new();
        app.enter(0, Pos::new(1, 1), "5", RecalcMode::Document)
            .unwrap();
        app.set_name("rate", "[$Sheet1.$B$2]").unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        let muted = color::mix(Palette::LIGHT.ink, Palette::LIGHT.page, 0.55);
        let count = |look: &Look| {
            cells(&app, 0, &grid, view, Selection::default(), look)
                .iter()
                .filter(|op| matches!(op, Op::Fill { color, .. } if *color == muted))
                .count()
        };
        assert_eq!(count(&LOOK), 0);
        let names = Look {
            overlays: Overlays::NAMES,
            ..LOOK
        };
        assert_eq!(count(&names), 4, "four edges round B2");
    }

    #[test]
    fn a_trace_outlines_what_it_reads_solid_and_what_reads_it_dashed() {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "5", RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(1, 1), "=[.A1]*2", RecalcMode::Document)
            .unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        let away = Selection {
            anchor: Pos::new(5, 5),
            active: Pos::new(5, 5),
        };
        let inside = |cell: Rect, look: &Look| {
            cells(&app, 0, &grid, view, away, look)
                .iter()
                .filter(|op| {
                    matches!(op, Op::Fill { rect, color } if *color == Palette::LIGHT.accent
                        && rect.x >= cell.x && rect.right() <= cell.right()
                        && rect.y >= cell.y && rect.bottom() <= cell.bottom())
                })
                .count()
        };
        let (a1, b2) = (grid.cell(0, 0), grid.cell(1, 1));
        assert_eq!(inside(a1, &LOOK), 0);
        let of_b2 = app.dependencies(0, Pos::new(1, 1), 3).unwrap().marks(0);
        let traced = Look {
            trace: &of_b2,
            ..LOOK
        };
        assert_eq!(inside(a1, &traced), 4, "A1 is read: four solid edges");
        let of_a1 = app.dependencies(0, Pos::new(0, 0), 3).unwrap().marks(0);
        let traced = Look {
            trace: &of_a1,
            ..LOOK
        };
        assert!(inside(b2, &traced) > 4, "B2 reads it: dashed edges");
    }

    /// A number stored as text among numbers gets a filled triangle in its top-left corner, and
    /// only when the findings are asked for.
    #[test]
    fn a_cell_with_a_finding_is_marked_only_when_asked() {
        let app = App::new();
        for row in 0..3 {
            app.enter(0, Pos::new(row, 0), "100", RecalcMode::Document)
                .unwrap();
        }
        app.enter(0, Pos::new(3, 0), "'1,5", RecalcMode::Document)
            .unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        let corners = |look: &Look| -> Vec<(f64, f64)> {
            cells(&app, 0, &grid, view, Selection::default(), look)
                .into_iter()
                .filter_map(|op| match op {
                    Op::Path {
                        points,
                        fill: Some(_),
                        ..
                    } if points.len() == 3 => Some(points[0]),
                    _ => None,
                })
                .collect()
        };
        assert_eq!(corners(&LOOK), Vec::<(f64, f64)>::new());
        let findings = Look {
            overlays: Overlays::FINDINGS,
            ..LOOK
        };
        let cell = grid.cell(3, 0);
        assert_eq!(corners(&findings), [(cell.x, cell.y)]);
    }

    /// A cell with a comment gets a filled triangle in its top-right corner, a merge at its own.
    #[test]
    fn a_comment_is_marked_at_the_far_corner_of_its_cell_or_merge() {
        let app = App::new();
        for pos in [Pos::new(0, 0), Pos::new(2, 0)] {
            let comment = grind_sheet::Comment {
                text: "check".to_owned(),
                ..Default::default()
            };
            app.set_comment(0, pos, Some(comment)).unwrap();
        }
        app.merge(0, Pos::new(2, 0), Pos::new(3, 1)).unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        let corners: Vec<(f64, f64)> = cells(&app, 0, &grid, view, Selection::default(), &LOOK)
            .into_iter()
            .filter_map(|op| match op {
                Op::Path {
                    points,
                    fill: Some(_),
                    ..
                } if points.len() == 3 => Some(points[1]),
                _ => None,
            })
            .collect();
        let (one, far) = (grid.cell(0, 0), grid.cell(2, 1));
        assert_eq!(corners, [(one.right(), one.y), (far.right(), far.y)]);
    }

    #[test]
    fn every_drawn_role_has_a_colour_in_both_appearances() {
        for palette in [Palette::LIGHT, Palette::DARK] {
            for role in CellRole::ALL {
                assert_eq!(
                    role_color(role, &palette).is_none(),
                    role == CellRole::Empty,
                    "{role:?}"
                );
            }
        }
    }

    /// Wrap Text draws a long label as lines inside its cell, each where the breaker put it.
    #[test]
    fn a_wrapping_cell_is_drawn_as_lines() {
        let app = App::new();
        app.enter(
            0,
            Pos::new(0, 0),
            "the quick brown fox jumps",
            RecalcMode::Document,
        )
        .unwrap();
        let wrap = grind_sheet::style::CellStyle {
            wrap: Some("wrap".into()),
            ..Default::default()
        };
        app.set_style(0, Pos::new(0, 0), Pos::new(0, 0), Some(wrap))
            .unwrap();
        app.set_row_height(0, 0..1, Some("2in".into())).unwrap();
        // About ten `Fixed` characters of room.
        app.set_col_width(0, 0..1, Some("0.25in".into())).unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 300.0);
        let ops = cells(&app, 0, &grid, view, Selection::default(), &LOOK);
        let lines: Vec<(&str, f64, f64)> = texts(&ops);
        assert!(lines.len() > 1, "{lines:?}");
        assert!(
            lines.array_windows().all(|[prev, next]| prev.2 < next.2),
            "down the cell"
        );
        let joined: Vec<&str> = lines.iter().map(|(text, ..)| *text).collect();
        assert_eq!(joined.join(" "), "the quick brown fox jumps");
    }

    #[test]
    fn a_border_is_centred_on_its_grid_line_and_double_is_two() {
        let cell = Rect::new(10.0, 20.0, 50.0, 18.0);
        let mut style = CellStyle::default();
        style.borders[1] = Some("2pt solid #ff0000".into());
        style.borders[3] = Some("0.06pt solid #000000".into());
        style.borders[0] = Some("none".into());
        style.borders[2] = Some("garbage".into());
        let ops = borders(cell, &style, &Palette::LIGHT, 0.5);
        assert_eq!(
            ops,
            [
                Op::Fill {
                    rect: Rect::new(60.0 - 0.25 - 1.0, 20.0, 2.0, 18.0),
                    color: (0xff, 0, 0),
                },
                Op::Fill {
                    rect: Rect::new(10.0, 38.0 - 0.25 - 0.25, 50.0, 0.5),
                    color: (0, 0, 0),
                },
            ],
            "the right edge 2pt wide, the bottom no thinner than a device pixel"
        );
        style.borders = [None, None, Some("3pt double #000000".into()), None];
        assert_eq!(borders(cell, &style, &Palette::LIGHT, 0.5).len(), 2);
    }

    #[test]
    fn with_formulas_shown_a_formula_cell_shows_its_formula() {
        let app = App::new();
        app.enter(0, Pos::new(0, 0), "2", RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(0, 1), "=[.A1]*3", RecalcMode::Document)
            .unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 500.0, 200.0);
        let shown = |look: &Look| {
            texts(&cells(&app, 0, &grid, view, Selection::default(), look))
                .into_iter()
                .map(|(text, ..)| text.to_owned())
                .collect::<Vec<_>>()
        };
        assert_eq!(shown(&LOOK), ["2", "6"]);
        let formulas = Look {
            formulas: true,
            ..LOOK
        };
        assert_eq!(
            shown(&formulas),
            ["2", "=A1*3"],
            "a plain value is still itself"
        );
    }

    #[test]
    fn a_long_label_runs_on_over_empty_cells_and_stops_at_a_full_one() {
        let app = App::new();
        // 75 characters, wider than a 72-point column and narrower than two.
        let long = "a label wider than one column of the sheet, at a unit a character in Fixed";
        app.enter(0, Pos::new(0, 0), long, RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(1, 0), long, RecalcMode::Document)
            .unwrap();
        app.enter(0, Pos::new(1, 2), "x", RecalcMode::Document)
            .unwrap();
        app.enter(
            0,
            Pos::new(2, 0),
            "123456789012345678901234567890",
            RecalcMode::Document,
        )
        .unwrap();
        let grid = Grid::of(&app, 0);
        let view = Rect::new(0.0, 0.0, 1000.0, 200.0);
        let ops = cells(&app, 0, &grid, view, Selection::default(), &LOOK);
        let clip_of = |row: u32| {
            ops.iter()
                .find_map(|op| match op {
                    Op::Text { top, clip, .. }
                        if *top > grid.cell(row, 0).y && *top < grid.cell(row, 0).bottom() =>
                    {
                        Some(*clip)
                    }
                    _ => None,
                })
                .unwrap()
        };
        let a1 = clip_of(0);
        assert!(a1.w > grid.cell(0, 0).w, "spills right: {a1:?}");
        let a2 = clip_of(1);
        assert_eq!(
            a2.right(),
            grid.cell(1, 1).right(),
            "stops before C2, which holds x"
        );
        assert_eq!(clip_of(2), grid.cell(2, 0), "a number never spills");
    }
}
