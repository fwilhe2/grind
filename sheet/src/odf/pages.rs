// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The pages a spreadsheet prints on — `style:page-layout` (rng:12213) and `style:master-page` with
//! its headers and footers — read into [`crate::print::PageStyle`] and never written: a save keeps
//! the file's own (`doc/ods-format.md` §3.8).

use std::collections::HashMap;

use grind_core::odf::context::{Attrs, Context};
use grind_core::odf::names::{Name, Ns};
use grind_core::page::PageGeometry;
use grind_core::style::length_mm;

use super::read::Builder;
use crate::print::{Marginal, PageStyle, Piece, Regions, Said, Scale, Shows};
use crate::style::CellStyle;

type Ctx = Box<dyn Context<Builder>>;

/// What LibreOffice takes for a page's margin, and a header's side margin, when none is stated.
const MARGIN: &str = "2cm";

/// What is read of them on the way to a document's page styles.
#[derive(Default)]
pub(super) struct Pages {
    /// Each page layout by name, its headers without their text.
    layouts: HashMap<String, PageStyle>,
    /// Each `text` style by name, for the spans of a header.
    text_styles: HashMap<String, CellStyle>,
    /// The header being read.
    regions: Regions,
}

/// `style:style style:family="text"`: how a span of a header looks.
pub(super) struct TextStyle {
    pub name: String,
}

impl Context<Builder> for TextStyle {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        if name.is(Ns::Style, "text-properties") {
            let fo = |local: &str| attrs.get(Ns::Fo, local).map(str::to_owned);
            let line = |local: &str| {
                let line = attrs.get(Ns::Style, local).filter(|line| *line != "none");
                line.map(str::to_owned)
            };
            let style = CellStyle {
                font_weight: fo("font-weight"),
                font_style: fo("font-style"),
                font_size: fo("font-size"),
                color: fo("color"),
                underline: line("text-underline-style"),
                line_through: line("text-line-through-style"),
                ..CellStyle::default()
            };
            b.pages.text_styles.insert(self.name.clone(), style);
        }
        None
    }
}

/// `style:page-layout`.
pub(super) struct PageLayout {
    pub name: String,
}

impl Context<Builder> for PageLayout {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        let layout = b.pages.layouts.entry(self.name.clone()).or_default();
        let header = match (name.ns, name.local.as_str()) {
            (Ns::Style, "page-layout-properties") => {
                page_properties(layout, attrs);
                return None;
            }
            (Ns::Style, "header-style") => true,
            (Ns::Style, "footer-style") => false,
            _ => return None,
        };
        Some(Box::new(MarginalStyle {
            layout: self.name.clone(),
            header,
        }))
    }
}

fn page_properties(layout: &mut PageStyle, attrs: &Attrs) {
    let style = |local: &str| attrs.get(Ns::Style, local);
    layout.geometry = PageGeometry::from_properties(|local| {
        let stated = attrs.get(Ns::Fo, local);
        // `fo:margin` covers a side that says nothing itself.
        let side = local.starts_with("margin-") && attrs.get(Ns::Fo, "margin").is_none();
        stated.or(side.then_some(MARGIN))
    });
    let count = |value: Option<&str>| value.and_then(|v| v.trim().parse::<u32>().ok());
    let some = |value: Option<&str>| count(value).filter(|n| *n > 0);
    let either = |local: &str| attrs.get_any(&[(Ns::Style, local), (Ns::Loext, local)]);
    let across = (some(either("scale-to-X")), some(either("scale-to-Y")));
    let percent = || {
        let stated = style("scale-to")?.trim().strip_suffix('%')?;
        let percent = stated.trim().parse::<f64>().ok()?;
        // The least LibreOffice prints at, and four times the size.
        Some(percent.round().clamp(10.0, 400.0) as u32)
    };
    layout.scale = if across != (None, None) {
        Scale::Across(across.0, across.1)
    } else if let Some(pages) = some(style("scale-to-pages")) {
        Scale::Pages(pages)
    } else {
        Scale::Percent(percent().unwrap_or(100))
    };
    layout.across_first = style("print-page-order") == Some("ltr");
    layout.centred = match style("table-centering") {
        Some("both") => (true, true),
        Some("horizontal") => (true, false),
        Some("vertical") => (false, true),
        _ => (false, false),
    };
    if let Some(shows) = style("print") {
        let has = |what: &str| shows.split_whitespace().any(|word| word == what);
        layout.shows = Shows {
            grid: has("grid"),
            headings: has("headers"),
            charts: has("charts"),
            zeros: has("zero-values"),
        };
    }
    layout.first_page = match style("first-page-number") {
        Some("continue") => None,
        stated => Some(count(stated).unwrap_or(1)),
    };
    if let Some(format) = style("num-format") {
        format.clone_into(&mut layout.number_format);
    }
}

