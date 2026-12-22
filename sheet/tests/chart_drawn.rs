// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Every mark of a chart, held to a drawing of it that a person can open and look at:
//! `sheet/tests/data/charts/*.svg`. Each also carries what a pointer finds where, as a map with a
//! letter for each thing on the chart.
//!
//! A drawing that is meant to change: look at the one the failing test writes under `target/`,
//! then copy it over the old one.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use grind_core::color::Rgb;
use grind_core::layout::Metrics;
use grind_core::style::TextStyle;
use grind_sheet::chart::Series;
use grind_sheet::chart_paint::{self, Colours, Mark, Picture, Rect, Target};
use grind_sheet::{Chart, ChartAxis, ChartData, ChartKind, ChartLegend, ChartScale};

/// Six units a letter, seven in bold, and twelve or fourteen a line.
struct Letters;

impl Metrics for Letters {
    fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
        let each = if style.font_weight.is_some() {
            7.0
        } else {
            6.0
        };
        out.extend((1..=text.chars().count()).map(|n| n as f32 * each));
    }

    fn line_height(&self, style: &TextStyle) -> f32 {
        if style.font_weight.is_some() {
            14.0
        } else {
            12.0
        }
    }
}

const LIGHT: Colours = Colours {
    page: (255, 255, 255),
    ink: (0, 0, 0),
    grid: (200, 200, 200),
    accent: (0, 0, 255),
    dark: false,
};

const DARK: Colours = Colours {
    page: (30, 30, 30),
    ink: (240, 240, 240),
    grid: (80, 80, 80),
    accent: (255, 200, 0),
    dark: true,
};

/// A chart of `kind` over `series`, each its name and values, with names for the categories.
fn chart(kind: ChartKind, names: &[&str], series: &[(&str, &[f64])]) -> (Chart, ChartData) {
    let mut chart = Chart::new(kind, "0cm".into(), "0cm".into(), "1cm".into(), "1cm".into());
    chart.series = series
        .iter()
        .map(|_| Series {
            values: "A1".into(),
            label: None,
            color: None,
            point_colors: Vec::new(),
            name: None,
            kind: None,
        })
        .collect();
    let data = ChartData {
        kind,
        categories: names.iter().map(|name| (*name).to_owned()).collect(),
        series: series
            .iter()
            .map(|(name, values)| ((*name).to_owned(), values.to_vec()))
            .collect(),
        value_format: None,
        kinds: Vec::new(),
        stacked: false,
        reversed: false,
    };
    (chart, data)
}

fn titled(label: &str, tick_labels: bool, gridlines: bool) -> ChartAxis {
    ChartAxis {
        label: Some(label.to_owned()),
        tick_labels,
        gridlines,
        ..ChartAxis::default()
    }
}

fn hex((r, g, b): Rgb) -> String {
    format!("#{r:02x}{g:02x}{b:02x}")
}

/// A number as a drawing writes it: to a hundredth, and never a negative nothing.
fn n(value: f64) -> String {
    let text = format!("{value:.2}");
    let text = text.trim_end_matches('0').trim_end_matches('.');
    if text == "-0" { "0" } else { text }.to_owned()
}

fn rect(at: Rect) -> String {
    let (x, y, w, h) = (n(at.x), n(at.y), n(at.w), n(at.h));
    format!("x=\"{x}\" y=\"{y}\" width=\"{w}\" height=\"{h}\"")
}

