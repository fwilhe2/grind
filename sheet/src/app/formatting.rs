// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later
//! How cells and tracks look: number formats, cell styles, column widths, row heights, and
//! hidden tracks.

use grind_core::tr;
use grind_core::tr_n;
use std::ops::RangeInclusive;
use std::sync::Arc;

use crate::{
    Action, App, CellValue, Error, MAX_EDITED_CELLS, MAX_TRACK_RUN, Pos, Range, RecalcMode, Result,
    State, apply_batch, at_most, commit, fit, locale, locale_fix, numfmt, style,
};

impl App {
    /// Spell every number one way, as one undo step: the document's locale set to `to` when
    /// given, every format whose own locale spells numbers differently given the document's, and
    /// every text cell `number-as-text` reports made the number it is. Ambiguous text is listed,
    /// never guessed.
    ///
    /// # Errors
    /// Only what recalculating can return.
    pub fn normalize_locale(
        &self,
        to: Option<Option<locale::Locale>>,
        recalc: RecalcMode,
    ) -> Result<locale_fix::Normalized> {
        let done = self.normalize(to, recalc)?;
        if done.changed {
            self.offer_undo(done.sentence(self.locale().as_ref()));
        }
        Ok(done)
    }

    fn normalize(
        &self,
        to: Option<Option<locale::Locale>>,
        recalc: RecalcMode,
    ) -> Result<locale_fix::Normalized> {
        self.mutate(|state| {
            let doc = &state.doc;
            let locale = to.clone().unwrap_or_else(|| doc.locale.clone());
            let mut edits = Vec::new();
            if locale != doc.locale {
                edits.push(Action::SetLocale {
                    locale: locale.clone(),
                });
            }
            let mut done = locale_fix::Normalized::default();
            for (index, sheet) in doc.sheets.iter().enumerate() {
                for (pos, format) in sheet.formats() {
                    if locale_fix::foreign_to(format, locale.as_ref(), doc.null_date).is_some() {
                        let format = format.clone().in_locale(locale.clone());
                        edits.push(Action::SetFormat {
                            sheet: index,
                            pos,
                            format: Some(Arc::new(format)),
                        });
                        done.formats += 1;
                    }
                }
                for found in crate::lint::misplaced(sheet, locale.as_ref()) {
                    if let locale_fix::Spelled::Ambiguous(_) = found.spelled {
                        let at = crate::a1::format(Some(&sheet.name), found.pos);
                        done.ambiguous.push(at);
                        continue;
                    }
                    edits.push(Action::SetFormula {
                        sheet: index,
                        pos: found.pos,
                        formula: None,
                        value: CellValue::Number(found.value),
                    });
                    done.converted += 1;
                }
            }
            if edits.is_empty() {
                return Ok(done);
            }
            done.changed = true;
            done.recalc = commit(state, 0, edits, recalc)?;
            Ok(done)
        })
    }

    /// Set — or with `None`, clear — the number format of every cell in a rectangle, as one undo
    /// step. Returns how many cells were touched.
    ///
    /// Bounded by [`crate::MAX_EDITED_CELLS`]: a format costs an entry per cell, so `A1:Z1000000` is
    /// refused. A whole column (`A:A`) is resolved against the used extent by the caller first.
    pub fn set_format(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        format: Option<numfmt::Format>,
    ) -> Result<usize> {
        self.set_format_on(sheet, Self::rectangle(start, end)?, format)
    }

