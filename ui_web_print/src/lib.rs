// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The browser shell's paper: PDF export and print preview, in a wasm module of its own —
//! `grind-print`'s font stack and PDF writer are about four megabytes nobody should download to
//! open a spreadsheet. `ui_web` loads this the first time somebody exports or previews, and hands
//! it the document as flat ODF bytes (the `save_bytes`/`open_bytes` boundary every client uses)
//! with the fonts the page fetched. Functions with a host-side twin are tested without a browser;
//! the `#[wasm_bindgen]` wrappers only convert.
//!
//! [`Pages`] is the text pane's page view (`doc/page-model.md`): the document kept typeset,
//! its pages placed in a strip, and every question about where text is answered in the strip's
//! CSS pixels, so the main module positions elements and knows no font.

use std::cell::RefCell;
use std::pin::pin;
use std::rc::Rc;
use std::task::Poll;

use grind_print::raster::Rasteriser;
use grind_print::strip::{ColumnGrip, Strip};
use grind_print::view::Shown;
use grind_print::{Fonts, Options, Typesetter, place};
use grind_text::{App, Caret};
use wasm_bindgen::prelude::*;

/// Either kind of document, from its bytes (`grind_core::kind`).
enum Document {
    Text(Box<App>),
    Sheet(Box<grind_sheet::App>),
}

impl Document {
    fn open(document: &[u8]) -> Result<Self, String> {
        if grind_core::kind(document) == Some(grind_core::DocumentKind::Spreadsheet) {
            return open_sheet(document).map(|app| Document::Sheet(Box::new(app)));
        }
        open(document).map(|app| Document::Text(Box::new(app)))
    }
}

fn open_sheet(document: &[u8]) -> Result<grind_sheet::App, String> {
    let app = grind_sheet::App::new();
    app.open_bytes("document.fods", document)
        .map_err(|error| error.to_string())?;
    Ok(app)
}

/// The document's bytes, opened — refused by name when they are not a text document, since the
/// reader is tolerant and would otherwise hand back an empty one (`grind_core::kind`).
fn open(document: &[u8]) -> Result<App, String> {
    if grind_core::kind(document) != Some(grind_core::DocumentKind::Text) {
        return Err(grind_core::tr!("those bytes are not a text document").to_owned());
    }
    let app = App::new();
    app.open_bytes("document.fodt", document)
        .map_err(|error| error.to_string())?;
    Ok(app)
}

/// The faces, from the files the page fetched.
fn fonts(files: Vec<Vec<u8>>) -> Fonts {
    let mut fonts = Fonts::default();
    for bytes in files {
        fonts.add(bytes);
    }
    fonts
}

/// The document as a PDF, and the export's one-sentence report.
pub fn export_bytes(
    document: &[u8],
    title: &str,
    properties: grind_print::Properties,
    files: Vec<Vec<u8>>,
) -> Result<(Vec<u8>, String), String> {
    let document = Document::open(document)?;
    let options = Options {
        paper: None,
        title: Some(title.to_owned()).filter(|t| !t.is_empty()),
        properties,
    };
    let (pdf, report) = match &document {
        Document::Text(app) => grind_print::export(app, fonts(files), &options)?,
        Document::Sheet(app) => grind_print::export_sheets(app, fonts(files), &options, None)?,
    };
    Ok((pdf, report.summary()))
}

/// Every page rasterised at `scale` pixels per point: width, height, premultiplied RGBA.
pub fn preview_pages(
    document: &[u8],
    files: Vec<Vec<u8>>,
    scale: f32,
) -> Result<Vec<(u32, u32, Vec<u8>)>, String> {
    let options = Options::default();
    let (doc, setter) = match Document::open(document)? {
        Document::Text(app) => grind_print::typeset(&app, fonts(files), &options),
        Document::Sheet(app) => {
            let setter = Typesetter::new(fonts(files));
            let doc = grind_print::typeset_sheets(&app, &setter, &options, None)
                .map_err(|error| error.to_string())?;
            (doc, setter)
        }
    };
    Ok(doc
        .pages
        .iter()
        .map(|page| {
            let raster = grind_print::raster::render(page, setter.fonts(), scale);
            (raster.width, raster.height, raster.rgba)
        })
        .collect())
}

