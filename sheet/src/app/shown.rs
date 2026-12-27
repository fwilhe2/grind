// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a window does to a selection: the edits of [`App`] on the rows a filter lets show, since
//! nobody chose the others (`doc/sheet-shell.md`, "A selection in a filtered table"). A row
//! hidden by hand is in a selection like any other.

use crate::{App, EnterOutcome, Error, Pos, RecalcMode, Result, numfmt, style::CellStyle};

impl App {
    /// The rows of `first..=last` that the sheet's filter does not hide, in order.
    pub fn shown_rows(&self, sheet: usize, first: u32, last: u32) -> Result<Vec<u32>> {
        let hidden = self.filtered_out(sheet, first, last)?;
        Ok((first..=last)
            .filter(|row| hidden.binary_search(row).is_err())
            .collect())
    }

    /// The rows of `first..=last` that the sheet's filter hides, in order.
    pub(crate) fn filtered_out(&self, sheet: usize, first: u32, last: u32) -> Result<Vec<u32>> {
        let state = self.state.read().unwrap();
        let s = state.doc.sheet(sheet).ok_or(Error::NoSuchSheet(sheet))?;
        let Some(filter) = s.filter() else {
            return Ok(Vec::new());
        };
        let locale = state.doc.locale.as_ref();
        Ok((first.max(filter.start.row)..=last.min(filter.end.row))
            .filter(|row| filter.hides(s, *row, state.doc.null_date, locale))
            .collect())
    }

    /// [`App::clear_range`] on the rows that show.
    pub fn clear_shown(&self, sheet: usize, start: Pos, end: Pos) -> Result<usize> {
        let hidden = self.filtered_out(sheet, start.row, end.row)?;
        self.clear_but(sheet, start, end, &hidden)
    }

    /// [`App::fill`] on the rows that show.
    pub fn fill_shown(
        &self,
        sheet: usize,
        source: Pos,
        start: Pos,
        end: Pos,
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let hidden = self.filtered_out(sheet, start.row, end.row)?;
        let targets = Self::rectangle_but(start, end, &hidden)?.collect();
        self.fill_into(sheet, source, targets, recalc)
    }

    /// [`App::extend`] on the rows that show: a series counts those alone.
    pub fn extend_shown(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        to: Pos,
        recalc: RecalcMode,
    ) -> Result<EnterOutcome> {
        let hidden = self.filtered_out(sheet, start.row.min(to.row), end.row.max(to.row))?;
        self.extend_but(sheet, (start, end), to, &hidden, recalc)
    }

    /// [`App::set_format`] on the rows that show.
    pub fn format_shown(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        format: Option<numfmt::Format>,
    ) -> Result<usize> {
        let hidden = self.filtered_out(sheet, start.row, end.row)?;
        self.set_format_on(sheet, Self::rectangle_but(start, end, &hidden)?, format)
    }

    /// [`App::set_style`] on the rows that show.
    pub fn style_shown(
        &self,
        sheet: usize,
        start: Pos,
        end: Pos,
        style: Option<CellStyle>,
    ) -> Result<usize> {
        let hidden = self.filtered_out(sheet, start.row, end.row)?;
        self.set_style_on(sheet, Self::rectangle_but(start, end, &hidden)?, style)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Filter, clip, summary};

    /// Counterparties beside amounts and a constant, filtered to rows 2, 5 and 6 of 1 to 6.
    fn statements() -> App {
        let app = App::new();
        let rows = [
            "Who\tAmount\tc0",
            "a\t1\tc1",
            "x\t2\tc2",
            "x\t4\tc3",
            "b\t8\tc4",
            "c\t16\tc5",
        ];
        app.enter_range(
            0,
            Pos::new(0, 0),
            &clip::parse_rows(&rows.join("\n")),
            RecalcMode::Document,
        )
        .unwrap();
        let mut filter = Filter::new("f", Pos::new(0, 0), Pos::new(5, 2));
        filter
            .keep
            .insert(0, ["a", "b", "c"].map(str::to_owned).into());
        app.set_filter(0, Some(filter)).unwrap();
        app
    }