/// `picture` as a drawing, over the map of what is hit where.
fn svg(picture: &Picture, data: &ChartData, frame: Rect) -> String {
    let mut out = String::new();
    let (w, h) = (frame.right() + frame.x, frame.bottom() + frame.y);
    writeln!(
        out,
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}\" height=\"{h}\" \
         font-family=\"monospace\" font-size=\"10\">"
    )
    .unwrap();
    for mark in &picture.marks {
        match mark {
            Mark::Fill { rect: at, color } => {
                writeln!(out, "<rect {} fill=\"{}\"/>", rect(*at), hex(*color)).unwrap();
            }
            Mark::Text {
                x,
                top,
                text,
                style,
                color,
                clip,
                turn,
            } => {
                assert_eq!(*clip, frame, "text is cut at the chart's edge");
                let (x, top, width) = (n(*x), n(*top), chart_paint::width(&Letters, text, style));
                write!(
                    out,
                    "<text x=\"{x}\" y=\"{top}\" dy=\"10\" textLength=\"{width}\" fill=\"{}\"",
                    hex(*color)
                )
                .unwrap();
                if style.font_weight.is_some() {
                    out.push_str(" font-weight=\"bold\"");
                }
                if *turn != 0.0 {
                    write!(out, " transform=\"rotate(-{turn} {x} {top})\"").unwrap();
                }
                writeln!(out, ">{text}</text>").unwrap();
            }
            Mark::Path {
                points,
                fill,
                stroke,
            } => {
                let each: Vec<String> = points
                    .iter()
                    .map(|(x, y)| format!("{},{}", n(*x), n(*y)))
                    .collect();
                let shape = if fill.is_some() {
                    "polygon"
                } else {
                    "polyline"
                };
                let fill = fill.map_or("none".to_owned(), hex);
                write!(out, "<{shape} fill=\"{fill}\"").unwrap();
                if let Some((color, width)) = stroke {
                    write!(out, " stroke=\"{}\" stroke-width=\"{width}\"", hex(*color)).unwrap();
                }
                writeln!(out, " points=\"{}\"/>", each.join(" ")).unwrap();
            }
        }
    }
    if let Some(plot) = picture.plot {
        writeln!(out, "<rect {} fill=\"none\"/>", rect(plot)).unwrap();
    }
    out.push_str("<!--\n");
    // The middle of each square of five units: a letter for what is there, in the order found.
    let mut letters: BTreeMap<String, char> = BTreeMap::new();
    let mut key = String::new();
    let mut y = frame.y + 2.5;
    while y < frame.bottom() {
        let mut row = String::new();
        let mut x = frame.x + 2.5;
        while x < frame.right() {
            row.push(match picture.target_at(x, y, data) {
                None => '.',
                Some(target) => {
                    let told = picture.describe(x, y, data);
                    let what = format!("{target:?} {}", told.unwrap_or_default());
                    let next = ('A'..='Z')
                        .chain('a'..='z')
                        .nth(letters.len())
                        .unwrap_or('+');
                    *letters.entry(what).or_insert_with_key(|what| {
                        writeln!(key, "{next} {}", what.trim_end()).unwrap();
                        next
                    })
                }
            });
            x += 5.0;
        }
        writeln!(out, "{}", row.trim_end_matches('.')).unwrap();
        y += 5.0;
    }
    write!(out, "{key}-->\n</svg>\n").unwrap();
    out
}

/// Hold `chart`, drawn `w` by `h`, to `sheet/tests/data/charts/<name>.svg`.
fn hold(name: &str, (chart, data): &(Chart, ChartData), colours: &Colours, w: f64, h: f64) {
    let frame = Rect::new(20.0, 10.0, w, h);
    let picture = chart_paint::picture(chart, data, frame, colours, &Letters);
    let drawn = svg(&picture, data, frame);
    let file = format!("{name}.svg");
    let held = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/charts")
        .join(&file);
    let expected = std::fs::read_to_string(&held).unwrap_or_default();
    if drawn != expected.replace("\r\n", "\n") {
        let new = Path::new(env!("CARGO_TARGET_TMPDIR")).join(&file);
        std::fs::write(&new, &drawn).unwrap();
        let line = drawn
            .lines()
            .zip(expected.lines())
            .position(|(new, old)| new != old)
            .unwrap_or_else(|| drawn.lines().count().min(expected.lines().count()));
        panic!(
            "{file} differs from line {}: now {:?}\nlook at {}, and if it is meant, copy it to {}",
            line + 1,
            drawn.lines().nth(line).unwrap_or("(nothing)"),
            new.display(),
            held.display()
        );
    }
}

const MONTHS: [&str; 5] = ["Jan", "Feb", "Mar", "Apr", "May"];

#[test]
fn grouped_bars_with_everything_a_chart_can_wear() {
    let mut it = chart(
        ChartKind::Bar,
        &MONTHS,
        &[
            ("Sales", &[12.0, 31.0, 0.0, 47.0, -5.0]),
            ("", &[20.0, 8.0, 25.0]),
        ],
    );
    it.0.title = Some("Two years".into());
    it.0.legend = Some(ChartLegend::Bottom);
    it.0.x_axis = titled("Month", true, true);
    it.0.y_axis = titled("Euros", true, true);
    it.0.series[0].point_colors = vec![None, Some("#aa0000".into())];
    hold("bars", &it, &LIGHT, 360.0, 240.0);
}

/// A chart whose value axis says `scale`.
fn scaled(mut it: (Chart, ChartData), scale: ChartScale) -> (Chart, ChartData) {
    it.0.y_axis = titled("", true, true);
    it.0.y_axis.scale = scale;
    it
}

const JUMPY: [(&str, &[f64]); 1] = [("Load", &[85.0, 120.0, 0.0, -40.0, 97.0])];

