// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A frame as a list of things to draw, for either document — what `sheet/paint.rs` and
//! `text/paint.rs` speak and `render.rs` executes. No CoreGraphics in it, so what is drawn where
//! is tested on Linux (decision 9: one drawing path, two callers).

use std::rc::Rc;

use grind_core::color::Rgb;
use grind_core::style::TextStyle;

use crate::metrics::Font;
use crate::sheet::geom::Rect;

/// How strongly an [`Op::Wash`] tints what is under it: enough to read as selected, little enough
/// that a document's red stays red.
pub const WASH: f64 = 0.22;

/// One thing to draw.
#[derive(Clone, Debug, PartialEq)]
pub enum Op {
    /// A filled rectangle — a ground, a fill the document chose, a rule, a caret.
    Fill { rect: Rect, color: Rgb },
    /// A translucent tint over what is already down, at [`WASH`] times `strength` — the
    /// selection at 1, and what an undo just changed as it fades.
    Wash {
        rect: Rect,
        color: Rgb,
        strength: f64,
    },
    /// One line of a **cell's** text whose box starts at `(x, top)`, set in `style` as the grid
    /// sets it, drawn only inside `clip`. The renderer finds the baseline from the font it
    /// resolves `style` to — the same resolution `metrics::CoreText` measured with.
    Text {
        x: f64,
        top: f64,
        text: String,
        style: TextStyle,
        color: Rgb,
        clip: Rect,
    },
    /// A cell's line of text `w` by `h`, turned `degrees` anticlockwise about `centre` (its own
    /// middle), drawn only inside `clip`.
    Turned {
        centre: (f64, f64),
        degrees: f64,
        w: f64,
        h: f64,
        text: String,
        style: TextStyle,
        color: Rgb,
        clip: Rect,
    },
    /// One piece of a line on the **page**, whose box starts at `(x, top)`, set in `font` — the
    /// face its block and its run resolved to, which is exactly what measured it
    /// (`text/face.rs`). Underline and strike are drawn with it, from that font's own metrics.
    Run {
        x: f64,
        top: f64,
        text: String,
        font: Font,
        color: Rgb,
        underline: bool,
        strike: bool,
        clip: Rect,
    },
    /// Pixels already drawn — a printed page's raster, premultiplied RGBA `width` by `height`,
    /// top row first — scaled to fill `rect`. Shared, since a page is drawn again from the same
    /// raster on every paint until it changes.
    Pixels {
        rect: Rect,
        width: u32,
        height: u32,
        rgba: Rc<[u8]>,
    },
    /// A polygon through `points` — a chart's line or one slice of its pie — filled in `fill`
    /// when there is one, and stroked with `stroke`'s colour and width when there is one. Open
    /// when only stroked, closed when filled.
    Path {
        points: Vec<(f64, f64)>,
        fill: Option<Rgb>,
        stroke: Option<(Rgb, f64)>,
    },
}

/// The smallest rectangle holding every point.
fn bounds(points: &[(f64, f64)]) -> Rect {
    let (mut x0, mut y0) = (f64::INFINITY, f64::INFINITY);
    let (mut x1, mut y1) = (f64::NEG_INFINITY, f64::NEG_INFINITY);
    for (x, y) in points {
        (x0, y0, x1, y1) = (x0.min(*x), y0.min(*y), x1.max(*x), y1.max(*y));
    }
    if points.is_empty() {
        Rect::new(0.0, 0.0, 0.0, 0.0)
    } else {
        Rect::new(x0, y0, x1 - x0, y1 - y0)
    }
}