    fn column(app: &App, col: u32) -> Vec<String> {
        (0..6)
            .map(|row| app.input_text(0, Pos::new(row, col)).unwrap())
            .collect()
    }

    const TOP: Pos = Pos { row: 1, col: 0 };
    const BOTTOM: Pos = Pos { row: 4, col: 2 };

    #[test]
    fn a_copy_leaves_out_the_rows_a_filter_hides() {
        let app = statements();
        assert_eq!(
            clip::rect_text(&app, 0, TOP, BOTTOM, App::input_text, "\n"),
            "a\t1\tc1\nb\t8\tc4"
        );
        let html = clip::rect_html(&app, 0, TOP, BOTTOM);
        assert_eq!(
            grind_core::table_from_html(&html).unwrap(),
            [["a", "1", "c1"], ["b", "8", "c4"]]
        );
        // The heading is never hidden; a row hidden by hand is copied.
        assert_eq!(app.shown_rows(0, 0, 9).unwrap(), [0, 1, 4, 5, 6, 7, 8, 9]);
        app.set_row_hidden(0, 1..2, true).unwrap();
        assert_eq!(app.shown_rows(0, 0, 4).unwrap(), [0, 1, 4]);
        assert_eq!(app.shown_rows(0, 2, 3).unwrap(), [0; 0]);
        app.set_filter(0, None).unwrap();
        assert_eq!(app.shown_rows(0, 1, 3).unwrap(), [1, 2, 3]);
    }

    #[test]
    fn clearing_a_selection_keeps_what_the_filter_hides() {
        let app = statements();
        assert_eq!(app.clear_shown(0, TOP, BOTTOM).unwrap(), 6);
        assert_eq!(column(&app, 0), ["Who", "", "x", "x", "", "c"]);
        assert_eq!(column(&app, 1), ["Amount", "", "2", "4", "", "16"]);
        assert!(app.undo(), "one step");
        assert_eq!(column(&app, 0), ["Who", "a", "x", "x", "b", "c"]);
        // A range named outright is cleared whole.
        app.clear_range(0, TOP, BOTTOM).unwrap();
        assert_eq!(column(&app, 0), ["Who", "", "", "", "", "c"]);
    }

    #[test]
    fn an_array_formula_partly_hidden_is_not_cleared_in_part() {
        let row = |a: &str, cell: &str| {
            format!(
                "<table:table-row><table:table-cell office:value-type=\"string\"><text:p>{a}</text:p>\
                 </table:table-cell>{cell}</table:table-row>"
            )
        };
        let value = "<table:table-cell office:value-type=\"float\" office:value=\"7\"/>";
        let first = value.replace(
            "<table:table-cell",
            "<table:table-cell table:formula=\"of:=7*{1;1}\" table:number-matrix-columns-spanned=\"1\" \
             table:number-matrix-rows-spanned=\"2\"",
        );
        let file = format!(
            "<office:document xmlns:office=\"urn:oasis:names:tc:opendocument:xmlns:office:1.0\" \
             xmlns:table=\"urn:oasis:names:tc:opendocument:xmlns:table:1.0\" \
             xmlns:text=\"urn:oasis:names:tc:opendocument:xmlns:text:1.0\" \
             xmlns:of=\"urn:oasis:names:tc:opendocument:xmlns:of:1.2\" office:version=\"1.4\" \
             office:mimetype=\"application/vnd.oasis.opendocument.spreadsheet\"><office:body>\
             <office:spreadsheet><table:table table:name=\"S\">{}{}{}</table:table>\
             </office:spreadsheet></office:body></office:document>",
            row("Who", ""),
            row("a", &first),
            row("x", value),
        );
        let app = App::new();
        app.open_bytes("array.fods", file.as_bytes()).unwrap();
        let mut filter = Filter::new("f", Pos::new(0, 0), Pos::new(2, 1));
        filter.keep.insert(0, ["a".to_owned()].into());
        app.set_filter(0, Some(filter)).unwrap();
        let (top, bottom) = (Pos::new(1, 1), Pos::new(2, 1));
        assert!(app.clear_shown(0, top, bottom).is_err());
        assert_eq!(app.value_text(0, bottom).unwrap(), "7", "left as it was");
        app.set_filter(0, None).unwrap();
        app.clear_shown(0, top, bottom).unwrap();
        assert_eq!(app.value_text(0, bottom).unwrap(), "");
    }

