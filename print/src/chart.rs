// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A sheet's chart saved as a picture (`doc/chart-format.md`, Export): an SVG set in real font
//! metrics, or that SVG as a PNG at twice its size. Always on a white page.

use grind_core::layout::Metrics;
use grind_core::style::{TextStyle, length_mm};
use grind_sheet::App;
use grind_sheet::chart_paint::Colours;
use grind_sheet::{ChartWords, chart_svg};

use crate::{Fonts, Typesetter};

/// What a chart's text is set in, and its size in CSS pixels.
pub(crate) const FAMILY: &str = "Liberation Sans";
const SIZE: f64 = 12.0;

/// How many pixels of a PNG make one CSS pixel of the chart.
const SCALE: f64 = 2.0;

const PAPER: Colours = Colours {
    page: (255, 255, 255),
    ink: (0, 0, 0),
    grid: (204, 204, 204),
    accent: (0x1c, 0x71, 0xd8),
    dark: false,
};

/// Text in [`FAMILY`], whatever style a mark names.
struct Sans(Typesetter);

impl Sans {
    fn style(style: &TextStyle) -> TextStyle {
        TextStyle {
            font_family: Some(FAMILY.to_owned()),
            // The typesetter's unit is the point, here standing for the pixel.
            font_size: Some(format!("{SIZE}pt")),
            ..style.clone()
        }
    }
}

impl Metrics for Sans {
    fn advances(&self, text: &str, style: &TextStyle, out: &mut Vec<f32>) {
        self.0.advances(text, &Self::style(style), out);
    }

    fn line_height(&self, style: &TextStyle) -> f32 {
        self.0.line_height(&Self::style(style))
    }

    fn ascent(&self, style: &TextStyle) -> f32 {
        self.0.ascent(&Self::style(style))
    }
}

/// The chart at `index` of `sheet` as the file `name` asks for by its ending: `.svg` or `.png`.
pub fn export_chart(
    app: &App,
    sheet: usize,
    index: usize,
    name: &str,
    fonts: Fonts,
) -> Result<Vec<u8>, String> {
    let ending = name.rsplit_once('.').map(|(_, ending)| ending);
    let png = match ending.map(str::to_ascii_lowercase).as_deref() {
        Some("svg") => false,
        Some("png") => true,
        _ => {
            return Err(grind_core::tr!(
                "{name}: a chart is saved as .svg or .png",
                name = name
            ));
        }
    };
    let (svg, size, fonts) = svg(app, sheet, index, fonts)?;
    Ok(if png {
        crate::raster::svg_png(svg.as_bytes(), size, SCALE, &fonts)
    } else {
        svg.into_bytes()
    })
}

/// What a save dialog offers to call it: the chart's title, or `chart`, as a PNG.
#[must_use]
pub fn chart_name(app: &App, sheet: usize, index: usize) -> String {
    let title = app
        .charts(sheet)
        .ok()
        .and_then(|charts| charts.get(index)?.title.clone())
        .unwrap_or_default();
    // What no file system here refuses in a name.
    let title: String = title
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => ' ',
            c if c.is_control() => ' ',
            c => c,
        })
        .take(80)
        .collect();
    let title = title.split_whitespace().collect::<Vec<_>>().join(" ");
    match title.trim_matches('.') {
        "" => "chart.png".to_owned(),
        title => format!("{title}.png"),
    }
}

