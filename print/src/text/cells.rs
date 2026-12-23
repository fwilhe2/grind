// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The fills and borders of a table whose document styles its cells, where Writer puts them
//! (`doc/odt-format.md` §5c facts 18 and 102).

use std::collections::HashMap;

use grind_text::table_look::{BOTTOM, CellLook, Edge, LEFT, RIGHT, TOP};

use super::{Op, Rgb};

/// Two edges closer than this are one, in points.
const NEAR: f64 = 0.05;

/// A table cell on a page, in the page's coordinates.
pub(super) struct StyledCell<'a> {
    pub(super) left: f64,
    pub(super) top: f64,
    pub(super) right: f64,
    pub(super) bottom: f64,
    pub(super) look: &'a CellLook,
    /// In the table's last row, the room at the cell's bottom for the borders under the table.
    pub(super) foot: Option<f64>,
}

impl StyledCell<'_> {
    /// Where `side` is across its own direction, and where it starts and ends along it.
    fn side(&self, side: usize) -> (f64, f64, f64) {
        match side {
            TOP => (self.top, self.left, self.right),
            BOTTOM => (self.bottom, self.left, self.right),
            LEFT => (self.left, self.top, self.bottom),
            _ => (self.right, self.top, self.bottom),
        }
    }
}

/// A part of a cell's side with one neighbour, or none, along it.
struct Stretch {
    from: f64,
    to: f64,
    /// Whether the cell's own border is the one drawn there.
    own: bool,
    /// How thick the border drawn there is.
    thickness: f64,
}

/// Draw one table's `cells` on a page: their fills, and where two meet the one border Writer
/// draws there.
pub(super) fn draw(ops: &mut Vec<Op>, cells: &[StyledCell<'_>]) {
    for cell in cells {
        if let Some(fill) = cell.look.background.as_deref().and_then(Rgb::parse) {
            ops.push(Op::Rect {
                x: cell.left as f32,
                y: cell.top as f32,
                width: (cell.right - cell.left) as f32,
                height: (cell.bottom - cell.top) as f32,
                color: fill,
            });
        }
    }
    let edges: Vec<[Option<Edge>; 4]> = (cells.iter())
        .map(|cell| {
            [
                cell.look.edge(TOP),
                cell.look.edge(RIGHT).map(Edge::turned),
                cell.look.edge(BOTTOM),
                cell.look.edge(LEFT).map(Edge::turned),
            ]
        })
        .collect();
    let meeting = Meeting::new(cells);
    for (at, cell) in cells.iter().enumerate() {
        let sides = [TOP, RIGHT, BOTTOM, LEFT].map(|side| meeting.stretches(&edges, at, side));
        borders(ops, cell, &edges[at], &sides);
    }
}

/// Which cells have a side at a place, for finding the ones on the other side of a border.
struct Meeting<'c, 'a> {
    cells: &'c [StyledCell<'a>],
    sides: HashMap<(usize, i64), Vec<usize>>,
}

impl<'c, 'a> Meeting<'c, 'a> {
    fn new(cells: &'c [StyledCell<'a>]) -> Self {
        let mut sides: HashMap<_, Vec<usize>> = HashMap::new();
        for (at, cell) in cells.iter().enumerate() {
            for side in [TOP, RIGHT, BOTTOM, LEFT] {
                let place = Self::place(cell.side(side).0);
                sides.entry((side, place)).or_default().push(at);
            }
        }
        Meeting { cells, sides }
    }

    fn place(at: f64) -> i64 {
        (at / NEAR).round() as i64
    }

    /// `side` of the cell `at`, divided by the cells it meets.
    fn stretches(&self, edges: &[[Option<Edge>; 4]], at: usize, side: usize) -> Vec<Stretch> {
        let (place, start, end) = self.cells[at].side(side);
        let own = edges[at][side].as_ref();
        let opposite = (side + 2) % 4;
        let near = Self::place(place);
        let mut met: Vec<(f64, f64, usize)> = (near - 1..=near + 1)
            .filter_map(|near| self.sides.get(&(opposite, near)))
            .flatten()
            .map(|&other| {
                let (_, from, to) = self.cells[other].side(opposite);
                (from.max(start), to.min(end), other)
            })
            .filter(|&(from, to, _)| to - from > NEAR)
            .collect();
        met.sort_by(|a, b| a.0.total_cmp(&b.0));
        let mut out = Vec::new();
        let mut stretch = |from: f64, to: f64, other: Option<&Edge>| {
            let after = matches!(side, TOP | LEFT);
            out.push(Stretch {
                from,
                to,
                own: match (own, other) {
                    (Some(own), Some(other)) if after => outranks(own, other),
                    (Some(own), Some(other)) => !outranks(other, own),
                    (own, _) => own.is_some(),
                },
                thickness: [own, other]
                    .into_iter()
                    .flatten()
                    .map(|edge| edge.thickness)
                    .fold(0.0, f64::max),
            });
        };
        let mut reached = start;
        for (from, to, other) in met {
            if from - reached > NEAR {
                stretch(reached, from, None);
            }
            stretch(from, to, edges[other][opposite].as_ref());
            reached = to;
        }
        if end - reached > NEAR || reached == start {
            stretch(reached, end, None);
        }
        out
    }
}