/// Chart `index` of `sheet` as a picture, `ending` being `svg` or `png`, and what to call it.
pub fn chart_picture(
    document: &[u8],
    sheet: usize,
    index: usize,
    ending: &str,
    files: Vec<Vec<u8>>,
) -> Result<(String, Vec<u8>), String> {
    let app = open_sheet(document)?;
    let name = grind_print::chart_name(&app, sheet, index);
    let name = format!("{}.{ending}", name.trim_end_matches(".png"));
    let bytes = grind_print::export_chart(&app, sheet, index, &name, fonts(files))?;
    Ok((name, bytes))
}

fn files(fonts: &js_sys::Array) -> Vec<Vec<u8>> {
    fonts
        .iter()
        .map(|file| js_sys::Uint8Array::new(&file).to_vec())
        .collect()
}

/// An export, as the page receives it.
#[wasm_bindgen]
pub struct Printed {
    pdf: Vec<u8>,
    summary: String,
}

#[wasm_bindgen]
impl Printed {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn pdf(&self) -> Vec<u8> {
        self.pdf.clone()
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn summary(&self) -> String {
        self.summary.clone()
    }
}

/// A chart's picture, as the page receives it.
#[wasm_bindgen]
pub struct Picture {
    name: String,
    bytes: Vec<u8>,
}

#[wasm_bindgen]
impl Picture {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn name(&self) -> String {
        self.name.clone()
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn bytes(&self) -> Vec<u8> {
        self.bytes.clone()
    }
}

/// [`chart_picture`], for the page.
#[wasm_bindgen]
pub fn export_chart(
    document: &[u8],
    sheet: usize,
    index: usize,
    ending: &str,
    fonts: &js_sys::Array,
) -> Result<Picture, JsValue> {
    chart_picture(document, sheet, index, ending, files(fonts))
        .map(|(name, bytes)| Picture { name, bytes })
        .map_err(|error| JsValue::from_str(&error))
}

/// One previewed page, as the page receives it.
#[wasm_bindgen]
pub struct Sheet {
    width: u32,
    height: u32,
    rgba: Vec<u8>,
}

#[wasm_bindgen]
impl Sheet {
    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn width(&self) -> u32 {
        self.width
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn height(&self) -> u32 {
        self.height
    }

    #[wasm_bindgen(getter)]
    #[must_use]
    pub fn rgba(&self) -> Vec<u8> {
        self.rgba.clone()
    }
}

/// Say everything in the language of `catalogue`, a `.po` file, from now on.
#[wasm_bindgen]
pub fn speak(catalogue: &str) {
    if let Ok(catalogue) = grind_core::Catalogue::read(catalogue) {
        grind_core::speak(catalogue);
    }
}

/// What the page asks before [`export_pdf`].
#[wasm_bindgen]
#[must_use]
pub fn pdf_question() -> String {
    grind_core::said(grind_print::Properties::QUESTION).to_owned()
}

/// The answers to [`pdf_question`], in the order [`export_pdf`] indexes them.
#[wasm_bindgen]
#[must_use]
pub fn pdf_choices() -> Vec<String> {
    grind_print::Properties::CHOICES
        .iter()
        .map(|choice| grind_core::said(choice.label()).to_owned())
        .collect()
}

/// [`export_bytes`], for the page: `properties` indexes [`grind_print::Properties::CHOICES`],
/// `fonts` is an array of `Uint8Array`, one per bundled file.
#[wasm_bindgen]
pub fn export_pdf(
    document: &[u8],
    title: &str,
    properties: u32,
    fonts: &js_sys::Array,
) -> Result<Printed, JsValue> {
    let properties = usize::try_from(properties)
        .ok()
        .and_then(|at| grind_print::Properties::CHOICES.get(at).copied())
        .unwrap_or_default();
    export_bytes(document, title, properties, files(fonts))
        .map(|(pdf, summary)| Printed { pdf, summary })
        .map_err(|error| JsValue::from_str(&error))
}

/// [`preview_pages`], for the page.
#[wasm_bindgen]
pub fn preview(document: &[u8], fonts: &js_sys::Array, scale: f32) -> Result<Vec<Sheet>, JsValue> {
    preview_pages(document, files(fonts), scale)
        .map(|pages| {
            pages
                .into_iter()
                .map(|(width, height, rgba)| Sheet {
                    width,
                    height,
                    rgba,
                })
                .collect()
        })
        .map_err(|error| JsValue::from_str(&error))
}

/// The document's pages as the text pane shows them: set from its bytes when it changes, placed
/// in a strip at a zoom and a width, and asked about in the strip's pixels.
pub struct PageView {
    setter: Typesetter,
    shown: Shown,
    rasteriser: Rasteriser,
    /// The document as it was last set.
    app: App,
    /// Whether the document has no paper, and is set in one column as wide as the view.
    paperless: bool,
    /// What the pages were set for: [`Self::paperless`], and the view's width and scale as bits.
    set_for: (bool, u64, u64),
    /// The table column's edge the pointer holds.
    column: Option<ColumnGrip>,
}

impl PageView {
    #[must_use]
    pub fn new(files: Vec<Vec<u8>>) -> Self {
        let setter = Typesetter::new(fonts(files));
        let app = App::new();
        let set = grind_print::text::typeset(&app, &setter, &grind_print::text::Options::default());
        PageView {
            setter,
            shown: Shown::new(Rc::new(set), 1.0, 0.0),
            rasteriser: Rasteriser::default(),
            app,
            paperless: false,
            set_for: (false, 0, 0),
            column: None,
        }
    }

