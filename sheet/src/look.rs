// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! How a cell's text is set in its box, as far as the document and the value decide: where it sits
//! across and down, and whether it is bold or italic — so no shell decides it in its painting
//! code. Colour is `grind_core::color`'s.

use crate::formula::value::FormulaError;
use crate::model::CellValue;
use crate::style::{CellStyle, EDGES, border_parts};
use grind_core::color::{self, Rgb};

/// Where a cell's text sits across its box.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Align {
    Left,
    Center,
    Right,
}

/// Where a cell's text sits down its box.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum VAlign {
    Top,
    #[default]
    Middle,
    Bottom,
}

/// Where a value's type puts it when the document does not say: numbers right, text left, a
/// boolean or an error centred (`doc/sheet-shell.md`), so a column of figures lines up and a
/// number read as text shows. An error is a value spelled exactly as one of the error names — `#
/// of items` is text.
#[must_use]
pub fn by_type(value: &CellValue) -> Align {
    match value {
        CellValue::Number(_) => Align::Right,
        CellValue::Bool(_) => Align::Center,
        CellValue::Text(text) if is_error(text) => Align::Center,
        CellValue::Text(_) | CellValue::Empty => Align::Left,
    }
}

/// Whether `text` is an error's own name (`#DIV/0!`, `#N/A`) rather than text starting with `#`.
fn is_error(text: &str) -> bool {
    FormulaError::from_name(text).is_some_and(|error| error.name().eq_ignore_ascii_case(text))
}

/// `fo:text-align` as a left-to-right grid draws it: `start`/`end` and the `left`/`right` other
/// producers write. Anything else — `justify`, or a value from a newer ODF — is `None`, and the
/// value's own rule applies (R5).
#[must_use]
pub fn by_style(value: &str) -> Option<Align> {
    match value {
        "start" | "left" => Some(Align::Left),
        "center" => Some(Align::Center),
        "end" | "right" => Some(Align::Right),
        _ => None,
    }
}

/// Where a cell's text sits across its box: the style's alignment, else the value type's.
pub fn align(value: &CellValue, style: Option<&CellStyle>) -> Align {
    style
        .and_then(|style| style.align.as_deref())
        .and_then(by_style)
        .unwrap_or_else(|| by_type(value))
}

/// `zoom` kept where a grid is still one, 25% to 400%: past these a cell is unreadable or fills the
/// window by itself.
#[must_use]
pub fn within_zoom(zoom: f64) -> f64 {
    zoom.clamp(0.25, 4.0)
}

/// Where a cell's text sits down its box: `style:vertical-align`'s `top` and `middle`, else the
/// bottom, where LibreOffice puts it (`doc/ods-format.md` §5.1).
#[must_use]
pub fn valign(style: Option<&CellStyle>) -> VAlign {
    match style.and_then(|style| style.vertical_align.as_deref()) {
        Some("top") => VAlign::Top,
        Some("middle") => VAlign::Middle,
        _ => VAlign::Bottom,
    }
}

/// Whether a cell's text is bold: `fo:font-weight` of `bold`, or 600 and up.
#[must_use]
pub fn is_bold(style: Option<&CellStyle>) -> bool {
    bold_weight(style.and_then(|style| style.font_weight.as_deref()))
}

/// Whether a cell's text is set italic — `italic`, or `oblique`, which a grid draws the same.
#[must_use]
pub fn is_italic(style: Option<&CellStyle>) -> bool {
    italic_style(style.and_then(|style| style.font_style.as_deref()))
}

/// [`is_bold`]'s rule over a raw `fo:font-weight`.
#[must_use]
pub fn bold_weight(weight: Option<&str>) -> bool {
    match weight {
        Some("bold") => true,
        Some(other) => other.parse::<u32>().is_ok_and(|weight| weight >= 600),
        None => false,
    }
}

/// [`is_italic`]'s rule over the raw `fo:font-style`.
#[must_use]
pub fn italic_style(style: Option<&str>) -> bool {
    matches!(style, Some("italic" | "oblique"))
}