fn ends(min: Option<f64>, max: Option<f64>, log: bool) -> ChartScale {
    ChartScale { min, max, log }
}

#[test]
fn bars_a_line_and_an_area_are_cut_at_the_stated_ends() {
    let between = ends(Some(90.0), Some(112.0), false);
    for (name, kind) in [
        ("bars-cut", ChartKind::Bar),
        ("line-cut", ChartKind::Line),
        ("area-cut", ChartKind::Area),
    ] {
        let it = scaled(chart(kind, &MONTHS, &JUMPY), between);
        hold(name, &it, &LIGHT, 260.0, 160.0);
    }
}

#[test]
fn an_area_and_a_line_go_below_zero() {
    for (name, kind) in [
        ("area-below-zero", ChartKind::Area),
        ("line-below-zero", ChartKind::Line),
    ] {
        let it = chart(kind, &MONTHS, &JUMPY);
        hold(name, &it, &LIGHT, 260.0, 160.0);
    }
}

#[test]
fn a_logarithmic_axis_leaves_out_what_it_has_no_place_for() {
    let series: [(&str, &[f64]); 1] = [("Requests", &[3.0, 40.0, 0.0, 25_000.0, 900.0])];
    for (name, kind) in [
        ("bars-log", ChartKind::Bar),
        ("line-log", ChartKind::Line),
        ("area-log", ChartKind::Area),
    ] {
        let it = scaled(chart(kind, &MONTHS, &series), ends(None, None, true));
        hold(name, &it, &LIGHT, 260.0, 160.0);
    }
}

#[test]
fn bars_from_the_right_under_long_names() {
    let mut it = chart(
        ChartKind::Bar,
        &[
            "Housing costs",
            "Groceries",
            "",
            "Utilities",
            "Leisure and travel",
        ],
        &[("Budget", &[900.0, 500.0, 220.0, 260.0, 80.0])],
    );
    it.1.reversed = true;
    it.0.legend = Some(ChartLegend::End);
    it.0.y_axis = titled("Euros", true, false);
    hold("bars-reversed", &it, &LIGHT, 300.0, 200.0);
}

#[test]
fn names_too_close_to_read_are_left_out() {
    let names: Vec<String> = (1..=30).map(|day| format!("Day {day}")).collect();
    let names: Vec<&str> = names.iter().map(String::as_str).collect();
    let values: Vec<f64> = (1..=30).map(|day| f64::from(day % 7)).collect();
    let it = chart(ChartKind::Bar, &names, &[("Days", &values)]);
    hold("bars-many", &it, &LIGHT, 240.0, 120.0);
}

#[test]
fn stacked_bars_with_no_scale() {
    let mut it = chart(
        ChartKind::Bar,
        &MONTHS[..3],
        &[
            ("Low", &[10.0, 20.0, 30.0]),
            ("Middle", &[10.0, -4.0, 5.0]),
            ("High", &[5.0, 10.0, 0.0]),
        ],
    );
    it.1.stacked = true;
    it.0.legend = Some(ChartLegend::Start);
    it.0.x_axis = titled("Quarter", false, false);
    it.0.y_axis = titled("Tonnes", false, true);
    hold("bars-stacked", &it, &LIGHT, 300.0, 180.0);
}

#[test]
fn lines_on_a_dark_page_under_a_legend_of_two_rows() {
    let mut it = chart(
        ChartKind::Line,
        &MONTHS,
        &[
            ("Northern", &[1.0, 3.0, 2.0, 5.0, 4.0]),
            ("Southern", &[4.0, 4.0, 1.0, 0.5, 2.5]),
            ("Eastern", &[2.0, 2.5]),
            ("Western", &[5.0]),
        ],
    );
    it.0.legend = Some(ChartLegend::Top);
    it.0.series[1].color = Some("no colour".into());
    it.0.series[2].color = Some("#101040".into());
    hold("lines", &it, &DARK, 280.0, 200.0);
}

#[test]
fn stacked_areas_and_lines_through_their_totals() {
    let series: [(&str, &[f64]); 3] = [
        ("Base", &[10.0, 12.0, 8.0, 9.0]),
        ("Band", &[5.0, 6.0, -7.0]),
        ("Median", &[13.0, 15.0, 10.0, 11.0]),
    ];
    let mut it = chart(ChartKind::Area, &MONTHS[..4], &series);
    it.1.stacked = true;
    it.1.kinds = vec![ChartKind::Area, ChartKind::Area, ChartKind::Line];
    it.0.legend = Some(ChartLegend::Bottom);
    hold("areas-stacked", &it, &LIGHT, 300.0, 200.0);

    let mut it = chart(ChartKind::Line, &MONTHS[..4], &series);
    it.1.stacked = true;
    it.1.reversed = true;
    hold("lines-stacked", &it, &LIGHT, 300.0, 160.0);

    let it = chart(ChartKind::Area, &MONTHS[..4], &series[..2]);
    hold("areas", &it, &LIGHT, 300.0, 160.0);
}

