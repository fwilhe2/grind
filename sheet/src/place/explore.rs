// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The grid as a screen reader explores it: which parts it has, in which order, and what each says.
//! Where they are drawn is the shell's. Only what is in view has a place in the order, and any cell
//! of the sheet can be asked for.

use std::cell::OnceCell;

use super::{Headings, about, sentence};
use crate::nav::Selection;
use crate::view::Overlays;
use crate::{App, Pos, Viewports, a1};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Part {
    Grid,
    /// A column's heading.
    Column(u32),
    /// A row's heading.
    Row(u32),
    /// A cell; of merged ones, the first.
    Cell(Pos),
}

/// The spreadsheet as it is on the screen, for as long as it does not change.
pub struct Scene<'a> {
    pub app: &'a App,
    pub sheet: usize,
    /// The rows in view, the frozen ones first.
    pub rows: Vec<u32>,
    pub cols: Vec<u32>,
    pub selection: Selection,
    pub overlays: Overlays,
    /// Finding them may read every row, so they are found once, and only when asked for.
    headings: OnceCell<Headings>,
}

impl<'a> Scene<'a> {
    /// `rows` and `cols` are those in view, the frozen ones first.
    #[must_use]
    pub fn new(
        app: &'a App,
        sheet: usize,
        (rows, cols): (Vec<u32>, Vec<u32>),
        selection: Selection,
        overlays: Overlays,
    ) -> Self {
        Scene {
            app,
            sheet,
            rows,
            cols,
            selection,
            overlays,
            headings: OnceCell::new(),
        }
    }

    fn named(&self) -> Headings {
        let find = || Headings::of(self.app, self.sheet);
        *self.headings.get_or_init(find)
    }

    /// All there is to say of a cell in one go, headings first, where a screen reader has no table
    /// to find them by: `B2, Amount, 42. formula`.
    #[must_use]
    pub fn sentence(&self, at: Pos) -> String {
        let (selection, headings) = (Selection::at(at), self.named());
        sentence(
            self.app,
            self.sheet,
            headings,
            None,
            selection,
            self.overlays,
        )
    }

    fn view(&self, at: Pos) -> Option<Viewports> {
        let (rows, cols) = (at.row..at.row + 1, at.col..at.col + 1);
        let axis = std::slice::from_ref;
        (self.app)
            .get_viewports(self.sheet, axis(&rows), axis(&cols), self.overlays)
            .ok()
    }

    /// The cell at `at`, or the merged one that covers it.
    #[must_use]
    pub fn cell(&self, at: Pos) -> Part {
        let merged = self.view(at);
        let merged = merged
            .as_ref()
            .and_then(|view| view.merge_at(at.row, at.col));
        Part::Cell(merged.map_or(at, |merged| merged.anchor))
    }