/// How tall a row must be for `laid` set in a cell of `style`: its height, or for turned text the
/// height of the turned box — `width·|sin θ| + height·|cos θ|`, LibreOffice's optimal height to
/// within a point (`doc/ods-format.md` §5.4).
pub fn needed_height(laid: &grind_core::layout::Layout, style: Option<&CellStyle>) -> f32 {
    let height = laid.height();
    match style.and_then(CellStyle::rotation_degrees) {
        Some(degrees) => {
            let width = laid.lines().iter().map(|l| l.width).fold(0.0, f32::max);
            let turn = degrees.to_radians() as f32;
            width * turn.sin().abs() + height * turn.cos().abs()
        }
        None => height,
    }
}

/// Whether a cell can need a taller row than the default and so has to be laid out: it wraps,
/// breaks a line (which LibreOffice grows a row for, wrapping or not), or is larger or turned.
#[must_use]
pub fn grows_row(style: Option<&CellStyle>, text: &str) -> bool {
    wraps(style)
        || text.contains('\n')
        || style.is_some_and(|s| s.font_size.is_some() || s.rotation.is_some())
}

/// Whether a cell's text wraps at its column's width rather than running on — `fo:wrap-option`.
#[must_use]
pub fn wraps(style: Option<&CellStyle>) -> bool {
    style.is_some_and(|style| style.wrap.as_deref() == Some("wrap"))
}

/// The padding either side of a number `text` wide in a cell `room` wide: `pad`, or as much less
/// as keeps the number whole, down to `min`. A column fitted in another program's narrower face
/// then shows its numbers tight against the gridlines rather than as hashes.
#[must_use]
pub fn number_pad(text: f64, room: f64, pad: f64, min: f64) -> f64 {
    pad.min((room - text) / 2.0).max(min.min(pad))
}

/// The size a cell that names none is set in, in points — `style:default-style`'s `fo:font-size`
/// in every document LibreOffice writes.
pub const DEFAULT_FONT_PT: f64 = 10.0;

/// A cell's `fo:font-size` as a multiple of [`DEFAULT_FONT_PT`], or `None` for a size not read (a
/// percentage, another unit). A multiple, because a shell draws its default cell in its own UI
/// font, and a cell made twice as large must be twice that. Drawing and measuring share this, so a
/// cell is never drawn at one size and measured at another.
#[must_use]
pub fn font_scale(font_size: Option<&str>) -> Option<f64> {
    font_size
        .and_then(|size| size.strip_suffix("pt"))
        .and_then(|points| points.trim().parse::<f64>().ok())
        .filter(|points| *points > 0.0)
        .map(|points| points / DEFAULT_FONT_PT)
}

/// The four style properties that change how wide a cell's text is, for `grind_core::layout`. No
/// family: cells do not carry one.
#[must_use]
pub fn text_style(style: Option<&CellStyle>) -> grind_core::style::TextStyle {
    grind_core::style::TextStyle {
        font_size: style.and_then(|s| s.font_size.clone()),
        font_weight: style.and_then(|s| s.font_weight.clone()),
        font_style: style.and_then(|s| s.font_style.clone()),
        ..grind_core::style::TextStyle::default()
    }
}

/// One filled rectangle of a border — `(x, y, width, height)` in the cell's unit, and its colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Stroke {
    pub rect: (f64, f64, f64, f64),
    pub color: Rgb,
}