/// Whether the border of the lower cell or the right one is drawn, not the other cell's: the
/// thicker is, then a double one, then this.
fn outranks(edge: &Edge, other: &Edge) -> bool {
    let double = |edge: &Edge| edge.lines.len() > 1;
    if (edge.thickness - other.thickness).abs() < 1e-6 {
        double(edge) || !double(other)
    } else {
        edge.thickness > other.thickness
    }
}

/// The borders of `cell` it draws itself: down a column's edge, centred on it; across its top, in
/// the band its padding left room for above its content; and across its bottom in the band at the
/// top of the next row, or at the bottom of the table's last. A thinner border is at the top of
/// its band. A `double` border is its two lines.
fn borders(
    ops: &mut Vec<Op>,
    cell: &StyledCell<'_>,
    edges: &[Option<Edge>; 4],
    sides: &[Vec<Stretch>; 4],
) {
    let first = |side: usize| sides[side].first().map_or(0.0, |s| s.thickness);
    let last = |side: usize| sides[side].last().map_or(0.0, |s| s.thickness);
    // Where the second line of a double starts, from its band's outside edge: an inner line
    // meets the inner lines across it, an outer one runs out to the outer ones, so a double
    // border is two closed frames as Writer draws it rather than lines crossing at a corner.
    let inner_from = |side: usize| {
        let inner = edges[side].as_ref().and_then(|edge| edge.lines.get(1));
        inner.map_or(0.0, |line| line.0)
    };
    let under = cell.bottom - cell.foot.unwrap_or(0.0);
    for side in [TOP, RIGHT, BOTTOM, LEFT] {
        let Some(edge) = &edges[side] else {
            continue;
        };
        let color = Rgb::parse(&edge.color).unwrap_or(Rgb::BLACK);
        // The band's outside edge, and which way is inward from it.
        let (outside, inward) = match side {
            TOP => (cell.top, 1.0),
            BOTTOM => (under + edge.thickness, -1.0),
            LEFT => (cell.left - edge.thickness / 2.0, 1.0),
            _ => (cell.right + edge.thickness / 2.0, -1.0),
        };
        // How far its lines run past the cell's corners, to the outside of the borders there,
        // and how far short of that an inner line stops.
        let (before, after, inner) = match side {
            TOP => (first(LEFT) / 2.0, first(RIGHT) / 2.0, (LEFT, RIGHT)),
            BOTTOM => (last(LEFT) / 2.0, last(RIGHT) / 2.0, (LEFT, RIGHT)),
            LEFT => (0.0, under + first(BOTTOM) - cell.bottom, (TOP, BOTTOM)),
            _ => (0.0, under + last(BOTTOM) - cell.bottom, (TOP, BOTTOM)),
        };
        let (_, start, end) = cell.side(side);
        for stretch in sides[side].iter().filter(|stretch| stretch.own) {
            for (k, &(offset, width)) in edge.lines.iter().enumerate() {
                let at = outside + inward * (offset + width / 2.0);
                let inner = match k {
                    0 => (0.0, 0.0),
                    _ => (inner_from(inner.0), inner_from(inner.1)),
                };
                let from = if stretch.from - start > NEAR {
                    stretch.from
                } else {
                    start - before + inner.0
                };
                let to = if end - stretch.to > NEAR {
                    stretch.to
                } else {
                    end + after - inner.1
                };
                let point = |along: f64| match side {
                    TOP | BOTTOM => (along as f32, at as f32),
                    _ => (at as f32, along as f32),
                };
                ops.push(Op::Line {
                    from: point(from),
                    to: point(to),
                    width: width as f32,
                    color,
                });
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A look with these borders, top, right, bottom and left; an empty one is none.
    fn look(borders: [&str; 4]) -> CellLook {
        CellLook {
            border: borders.map(|border| (!border.is_empty()).then(|| border.to_owned())),
            ..CellLook::default()
        }
    }

    /// Every line of `cells` (left, top, right, bottom) with these looks: its color, its middle
    /// across and its ends along it.
    fn lines(cells: &[([f64; 4], CellLook, Option<f64>)]) -> Vec<(Rgb, f32, (f32, f32))> {
        let cells: Vec<_> = (cells.iter())
            .map(|([left, top, right, bottom], look, foot)| StyledCell {
                left: *left,
                top: *top,
                right: *right,
                bottom: *bottom,
                look,
                foot: *foot,
            })
            .collect();
        let mut ops = Vec::new();
        draw(&mut ops, &cells);
        (ops.into_iter())
            .filter_map(|op| match op {
                Op::Line {
                    from, to, color, ..
                } if from.1 == to.1 => Some((color, from.1, (from.0, to.0))),
                Op::Line {
                    from, to, color, ..
                } => Some((color, from.0, (from.1, to.1))),
                _ => None,
            })
            .collect()
    }

    const RED: Rgb = Rgb(255, 0, 0);
    const BLUE: Rgb = Rgb(0, 0, 255);

    /// `doc/odt-format.md` §5c fact 102: the thicker border, of two as thick a double one, else
    /// the lower cell's.
    #[test]
    fn two_rows_draw_one_border_between_them() {
        let between = |upper: &str, lower: &str| {
            let lines = lines(&[
                ([0.0, 0.0, 50.0, 10.0], look(["", "", upper, ""]), None),
                ([0.0, 10.0, 50.0, 20.0], look([lower, "", "", ""]), None),
            ]);
            lines.iter().map(|line| line.0).collect::<Vec<_>>()
        };
        assert_eq!(between("2pt solid #ff0000", "1pt solid #0000ff"), [RED]);
        assert_eq!(between("1pt solid #ff0000", "2pt solid #0000ff"), [BLUE]);
        assert_eq!(between("1pt solid #ff0000", "1pt solid #0000ff"), [BLUE]);
        assert_eq!(between("3pt double #ff0000", "3pt solid #0000ff"), [RED; 2]);
        assert_eq!(
            between("3pt solid #ff0000", "3pt double #0000ff"),
            [BLUE; 2]
        );
        assert_eq!(between("1pt solid #ff0000", ""), [RED]);
        assert_eq!(between("", "1pt solid #0000ff"), [BLUE]);
    }

    /// The right cell's between two as thick, down the whole of each stretch where they meet: a
    /// cell beside two draws its own beside the one with none.
    #[test]
    fn a_tall_cell_draws_its_border_only_where_no_neighbour_does() {
        let lines = lines(&[
            (
                [0.0, 0.0, 50.0, 20.0],
                look(["", "1pt solid #ff0000", "", ""]),
                None,
            ),
            (
                [50.0, 0.0, 90.0, 10.0],
                look(["", "", "", "1pt solid #0000ff"]),
                None,
            ),
            ([50.0, 10.0, 90.0, 20.0], look([""; 4]), None),
        ]);
        assert_eq!(
            lines,
            [(RED, 50.0, (10.0, 20.0)), (BLUE, 50.0, (0.0, 10.0))]
        );
    }

    /// A thin border under a table whose thickest is 6 pt is at the top of that band.
    #[test]
    fn a_tables_last_borders_start_level() {
        let lines = lines(&[(
            [0.0, 0.0, 50.0, 20.0],
            look(["", "", "1pt solid #ff0000", ""]),
            Some(6.0),
        )]);
        assert_eq!(lines, [(RED, 14.5, (0.0, 50.0))]);
    }
}