impl Op {
    /// The same thing drawn `(dx, dy)` further on, with nothing cut away — a view whose frame
    /// starts after a header band draws the band's frame shifted by it.
    pub fn shifted(self, dx: f64, dy: f64) -> Op {
        match self {
            Op::Fill { rect, color } => Op::Fill {
                rect: rect.offset(dx, dy),
                color,
            },
            Op::Wash {
                rect,
                color,
                strength,
            } => Op::Wash {
                rect: rect.offset(dx, dy),
                color,
                strength,
            },
            Op::Text {
                x,
                top,
                text,
                style,
                color,
                clip,
            } => Op::Text {
                x: x + dx,
                top: top + dy,
                text,
                style,
                color,
                clip: clip.offset(dx, dy),
            },
            Op::Turned {
                centre: (cx, cy),
                degrees,
                w,
                h,
                text,
                style,
                color,
                clip,
            } => Op::Turned {
                centre: (cx + dx, cy + dy),
                degrees,
                w,
                h,
                text,
                style,
                color,
                clip: clip.offset(dx, dy),
            },
            Op::Run {
                x,
                top,
                text,
                font,
                color,
                underline,
                strike,
                clip,
            } => Op::Run {
                x: x + dx,
                top: top + dy,
                text,
                font,
                color,
                underline,
                strike,
                clip: clip.offset(dx, dy),
            },
            Op::Pixels {
                rect,
                width,
                height,
                rgba,
            } => Op::Pixels {
                rect: rect.offset(dx, dy),
                width,
                height,
                rgba,
            },
            Op::Path {
                points,
                fill,
                stroke,
            } => Op::Path {
                points: points.into_iter().map(|(x, y)| (x + dx, y + dy)).collect(),
                fill,
                stroke,
            },
        }
    }

    /// The same thing drawn `(dx, dy)` further on, kept inside `clip` — how one part of a frame
    /// (a header band, the cells) is placed in the whole.
    pub fn placed(self, dx: f64, dy: f64, clip: &Rect) -> Option<Op> {
        match self {
            Op::Fill { rect, color } => {
                let rect = rect.offset(dx, dy).intersection(clip);
                (!rect.is_empty()).then_some(Op::Fill { rect, color })
            }
            Op::Wash {
                rect,
                color,
                strength,
            } => {
                let rect = rect.offset(dx, dy).intersection(clip);
                (!rect.is_empty()).then_some(Op::Wash {
                    rect,
                    color,
                    strength,
                })
            }
            Op::Text {
                x,
                top,
                text,
                style,
                color,
                clip: own,
            } => {
                let clip = own.offset(dx, dy).intersection(clip);
                (!clip.is_empty()).then_some(Op::Text {
                    x: x + dx,
                    top: top + dy,
                    text,
                    style,
                    color,
                    clip,
                })
            }
            Op::Turned {
                centre: (cx, cy),
                degrees,
                w,
                h,
                text,
                style,
                color,
                clip: own,
            } => {
                let clip = own.offset(dx, dy).intersection(clip);
                (!clip.is_empty()).then_some(Op::Turned {
                    centre: (cx + dx, cy + dy),
                    degrees,
                    w,
                    h,
                    text,
                    style,
                    color,
                    clip,
                })
            }
            Op::Run {
                x,
                top,
                text,
                font,
                color,
                underline,
                strike,
                clip: own,
            } => {
                let clip = own.offset(dx, dy).intersection(clip);
                (!clip.is_empty()).then_some(Op::Run {
                    x: x + dx,
                    top: top + dy,
                    text,
                    font,
                    color,
                    underline,
                    strike,
                    clip,
                })
            }
            // A page is drawn whole or not at all: cutting one would need the renderer to
            // clip, and a page straddling a band's edge is not a case any frame has.
            Op::Pixels {
                rect,
                width,
                height,
                rgba,
            } => {
                let rect = rect.offset(dx, dy);
                (!rect.intersection(clip).is_empty()).then_some(Op::Pixels {
                    rect,
                    width,
                    height,
                    rgba,
                })
            }
            // A path is the same: whole, when any of it is inside, and the band clips it in the
            // renderer the way a chart frame straddling the header band needs.
            path @ Op::Path { .. } => {
                let path = path.shifted(dx, dy);
                let Op::Path { points, .. } = &path else {
                    unreachable!()
                };
                let mut reach = bounds(points);
                // A level or upright line has no area and still meets the band.
                (reach.w, reach.h) = (reach.w.max(1.0), reach.h.max(1.0));
                (!reach.intersection(clip).is_empty()).then_some(path)
            }
        }
    }
}