#[test]
fn a_pie_and_its_slices() {
    let mut it = chart(
        ChartKind::Pie,
        &["Rent", "", "Food", "Fun"],
        &[("Share", &[50.0, 25.0, 0.0, 12.5])],
    );
    it.0.title = Some("Where it goes".into());
    it.0.legend = Some(ChartLegend::End);
    hold("pie", &it, &LIGHT, 260.0, 180.0);
    it.0.clockwise = false;
    it.0.legend = Some(ChartLegend::Start);
    it.0.title = None;
    hold("pie-widdershins", &it, &LIGHT, 180.0, 220.0);
}

#[test]
fn a_chart_too_small_for_its_dress_leaves_it_off() {
    let mut it = chart(
        ChartKind::Bar,
        &MONTHS[..2],
        &[("One", &[1.0, 2.0]), ("Two", &[2.0, 1.0])],
    );
    it.0.title = Some("A title longer than its chart".into());
    it.0.legend = Some(ChartLegend::Bottom);
    hold("small", &it, &LIGHT, 100.0, 80.0);
    it.0.legend = Some(ChartLegend::End);
    hold("tiny", &it, &LIGHT, 90.0, 50.0);
}

/// Where the legend's entries stand, top to bottom and left to right: nothing when it is left off.
fn legend(names: &[&str], at: ChartLegend, w: f64, h: f64) -> Vec<(f64, f64)> {
    let series: Vec<(&str, &[f64])> = names.iter().map(|name| (*name, &[1.0][..])).collect();
    let mut it = chart(ChartKind::Bar, &MONTHS[..1], &series);
    it.0.legend = Some(at);
    let frame = Rect::new(0.0, 0.0, w, h);
    let marks = chart_paint::picture(&it.0, &it.1, frame, &LIGHT, &Letters).marks;
    let entry = |mark: &Mark| match mark {
        Mark::Text { x, top, text, .. } if names.contains(&text.as_str()) => Some((*x, *top)),
        _ => None,
    };
    marks.iter().filter_map(entry).collect()
}

/// A legend stays while it fits exactly in its share of the chart, and goes with a unit less.
#[test]
fn a_legend_has_its_share_of_the_chart_and_no_more() {
    // `ab` beside its key is 28 wide, and 10 from the plot: 38, against 45 % of the width.
    let side = |w: f64, h: f64| legend(&["ab"], ChartLegend::End, w, h).len();
    assert_eq!((side(38.0 / 0.45, 200.0), side(84.0, 200.0)), (1, 0));
    // One line of 12, between insets of 6.
    assert_eq!((side(200.0, 24.0), side(200.0, 23.0)), (1, 0));
    // Above the plot: a line and the space under it are 22, against 35 % of the height.
    let above = |w: f64, h: f64| legend(&["ab"], ChartLegend::Top, w, h).len();
    assert_eq!((above(200.0, 22.0 / 0.35), above(200.0, 62.0)), (1, 0));
    // Two entries and the space between them are 70, between insets of 6.
    let rows = |names: &[&str], w: f64| {
        let mut tops: Vec<f64> = legend(names, ChartLegend::Top, w, 400.0)
            .iter()
            .map(|at| at.1)
            .collect();
        tops.dedup();
        tops.len()
    };
    assert_eq!(
        (rows(&["ab", "cd"], 82.0), rows(&["ab", "cd"], 81.0)),
        (1, 2)
    );
    // Three rows at most.
    assert_eq!(rows(&["ab", "cd", "ef"], 50.0), 3);
    assert_eq!(rows(&["ab", "cd", "ef", "gh"], 50.0), 0);
    assert_eq!(rows(&["ab", "cd", "ef", "gh", "ij"], 50.0), 0);
}

#[test]
fn a_title_takes_no_more_than_a_quarter_of_the_chart() {
    let mut it = chart(ChartKind::Bar, &MONTHS[..1], &[("One", &[1.0])]);
    it.0.title = Some("T".into());
    let titled = |h: f64| {
        let frame = Rect::new(0.0, 0.0, 100.0, h);
        let picture = chart_paint::picture(&it.0, &it.1, frame, &LIGHT, &Letters);
        let bold = |mark: &&Mark| matches!(mark, Mark::Text { text, .. } if text == "T");
        picture.marks.iter().filter(bold).count()
    };
    assert_eq!((titled(56.0), titled(57.0)), (0, 1));
}