    /// `document` set as [`PageView::set`] and [`PageView::place`] would, `pause` awaited every so
    /// often (`grind_print::text::typeset_in_turns`).
    pub async fn in_turns(
        files: Vec<Vec<u8>>,
        document: &[u8],
        paperless: bool,
        (scale, width): (f64, f64),
        pause: &mut impl AsyncFnMut(),
    ) -> Result<Self, String> {
        let mut view = PageView::new(files);
        pause().await;
        view.app = open(document)?;
        view.paperless(paperless);
        pause().await;
        let options = view.options(scale, width);
        let set =
            grind_print::text::typeset_in_turns(&view.app, &view.setter, &options, pause).await;
        view.show(set, scale, width);
        Ok(view)
    }

    /// Whether the document [`PageView::set`] is given next has no paper — which its bytes, ODF
    /// whatever the document is, do not say.
    pub fn paperless(&mut self, on: bool) {
        self.paperless = on;
    }

    /// Set the document again from its bytes. Answers the pages that differ from before, new
    /// ones included — what has to be drawn again.
    pub fn set(&mut self, document: &[u8]) -> Result<Vec<u32>, String> {
        self.app = open(document)?;
        self.column = None;
        Ok(self.typeset(self.shown.strip.scale(), self.shown.strip.size().0))
    }

    /// Set the document for a view `width` pixels wide at `scale` pixels per point, answering
    /// the pages that differ from before.
    fn typeset(&mut self, scale: f64, width: f64) -> Vec<u32> {
        let options = self.options(scale, width);
        let set = grind_print::text::typeset(&self.app, &self.setter, &options);
        self.show(set, scale, width)
    }

    fn options(&self, scale: f64, width: f64) -> grind_print::text::Options {
        if self.paperless {
            grind_print::text::Options::in_room(Strip::room(scale, width))
        } else {
            grind_print::text::Options::default()
        }
    }

    /// Show `set`, answering its pages that differ from those shown before.
    fn show(&mut self, set: grind_print::ops::Document, scale: f64, width: f64) -> Vec<u32> {
        self.set_for = (self.paperless, width.to_bits(), scale.to_bits());
        let damaged = set
            .pages
            .iter()
            .enumerate()
            .filter(|(at, page)| self.shown.set.pages.get(*at) != Some(page))
            .map(|(at, _)| at as u32)
            .collect();
        self.shown = Shown::new(Rc::new(set), scale, width);
        damaged
    }