/// A cell's own borders as rectangles, each centred on its grid line, so a cell's right border and
/// its neighbour's left one coincide. A border is ODF's three parts ([`border_parts`]), at least
/// one device pixel (`hairline`) thick, in the document's colour lifted for a dark page
/// (`color::document_ink`), and `double` as two lines with a gap. `none`, `hidden` and unreadable
/// borders draw nothing (R5). `cell` is `(x, y, w, h)`. `dashed` and `dotted` are runs of short
/// strokes in step from the origin, so one ruled line reads as one across many cells.
pub fn border_strokes(
    cell: (f64, f64, f64, f64),
    style: &CellStyle,
    page: Rgb,
    dark: bool,
    hairline: f64,
) -> Vec<Stroke> {
    let (x, y, w, h) = cell;
    let mut out = Vec::new();
    if w <= 0.0 || h <= 0.0 {
        return out;
    }
    for (edge, border) in style.borders.iter().enumerate() {
        let Some((points, line, ink)) = border.as_deref().and_then(border_parts) else {
            continue;
        };
        if matches!(line, "none" | "hidden") || points <= 0.0 {
            continue;
        }
        let Some(own) = color::parse(ink) else {
            continue;
        };
        let color = color::document_ink(Some(own), None, page, own, dark);
        let width = points.max(hairline);
        let at = match EDGES[edge] {
            "left" => x,
            "right" => x + w,
            "top" => y,
            _ => y + h,
        } - hairline / 2.0;
        let vertical = matches!(EDGES[edge], "left" | "right");
        let strokes: Vec<(f64, f64)> = match line {
            "double" | "double-thin" => {
                let thin = (width / 3.0).max(hairline);
                let gap = thin.max(hairline);
                vec![(at - gap / 2.0 - thin, thin), (at + gap / 2.0, thin)]
            }
            _ => vec![(at - width / 2.0, width)],
        };
        let (start, length) = if vertical { (y, h) } else { (x, w) };
        let runs = match line {
            // LibreOffice's own dash kinds drawn as the nearest ODF one.
            "dashed" | "fine-dashed" | "dash-dot" | "dash-dot-dot" => {
                dashes(start, start + length, 3.0 * width, 2.0 * width)
            }
            "dotted" => dashes(start, start + length, width, width),
            _ => vec![(start, length)],
        };
        for (from, thickness) in strokes {
            for &(along, run) in &runs {
                let rect = if vertical {
                    (from, along, thickness, run)
                } else {
                    (along, from, run, thickness)
                };
                out.push(Stroke { rect, color });
            }
        }
    }
    out
}

/// A trace's outline round an area `(x, y, w, h)`, inside its edge, as rectangles: solid round
/// what the traced cell reads, dashed round what reads it, two `unit`s thick one level away and one
/// further. `unit` is a point in the caller's pixels.
#[must_use]
pub fn trace_outline(
    area: (f64, f64, f64, f64),
    mark: crate::graph::Mark,
    unit: f64,
) -> Vec<(f64, f64, f64, f64)> {
    let (x, y, w, h) = area;
    if w <= 0.0 || h <= 0.0 {
        return Vec::new();
    }
    let weight = (if mark.direct { 2.0 } else { 1.0 } * unit).max(1.0);
    let runs = |start: f64, length: f64| {
        if mark.reads {
            vec![(start, length)]
        } else {
            dashes(start, start + length, 4.0 * unit, 3.0 * unit)
        }
    };
    let mut out = Vec::new();
    for (along, run) in runs(x, w) {
        out.push((along, y, run, weight));
        out.push((along, y + h - weight, run, weight));
    }
    for (along, run) in runs(y, h) {
        out.push((x, along, weight, run));
        out.push((x + w - weight, along, weight, run));
    }
    out
}