/// `style:header-style` or `style:footer-style` of a page layout.
struct MarginalStyle {
    layout: String,
    header: bool,
}

impl Context<Builder> for MarginalStyle {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        if !name.is(Ns::Style, "header-footer-properties") {
            return None;
        }
        let length = |ns, local: &str| {
            let length = attrs.get(ns, local).and_then(length_mm);
            length.filter(|mm| mm.is_finite() && *mm >= 0.0)
        };
        let fixed = length(Ns::Svg, "height");
        let height = fixed.or(length(Ns::Fo, "min-height"))?;
        let spacing = if self.header {
            "margin-bottom"
        } else {
            "margin-top"
        };
        let side = |local: &str| {
            length(Ns::Fo, local)
                .or_else(|| length(Ns::Fo, "margin"))
                .or_else(|| length_mm(MARGIN))
                .unwrap_or_default()
        };
        let marginal = Marginal {
            height,
            fixed: fixed.is_some(),
            spacing: length(Ns::Fo, spacing).unwrap_or_default(),
            left: side("margin-left"),
            right: side("margin-right"),
            regions: Regions::default(),
            first: None,
            even: None,
        };
        let layout = b.pages.layouts.get_mut(&self.layout)?;
        *(if self.header {
            &mut layout.header
        } else {
            &mut layout.footer
        }) = Some(marginal);
        None
    }
}

/// `office:master-styles`.
pub(super) struct MasterStyles;

impl Context<Builder> for MasterStyles {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        if !name.is(Ns::Style, "master-page") {
            return None;
        }
        let master = attrs.get(Ns::Style, "name")?;
        let layout = attrs.get(Ns::Style, "page-layout-name");
        let layout = layout.and_then(|layout| b.pages.layouts.get(layout));
        let style = layout.cloned().unwrap_or_default();
        b.doc.page_styles.insert(master.to_owned(), style);
        Some(Box::new(MasterPage {
            name: master.to_owned(),
        }))
    }
}

struct MasterPage {
    name: String,
}

/// Which pages a header is for.
#[derive(Clone, Copy, PartialEq)]
enum On {
    Every,
    First,
    Even,
}

impl Context<Builder> for MasterPage {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        if name.ns != Ns::Style {
            return None;
        }
        let (header, on) = match name.local.as_str() {
            "header" => (true, On::Every),
            "header-first" => (true, On::First),
            "header-left" => (true, On::Even),
            "footer" => (false, On::Every),
            "footer-first" => (false, On::First),
            "footer-left" => (false, On::Even),
            _ => return None,
        };
        if attrs.get(Ns::Style, "display") == Some("false") {
            if on == On::Every
                && let Some(style) = b.doc.page_styles.get_mut(&self.name)
            {
                *marginal(style, header) = None;
            }
            return None;
        }
        b.pages.regions = Regions::default();
        Some(Box::new(MarginalText {
            master: self.name.clone(),
            header,
            on,
        }))
    }
}

fn marginal(style: &mut PageStyle, header: bool) -> &mut Option<Marginal> {
    if header {
        &mut style.header
    } else {
        &mut style.footer
    }
}