    /// Place the pages at `scale` pixels per point in a view `width` pixels wide. Answers the
    /// ones to draw again: a column wraps anew at another width.
    pub fn place(&mut self, scale: f64, width: f64) -> Vec<u32> {
        if self.paperless && self.set_for != (true, width.to_bits(), scale.to_bits()) {
            return self.typeset(scale, width);
        }
        self.shown = Shown::new(self.shown.set.clone(), scale, width);
        Vec::new()
    }

    /// Whether the pages are the bands of one column rather than paper.
    #[must_use]
    pub fn continuous(&self) -> bool {
        self.shown.set.continuous
    }

    /// The line at height `y` of the strip: its block, its offset, and how far under its top `y`
    /// is.
    #[must_use]
    pub fn line_at(&self, y: f64) -> Option<(Caret, f64)> {
        grind_print::view::line_at(&self.shown.set, &self.shown.strip, y)
    }

    /// Where in the strip a line [`PageView::line_at`] answered is now.
    #[must_use]
    pub fn top_with(&self, held: (Caret, f64)) -> Option<f64> {
        grind_print::view::top_with(&self.shown.set, &self.shown.strip, held)
    }

    /// `scale`, or less where the widest page would not fit a view `width` pixels wide.
    #[must_use]
    pub fn fitting(&self, scale: f64, width: f64) -> f64 {
        if self.paperless {
            return scale;
        }
        let widest = self
            .shown
            .set
            .pages
            .iter()
            .map(|page| f64::from(page.width))
            .fold(0.0, f64::max);
        if widest == 0.0 {
            return scale;
        }
        scale * grind_print::strip::fit_width(widest, width, scale).min(1.0)
    }

    #[must_use]
    pub fn count(&self) -> usize {
        self.shown.set.pages.len()
    }

    /// The strip's width and height.
    #[must_use]
    pub fn size(&self) -> [f64; 2] {
        let (width, height) = self.shown.strip.size();
        [width, height]
    }

    /// Page `page`'s rectangle in the strip: x, y, width, height.
    #[must_use]
    pub fn sheet(&self, page: usize) -> Option<[f64; 4]> {
        self.shown.sheet(page)
    }

    /// The pages any part of which is between `top` and `bottom`.
    #[must_use]
    pub fn visible(&self, top: f64, bottom: f64) -> [usize; 2] {
        let range = self.shown.visible(top, bottom);
        [range.start, range.end]
    }

    /// Page `page` drawn at `scale` pixels per point: width, height and premultiplied RGBA.
    pub fn render(&mut self, page: usize, scale: f32) -> Option<(u32, u32, Vec<u8>)> {
        let page = self.shown.set.pages.get(page)?;
        let raster = self.rasteriser.render(page, self.setter.fonts(), scale);
        Some((raster.width, raster.height, raster.rgba))
    }

    /// The caret's stroke in the strip: x, top, height — and its x on its page, in points,
    /// which is what a run of Down presses aims for.
    #[must_use]
    pub fn spot(&self, at: Caret) -> Option<[f64; 4]> {
        let stroke = self.shown.stroke(at)?;
        Some([stroke.x, stroke.y, stroke.height, f64::from(stroke.page_x)])
    }

    /// The caret a point of the strip means: on the page under it or the nearer of two, and on
    /// it the nearest line.
    #[must_use]
    pub fn hit(&self, x: f64, y: f64) -> Option<Caret> {
        self.shown.hit(x, y)
    }

    /// Whether a table column's edge is at a point of the strip.
    #[must_use]
    pub fn on_column(&self, x: f64, y: f64) -> bool {
        ColumnGrip::at(&self.app, &self.shown.set, &self.shown.strip, x, y).is_some()
    }

    /// Take hold of the table column's edge at a point of the strip, if there is one.
    pub fn hold_column(&mut self, x: f64, y: f64) -> bool {
        self.column = ColumnGrip::at(&self.app, &self.shown.set, &self.shown.strip, x, y);
        self.column.is_some()
    }

