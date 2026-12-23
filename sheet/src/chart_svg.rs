// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A chart as an SVG document: [`crate::chart_paint`]'s marks as elements, text as text.

use std::fmt::Write as _;

use grind_core::color::Rgb;
use grind_core::layout::Metrics;

use crate::chart_paint::{Colours, Mark, Rect, picture};
use crate::{Chart, ChartData};

/// How the words are set. Its metrics must measure the same face at the same size.
#[derive(Clone, Copy, Debug)]
pub struct Words<'a> {
    pub size: f64,
    /// `None` is the page's own.
    pub family: Option<&'a str>,
    /// How far under the top of its line a word stands; `None` leaves that to whoever draws it.
    pub ascent: Option<f64>,
}

/// The whole `<svg>` for one chart, drawn `w` by `h` and as big as what holds it. Every value reaching it is a number, a colour or
/// escaped text.
pub fn svg(
    chart: &Chart,
    data: &ChartData,
    (w, h): (f64, f64),
    colours: &Colours,
    metrics: &dyn Metrics,
    words: Words,
) -> String {
    let mut out = format!(
        "<svg viewBox=\"0 0 {w:.1} {h:.1}\" preserveAspectRatio=\"none\" \
         xmlns=\"http://www.w3.org/2000/svg\" font-size=\"{}\"",
        words.size
    );
    if let Some(family) = words.family {
        let _ = write!(out, " font-family=\"{}\"", escape(family));
    }
    out.push('>');
    for mark in picture(chart, data, Rect::new(0.0, 0.0, w, h), colours, metrics).marks {
        put(&mut out, mark, words.ascent);
    }
    out.push_str("</svg>");
    out
}

fn put(out: &mut String, mark: Mark, ascent: Option<f64>) {
    let color = |(r, g, b): Rgb| format!("#{r:02x}{g:02x}{b:02x}");
    let points = |points: &[(f64, f64)]| {
        points
            .iter()
            .map(|(x, y)| format!("{x:.1},{y:.1}"))
            .collect::<Vec<_>>()
            .join(" ")
    };
    let _ = match mark {
        Mark::Fill { rect, color: c } => write!(
            out,
            "<rect x=\"{:.1}\" y=\"{:.1}\" width=\"{:.1}\" height=\"{:.1}\" fill=\"{}\"/>",
            rect.x,
            rect.y,
            rect.w,
            rect.h,
            color(c)
        ),
        Mark::Path {
            points: at,
            fill: Some(fill),
            stroke,
        } => {
            let stroke = stroke.map_or(String::new(), |(c, w)| {
                format!(" stroke=\"{}\" stroke-width=\"{w}\"", color(c))
            });
            write!(
                out,
                "<path d=\"M{}Z\" fill=\"{}\"{stroke}/>",
                points(&at).replace(' ', " L"),
                color(fill)
            )
        }
        Mark::Path {
            points: at,
            fill: None,
            stroke: Some((c, w)),
        } => write!(
            out,
            "<polyline points=\"{}\" fill=\"none\" stroke=\"{}\" stroke-width=\"{w}\" \
             stroke-linejoin=\"round\" stroke-linecap=\"round\"/>",
            points(&at),
            color(c)
        ),
        Mark::Path { .. } => Ok(()),
        Mark::Text {
            x,
            top,
            text,
            style,
            color: c,
            turn,
            ..
        } => {
            let weight = match style.font_weight.as_deref() {
                Some("bold") => " font-weight=\"bold\"",
                _ => "",
            };
            // The core turns counter-clockwise about the box's top-left corner; SVG clockwise.
            let turn = if turn == 0.0 {
                String::new()
            } else {
                format!(" transform=\"rotate({:.1} {x:.1} {top:.1})\"", -turn)
            };
            let y = match ascent {
                Some(ascent) => format!("y=\"{:.1}\"", top + ascent),
                None => format!("y=\"{top:.1}\" dominant-baseline=\"text-before-edge\""),
            };
            write!(
                out,
                "<text x=\"{x:.1}\" {y} fill=\"{}\"{weight}{turn}>{}</text>",
                color(c),
                escape(&text)
            )
        }
    };
}

/// A chart's text is the document's, so it can be anything at all: `<`, or a control character,
/// which XML has no way to say.
fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c if c.is_control() || matches!(c, '\u{fffe}' | '\u{ffff}') => out.push(' '),
            c => out.push(c),
        }
    }
    out
}