/// A header or footer: paragraphs of its own, which are the centre region's, or regions of them.
struct MarginalText {
    master: String,
    header: bool,
    on: On,
}

impl Context<Builder> for MarginalText {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        let region = match (name.ns, name.local.as_str()) {
            (Ns::Style, "region-left") => Side::Left,
            (Ns::Style, "region-center") => Side::Center,
            (Ns::Style, "region-right") => Side::Right,
            _ => return Region(Side::Center).start_child(name, attrs, b),
        };
        Some(Box::new(Region(region)))
    }

    fn end(&mut self, b: &mut Builder) {
        let regions = std::mem::take(&mut b.pages.regions);
        let style = b.doc.page_styles.get_mut(&self.master);
        if let Some(marginal) = style.and_then(|style| marginal(style, self.header).as_mut()) {
            match self.on {
                On::Every => marginal.regions = regions,
                On::First => marginal.first = Some(regions),
                On::Even => marginal.even = Some(regions),
            }
        }
    }
}

#[derive(Clone, Copy)]
enum Side {
    Left,
    Center,
    Right,
}

impl Side {
    fn of(self, regions: &mut Regions) -> &mut Vec<Vec<Piece>> {
        match self {
            Side::Left => &mut regions.left,
            Side::Center => &mut regions.center,
            Side::Right => &mut regions.right,
        }
    }
}

struct Region(Side);

impl Context<Builder> for Region {
    fn start_child(&mut self, name: &Name, _attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        if !name.is(Ns::Text, "p") && !name.is(Ns::Text, "h") {
            return None;
        }
        self.0.of(&mut b.pages.regions).push(Vec::new());
        Some(Box::new(Run {
            side: self.0,
            style: CellStyle::default(),
        }))
    }
}

/// A header's paragraph or a span in it.
struct Run {
    side: Side,
    style: CellStyle,
}

impl Run {
    fn push(&self, said: Said, b: &mut Builder) {
        let Some(paragraph) = self.side.of(&mut b.pages.regions).last_mut() else {
            return;
        };
        if let Said::Text(more) = &said
            && let Some(Piece {
                said: Said::Text(text),
                style,
            }) = paragraph.last_mut()
            && *style == self.style
        {
            text.push_str(more);
            return;
        }
        paragraph.push(Piece {
            said,
            style: self.style.clone(),
        });
    }
}

impl Context<Builder> for Run {
    fn start_child(&mut self, name: &Name, attrs: &Attrs, b: &mut Builder) -> Option<Ctx> {
        if name.ns != Ns::Text {
            return None;
        }
        let said = match name.local.as_str() {
            "span" | "a" => {
                let named = attrs.get(Ns::Text, "style-name");
                let style = named.and_then(|name| b.pages.text_styles.get(name));
                return Some(Box::new(Run {
                    side: self.side,
                    style: style.unwrap_or(&self.style).clone(),
                }));
            }
            "s" => Said::Text(" ".repeat(attrs.count(Ns::Text, "c", 100) as usize)),
            "tab" => Said::Text("\t".to_owned()),
            "line-break" => Said::Text("\n".to_owned()),
            "sheet-name" => Said::SheetName,
            "page-number" => Said::Page,
            "page-count" => Said::Pages,
            "title" => Said::Title,
            // Any other field's text is what a program last left in it, `???` in LibreOffice's.
            _ => return None,
        };
        self.push(said, b);
        None
    }

    fn text(&mut self, text: &str, b: &mut Builder) {
        // White space in XML is one space, however the file is laid out.
        let mut one = String::with_capacity(text.len());
        for c in text.chars() {
            match c {
                ' ' | '\n' | '\t' | '\r' if one.ends_with(' ') => {}
                '\n' | '\t' | '\r' => one.push(' '),
                c => one.push(c),
            }
        }
        self.push(Said::Text(one), b);
    }
}