    /// The pointer is `dx` pixels to the right of where it took hold: where the edge is now, as
    /// x, top and bottom.
    pub fn drag_column(&mut self, dx: f64) -> Option<[f64; 3]> {
        let grip = self.column.as_mut()?;
        grip.follow(&self.shown.strip, dx);
        let (x, top, bottom) = grip.line(&self.shown.strip)?;
        Some([x, top, bottom])
    }

    /// Let go: a block of the table, the column and its new width in millimetres; `None` when it
    /// is as it was.
    pub fn drop_column(&mut self) -> Option<(usize, u32, f64)> {
        self.column.take()?.width()
    }

    /// `delta` lines from `at`, as near the page x `goal` as each line allows.
    #[must_use]
    pub fn step(&self, at: Caret, delta: isize, goal: f32) -> Caret {
        place::step(&self.shown.set, at, delta, goal)
    }

    /// The two ends of the caret's own line.
    #[must_use]
    pub fn bounds(&self, at: Caret) -> Option<(Caret, Caret)> {
        place::line_bounds(&self.shown.set, at)
    }

    /// The text between two carets on the pages between `top` and `bottom` of the strip, one
    /// rectangle per line: x, y, width, height after each other.
    #[must_use]
    pub fn bands(&self, from: Caret, to: Caret, top: f64, bottom: f64) -> Vec<f64> {
        let pages = self.shown.visible(top, bottom);
        self.shown
            .bands(from, to, pages)
            .into_iter()
            .flatten()
            .collect()
    }

    /// The blocks with a line on the pages between `top` and `bottom` of the strip.
    #[must_use]
    pub fn blocks(&self, top: f64, bottom: f64) -> Option<[usize; 2]> {
        let range = self.shown.blocks(self.shown.visible(top, bottom))?;
        Some([range.start, range.end])
    }
}

/// [`PageView`], for the page. Carets cross as `[block, offset]`.
#[wasm_bindgen]
pub struct Pages(PageView);

/// [`PageView::in_turns`], for the page. `pause` answers with a promise to wait for, or with
/// nothing when it is not time yet; when it throws or the promise fails, that ends the work.
#[wasm_bindgen]
pub async fn pages_in_turns(
    document: Vec<u8>,
    fonts: js_sys::Array,
    paperless: bool,
    scale: f64,
    width: f64,
    pause: js_sys::Function,
) -> Result<Pages, JsValue> {
    let ended = RefCell::new(None);
    let mut turn = async || {
        let waited = match pause.call0(&JsValue::NULL) {
            Ok(answer) => match answer.dyn_into::<js_sys::Promise>() {
                Ok(promise) => wasm_bindgen_futures::JsFuture::from(promise).await,
                Err(answer) => Ok(answer),
            },
            Err(error) => Err(error),
        };
        if let Err(error) = waited {
            ended.replace(Some(error));
            std::future::pending::<()>().await;
        }
    };
    let files = files(&fonts);
    let at = (scale, width);
    let mut setting = pin!(PageView::in_turns(
        files, &document, paperless, at, &mut turn
    ));
    std::future::poll_fn(|context| match setting.as_mut().poll(context) {
        Poll::Ready(set) => Poll::Ready(set.map(Pages).map_err(|error| JsValue::from_str(&error))),
        Poll::Pending => ended
            .take()
            .map_or(Poll::Pending, |error| Poll::Ready(Err(error))),
    })
    .await
}

fn caret(block: u32, offset: u32) -> Caret {
    Caret {
        block: block as usize,
        offset: offset as usize,
    }
}

fn pair(at: Caret) -> Vec<u32> {
    vec![at.block as u32, at.offset as u32]
}

#[wasm_bindgen]
impl Pages {
    #[wasm_bindgen(constructor)]
    #[must_use]
    pub fn new(fonts: &js_sys::Array) -> Pages {
        Pages(PageView::new(files(fonts)))
    }

    /// The pages that changed, which the page draws again.
    pub fn set(&mut self, document: &[u8]) -> Result<Vec<u32>, JsValue> {
        self.0
            .set(document)
            .map_err(|error| JsValue::from_str(&error))
    }