    /// How many rows and columns the cell at `at` covers.
    #[must_use]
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
    fn part(&self, index: usize) -> Option<Part> {
        let (rows, cols) = (&self.rows, &self.cols);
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
    fn from(&self, mut index: usize, step: isize) -> Option<Part> {
        loop {
            let part = self.part(index)?;
            match part {
                Part::Cell(at) if self.cell(at) != part => {
                    index = index.checked_add_signed(step)?;
                }
                _ => return Some(part),
            }
        }
    }

    /// The first part in view (`1`), or the last (`-1`).
    #[must_use]
    pub fn end(&self, step: isize) -> Option<Part> {
        let (rows, cols) = (&self.rows, &self.cols);
        let count = cols.len() + rows.len() * (cols.len() + 1);
        let index = if step > 0 { 0 } else { count.checked_sub(1)? };
        self.from(index, step)
    }

    /// The part after (`1`) or before (`-1`) this one, among those in view.
    #[must_use]
    pub fn beside(&self, part: Part, step: isize) -> Option<Part> {
        let (rows, cols) = (&self.rows, &self.cols);
        let find = |tracks: &[u32], track| tracks.iter().position(|&other| other == track);
        let line = |row| Some(cols.len() + find(rows, row)? * (cols.len() + 1));
        let index = match part {
            Part::Grid => return None,
            Part::Column(col) => find(cols, col)?,
            Part::Row(row) => line(row)?,
            Part::Cell(at) => line(at.row)? + 1 + find(cols, at.col)?,
        };
        self.from(index.checked_add_signed(step)?, step)
    }

    /// The headings in view: the columns', or the rows'.
    #[must_use]
    pub fn headings(&self, columns: bool) -> Vec<Part> {
        if columns {
            self.cols.iter().copied().map(Part::Column).collect()
        } else {
            self.rows.iter().copied().map(Part::Row).collect()
        }
    }

    /// What a part is called: the sheet's name, `B, Amount`, `3, Rent` or `B3`.
    #[must_use]
    pub fn name(&self, part: Part) -> String {
        match part {
            Part::Grid => self.app.sheet_name(self.sheet).unwrap_or_default(),
            Part::Column(col) => self.named().column(self.app, self.sheet, col),
            Part::Row(row) => self.named().row(self.app, self.sheet, row),
            Part::Cell(at) => a1::format(None, at),
        }
    }

    /// What a cell shows.
    #[must_use]
    pub fn value(&self, at: Pos) -> String {
        let view = self.view(at);
        let text = view.as_ref().and_then(|view| view.text(at.row, at.col));
        text.unwrap_or_default().to_owned()
    }

    /// What there is to know about a cell besides ([`about`]).
    #[must_use]
    pub fn about(&self, at: Pos) -> String {
        let said = (self.view(at)).map(|view| about(self.app, self.sheet, &view, at));
        said.unwrap_or_default().join(". ")
    }

    /// The cell the keyboard is on.
    #[must_use]
    pub fn active(&self) -> Part {
        self.cell(self.selection.active)
    }

    /// The selected cells: the active one first, then the others in view.
    #[must_use]
    pub fn selected(&self) -> Vec<Part> {
        let (active, cols) = (self.active(), &self.cols);
        let others = self.rows.iter().copied().flat_map(|row| {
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

    fn at(address: &str) -> Pos {
        let reference = a1::parse(address).unwrap();
        a1::resolve_in(&App::new(), 0, &reference).unwrap().1
    }

    fn book() -> App {
        let app = App::new();
        for (cell, text) in [
            ("A1", "Item"),
            ("B1", "Amount"),
            ("A2", "Rent"),
            ("A3", "Rent"),
            ("B2", "42"),
            ("B3", "=[.B2]*2"),
        ] {
            (app.enter(0, at(cell), text, crate::RecalcMode::Document)).unwrap();
        }
        app
    }

    fn scene(app: &App) -> Scene<'_> {
        let view = ((0..5).collect(), (0..4).collect());
        Scene::new(app, 0, view, Selection::at(at("B2")), Overlays::NONE)
    }

    #[test]
    fn every_part_in_view_is_reached_once_in_either_direction() {
        let app = book();
        app.merge(0, at("C2"), at("D3")).unwrap();
        let scene = scene(&app);
        let walk = |from: Option<Part>, step| {
            std::iter::successors(from, |&part| scene.beside(part, step)).collect::<Vec<_>>()
        };
        let there = walk(scene.end(1), 1);
        let mut back = walk(scene.end(-1), -1);
        back.reverse();
        assert_eq!(there, back);
        assert_eq!(
            there[..5],
            [0, 1, 2, 3]
                .map(Part::Column)
                .into_iter()
                .chain([Part::Row(0)])
                .collect::<Vec<_>>()
        );
        assert_eq!(
            there.len(),
            4 + 5 * 5 - 3,
            "three cells are under the merge"
        );
        assert!(there.contains(&Part::Cell(at("C2"))));
        assert!(!there.contains(&Part::Cell(at("D3"))));
        assert_eq!(scene.beside(Part::Cell(at("Z9")), 1), None, "not in view");
        assert_eq!(scene.beside(Part::Grid, 1), None);
        assert_eq!(scene.headings(false).len(), 5);
        assert_eq!(scene.headings(true)[1], Part::Column(1));
        let nothing = Scene {
            rows: Vec::new(),
            cols: Vec::new(),
            ..scene
        };
        assert_eq!((nothing.end(1), nothing.end(-1)), (None, None));
    }

    #[test]
    fn a_part_says_what_it_is() {
        let app = book();
        app.set_frozen(0, 1, 1).unwrap();
        let scene = scene(&app);
        assert_eq!(scene.name(Part::Grid), "Sheet1");
        assert_eq!(scene.name(Part::Column(1)), "B, Amount");
        assert_eq!(scene.name(Part::Row(1)), "2, Rent");
        assert_eq!(scene.name(Part::Cell(at("B3"))), "B3");
        assert_eq!(scene.value(at("B3")), "84");
        assert_eq!(scene.about(at("B3")), "formula");
        assert_eq!(scene.sentence(at("B3")), "B3, Amount, Rent, 84. formula");
        assert_eq!(scene.value(at("Z900")), "");
    }

    #[test]
    fn merged_cells_are_one_and_the_active_one_leads_the_selection() {
        let app = book();
        app.merge(0, at("C2"), at("D3")).unwrap();
        let mut scene = scene(&app);
        assert_eq!(scene.cell(at("D3")), Part::Cell(at("C2")));
        assert_eq!(scene.span(at("C2")), (2, 2));
        assert_eq!(scene.span(at("B2")), (1, 1));
        scene.rows = vec![0, 9, 10];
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
