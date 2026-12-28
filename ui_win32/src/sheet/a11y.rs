// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The grid as a screen reader explores it: which parts it has, where each is and what each says.
//! Portable; `uia.rs` hands the answers to UI Automation. Only what is in view has a place in the
//! order, and any cell of the sheet can be asked for.

use grind_sheet::nav::Selection;
use grind_sheet::place::{self, Headings};
use grind_sheet::view::Overlays;
use grind_sheet::{App, Pos, Viewports};

use super::geom::{GridGeom, Hit, Rect};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    Grid,
    /// A column's heading.
    Column(u32),
    /// A row's heading.
    Row(u32),
    /// A cell; of merged ones, the first.
    Cell(Pos),
}

/// The spreadsheet as it is on the screen.
pub struct Scene<'a> {
    pub app: &'a App,
    pub sheet: usize,
    pub geom: &'a GridGeom,
    pub selection: Selection,
    pub overlays: Overlays,
}

impl Scene<'_> {
    fn view(&self, at: Pos) -> Option<Viewports> {
        let (rows, cols) = (at.row..at.row + 1, at.col..at.col + 1);
        let axis = std::slice::from_ref;
        (self.app)
            .get_viewports(self.sheet, axis(&rows), axis(&cols), self.overlays)
            .ok()
    }

    fn rows(&self) -> Vec<u32> {
        let geom = self.geom;
        (0..geom.frozen_rows)
            .chain(geom.visible_rows())
            .filter(|&row| self.shown(geom.row_header_rect(row)).is_some())
            .collect()
    }

    fn cols(&self) -> Vec<u32> {
        let geom = self.geom;
        (0..geom.frozen_cols)
            .chain(geom.visible_cols())
            .filter(|&col| self.shown(geom.col_header_rect(col)).is_some())
            .collect()
    }

    /// What of a rectangle the grid and its headings leave in view.
    fn shown(&self, rect: Rect) -> Option<Rect> {
        let whole = self.rect(Part::Grid)?;
        let (left, top) = (rect.x.max(whole.x), rect.y.max(whole.y));
        let right = (rect.x + rect.w).min(whole.x + whole.w);
        let bottom = (rect.y + rect.h).min(whole.y + whole.h);
        (right > left && bottom > top).then_some(Rect {
            x: left,
            y: top,
            w: right - left,
            h: bottom - top,
        })
    }

    /// Where a part is drawn, in client pixels; `None` when it is scrolled out of view.
    pub fn rect(&self, part: Part) -> Option<Rect> {
        let geom = self.geom;
        let body = geom.body();
        match part {
            Part::Grid => Some(Rect {
                x: body.x - geom.header_w,
                y: body.y - geom.header_h,
                w: body.w + geom.header_w,
                h: body.h + geom.header_h,
            }),
            Part::Column(col) if col >= geom.frozen_cols && col < geom.first_col => None,
            Part::Row(row) if row >= geom.frozen_rows && row < geom.first_row => None,
            Part::Column(col) => self.shown(geom.col_header_rect(col)),
            Part::Row(row) => self.shown(geom.row_header_rect(row)),
            Part::Cell(at) => {
                self.rect(Part::Row(at.row))?;
                self.rect(Part::Column(at.col))?;
                let first = geom.cell_rect(at.row, at.col);
                let (rows, cols) = self.span(at);
                self.shown(Rect {
                    w: (at.col..at.col + cols)
                        .map(|col| geom.cols.size_of(col))
                        .sum(),
                    h: (at.row..at.row + rows)
                        .map(|row| geom.rows.size_of(row))
                        .sum(),
                    ..first
                })
            }
        }
    }

    /// The part at a point of the client area.
    pub fn at(&self, x: f64, y: f64) -> Option<Part> {
        match self.geom.hit(x, y) {
            Hit::Cell { row, col } => Some(self.cell(Pos::new(row, col))),
            Hit::ColHeader(col) => Some(Part::Column(col)),
            Hit::RowHeader(row) => Some(Part::Row(row)),
            Hit::Corner => Some(Part::Grid),
            Hit::Chrome => None,
        }
    }

    /// The cell at `at`, or the merged one that covers it.
    pub fn cell(&self, at: Pos) -> Part {
        let merged = self.view(at);
        let merged = merged
            .as_ref()
            .and_then(|view| view.merge_at(at.row, at.col));
        Part::Cell(merged.map_or(at, |merged| merged.anchor))
    }

    /// How many rows and columns the cell at `at` covers.
    pub fn span(&self, at: Pos) -> (u32, u32) {
        let view = self.view(at);
        (view.as_ref().and_then(|view| view.merge_at(at.row, at.col))).map_or((1, 1), |merged| {
            (
                merged.end.row - merged.anchor.row + 1,
                merged.end.col - merged.anchor.col + 1,
            )
        })
    }

    /// The parts in view in the order they are read: the column headings, then row by row the
    /// row's heading and its cells.
    fn part(index: usize, rows: &[u32], cols: &[u32]) -> Option<Part> {
        if let Some(&col) = cols.get(index) {
            return Some(Part::Column(col));
        }
        let index = index.checked_sub(cols.len())?;
        let row = *rows.get(index / (cols.len() + 1))?;
        Some(match index % (cols.len() + 1) {
            0 => Part::Row(row),
            col => Part::Cell(Pos::new(row, cols[col - 1])),
        })
    }

    /// The first part in view at or past `index`, going by `step`, that no merge hides.
    fn from(&self, mut index: usize, step: isize, rows: &[u32], cols: &[u32]) -> Option<Part> {
        loop {
            let part = Self::part(index, rows, cols)?;
            match part {
                Part::Cell(at) if self.cell(at) != part => {
                    index = index.checked_add_signed(step)?;
                }
                _ => return Some(part),
            }
        }
    }

    /// The first part in view (`1`), or the last (`-1`).
    pub fn end(&self, step: isize) -> Option<Part> {
        let (rows, cols) = (self.rows(), self.cols());
        let count = cols.len() + rows.len() * (cols.len() + 1);
        let index = if step > 0 { 0 } else { count.checked_sub(1)? };
        self.from(index, step, &rows, &cols)
    }

    /// The part after (`1`) or before (`-1`) this one, among those in view.
    pub fn beside(&self, part: Part, step: isize) -> Option<Part> {
        let (rows, cols) = (self.rows(), self.cols());
        let find = |tracks: &[u32], track| tracks.iter().position(|&other| other == track);
        let line = |row| Some(cols.len() + find(&rows, row)? * (cols.len() + 1));
        let index = match part {
            Part::Grid => return None,
            Part::Column(col) => find(&cols, col)?,
            Part::Row(row) => line(row)?,
            Part::Cell(at) => line(at.row)? + 1 + find(&cols, at.col)?,
        };
        self.from(index.checked_add_signed(step)?, step, &rows, &cols)
    }

    /// The headings in view: the columns', or the rows'.
    pub fn headings(&self, columns: bool) -> Vec<Part> {
        if columns {
            self.cols().into_iter().map(Part::Column).collect()
        } else {
            self.rows().into_iter().map(Part::Row).collect()
        }
    }

    /// What a part is called: the sheet's name, `B, Amount`, `3, Rent` or `B3`.
    pub fn name(&self, part: Part) -> String {
        let headings = || Headings::of(self.app, self.sheet);
        match part {
            Part::Grid => self.app.sheet_name(self.sheet).unwrap_or_default(),
            Part::Column(col) => headings().column(self.app, self.sheet, col),
            Part::Row(row) => headings().row(self.app, self.sheet, row),
            Part::Cell(at) => grind_sheet::a1::format(None, at),
        }
    }

    /// What a cell shows.
    pub fn value(&self, at: Pos) -> String {
        let view = self.view(at);
        let text = view.as_ref().and_then(|view| view.text(at.row, at.col));
        text.unwrap_or_default().to_owned()
    }

    /// What there is to know about a cell besides (`place::about`).
    pub fn about(&self, at: Pos) -> String {
        let said = (self.view(at)).map(|view| place::about(self.app, self.sheet, &view, at));
        said.unwrap_or_default().join(". ")
    }

    /// The cell the keyboard is on.
    pub fn active(&self) -> Part {
        self.cell(self.selection.active)
    }

    /// The selected cells: the active one first, then the others in view.
    pub fn selected(&self) -> Vec<Part> {
        let (active, cols) = (self.active(), self.cols());
        let others = self.rows().into_iter().flat_map(|row| {
            let across = cols
                .iter()
                .filter(move |&&col| self.selection.contains(row, col));
            across.map(move |&col| Part::Cell(Pos::new(row, col)))
        });
        let others = others.filter(|&part| part != active && self.is_first(part));
        std::iter::once(active).chain(others).collect()
    }

    fn is_first(&self, part: Part) -> bool {
        matches!(part, Part::Cell(at) if self.cell(at) == part)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::geom::tests::geom;

    fn at(address: &str) -> Pos {
        {
            let reference = grind_sheet::a1::parse(address).unwrap();
            grind_sheet::a1::resolve_in(&App::new(), 0, &reference)
                .unwrap()
                .1
        }
    }

    fn book() -> App {
        let app = App::new();
        for (cell, text) in [
            ("A1", "Item"),
            ("B1", "Amount"),
            ("A2", "Rent"),
            ("B2", "42"),
            ("B3", "=[.B2]*2"),
        ] {
            app.enter(0, at(cell), text, grind_sheet::RecalcMode::Document)
                .unwrap();
        }
        app
    }

    fn scene<'a>(app: &'a App, geom: &'a GridGeom) -> Scene<'a> {
        Scene {
            app,
            sheet: 0,
            geom,
            selection: Selection::at(at("B2")),
            overlays: Overlays::NONE,
        }
    }

    #[test]
    fn every_part_in_view_is_reached_once_in_either_direction() {
        let (app, geom) = (book(), geom());
        app.merge(0, at("C2"), at("D3")).unwrap();
        let scene = scene(&app, &geom);
        let walk = |from: Option<Part>, step| {
            std::iter::successors(from, |&part| scene.beside(part, step)).collect::<Vec<_>>()
        };
        let there = walk(scene.end(1), 1);
        let mut back = walk(scene.end(-1), -1);
        back.reverse();
        assert_eq!(there, back);
        assert_eq!(there[0], Part::Column(0));
        assert!(there.contains(&Part::Cell(at("C2"))));
        assert!(!there.contains(&Part::Cell(at("D3"))), "under the merge");
        let (rows, cols) = (scene.rows().len(), scene.cols().len());
        assert_eq!(there.len(), cols + rows * (cols + 1) - 3);
        for part in there {
            let rect = scene.rect(part).unwrap();
            assert_eq!(scene.at(rect.x + 1.0, rect.y + 1.0), Some(part));
        }
    }

    #[test]
    fn a_part_says_what_it_is() {
        let (app, geom) = (book(), geom());
        app.set_frozen(0, 1, 1).unwrap();
        let scene = scene(&app, &geom);
        assert_eq!(scene.name(Part::Grid), "Sheet1");
        assert_eq!(scene.name(Part::Column(1)), "B, Amount");
        assert_eq!(scene.name(Part::Row(1)), "2, Rent");
        assert_eq!(scene.name(Part::Cell(at("B3"))), "B3");
        assert_eq!(scene.value(at("B3")), "84");
        assert_eq!(scene.about(at("B3")), "formula");
        assert_eq!(scene.value(at("Z900")), "");
    }

    #[test]
    fn a_cell_out_of_view_has_no_place_and_merged_ones_are_one() {
        let (app, mut geom) = (book(), geom());
        app.merge(0, at("C2"), at("D3")).unwrap();
        geom.first_row = 10;
        geom.frozen_rows = 1;
        let mut scene = scene(&app, &geom);
        assert_eq!(scene.rect(Part::Cell(at("B2"))), None);
        assert!(scene.rect(Part::Cell(at("B1"))).is_some(), "frozen");
        assert_eq!(
            scene.beside(Part::Row(0), -1),
            Some(Part::Column(scene.cols()[scene.cols().len() - 1]))
        );
        assert_eq!(scene.cell(at("D3")), Part::Cell(at("C2")));
        assert_eq!(scene.span(at("C2")), (2, 2));
        scene.selection = Selection {
            anchor: at("A1"),
            active: at("B2"),
        };
        assert_eq!(
            scene.selected(),
            [at("B2"), at("A1"), at("B1")].map(Part::Cell),
            "the active cell, and what is in view of the rest"
        );
    }
}
