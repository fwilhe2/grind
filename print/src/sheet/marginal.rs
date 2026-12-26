// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a page has besides its cells: the room its margins, header and footer leave, and the
//! header and footer themselves.

use grind_core::layout::Metrics;
use grind_core::page::pt;
use grind_sheet::look::{self, Align};
use grind_sheet::{Marginal, PageStyle, Piece, Regions, Said};

use super::Face;
use super::body::{Look, set};
use crate::ops::{Mark, Op};

/// The page inside its margins, in points, and what a header and a footer take of it before they
/// are scaled.
pub(super) struct Room {
    pub left: f64,
    pub top: f64,
    width: f64,
    height: f64,
    pub header: f64,
    footer: f64,
}

/// What the fields of a header say on one page.
pub(super) struct Filled<'a> {
    pub sheet: &'a str,
    pub title: &'a str,
    pub number: u32,
    pub count: u32,
    /// Whether it is the first of a run of pages on one style.
    pub first: bool,
}

impl Room {
    pub(super) fn of(page: &PageStyle, face: &Face) -> Self {
        let g = page.geometry;
        let takes = |marginal: &Option<Marginal>| {
            marginal.as_ref().map_or(0.0, |marginal| {
                let all = [
                    Some(&marginal.regions),
                    marginal.first.as_ref(),
                    marginal.even.as_ref(),
                ];
                let tallest = (all.into_iter().flatten())
                    .flat_map(|regions| [&regions.left, &regions.center, &regions.right])
                    .map(|paragraphs| lines(paragraphs).map(|line| height(&line, face)).sum())
                    .fold(0.0, f64::max);
                if marginal.fixed {
                    pt(marginal.height)
                } else {
                    pt(marginal.height).max(tallest + pt(marginal.spacing))
                }
            })
        };
        Room {
            left: pt(g.left),
            top: pt(g.top),
            width: pt(g.width - g.left - g.right),
            height: pt(g.height - g.top - g.bottom),
            header: takes(&page.header),
            footer: takes(&page.footer),
        }
    }

    /// What is left for the cells, across and down, at a scale.
    pub(super) fn body(&self, scale: f64) -> (f64, f64) {
        let down = self.height - (self.header + self.footer) * scale;
        (self.width.max(1.0), down.max(1.0))
    }

    /// The header and the footer of one page.
    pub(super) fn draw(
        &self,
        page: &PageStyle,
        face: &Face,
        filled: &Filled,
        scale: f64,
    ) -> Vec<Op> {
        let foot = self.top + self.height - self.footer * scale;
        let mut out = Vec::new();
        for (marginal, all, top, gap) in [
            (&page.header, self.header, self.top, 0.0),
            (&page.footer, self.footer, foot, 1.0),
        ] {
            let Some(marginal) = marginal else {
                continue;
            };
            let even = marginal
                .even
                .as_ref()
                .filter(|_| filled.number.is_multiple_of(2));
            let first = marginal.first.as_ref().filter(|_| filled.first);
            let regions = first.or(even).unwrap_or(&marginal.regions);
            let ops = self.regions(
                marginal,
                regions,
                page,
                face,
                filled,
                (all - pt(marginal.spacing), scale),
            );
            let at = (
                self.left as f32,
                (top + pt(marginal.spacing) * gap * scale) as f32,
            );
            out.extend(ops.into_iter().map(|op| op.placed(scale as f32, at)));
        }
        out
    }

    fn regions(
        &self,
        marginal: &Marginal,
        regions: &Regions,
        page: &PageStyle,
        face: &Face,
        filled: &Filled,
        (room, scale): (f64, f64),
    ) -> Vec<Op> {
        let left = pt(marginal.left);
        let width = (self.width / scale - left - pt(marginal.right)).max(0.0);
        let mut out = Vec::new();
        for (paragraphs, align) in [
            (&regions.left, Align::Left),
            (&regions.center, Align::Center),
            (&regions.right, Align::Right),
        ] {
            let tall: f64 = lines(paragraphs).map(|line| height(&line, face)).sum();
            let mut top = ((room - tall) / 2.0).max(0.0);
            for line in lines(paragraphs) {
                let said: Vec<(String, Look)> = line
                    .iter()
                    .map(|piece| (says(&piece.said, page, filled), Look::of(&piece.style)))
                    .collect();
                let run: f64 = (said.iter())
                    .map(|(text, look)| face.width(text, &look.text))
                    .sum();
                let ascent = (said.iter())
                    .map(|(_, look)| f64::from(face.ascent(&look.text)))
                    .fold(0.0, f64::max);
                let mut x = left
                    + match align {
                        Align::Left => 0.0,
                        Align::Center => (width - run) / 2.0,
                        Align::Right => width - run,
                    };
                for (text, look) in &said {
                    x += set(
                        &mut out,
                        face,
                        text,
                        look,
                        (x, top + ascent),
                        Mark::Decoration,
                    );
                }
                top += height(&line, face);
            }
        }
        out
    }
}

/// The lines of a region: its paragraphs, each apart at its line breaks.
fn lines(paragraphs: &[Vec<Piece>]) -> impl Iterator<Item = Vec<Piece>> + '_ {
    paragraphs.iter().flat_map(|paragraph| {
        let mut lines = vec![Vec::new()];
        for piece in paragraph {
            let Said::Text(text) = &piece.said else {
                lines.last_mut().expect("one at least").push(piece.clone());
                continue;
            };
            for (i, text) in text.split('\n').enumerate() {
                if i > 0 {
                    lines.push(Vec::new());
                }
                lines.last_mut().expect("one at least").push(Piece {
                    said: Said::Text(text.replace('\t', " ")),
                    style: piece.style.clone(),
                });
            }
        }
        lines
    })
}

fn height(line: &[Piece], face: &Face) -> f64 {
    let styles = line
        .iter()
        .map(|piece| look::text_style(Some(&piece.style)));
    let heights = styles.map(|style| f64::from(face.line_height(&style)));
    heights
        .reduce(f64::max)
        .unwrap_or_else(|| f64::from(face.line_height(&look::text_style(None))))
}

fn says(said: &Said, page: &PageStyle, filled: &Filled) -> String {
    let number = |n| grind_text::numbering::number(n, &page.number_format);
    match said {
        Said::Text(text) => text.clone(),
        Said::SheetName => filled.sheet.to_owned(),
        Said::Page => number(filled.number),
        Said::Pages => number(filled.count),
        Said::Title => filled.title.to_owned(),
    }
}