    pub fn paperless(&mut self, on: bool) {
        self.0.paperless(on);
    }

    pub fn place(&mut self, scale: f64, width: f64) -> Vec<u32> {
        self.0.place(scale, width)
    }

    #[must_use]
    pub fn continuous(&self) -> bool {
        self.0.continuous()
    }

    #[must_use]
    pub fn line_at(&self, y: f64) -> Option<Vec<f64>> {
        let (at, under) = self.0.line_at(y)?;
        Some(vec![at.block as f64, at.offset as f64, under])
    }

    #[must_use]
    pub fn top_with(&self, block: u32, offset: u32, under: f64) -> Option<f64> {
        self.0.top_with((caret(block, offset), under))
    }

    #[must_use]
    pub fn fitting(&self, scale: f64, width: f64) -> f64 {
        self.0.fitting(scale, width)
    }

    #[must_use]
    pub fn count(&self) -> u32 {
        self.0.count() as u32
    }

    #[must_use]
    pub fn size(&self) -> Vec<f64> {
        self.0.size().to_vec()
    }

    #[must_use]
    pub fn sheet(&self, page: u32) -> Option<Vec<f64>> {
        self.0.sheet(page as usize).map(|sheet| sheet.to_vec())
    }

    #[must_use]
    pub fn visible(&self, top: f64, bottom: f64) -> Vec<u32> {
        self.0.visible(top, bottom).map(|at| at as u32).to_vec()
    }

    pub fn render(&mut self, page: u32, scale: f32) -> Option<Sheet> {
        let (width, height, rgba) = self.0.render(page as usize, scale)?;
        Some(Sheet {
            width,
            height,
            rgba,
        })
    }

    #[must_use]
    pub fn spot(&self, block: u32, offset: u32) -> Option<Vec<f64>> {
        self.0.spot(caret(block, offset)).map(|spot| spot.to_vec())
    }

    #[must_use]
    pub fn hit(&self, x: f64, y: f64) -> Option<Vec<u32>> {
        self.0.hit(x, y).map(pair)
    }

    #[must_use]
    pub fn on_column(&self, x: f64, y: f64) -> bool {
        self.0.on_column(x, y)
    }

    pub fn hold_column(&mut self, x: f64, y: f64) -> bool {
        self.0.hold_column(x, y)
    }

    pub fn drag_column(&mut self, dx: f64) -> Option<Vec<f64>> {
        self.0.drag_column(dx).map(|line| line.to_vec())
    }

    pub fn drop_column(&mut self) -> Option<Vec<f64>> {
        let (block, column, width) = self.0.drop_column()?;
        Some(vec![block as f64, f64::from(column), width])
    }

    #[must_use]
    pub fn step(&self, block: u32, offset: u32, delta: i32, goal: f32) -> Vec<u32> {
        pair(self.0.step(caret(block, offset), delta as isize, goal))
    }

    #[must_use]
    pub fn bounds(&self, block: u32, offset: u32) -> Option<Vec<u32>> {
        let (start, end) = self.0.bounds(caret(block, offset))?;
        Some([pair(start), pair(end)].concat())
    }

    #[must_use]
    pub fn bands(&self, from: Vec<u32>, to: Vec<u32>, top: f64, bottom: f64) -> Vec<f64> {
        let at = |pair: &[u32]| {
            caret(
                pair.first().copied().unwrap_or(0),
                pair.get(1).copied().unwrap_or(0),
            )
        };
        self.0.bands(at(&from), at(&to), top, bottom)
    }