    #[test]
    fn filling_and_extending_pass_over_what_the_filter_hides() {
        let app = statements();
        let recalc = RecalcMode::Document;
        app.fill_shown(0, Pos::new(1, 0), Pos::new(2, 0), Pos::new(4, 0), recalc)
            .unwrap();
        assert_eq!(column(&app, 0), ["Who", "a", "x", "x", "a", "c"]);
        app.undo();

        let at = |row| Pos::new(row, 1);
        app.extend_shown(0, at(1), at(1), at(5), recalc).unwrap();
        assert_eq!(column(&app, 1), ["Amount", "1", "2", "4", "1", "1"]);
        app.undo();
        // Upwards; then from a selection with hidden rows in it: 1 and 8 go on in steps of 7.
        app.extend_shown(0, at(5), at(5), at(1), recalc).unwrap();
        assert_eq!(column(&app, 1), ["Amount", "16", "2", "4", "16", "16"]);
        app.undo();
        app.extend_shown(0, at(1), at(4), at(5), recalc).unwrap();
        assert_eq!(column(&app, 1), ["Amount", "1", "2", "4", "8", "15"]);
        app.undo();
        // Sideways, and nothing at all where no row of the selection shows.
        app.extend_shown(0, at(1), at(4), Pos::new(4, 2), recalc)
            .unwrap();
        assert_eq!(column(&app, 2), ["c0", "1", "c2", "c3", "8", "c5"]);
        app.undo();
        let none = app.extend_shown(0, at(2), at(3), at(5), recalc).unwrap();
        assert_eq!(none.cells, 0);

        app.enter(0, Pos::new(1, 2), "=[.B2]*10", recalc).unwrap();
        app.extend_shown(0, Pos::new(1, 2), Pos::new(1, 2), Pos::new(5, 2), recalc)
            .unwrap();
        assert_eq!(
            column(&app, 2),
            ["c0", "=B2*10", "c2", "c3", "=B5*10", "=B6*10"]
        );
    }

    #[test]
    fn a_look_goes_to_the_rows_that_show() {
        let app = statements();
        let bold = CellStyle {
            font_weight: Some("bold".into()),
            ..CellStyle::default()
        };
        assert_eq!(app.style_shown(0, TOP, BOTTOM, Some(bold)).unwrap(), 6);
        let percent = numfmt::Format::new(numfmt::Kind::Percentage);
        let amounts = (Pos::new(1, 1), Pos::new(4, 1));
        assert_eq!(
            app.format_shown(0, amounts.0, amounts.1, Some(percent))
                .unwrap(),
            2
        );
        app.set_filter(0, None).unwrap();
        for (row, shown) in [(1, true), (2, false), (3, false), (4, true)] {
            assert_eq!(app.style_at(0, Pos::new(row, 0)).unwrap().is_some(), shown);
            assert_eq!(app.format_at(0, Pos::new(row, 1)).unwrap().is_some(), shown);
        }
    }

    #[test]
    fn a_selection_adds_up_to_what_shows() {
        let app = statements();
        let (top, bottom) = (Pos::new(1, 1), Pos::new(5, 1));
        let summary = summary::summarise(&app, 0, top, bottom).unwrap();
        assert_eq!(
            (summary.count, summary.totals),
            (3.0, Some((25.0, 25.0 / 3.0)))
        );
        let hidden = summary::summarise(&app, 0, Pos::new(2, 1), Pos::new(3, 1));
        assert_eq!(hidden, None);
        for (total, formula, value) in [
            (summary::Total::Sum, "=SUBTOTAL(9;[.B2:.B6])", "25"),
            (summary::Total::Count, "=SUBTOTAL(3;[.B2:.B6])", "3"),
        ] {
            let at = summary::insert_below(&app, 0, top, bottom, total)
                .unwrap()
                .unwrap();
            assert_eq!(app.formula(0, at).unwrap().as_deref(), Some(formula));
            assert_eq!(app.value_text(0, at).unwrap(), value);
            app.undo();
        }
    }
}