    /// [`App::set_format`] over these cells.
    pub(super) fn set_format_on(
        &self,
        sheet: usize,
        cells: impl Iterator<Item = Pos>,
        format: Option<numfmt::Format>,
    ) -> Result<usize> {
        let format = format.map(Arc::new);
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            // A cell that already has the format is left out, so re-applying one pushes no empty
            // undo entry.
            let updates = cells
                .filter(|pos| {
                    state.doc.sheet(sheet).and_then(|s| s.format(*pos)) != format.as_deref()
                })
                .map(|pos| Action::SetFormat {
                    sheet,
                    pos,
                    format: format.clone(),
                })
                .collect::<Vec<_>>();
            self::apply_batch(state, sheet, updates)
        })
    }

    /// Set — or with `None`, clear — the styling of every cell in a rectangle, as
    /// [`App::set_format`] does. It replaces rather than merges: "bold as well" reads the style
    /// first ([`App::style_at`]).
    pub fn set_style(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        style: Option<style::CellStyle>,
    ) -> Result<usize> {
        self.set_style_on(sheet, Self::rectangle(start, end)?, style)
    }

    /// [`App::set_style`] over these cells.
    pub(super) fn set_style_on(
        &self,
        sheet: usize,
        cells: impl Iterator<Item = Pos>,
        style: Option<style::CellStyle>,
    ) -> Result<usize> {
        // A style that sets nothing is no style, so both spellings of "plain" give the same
        // document.
        let style = style.filter(|s| !s.is_plain()).map(Arc::new);
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let updates = cells
                .filter(|pos| {
                    state.doc.sheet(sheet).and_then(|s| s.style(*pos)) != style.as_deref()
                })
                .map(|pos| Action::SetStyle {
                    sheet,
                    pos,
                    style: style.clone(),
                })
                .collect::<Vec<_>>();
            self::apply_batch(state, sheet, updates)
        })
    }

    /// *Clone Formatting*: each cell of `target` takes the cell style and number format of the
    /// cell of `source` at the same offset, the source repeated across a larger target; a one-cell
    /// target takes the source's size from there. Values, formulas and every other cell stay as
    /// they are. Each is a `(sheet, start, end)`; one undo step, bounded by
    /// [`crate::MAX_EDITED_CELLS`]. Returns how many cells changed.
    pub fn clone_formatting(
        &self,
        (from, source_start, source_end): (usize, Pos, Pos),
        (to, start, end): (usize, Pos, Pos),
    ) -> Result<usize> {
        let height = source_end.row.saturating_sub(source_start.row) + 1;
        let width = source_end.col.saturating_sub(source_start.col) + 1;
        let end = if start == end {
            Pos::new(
                start.row.saturating_add(height - 1),
                start.col.saturating_add(width - 1),
            )
        } else {
            end
        };
        // For the size check, before a row is listed.
        let _bounded = Self::rectangle(start, end)?;
        let lines: Vec<u32> = (start.row..=end.row).collect();
        self.clone_on(
            (
                from,
                &|nth| source_start.row + nth % height,
                source_start.col,
                width,
            ),
            (to, &lines, start.col..=end.col),
        )
    }

    /// [`App::clone_formatting`] onto the columns `cols` of the rows `lines`. The source is its
    /// sheet, which row the nth line takes, its first column and its width.
    pub(super) fn clone_on(
        &self,
        (from, row_for, first_col, width): (usize, &dyn Fn(u32) -> u32, u32, u32),
        (to, lines, cols): (usize, &[u32], RangeInclusive<u32>),
    ) -> Result<usize> {
        let count = u64::from(cols.end().saturating_sub(*cols.start())) + 1;
        at_most(count * lines.len() as u64, MAX_EDITED_CELLS)?;
        let cells = (0u32..)
            .zip(lines)
            .flat_map(|(nth, line)| cols.clone().map(move |col| (nth, Pos::new(*line, col))));
        self.mutate(|state| {
            let source = state.doc.sheet(from).ok_or(Error::NoSuchSheet(from))?;
            let target = state.doc.sheet(to).ok_or(Error::NoSuchSheet(to))?;
            let mut updates = Vec::new();
            let mut changed = 0;
            for (nth, pos) in cells {
                let at = Pos::new(row_for(nth), first_col + (pos.col - cols.start()) % width);
                let (style, format) = (source.style(at), source.format(at));
                let before = updates.len();
                if target.style(pos) != style {
                    updates.push(Action::SetStyle {
                        sheet: to,
                        pos,
                        style: source.style_shared(at),
                    });
                }
                if target.format(pos) != format {
                    updates.push(Action::SetFormat {
                        sheet: to,
                        pos,
                        format: source.format_shared(at),
                    });
                }
                changed += usize::from(updates.len() > before);
            }
            self::apply_batch(state, to, updates)?;
            Ok(changed)
        })
    }

    /// Set — or with `None`, clear — the width of a run of columns (§5.4), as one undo step,
    /// bounded by [`MAX_TRACK_RUN`]. The width is an ODF length (`"2.5cm"`, `"64pt"`), checked
    /// here: an unparseable one would be a column no renderer draws. `style::mm_length` spells a
    /// measured one.
    pub fn set_col_width(
        &self,
        sheet: usize,
        cols: Range<u32>,
        width: Option<String>,
    ) -> Result<usize> {
        let width = Self::track_size(cols.len() as u64, width)?;
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let updates = cols
                .filter(|col| {
                    state.doc.sheet(sheet).and_then(|s| s.col_width(*col)) != width.as_deref()
                })
                .map(|col| Action::SetColWidth {
                    sheet,
                    col,
                    width: width.clone(),
                })
                .collect::<Vec<_>>();
            self::apply_batch(state, sheet, updates)
        })
    }

    /// The row twin of [`App::set_col_width`], in every respect.
    pub fn set_row_height(
        &self,
        sheet: usize,
        rows: Range<u32>,
        height: Option<String>,
    ) -> Result<usize> {
        let height = Self::track_size(rows.len() as u64, height)?;
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let updates = rows
                .filter(|row| {
                    state.doc.sheet(sheet).and_then(|s| s.row_height(*row)) != height.as_deref()
                })
                .map(|row| Action::SetRowHeight {
                    sheet,
                    row,
                    height: height.clone(),
                    measured: false,
                })
                .collect::<Vec<_>>();
            self::apply_batch(state, sheet, updates)
        })
    }

    /// Fit tracks to their content, as one undo step: each column of the plan set to its width
    /// (`None` for the default), and each of its rows that has a height of its own given it back.
    /// [`fit::plan`] makes one, measured in the caller's own font.
    pub fn fit(&self, sheet: usize, plan: fit::Plan) -> Result<usize> {
        let fitted = self.fit_tracks(sheet, plan)?;
        if fitted > 0 {
            self.offer_undo(tr_n!(
                "Fitted {count} row or column to its content",
                "Fitted {count} rows and columns to their content",
                fitted
            ));
        }
        Ok(fitted)
    }

    fn fit_tracks(&self, sheet: usize, plan: fit::Plan) -> Result<usize> {
        let fit::Plan { widths, rows } = plan;
        at_most(widths.len().max(rows.len()) as u64, MAX_TRACK_RUN.into())?;
        let widths = widths
            .into_iter()
            .map(|(col, width)| Ok((col, Self::track_size(1, width)?)))
            .collect::<Result<Vec<_>>>()?;
        self.mutate(|state| {
            let Some(s) = state.doc.sheet(sheet) else {
                return Err(Error::NoSuchSheet(sheet));
            };
            let mut updates = widths
                .into_iter()
                .filter(|(col, width)| s.col_width(*col) != width.as_deref())
                .map(|(col, width)| Action::SetColWidth { sheet, col, width })
                .collect::<Vec<_>>();
            updates.extend(
                rows.into_iter()
                    .filter(|row| s.row_height(*row).is_some())
                    .map(|row| Action::SetRowHeight {
                        sheet,
                        row,
                        height: None,
                        measured: false,
                    }),
            );
            self::apply_batch(state, sheet, updates)
        })
    }

    /// Hide — or with `hidden: false`, show — a run of columns by hand
    /// (`table:visibility="collapse"`), as one undo step bounded by [`MAX_TRACK_RUN`].
    pub fn set_col_hidden(&self, sheet: usize, cols: Range<u32>, hidden: bool) -> Result<usize> {
        at_most(cols.len() as u64, MAX_TRACK_RUN.into())?;
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let updates = cols
                .filter(|col| {
                    state
                        .doc
                        .sheet(sheet)
                        .is_some_and(|s| s.col_hidden(*col) != hidden)
                })
                .map(|col| Action::SetColHidden { sheet, col, hidden })
                .collect::<Vec<_>>();
            self::apply_batch(state, sheet, updates)
        })
    }

    /// The row twin of [`App::set_col_hidden`].
    pub fn set_row_hidden(&self, sheet: usize, rows: Range<u32>, hidden: bool) -> Result<usize> {
        at_most(rows.len() as u64, MAX_TRACK_RUN.into())?;
        self.mutate(|state| {
            if state.doc.sheet(sheet).is_none() {
                return Err(Error::NoSuchSheet(sheet));
            }
            let updates = rows
                .filter(|row| {
                    state
                        .doc
                        .sheet(sheet)
                        .is_some_and(|s| s.row_manually_hidden(*row) != hidden)
                })
                .map(|row| Action::SetRowHidden { sheet, row, hidden })
                .collect::<Vec<_>>();
            self::apply_batch(state, sheet, updates)
        })
    }

    /// Every column hidden by hand, in order.
    pub fn hidden_cols(&self, sheet: usize) -> Result<Vec<u32>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.hidden_cols().collect())
    }

    /// Every row hidden by hand — unlike [`App::hidden_rows`], which is what the filter hides.
    pub fn manually_hidden_rows(&self, sheet: usize) -> Result<Vec<u32>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(s.manually_hidden_rows().collect())
    }

    /// A track size as it will be stored: bounded, and a length something can measure.
    fn track_size(tracks: u64, size: Option<String>) -> Result<Option<String>> {
        at_most(tracks, MAX_TRACK_RUN.into())?;
        match size {
            Some(size) => match style::length_mm(&size) {
                Some(mm) if mm > 0.0 => Ok(Some(size)),
                _ => Err(Error::Formula(tr!(
                    "not a positive ODF length: {size}",
                    size = size
                ))),
            },
            None => Ok(None),
        }
    }

    /// Show `plan` on `sheet` without writing it: a view, as a fit on opening is
    /// (`doc/fit.md`). Not an edit, so no undo step and no notification — the caller redraws.
    /// It lasts until [`App::hide_fit`], [`App::keep_fit`] or any change to a sheet's tracks.
    pub fn show_fit(&self, sheet: usize, plan: fit::Plan) -> Result<()> {
        let mut state = self.state.write().unwrap();
        if state.doc.sheet(sheet).is_none() {
            return Err(Error::NoSuchSheet(sheet));
        }
        let at = state.doc.edits.tracks;
        state.shown_fits.insert(sheet, (plan, at));
        Ok(())
    }

    /// Whether a fit [`App::show_fit`] showed on `sheet` still shows.
    #[must_use]
    pub fn shows_fit(&self, sheet: usize) -> bool {
        Self::shown_fit(&self.state.read().unwrap(), sheet).is_some()
    }

    /// Go back to the document's own sizes on `sheet`. Like [`App::show_fit`], no notification.
    pub fn hide_fit(&self, sheet: usize) {
        self.state.write().unwrap().shown_fits.remove(&sheet);
    }

    /// Write the fit shown on `sheet`, as [`App::fit`] does: one undo step. `Ok(0)` when none
    /// shows.
    pub fn keep_fit(&self, sheet: usize) -> Result<usize> {
        let plan = {
            let mut state = self.state.write().unwrap();
            if Self::shown_fit(&state, sheet).is_none() {
                return Ok(0);
            }
            state.shown_fits.remove(&sheet).map(|(plan, _)| plan)
        };
        plan.map_or(Ok(0), |plan| self.fit(sheet, plan))
    }

    fn shown_fit(state: &State, sheet: usize) -> Option<&fit::Plan> {
        let (plan, at) = state.shown_fits.get(&sheet)?;
        (*at == state.doc.edits.tracks).then_some(plan)
    }

    /// Every sized column of a sheet, in order, for a renderer's prefix sums: offsets count from
    /// column zero, so the whole sheet rather than a viewport. Sparse and capped by
    /// [`MAX_TRACK_RUN`]. A fit [`App::show_fit`] shows is in it.
    pub fn col_widths(&self, sheet: usize) -> Result<Vec<(u32, String)>> {
        let state = self.state.read().unwrap();
        let index = sheet;
        let sheet = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        let mut widths: std::collections::BTreeMap<u32, String> =
            sheet.col_widths().map(|(c, w)| (c, w.to_owned())).collect();
        for (col, width) in Self::shown_fit(&state, index).map_or(&[][..], |p| &p.widths) {
            match width {
                Some(width) => widths.insert(*col, width.clone()),
                None => widths.remove(col),
            };
        }
        Ok(widths.into_iter().collect())
    }

    /// The rows of [`App::row_heights`] whose height measures their content, which a grid lets
    /// them outgrow ([`crate::autoheight::heights`]).
    pub fn measured_rows(&self, sheet: usize) -> Result<std::collections::BTreeSet<u32>> {
        let state = self.state.read().unwrap();
        let fitted = Self::shown_fit(&state, sheet).map_or(&[][..], |p| &p.rows);
        let sheet = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(sheet
            .measured_rows()
            .filter(|row| !fitted.contains(row))
            .collect())
    }

    /// The row twin of [`App::col_widths`].
    pub fn row_heights(&self, sheet: usize) -> Result<Vec<(u32, String)>> {
        let state = self.state.read().unwrap();
        let fitted = Self::shown_fit(&state, sheet).map_or(&[][..], |p| &p.rows);
        let sheet = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        Ok(sheet
            .row_heights()
            .filter(|(row, _)| !fitted.contains(row))
            .map(|(r, h)| (r, h.to_owned()))
            .collect())
    }
}