/// The `on` lengths of an `on`/`off` pattern counted from zero that fall within `start..end`,
/// as `(from, length)`.
fn dashes(start: f64, end: f64, on: f64, off: f64) -> Vec<(f64, f64)> {
    let period = on + off;
    let first = (start / period).floor() as i64;
    let past = (end / period).ceil() as i64;
    (first..past)
        .map(|nth| nth as f64 * period)
        .map(|at| (at.max(start), (at + on).min(end)))
        .filter(|(from, to)| to > from)
        .map(|(from, to)| (from, to - from))
        .collect()
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_number_gives_up_padding_before_it_is_hashes() {
        use super::number_pad;
        assert_eq!(number_pad(60.0, 80.0, 6.0, 1.0), 6.0, "room to spare");
        assert_eq!(number_pad(74.0, 80.0, 6.0, 1.0), 3.0, "squeezed");
        assert_eq!(
            number_pad(90.0, 80.0, 6.0, 1.0),
            1.0,
            "never under the least"
        );
    }

    use super::*;

    fn styled(set: impl FnOnce(&mut CellStyle)) -> CellStyle {
        let mut style = CellStyle::default();
        set(&mut style);
        style
    }

    /// A bottom border alone, on a 10 × 10 cell at `x`, a point a device pixel.
    fn bottom(x: f64, border: &str) -> Vec<(f64, f64)> {
        let style = styled(|s| s.borders[3] = Some(border.to_owned()));
        border_strokes((x, 0.0, 10.0, 10.0), &style, (255, 255, 255), false, 1.0)
            .into_iter()
            .map(|stroke| (stroke.rect.0, stroke.rect.2))
            .collect()
    }

    #[test]
    fn a_trace_reads_solid_and_is_read_dashed_thicker_one_level_away() {
        use crate::graph::Mark;
        let read = trace_outline(
            (10.0, 20.0, 40.0, 14.0),
            Mark {
                reads: true,
                direct: true,
            },
            1.0,
        );
        assert_eq!(
            read,
            [
                (10.0, 20.0, 40.0, 2.0),
                (10.0, 32.0, 40.0, 2.0),
                (10.0, 20.0, 2.0, 14.0),
                (48.0, 20.0, 2.0, 14.0),
            ]
        );
        let reader = trace_outline(
            (0.0, 0.0, 14.0, 7.0),
            Mark {
                reads: false,
                direct: false,
            },
            1.0,
        );
        assert!(reader.iter().all(|rect| rect.2.min(rect.3) == 1.0));
        let top: Vec<_> = reader.iter().filter(|r| r.1 == 0.0 && r.3 == 1.0).collect();
        assert_eq!(top, [&(0.0, 0.0, 4.0, 1.0), &(7.0, 0.0, 4.0, 1.0)]);
        // Two pixels a point: twice the weight, twice the dashes.
        let doubled = trace_outline(
            (0.0, 0.0, 28.0, 14.0),
            Mark {
                reads: false,
                direct: true,
            },
            2.0,
        );
        let top: Vec<_> = doubled.iter().filter(|r| r.1 == 0.0 && r.2 > r.3).collect();
        assert_eq!(top, [&(0.0, 0.0, 8.0, 4.0), &(14.0, 0.0, 8.0, 4.0)]);
        assert_eq!(
            trace_outline(
                (0.0, 0.0, 0.0, 7.0),
                Mark {
                    reads: true,
                    direct: true
                },
                1.0
            ),
            []
        );
    }

    #[test]
    fn a_dashed_or_dotted_border_is_cut_in_step_across_cells() {
        assert_eq!(bottom(0.0, "1pt solid #000000"), [(0.0, 10.0)]);
        assert_eq!(bottom(0.0, "1pt double #000000").len(), 2);
        assert_eq!(bottom(0.0, "1pt dashed #000000"), [(0.0, 3.0), (5.0, 3.0)]);
        // The next cell carries on the pattern rather than starting it again.
        assert_eq!(
            bottom(12.0, "1pt dashed #000000"),
            [(12.0, 1.0), (15.0, 3.0), (20.0, 2.0)]
        );
        assert_eq!(bottom(0.0, "1pt dotted #000000").len(), 5);
        assert_eq!(bottom(0.0, "1pt dotted #000000")[1], (2.0, 1.0));
        assert!(
            bottom(0.0, "1pt none #000000").is_empty(),
            "{:?}",
            bottom(0.0, "1pt none #000000")
        );
        assert_eq!(bottom(0.0, "1pt dash-dot #000000").len(), 2);
        assert_eq!(bottom(0.0, "1pt double-thin #000000").len(), 2);
    }

    /// Every edge where it belongs, half a hairline up and left of its grid line.
    #[test]
    fn each_edge_is_drawn_on_its_own_side() {
        let round = |v: f64| (v * 1e6).round() / 1e6;
        let drawn = |cell, border: &str, hairline| {
            EDGES
                .iter()
                .enumerate()
                .map(|(edge, name)| {
                    let style = styled(|s| s.borders[edge] = Some(border.to_owned()));
                    let rects: Vec<_> =
                        border_strokes(cell, &style, (255, 255, 255), false, hairline)
                            .into_iter()
                            .map(|stroke| stroke.rect)
                            .map(|(x, y, w, h)| (round(x), round(y), round(w), round(h)))
                            .collect();
                    (*name, rects)
                })
                .collect::<std::collections::BTreeMap<_, _>>()
        };
        let cell = (100.0, 200.0, 40.0, 20.0);
        let solid = drawn(cell, "2pt solid #000000", 1.0);
        assert_eq!(solid["left"], [(98.5, 200.0, 2.0, 20.0)]);
        assert_eq!(solid["right"], [(138.5, 200.0, 2.0, 20.0)]);
        assert_eq!(solid["top"], [(100.0, 198.5, 40.0, 2.0)]);
        assert_eq!(solid["bottom"], [(100.0, 218.5, 40.0, 2.0)]);
        // Two lines of a third each, and a gap as wide between them.
        let double = drawn(cell, "6pt double #000000", 0.5);
        assert_eq!(
            double["top"],
            [(100.0, 196.75, 40.0, 2.0), (100.0, 200.75, 40.0, 2.0)]
        );
        // Three widths on, two off, counted from the page's own edge.
        let dashed = drawn(cell, "2pt dashed #000000", 1.0);
        assert_eq!(
            dashed["left"],
            [(98.5, 200.0, 2.0, 6.0), (98.5, 210.0, 2.0, 6.0)]
        );
        for flat in [(0.0, 0.0, 0.0, 20.0), (0.0, 0.0, 40.0, 0.0)] {
            let none = drawn(flat, "2pt solid #000000", 1.0);
            assert!(none.values().all(Vec::is_empty), "{none:?}");
        }
    }

    #[test]
    fn a_dash_that_ends_where_the_line_starts_is_not_drawn() {
        assert_eq!(dashes(3.0, 8.0, 3.0, 2.0), [(5.0, 3.0)]);
        assert_eq!(dashes(101.0, 105.0, 3.0, 2.0), [(101.0, 2.0)]);
        assert_eq!(dashes(-4.0, 1.0, 3.0, 2.0), [(-4.0, 2.0), (0.0, 1.0)]);
    }

    /// Turned text needs the height of the box it turns in.
    #[test]
    fn a_turned_cell_is_as_tall_as_its_text_reaches() {
        use grind_core::layout::{Fixed, Fragment, wrap};
        let plain = text_style(None);
        let fragment = Fragment {
            text: "eight ch",
            style: &plain,
        };
        let laid = wrap(&[fragment], 0.0, &Fixed);
        let (width, height) = (laid.lines()[0].width, laid.height());
        assert_ne!(width, height);
        let turned = |degrees: Option<&str>| {
            let style = styled(|s| s.rotation = degrees.map(str::to_owned));
            needed_height(&laid, Some(&style))
        };
        let near = |a: f32, b: f32| assert!((a - b).abs() < 1e-3, "{a} is not {b}");
        near(needed_height(&laid, None), height);
        near(turned(None), height);
        near(turned(Some("90")), width);
        near(turned(Some("180")), height);
        near(turned(Some("30")), width * 0.5 + height * 0.866_025_4);
        near(turned(Some("330")), width * 0.5 + height * 0.866_025_4);
    }

    #[test]
    fn a_row_is_measured_only_for_a_cell_that_may_need_more() {
        assert!(!grows_row(None, "one line"));
        assert!(!grows_row(
            Some(&styled(|s| s.color = Some("#ff0000".into()))),
            "x"
        ));
        assert!(grows_row(None, "two\nlines"));
        assert!(grows_row(
            Some(&styled(|s| s.wrap = Some("wrap".into()))),
            "x"
        ));
        assert!(grows_row(
            Some(&styled(|s| s.font_size = Some("20pt".into()))),
            "x"
        ));
        assert!(grows_row(
            Some(&styled(|s| s.rotation = Some("45".into()))),
            "x"
        ));
    }

    #[test]
    fn a_cells_text_is_measured_in_its_weight_slant_and_size() {
        let style = styled(|s| {
            s.font_size = Some("12pt".into());
            s.font_weight = Some("bold".into());
            s.font_style = Some("italic".into());
        });
        let text = text_style(Some(&style));
        assert_eq!(text.font_size.as_deref(), Some("12pt"));
        assert_eq!(text.font_weight.as_deref(), Some("bold"));
        assert_eq!(text.font_style.as_deref(), Some("italic"));
    }

    #[test]
    fn a_values_type_decides_where_it_sits() {
        assert_eq!(by_type(&CellValue::Number(1.5)), Align::Right);
        assert_eq!(by_type(&CellValue::Text("Rent".into())), Align::Left);
        assert_eq!(by_type(&CellValue::Bool(true)), Align::Center);
        assert_eq!(by_type(&CellValue::Text("#DIV/0!".into())), Align::Center);
        assert_eq!(by_type(&CellValue::Text("#N/A".into())), Align::Center);
        // A label that starts with `#` is a label.
        assert_eq!(by_type(&CellValue::Text("# of items".into())), Align::Left);
        assert_eq!(by_type(&CellValue::Text("#hashtag".into())), Align::Left);
        assert_eq!(by_type(&CellValue::Empty), Align::Left);
    }

    #[test]
    fn the_style_overrides_the_type_and_an_unknown_value_does_not() {
        let number = CellValue::Number(3.0);
        let centred = styled(|s| s.align = Some("center".into()));
        assert_eq!(align(&number, Some(&centred)), Align::Center);
        let start = styled(|s| s.align = Some("start".into()));
        assert_eq!(align(&number, Some(&start)), Align::Left);
        let right = styled(|s| s.align = Some("right".into()));
        assert_eq!(
            align(&CellValue::Text("x".into()), Some(&right)),
            Align::Right
        );
        let justify = styled(|s| s.align = Some("justify".into()));
        assert_eq!(
            align(&number, Some(&justify)),
            Align::Right,
            "tolerated, not obeyed"
        );
        assert_eq!(align(&number, None), Align::Right);
    }

    #[test]
    fn vertical_alignment_is_the_bottom_unless_the_cell_says() {
        assert_eq!(valign(None), VAlign::Bottom);
        let top = styled(|s| s.vertical_align = Some("top".into()));
        assert_eq!(valign(Some(&top)), VAlign::Top);
        let middle = styled(|s| s.vertical_align = Some("middle".into()));
        assert_eq!(valign(Some(&middle)), VAlign::Middle);
        let automatic = styled(|s| s.vertical_align = Some("automatic".into()));
        assert_eq!(valign(Some(&automatic)), VAlign::Bottom);
    }

    #[test]
    fn a_font_size_is_a_multiple_of_the_default() {
        assert_eq!(font_scale(Some("20pt")), Some(2.0));
        assert_eq!(font_scale(Some("10pt")), Some(1.0));
        assert_eq!(font_scale(Some("120%")), None, "not a size this reads");
        assert_eq!(font_scale(Some("0pt")), None);
        assert_eq!(font_scale(None), None);
        let big = styled(|s| s.font_size = Some("14pt".into()));
        assert_eq!(text_style(Some(&big)).font_size.as_deref(), Some("14pt"));
        assert_eq!(text_style(None), grind_core::style::TextStyle::default());
    }

    #[test]
    fn weight_six_hundred_and_up_is_bold_and_oblique_is_italic() {
        assert!(!is_bold(None));
        assert!(is_bold(Some(&styled(
            |s| s.font_weight = Some("bold".into())
        ))));
        assert!(is_bold(Some(&styled(
            |s| s.font_weight = Some("600".into())
        ))));
        assert!(!is_bold(Some(&styled(
            |s| s.font_weight = Some("500".into())
        ))));
        assert!(!is_bold(Some(&styled(
            |s| s.font_weight = Some("normal".into())
        ))));
        assert!(is_italic(Some(&styled(
            |s| s.font_style = Some("oblique".into())
        ))));
        assert!(!is_italic(Some(&styled(
            |s| s.font_style = Some("normal".into())
        ))));
        assert!(wraps(Some(&styled(|s| s.wrap = Some("wrap".into())))));
        assert!(!wraps(None));
    }
}