/// The SVG, its size in CSS pixels, and `fonts` with a face for every character it uses that the
/// machine has one for.
pub(crate) fn svg(
    app: &App,
    sheet: usize,
    index: usize,
    fonts: Fonts,
) -> Result<(String, (f64, f64), Fonts), String> {
    let charts = app.charts(sheet).map_err(|e| e.to_string())?;
    let chart = charts
        .get(index)
        .ok_or_else(|| grind_core::tr!("the sheet has no chart {index}", index = index))?;
    let data = app.chart_data(sheet, index).map_err(|e| e.to_string())?;
    let pixels = |length: &str, least: f64| {
        let mm = length_mm(length).filter(|mm| mm.is_finite());
        // As big as a page is still a picture; a length gone wrong is not gigabytes of pixels.
        (mm.unwrap_or(0.0) * 96.0 / 25.4).clamp(least, 4000.0)
    };
    let size = (pixels(&chart.width, 40.0), pixels(&chart.height, 30.0));
    let draw = |fonts: Fonts| {
        let sans = Sans(Typesetter::new(fonts));
        let words = ChartWords {
            size: SIZE,
            family: Some(FAMILY),
            ascent: Some(f64::from(sans.ascent(&TextStyle::default()))),
        };
        let svg = chart_svg(chart, &data, size, &PAPER, &sans, words);
        (svg, sans.0.fonts().clone())
    };
    let (svg, fonts) = draw(fonts);
    #[cfg(feature = "system-fonts")]
    let (svg, fonts) = {
        let mut fonts = fonts;
        let words = data
            .categories
            .iter()
            .chain(data.series.iter().map(|s| &s.0));
        let used: Vec<char> = words
            .chain(&chart.title)
            .chain(&chart.x_axis.label)
            .chain(&chart.y_axis.label)
            .flat_map(|text| text.chars())
            .filter(|c| !c.is_whitespace() && !c.is_control())
            .collect();
        if used.iter().any(|&c| !fonts.has(c)) {
            fonts.add_fallbacks(&Fonts::system_database(), &crate::fonts::FALLBACK, &used);
            draw(fonts)
        } else {
            (svg, fonts)
        }
    };
    let (w, h) = size;
    let sized = format!("<svg width=\"{w:.1}\" height=\"{h:.1}\"");
    Ok((svg.replacen("<svg", &sized, 1), size, fonts))
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_sheet::{ChartKind, ChartSpec, Pos};

    /// Two months of sales under a title that is markup, 8cm by 5cm.
    fn sales(kind: ChartKind) -> App {
        let app = App::new();
        for (row, (month, sold)) in [("Jan", 10.0), ("Feb & Mar", 25.0)].iter().enumerate() {
            app.set_cell(0, Pos::new(row as u32, 0), *month).unwrap();
            app.set_cell(0, Pos::new(row as u32, 1), *sold).unwrap();
        }
        let mut spec = ChartSpec::new(kind);
        spec.categories = Some("A1:A2".into());
        spec.series = vec![("B1:B2".into(), None)];
        spec.title = Some("Sales <net>".into());
        app.add_chart(0, &spec, "0cm", "0cm", "8cm", "5cm").unwrap();
        app
    }

    fn pixels(png: &[u8]) -> tiny_skia::Pixmap {
        tiny_skia::Pixmap::decode_png(png).expect("a PNG")
    }

    #[test]
    fn a_chart_is_an_svg_of_its_own_size_with_its_text_as_text() {
        for kind in ChartKind::ALL {
            let svg = export_chart(&sales(kind), 0, 0, "c.SVG", Fonts::bundled()).unwrap();
            let text = String::from_utf8(svg.clone()).unwrap();
            assert!(text.contains("Sales &lt;net&gt;"), "{text}");
            assert!(text.contains("font-family=\"Liberation Sans\""));
            let size = crate::svg::tree(&svg, &Fonts::bundled())
                .expect("it parses")
                .size();
            assert_eq!((size.width(), size.height()), (302.4, 189.0));
        }
    }

    #[test]
    fn a_png_is_the_svg_at_twice_its_size() {
        let app = sales(ChartKind::Bar);
        let png = pixels(&export_chart(&app, 0, 0, "c.png", Fonts::bundled()).unwrap());
        assert_eq!((png.width(), png.height()), (605, 378));
        let is = |x: u32, y: u32| {
            let at = png.pixel(x, y).unwrap();
            (at.red(), at.green(), at.blue(), at.alpha())
        };
        // White paper to the corner, and the second bar's blue where the core puts it.
        assert_eq!(is(10, 10), (255, 255, 255, 255));
        assert_eq!(is(450, 280), (0, 0x74, 0xd9, 255));
        // The title is ink at the top, in letters rather than boxes: more than one run of it.
        let row: Vec<bool> = (0..png.width()).map(|x| is(x, 28).0 < 128).collect();
        assert!(row.windows(2).filter(|pair| pair[0] != pair[1]).count() > 8);
    }

    /// The width a word is given is the width it is drawn at, so nothing centred is off.
    #[test]
    fn words_are_measured_as_they_are_drawn() {
        let style = TextStyle::default();
        let sans = Sans(Typesetter::new(Fonts::bundled()));
        let told = grind_sheet::chart_paint::width(&sans, "Housing costs", &style);
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"200\" height=\"20\">\
             <text y=\"15\" font-size=\"{SIZE}\" font-family=\"{FAMILY}\">Housing costs</text></svg>"
        );
        let tree = crate::svg::tree(svg.as_bytes(), &Fonts::bundled()).unwrap();
        let drawn = f64::from(tree.root().bounding_box().width());
        assert!((told - drawn).abs() < 2.0, "{told} told, {drawn} drawn");
    }

    #[test]
    fn what_cannot_be_saved_says_why() {
        let app = sales(ChartKind::Bar);
        for name in ["c.gif", "c", "c.svg.txt"] {
            let error = export_chart(&app, 0, 0, name, Fonts::bundled()).unwrap_err();
            assert!(error.contains(".svg or .png"), "{error}");
        }
        assert!(export_chart(&app, 0, 1, "c.svg", Fonts::bundled()).is_err());
        assert!(export_chart(&app, 1, 0, "c.svg", Fonts::bundled()).is_err());
    }

    #[test]
    fn the_name_offered_is_the_title_as_a_file_can_be_called() {
        let app = sales(ChartKind::Bar);
        assert_eq!(chart_name(&app, 0, 0), "Sales net.png");
        assert_eq!(chart_name(&app, 0, 3), "chart.png");
        let mut spec = ChartSpec::of(&app.charts(0).unwrap()[0]);
        spec.title = Some("..".into());
        app.edit_chart(0, 0, &spec).unwrap();
        assert_eq!(chart_name(&app, 0, 0), "chart.png");
    }

    /// A size no picture has is brought to one that can be made.
    #[test]
    fn a_size_gone_wrong_is_still_a_picture() {
        let app = sales(ChartKind::Pie);
        app.reshape_chart(0, 0, "0cm", "0cm", "9000cm", "0.01cm")
            .unwrap();
        let svg = export_chart(&app, 0, 0, "c.svg", Fonts::bundled()).unwrap();
        assert!(svg.starts_with(b"<svg width=\"4000.0\" height=\"30.0\""));
    }
}
