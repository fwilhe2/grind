// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A document without paper, set as one column as wide as its window (`doc/page-model.md`
//! §2.5). It is laid out as one page without an end and cut between blocks into bands that
//! touch, each a [`Page`] of its own height: what draws, finds and keeps pages does the same
//! with bands.

use std::collections::HashMap;
use std::sync::Arc;

use grind_core::page::PageGeometry;
use grind_text::page::Paginated;
use grind_text::{App, BlockView};

use super::{Heads, Kind, Maps, Options, Paper, breaking, page_key, structure};
use crate::Typesetter;
use crate::faces::SPACING;
use crate::ops::{Document, Page};

/// The widest a line of the column gets, in points: that of a printed A4 page.
const MEASURE: f64 = 482.0;
/// The narrowest, however small the window.
const NARROWEST: f64 = 120.0;
/// Room either side of the text for what stands out of it, such as a code block's fill.
const SIDE: f64 = 8.0;
/// How tall a band is at least, but for the last.
const BAND: f64 = 600.0;
/// The end of a page without an end.
const ENDLESS: f64 = 1e9;

/// The width of the column's text in a window with `room` points for it.
#[must_use]
pub(crate) fn measure(room: f64) -> f64 {
    (room - 2.0 * SIDE).clamp(NARROWEST, MEASURE)
}

/// Set `app`'s document in a column `measure` points wide, copying `previous`'s bands that are
/// the same. `None` for one with notes, which need a page to stand at the foot of.
// ponytail: every edit lays the whole document out again and cuts it from the top, which a
// Markdown file is short enough for. Cut again from the edit, as `recut` does, when one is not.
pub(super) async fn typeset(
    of: (&App, &Typesetter),
    measure: f64,
    previous: Option<&Document>,
    pause: &mut Option<&mut impl AsyncFnMut()>,
) -> Option<Document> {
    banded(of, measure, previous, BAND, pause).await
}

/// [`typeset`] in bands at least `tall` points tall.
async fn banded(
    (app, setter): (&App, &Typesetter),
    measure: f64,
    previous: Option<&Document>,
    tall: f64,
    pause: &mut Option<&mut impl AsyncFnMut()>,
) -> Option<Document> {
    if !app.notes().is_empty() {
        return None;
    }
    let mm = |points: f64| points * 25.4 / 72.0;
    let options = Options {
        paper: Some(PageGeometry {
            width: mm(measure + 2.0 * SIDE),
            height: mm(ENDLESS),
            top: 0.0,
            bottom: 0.0,
            left: mm(SIDE),
            right: mm(SIDE),
        }),
        column: None,
    };
    let viewport = app.get_viewport(0..app.block_count());
    let mut paper = Paper::new(app, setter, &options, vec![Kind::plain()]);
    let sheet = &mut paper.sheets[0];
    (sheet.header, sheet.footer, sheet.continuous) = (None, None, true);
    (sheet.top, sheet.height) = (0.0, ENDLESS);
    paper.slots[0].height = ENDLESS;
    let maps = Maps::over(app, setter, &viewport, &paper.widths);
    let columns = maps.columns();
    let column = &columns[0];
    maps.measure(column, pause).await;
    let picture =
        |view: &BlockView, measure: f64| maps.figure(view, measure).map(|figure| figure.height);
    let Paginated { pages, .. } = grind_text::page::paginate_slots(
        (app, &viewport),
        &[(column as &dyn grind_text::Faces, column.width)],
        &paper.slots,
        (0, &grind_text::page::Starts::new()),
        None,
        &SPACING,
        breaking(app),
        &picture,
    );
    let bands: Vec<_> = pages
        .iter()
        .flat_map(|page| bands(page, tall, |index| maps.above(index)))
        .collect();
    let kept: HashMap<u64, &Arc<Page>> = previous
        .map_or_default(|previous| previous.keys.iter().copied().zip(&previous.pages).collect());
    let sheet = &paper.sheets[0];
    let heads = Heads::default();
    let mut set = Document {
        structure: structure(&viewport),
        continuous: true,
        ..Document::default()
    };
    for (number, (band, height)) in bands.iter().enumerate() {
        let relative = maps.key(column, paper.seed, band, ((1, 1), &heads));
        let key = page_key(band, relative ^ height.map_or(1, f64::to_bits));
        set.keys.push(key);
        set.outline.extend(maps.headings(sheet, band, number, 1));
        set.pages.push(kept.get(&key).map_or_else(
            || {
                let mut page = maps.draw(column, sheet, band, ((1, 1), &heads));
                page.height = height.unwrap_or_else(|| {
                    let last = band
                        .pieces
                        .last()
                        .map_or(0.0, |piece| maps.below(piece.index));
                    let lines = page.lines.iter().map(|line| line.top + line.height);
                    let cells = page.cells.iter().map(|cell| cell.area.y + cell.area.height);
                    f64::from(lines.chain(cells).fold(0.0, f32::max)) + last
                }) as f32;
                Arc::new(page)
            },
            |same| Arc::clone(same),
        ));
        super::rest(pause).await;
    }
    Some(set)
}

