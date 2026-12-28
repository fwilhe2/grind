// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Where the parts of the grid a screen reader explores are (`grind_sheet::place::Scene` says which
//! they are and what each says). Portable; `uia.rs` hands the answers to UI Automation.

use grind_sheet::Pos;
use grind_sheet::place::{Part, Scene};

use super::geom::{GridGeom, Hit, Rect};

/// The rows in view, the frozen ones first.
pub fn rows(geom: &GridGeom) -> Vec<u32> {
    (0..geom.frozen_rows)
        .chain(geom.visible_rows())
        .filter(|&row| shown(geom, geom.row_header_rect(row)).is_some())
        .collect()
}

pub fn cols(geom: &GridGeom) -> Vec<u32> {
    (0..geom.frozen_cols)
        .chain(geom.visible_cols())
        .filter(|&col| shown(geom, geom.col_header_rect(col)).is_some())
        .collect()
}

/// The grid with its headings.
fn whole(geom: &GridGeom) -> Rect {
    let body = geom.body();
    Rect {
        x: body.x - geom.header_w,
        y: body.y - geom.header_h,
        w: body.w + geom.header_w,
        h: body.h + geom.header_h,
    }
}

/// What of a rectangle the grid leaves in view.
fn shown(geom: &GridGeom, rect: Rect) -> Option<Rect> {
    let whole = whole(geom);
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
pub fn rect(scene: &Scene, geom: &GridGeom, part: Part) -> Option<Rect> {
    match part {
        Part::Grid => Some(whole(geom)),
        Part::Column(col) => {
            (scene.cols.contains(&col)).then(|| shown(geom, geom.col_header_rect(col)))?
        }
        Part::Row(row) => {
            (scene.rows.contains(&row)).then(|| shown(geom, geom.row_header_rect(row)))?
        }
        Part::Cell(at) if scene.rows.contains(&at.row) && scene.cols.contains(&at.col) => {
            let (rows, cols) = scene.span(at);
            let size = |sizes: &grind_sheet::tracks::Sizes, from: u32, count: u32| {
                (from..from + count).map(|track| sizes.size_of(track)).sum()
            };
            let cell = Rect {
                w: size(&geom.cols, at.col, cols),
                h: size(&geom.rows, at.row, rows),
                ..geom.cell_rect(at.row, at.col)
            };
            shown(geom, cell)
        }
        Part::Cell(_) => None,
    }
}

/// The part at a point of the client area.
pub fn at(scene: &Scene, geom: &GridGeom, x: f64, y: f64) -> Option<Part> {
    match geom.hit(x, y) {
        Hit::Cell { row, col } => Some(scene.cell(Pos::new(row, col))),
        Hit::ColHeader(col) => Some(Part::Column(col)),
        Hit::RowHeader(row) => Some(Part::Row(row)),
        Hit::Corner => Some(Part::Grid),
        Hit::Chrome => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sheet::geom::tests::geom;
    use grind_sheet::nav::Selection;

    fn scene<'a>(app: &'a grind_sheet::App, geom: &GridGeom) -> Scene<'a> {
        let view = (rows(geom), cols(geom));
        let overlays = grind_sheet::view::Overlays::NONE;
        Scene::new(app, 0, view, Selection::default(), overlays)
    }

    #[test]
    fn every_part_in_view_is_the_one_found_where_it_is_drawn() {
        let (app, geom) = (grind_sheet::App::new(), geom());
        app.merge(0, Pos::new(1, 2), Pos::new(2, 3)).unwrap();
        let scene = scene(&app, &geom);
        let parts = std::iter::successors(scene.end(1), |&part| scene.beside(part, 1));
        let mut count = 0;
        for part in parts {
            let rect = rect(&scene, &geom, part).unwrap();
            assert_eq!(at(&scene, &geom, rect.x + 1.0, rect.y + 1.0), Some(part));
            let end = (rect.x + rect.w - 1.0, rect.y + rect.h - 1.0);
            assert_eq!(at(&scene, &geom, end.0, end.1), Some(part));
            count += 1;
        }
        assert!(count > 200, "{count}");
    }

    #[test]
    fn a_cell_scrolled_out_of_view_has_no_place_and_a_frozen_one_has() {
        let (app, mut geom) = (grind_sheet::App::new(), geom());
        geom.first_row = 10;
        geom.frozen_rows = 1;
        let scene = scene(&app, &geom);
        assert_eq!(scene.rows[..2], [0, 10]);
        let rect = |row| rect(&scene, &geom, Part::Cell(Pos::new(row, 1)));
        assert_eq!(rect(1), None);
        assert!(rect(0).is_some() && rect(10).is_some());
        assert_eq!(super::rect(&scene, &geom, Part::Row(4)), None);
    }
}