#[test]
fn a_chart_with_no_room_draws_what_it_has_room_for() {
    let (mut it, data) = chart(ChartKind::Bar, &MONTHS[..1], &[("One", &[1.0])]);
    let at = |it: &Chart, w: f64, h: f64| {
        chart_paint::picture(it, &data, Rect::new(0.0, 0.0, w, h), &LIGHT, &Letters)
    };
    assert_eq!(at(&it, 0.0, 100.0).marks, []);
    assert_eq!(at(&it, 100.0, 0.0).marks, []);
    // The card alone, where one side leaves the plot nothing.
    it.x_axis = titled("x", false, false);
    let card = at(&it, 100.0, 100.0);
    assert!(card.plot.is_some());
    assert_eq!(at(&it, 12.0, 100.0).plot, None);
    assert_eq!(at(&it, 100.0, 12.0).plot, None);
}

/// A legend's words in a face shorter than its keys stand at the middle of them.
#[test]
fn small_words_stand_at_the_middle_of_their_key() {
    struct Small;
    impl Metrics for Small {
        fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
            Letters.advances(text, style, out);
        }
        fn line_height(&self, _: &TextStyle) -> f32 {
            4.0
        }
    }
    let mut it = chart(ChartKind::Bar, &MONTHS[..1], &[("One", &[1.0])]);
    it.0.legend = Some(ChartLegend::Top);
    let frame = Rect::new(0.0, 0.0, 200.0, 200.0);
    let picture = chart_paint::picture(&it.0, &it.1, frame, &LIGHT, &Small);
    let word = picture.marks.iter().find_map(|mark| match mark {
        Mark::Text { top, text, .. } if text == "One" => Some(*top),
        _ => None,
    });
    assert_eq!(word, Some(6.0 + (10.0 - 4.0) / 2.0));
}

#[test]
fn an_area_needs_two_points_and_a_flat_bar_keeps_its_corners_inside() {
    let paths = |kind: ChartKind, values: &[f64], h: f64| {
        let it = chart(kind, &MONTHS[..values.len()], &[("One", values)]);
        let frame = Rect::new(0.0, 0.0, 200.0, h);
        chart_paint::picture(&it.0, &it.1, frame, &LIGHT, &Letters)
            .marks
            .into_iter()
            .filter_map(|mark| match mark {
                Mark::Path { points, .. } => Some(points),
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(paths(ChartKind::Area, &[1.0], 100.0).len(), 0);
    assert_eq!(paths(ChartKind::Area, &[1.0, 2.0], 100.0).len(), 1);
    // A bar of 1 against one of 100 is about a unit high, less than its corners' radius.
    let bars = paths(ChartKind::Bar, &[100.0, 1.0], 150.0);
    let ys = bars[1].iter().map(|at| at.1);
    let (top, bottom) = (ys.clone().fold(f64::MAX, f64::min), ys.fold(0.0, f64::max));
    let tall = bars[0].iter().map(|at| at.1).fold(0.0, f64::max);
    assert_eq!(bottom, tall, "both stand on the axis");
    assert!((0.5..3.0).contains(&(bottom - top)), "{top} to {bottom}");
    // Going round it, the corners never cross: the left edge is left of the right one throughout.
    let left = bars[1].first().unwrap().0;
    assert!(bars[1].iter().all(|at| at.0 >= left));
    let first = bars[1][0].1;
    assert!(
        (top..=bottom).contains(&first),
        "the corner starts on the bar"
    );
}

#[test]
fn a_target_names_the_mark_it_colours() {
    let of = |target: Target| target.mark();
    assert_eq!(
        of(Target::Bar {
            series: 1,
            point: 2
        }),
        (1, Some(2))
    );
    assert_eq!(of(Target::Line { series: 3 }), (3, None));
    assert_eq!(of(Target::Area { series: 0 }), (0, None));
    assert_eq!(of(Target::Slice { point: 4 }), (0, Some(4)));
    let key = Target::Legend {
        series: 0,
        point: None,
    };
    assert_eq!(of(key), (0, None));
    // A rectangle holds its left and top edges, not its right and bottom ones.
    let r = Rect::new(1.0, 1.0, 2.0, 2.0);
    assert!(r.contains(1.0, 1.0));
    assert!(!r.contains(3.0, 2.0) && !r.contains(2.0, 3.0));
}