/// `page` cut into bands at least `tall`, each with its height — `None` for the last,
/// which ends with its text. A cut is above a block that no table cell reaches over; `above`
/// says how far a block's box stands out over its first line.
fn bands(
    page: &grind_text::page::Page,
    tall: f64,
    above: impl Fn(usize) -> f64,
) -> Vec<(grind_text::page::Page, Option<f64>)> {
    let mut starts: HashMap<usize, f64> = HashMap::new();
    for cell in &page.cells {
        let top = starts.entry(cell.first).or_insert(cell.top);
        *top = top.min(cell.top);
    }
    let tops: Vec<f64> = page
        .pieces
        .iter()
        .map(|piece| {
            let own = piece.top - above(piece.index);
            starts.get(&piece.index).map_or(own, |cell| own.min(*cell))
        })
        .collect();
    // The cells from the top down, and what is above each piece's successors.
    let mut cells: Vec<(f64, f64)> = (page.cells.iter())
        .map(|cell| (cell.top, cell.top + cell.height))
        .collect();
    cells.sort_by(|a, b| a.0.total_cmp(&b.0));
    let mut under = tops.clone();
    for at in (1..under.len()).rev() {
        under[at - 1] = under[at - 1].min(under[at]);
    }
    let near = 0.01;
    let (mut from, mut start, mut cell, mut reach) = (0, 0.0, 0, 0.0_f64);
    let mut out = Vec::new();
    let mut cut = |pieces: std::ops::Range<usize>, start: f64, end: Option<f64>| {
        let mut band = grind_text::page::Page {
            pieces: page.pieces[pieces].to_vec(),
            cells: (page.cells.iter())
                .filter(|cell| {
                    cell.top >= start - near && end.is_none_or(|end| cell.top < end - near)
                })
                .copied()
                .collect(),
            ..page.clone()
        };
        band.pieces.iter_mut().for_each(|piece| piece.top -= start);
        band.cells.iter_mut().for_each(|cell| cell.top -= start);
        out.push((band, end.map(|end| end - start)));
    };
    for (at, &top) in tops.iter().enumerate() {
        while cells.get(cell).is_some_and(|&(from, _)| from < top - near) {
            reach = reach.max(cells[cell].1);
            cell += 1;
        }
        if top - start >= tall && under[at] >= top - near && reach <= top + near {
            cut(from..at, start, Some(top));
            (from, start) = (at, top);
        }
    }
    cut(from..page.pieces.len(), start, None);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Fonts;
    use crate::session::Session;
    use crate::text::NoPause;
    use grind_core::at_once;

    fn guide() -> App {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/../doc/user-guide.md");
        let app = App::new();
        app.open_bytes("user-guide.md", &std::fs::read(path).unwrap())
            .unwrap();
        app
    }

    /// Every line of `set` with where it is down the column, to a hundredth of a point.
    fn lines(set: &Document) -> Vec<(usize, usize, i64, i64)> {
        let mut from = 0.0;
        let mut out = Vec::new();
        for page in &set.pages {
            for line in &page.lines {
                let top = ((from + f64::from(line.top)) * 100.0).round() as i64;
                let x = (line.xs[0] * 100.0).round() as i64;
                out.push((line.block, line.start, top, x));
            }
            from += f64::from(page.height);
        }
        out
    }

    /// Cut into bands, every line is where it is in the column uncut, and in its own band.
    #[test]
    fn bands_change_nothing_but_where_the_column_is_cut() {
        let app = guide();
        let setter = Typesetter::new(Fonts::bundled());
        let whole = at_once(banded(
            (&app, &setter),
            MEASURE,
            None,
            ENDLESS,
            &mut None::<&mut NoPause>,
        ))
        .unwrap();
        assert_eq!(whole.pages.len(), 1);
        let cut = at_once(typeset(
            (&app, &setter),
            MEASURE,
            None,
            &mut None::<&mut NoPause>,
        ))
        .unwrap();
        assert!(cut.pages.len() > 40, "{}", cut.pages.len());
        for (a, b) in lines(&whole).iter().zip(&lines(&cut)) {
            assert!(
                (a.0, a.1, a.3) == (b.0, b.1, b.3) && (a.2 - b.2).abs() <= 40,
                "{a:?} {b:?}"
            );
        }
        assert_eq!(lines(&whole).len(), lines(&cut).len());
        for page in &cut.pages {
            assert!(page.height < 4000.0, "{}", page.height);
            for line in &page.lines {
                assert!(line.top >= -0.01 && line.top + line.height <= page.height + 0.01);
            }
        }
    }

    /// A window's room decides the measure, for a Markdown document alone, and an edit sets the
    /// column as setting it from nothing does.
    #[test]
    fn a_session_told_its_room_sets_markdown_without_paper() {
        let app = App::new();
        let text = format!("# Title\n\n{}\n\n```\none\ntwo\n```\n", "word ".repeat(400));
        app.open_bytes("a.md", text.as_bytes()).unwrap();
        let session = Session::new(true);
        assert!(!session.document(&app).continuous);
        session.set_room(2000.0);
        let wide = session.document(&app);
        assert!(wide.continuous && wide.pages.len() == 1);
        assert_eq!(f64::from(wide.pages[0].width), MEASURE + 2.0 * SIDE);
        session.set_room(300.0);
        let narrow = session.document(&app);
        assert!(narrow.pages[0].height > 1.5 * wide.pages[0].height);

        let at = grind_text::Caret {
            block: 1,
            offset: 4,
        };
        app.insert_text(at, "more ").unwrap();
        session.changed();
        let fresh = Session::new(true);
        fresh.set_room(300.0);
        assert_eq!(session.document(&app).pages, fresh.document(&app).pages);

        let odf = App::new();
        session.changed();
        assert!(!session.document(&odf).continuous);
    }
}