    #[must_use]
    pub fn blocks(&self, top: f64, bottom: f64) -> Option<Vec<u32>> {
        self.0
            .blocks(top, bottom)
            .map(|range| range.map(|at| at as u32).to_vec())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn bundled() -> Vec<Vec<u8>> {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../print/fonts");
        grind_print::fonts::BUNDLED_NAMES
            .iter()
            .map(|name| std::fs::read(dir.join(name)).unwrap())
            .collect()
    }

    fn document(paragraphs: &[&str]) -> Vec<u8> {
        let app = App::new();
        for (at, text) in paragraphs.iter().enumerate() {
            app.insert(at, grind_text::BlockKind::Paragraph, text)
                .unwrap();
        }
        app.save_bytes(grind_text::Form::Flat).unwrap()
    }

    /// A document opened in turns shows what one opened at once does, on paper and without.
    #[test]
    fn a_view_set_in_turns_is_the_same() {
        let long = "All work and no play makes a dull document. ".repeat(60);
        let document = document(&[&long, &long, &long]);
        for paperless in [false, true] {
            let mut whole = PageView::new(bundled());
            whole.paperless(paperless);
            whole.set(&document).unwrap();
            whole.place(2.0, 700.0);
            let mut pause = async || {};
            let view =
                PageView::in_turns(bundled(), &document, paperless, (2.0, 700.0), &mut pause);
            let mut view = grind_core::at_once(view).unwrap();
            assert_eq!(view.shown.set.pages, whole.shown.set.pages);
            assert_eq!(view.size(), whole.size());
            assert_eq!(view.continuous(), paperless);
            assert!(view.place(2.0, 700.0).is_empty(), "set for that width");
            assert!(view.set(&document).unwrap().is_empty(), "nothing changed");
        }
    }

    /// Without paper the pages touch, wrap at the view's width, and keep a line where it was.
    #[test]
    fn a_document_without_paper_is_one_column() {
        let mut view = PageView::new(bundled());
        let long = "All work and no play makes a dull document. ".repeat(40);
        view.paperless(true);
        view.set(&document(&[long.as_str(); 12])).unwrap();
        view.place(1.0, 900.0);
        assert!(view.continuous() && view.count() > 1);
        let ([_, y, _, h], [_, next, ..]) = (view.sheet(0).unwrap(), view.sheet(1).unwrap());
        assert_eq!(y + h, next);
        let held = view.line_at(700.0).unwrap();
        assert!(
            !view.place(1.0, 300.0).is_empty(),
            "the bands are drawn again"
        );
        assert!(view.place(1.0, 300.0).is_empty(), "but once");
        assert_eq!(view.fitting(1.0, 300.0), 1.0);
        assert!(view.size()[0] <= 300.0);
        let top = view.top_with(held).unwrap();
        assert!(top > 700.0);
        assert_eq!(view.line_at(top).unwrap().0.block, held.0.block);
        view.paperless(false);
        view.set(&document(&[&long])).unwrap();
        assert!(!view.continuous());
    }

    #[test]
    fn a_tables_column_is_dragged_by_its_edge() {
        let app = App::new();
        app.insert_table(0, 1, 2, None).unwrap();
        let mut view = PageView::new(bundled());
        view.set(&app.save_bytes(grind_text::Form::Flat).unwrap())
            .unwrap();
        view.place(1.0, 700.0);
        let edge = view.shown.set.pages[0].columns[0];
        let (x, y) = view
            .shown
            .strip
            .in_strip(0, edge.x, edge.top + 1.0)
            .unwrap();
        assert!(view.on_column(x, y) && !view.on_column(x + 20.0, y));
        assert!(!view.hold_column(x + 20.0, y));
        assert_eq!(view.drag_column(5.0), None);
        assert!(view.hold_column(x, y));
        assert_eq!(
            view.drag_column(72.0).unwrap()[0].round(),
            (x + 72.0).round()
        );
        let (block, column, width) = view.drop_column().unwrap();
        assert_eq!((block, column, (width * 10.0).round()), (0, 0, 1104.0));
        assert_eq!(view.drop_column(), None);
    }

    #[test]
    fn a_document_arrives_as_bytes_and_leaves_as_a_pdf() {
        let (pdf, summary) = export_bytes(
            &document(&["Hello, paper."]),
            "note",
            grind_print::Properties::All,
            bundled(),
        )
        .unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        assert_eq!(summary, "1 page, A4.");
    }

    #[test]
    fn a_spreadsheet_is_exported_and_previewed_too() {
        let app = grind_sheet::App::new();
        app.set_cell(0, grind_sheet::Pos::new(0, 0), 3.0).unwrap();
        app.set_cell(0, grind_sheet::Pos::new(200, 0), 4.0).unwrap();
        let bytes = app.save_bytes(grind_sheet::Form::Flat).unwrap();
        let all = grind_print::Properties::All;
        let (pdf, _) = export_bytes(&bytes, "book", all, bundled()).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let pages = preview_pages(&bytes, bundled(), 0.5).unwrap();
        assert!(pages.len() >= 2, "{} pages", pages.len());
    }

    #[test]
    fn a_chart_leaves_as_a_picture_under_its_title() {
        let app = grind_sheet::App::new();
        app.set_cell(0, grind_sheet::Pos::new(0, 0), 3.0).unwrap();
        let mut spec = grind_sheet::ChartSpec::new(grind_sheet::ChartKind::Bar);
        spec.series = vec![("A1:A1".into(), None)];
        spec.title = Some("Sales".into());
        app.add_chart(0, &spec, "0cm", "0cm", "8cm", "5cm").unwrap();
        let bytes = app.save_bytes(grind_sheet::Form::Flat).unwrap();
        let (name, svg) = chart_picture(&bytes, 0, 0, "svg", bundled()).unwrap();
        assert_eq!(name, "Sales.svg");
        assert!(svg.starts_with(b"<svg"));
        let (name, png) = chart_picture(&bytes, 0, 0, "png", bundled()).unwrap();
        assert_eq!(name, "Sales.png");
        assert!(png.starts_with(b"\x89PNG"));
        assert!(chart_picture(&bytes, 0, 1, "png", bundled()).is_err());
    }

    #[test]
    fn the_preview_is_every_page_at_the_scale_asked_for() {
        let long = "words ".repeat(900);
        let pages = preview_pages(&document(&[&long, &long]), bundled(), 0.5).unwrap();
        assert!(pages.len() >= 2, "{} pages", pages.len());
        let (width, height, rgba) = &pages[0];
        assert_eq!((*width, *height), (297, 420));
        assert_eq!(rgba.len(), (width * height * 4) as usize);
    }

    #[test]
    fn bytes_that_are_no_text_document_are_refused_by_name() {
        let error = export_bytes(
            b"not a document",
            "x",
            grind_print::Properties::All,
            bundled(),
        )
        .unwrap_err();
        assert!(error.contains("not a text document"), "{error}");
    }

    #[test]
    fn the_page_view_answers_in_the_strips_pixels_and_damages_only_what_changed() {
        let long = "All work and no play makes a dull document. ".repeat(60);
        let mut view = PageView::new(bundled());
        let first = view.set(&document(&[&long, &long, &long])).unwrap();
        assert!(first.len() >= 2, "every page is drawn: {first:?}");
        view.place(96.0 / 72.0, 1000.0);
        let [x, y, w, h] = view.sheet(0).unwrap();
        assert!(x > 0.0 && y > 0.0 && w > 700.0 && h > 1000.0);
        let at = Caret {
            block: 0,
            offset: 30,
        };
        let [cx, cy, ch, _] = view.spot(at).unwrap();
        assert_eq!(view.hit(cx, cy + ch / 2.0), Some(at));
        let below = view.step(at, 1, 0.0);
        assert!(below > at);
        assert!(view.bounds(at).is_some());
        let bands = view.bands(
            at,
            Caret {
                block: 0,
                offset: 300,
            },
            0.0,
            2000.0,
        );
        assert_eq!(bands.len() % 4, 0);
        assert!(bands.len() >= 8);
        assert_eq!(view.blocks(0.0, 100.0).map(|[from, _]| from), Some(0));
        let (width, height, rgba) = view.render(0, 0.25).unwrap();
        assert_eq!(rgba.len(), (width * height * 4) as usize);

        // The last paragraph grows: the first page is not drawn again.
        let again = view
            .set(&document(&[&long, &long, &format!("{long} More.")]))
            .unwrap();
        assert!(!again.contains(&0), "{again:?}");
        assert_ne!(again, Vec::<u32>::new());
    }
}
