// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The document as its printed pages (`doc/page-model.md`): a canvas per page, drawn by the
//! print module's `Pages`, which keeps the document typeset and answers every question about
//! where its text is in the strip's CSS pixels. This module holds the canvases and asks; it knows
//! no font.

use std::cell::Cell;
use std::collections::HashSet;
use std::rc::Rc;

use grind_text::{Caret, Form};
use wasm_bindgen::prelude::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::JsFuture;
use web_sys::{CanvasRenderingContext2d, Document, HtmlCanvasElement, HtmlElement};

use super::Ui;
use crate::opening::{SLICE, next_turn};

/// The print module's `Pages`, and the canvases its pages are drawn on.
pub struct Paged {
    pages: JsValue,
    /// The document's change count as of the last setting; `None` before the first.
    seen: Option<u64>,
    /// Pages that changed since they were last drawn — drawn when they come into view.
    stale: HashSet<usize>,
    canvases: Vec<HtmlCanvasElement>,
    /// Device pixels per point the canvases were drawn at.
    drawn: f64,
}

/// Call `name` on a JS object with `args`.
fn call(this: &JsValue, name: &str, args: &[JsValue]) -> Result<JsValue, JsValue> {
    let function: js_sys::Function = js_sys::Reflect::get(this, &name.into())?.dyn_into()?;
    let array = js_sys::Array::new();
    for arg in args {
        array.push(arg);
    }
    function.apply(this, &array)
}

/// A typed array of numbers the print module answered with, or `None` for `undefined`.
fn numbers(value: &JsValue) -> Option<Vec<f64>> {
    if value.is_undefined() || value.is_null() {
        return None;
    }
    Some(js_sys::Float64Array::new(value).to_vec())
}

fn caret(pair: &[f64]) -> Option<Caret> {
    Some(Caret {
        block: *pair.first()? as usize,
        offset: *pair.get(1)? as usize,
    })
}

fn pair(at: Caret) -> JsValue {
    js_sys::Uint32Array::from(&[at.block as u32, at.offset as u32][..]).into()
}

impl Drop for Paged {
    /// The print module holds a document and its pages for each of these.
    fn drop(&mut self) {
        let _ = call(&self.pages, "free", &[]);
    }
}

/// A rectangle in the strip: x, y, width, height.
pub type Rect = [f64; 4];

impl Paged {
    /// The pages of `wanted`'s document, set by the print module's `pages_in_turns`; `None` when
    /// `wanted` no longer answers with it.
    pub async fn in_turns(
        setter: &js_sys::Function,
        fonts: &js_sys::Array,
        wanted: &(impl Fn() -> Option<Rc<Ui>> + Clone + 'static),
    ) -> Result<Option<Self>, JsValue> {
        let since = Rc::new(Cell::new(js_sys::Date::now()));
        let still = wanted.clone();
        let pause = Closure::<dyn Fn() -> Result<JsValue, JsValue>>::new(move || {
            if still().is_none() {
                return Err(JsValue::NULL);
            }
            if js_sys::Date::now() - since.get() < SLICE {
                return Ok(JsValue::UNDEFINED);
            }
            let since = since.clone();
            Ok(wasm_bindgen_futures::future_to_promise(async move {
                next_turn().await;
                since.set(js_sys::Date::now());
                Ok(JsValue::UNDEFINED)
            })
            .into())
        });
        let Some(ui) = wanted() else { return Ok(None) };
        let changes = ui.edits();
        let bytes = (ui.app.save_bytes(Form::Flat)).map_err(|error| error.to_string())?;
        let args = js_sys::Array::of(&[
            js_sys::Uint8Array::from(bytes.as_slice()).into(),
            fonts.into(),
            ui.app.is_markdown().into(),
            super::PAGE_SCALE.into(),
            ui.width().into(),
            pause.as_ref().clone(),
        ]);
        drop((ui, bytes));
        let setting: js_sys::Promise = setter.apply(&JsValue::NULL, &args)?.dyn_into()?;
        let set = JsFuture::from(setting).await;
        if wanted().is_none() {
            return Ok(None);
        }
        Ok(Some(Paged {
            pages: set?,
            seen: Some(changes),
            stale: HashSet::new(),
            canvases: Vec::new(),
            drawn: 0.0,
        }))
    }

    /// Set the pages again from the document's bytes when it changed since they were, on paper
    /// or, `paperless`, in one column.
    pub fn sync(&mut self, changes: u64, paperless: bool, bytes: impl FnOnce() -> Option<Vec<u8>>) {
        if self.seen == Some(changes) {
            return;
        }
        let Some(bytes) = bytes() else { return };
        let _ = call(&self.pages, "paperless", &[paperless.into()]);
        let bytes: JsValue = js_sys::Uint8Array::from(bytes.as_slice()).into();
        match call(&self.pages, "set", &[bytes]).as_ref().map(numbers) {
            Ok(Some(damaged)) => {
                self.stale.extend(damaged.into_iter().map(|at| at as usize));
                self.seen = Some(changes);
            }
            Ok(None) => self.seen = Some(changes),
            Err(error) => web_sys::console::error_1(error),
        }
    }

    /// `scale`, or less where the widest page would not fit a view `width` wide.
    pub fn fitting(&self, scale: f64, width: f64) -> f64 {
        call(&self.pages, "fitting", &[scale.into(), width.into()])
            .ok()
            .and_then(|scale| scale.as_f64())
            .unwrap_or(scale)
    }

    /// Place the pages at `scale` CSS pixels per point in a view `width` wide.
    pub fn place(&mut self, scale: f64, width: f64) {
        let damaged = self.ask("place", &[scale.into(), width.into()]);
        (self.stale).extend(damaged.into_iter().flatten().map(|at| at as usize));
    }

    /// Whether the document is one column rather than pages.
    pub fn continuous(&self) -> bool {
        call(&self.pages, "continuous", &[]).is_ok_and(|on| on.is_truthy())
    }

    /// The line at height `y` of the strip, for [`Self::top_with`] to find again.
    pub fn line_at(&self, y: f64) -> Option<[f64; 3]> {
        self.ask("line_at", &[y.into()])?.try_into().ok()
    }

    pub fn top_with(&self, held: [f64; 3]) -> Option<f64> {
        call(&self.pages, "top_with", &held.map(JsValue::from))
            .ok()?
            .as_f64()
    }

    fn ask(&self, name: &str, args: &[JsValue]) -> Option<Vec<f64>> {
        numbers(&call(&self.pages, name, args).ok()?)
    }

    pub fn count(&self) -> usize {
        call(&self.pages, "count", &[])
            .ok()
            .and_then(|count| count.as_f64())
            .map_or(0, |count| count as usize)
    }

    /// The strip's width and height.
    pub fn size(&self) -> (f64, f64) {
        match self.ask("size", &[]).as_deref() {
            Some(&[width, height]) => (width, height),
            _ => (0.0, 0.0),
        }
    }

    pub fn sheet(&self, page: usize) -> Option<Rect> {
        self.ask("sheet", &[(page as u32).into()])?.try_into().ok()
    }

    pub fn visible(&self, top: f64, bottom: f64) -> std::ops::Range<usize> {
        match self.ask("visible", &[top.into(), bottom.into()]).as_deref() {
            Some(&[from, to]) => from as usize..to as usize,
            _ => 0..0,
        }
    }

    /// The caret's stroke: x, top, height in the strip, and its x on its page in points.
    pub fn spot(&self, at: Caret) -> Option<[f64; 4]> {
        let args = [(at.block as u32).into(), (at.offset as u32).into()];
        self.ask("spot", &args)?.try_into().ok()
    }

    pub fn hit(&self, x: f64, y: f64) -> Option<Caret> {
        caret(&self.ask("hit", &[x.into(), y.into()])?)
    }

    /// Whether a table column's edge is at a point of the strip.
    pub fn on_column(&self, x: f64, y: f64) -> bool {
        call(&self.pages, "on_column", &[x.into(), y.into()]).is_ok_and(|on| on.is_truthy())
    }

    /// Take hold of the table column's edge at a point of the strip, if there is one.
    pub fn hold_column(&self, x: f64, y: f64) -> bool {
        call(&self.pages, "hold_column", &[x.into(), y.into()]).is_ok_and(|held| held.is_truthy())
    }

    /// Where the held edge is with the pointer `dx` to the right of where it took hold: x, top
    /// and bottom.
    pub fn drag_column(&self, dx: f64) -> Option<[f64; 3]> {
        self.ask("drag_column", &[dx.into()])?.try_into().ok()
    }

    /// Let go: a block of the table, the column and its new width in millimetres.
    pub fn drop_column(&self) -> Option<(usize, u32, f64)> {
        let &[block, column, width] = self.ask("drop_column", &[])?.as_slice() else {
            return None;
        };
        Some((block as usize, column as u32, width))
    }

    pub fn step(&self, at: Caret, delta: isize, goal: f64) -> Option<Caret> {
        let args = [
            (at.block as u32).into(),
            (at.offset as u32).into(),
            (delta as i32).into(),
            (goal as f32).into(),
        ];
        caret(&self.ask("step", &args)?)
    }

    pub fn bounds(&self, at: Caret) -> Option<(Caret, Caret)> {
        let args = [(at.block as u32).into(), (at.offset as u32).into()];
        let ends = self.ask("bounds", &args)?;
        Some((caret(&ends)?, caret(ends.get(2..)?)?))
    }

    /// The text between two carets on the pages between `top` and `bottom`, a rectangle a line.
    pub fn bands(&self, from: Caret, to: Caret, top: f64, bottom: f64) -> Vec<Rect> {
        self.ask("bands", &[pair(from), pair(to), top.into(), bottom.into()])
            .unwrap_or_default()
            .as_chunks::<4>()
            .0
            .to_vec()
    }

    pub fn blocks(&self, top: f64, bottom: f64) -> Option<std::ops::Range<usize>> {
        match self.ask("blocks", &[top.into(), bottom.into()])?.as_slice() {
            &[from, to] => Some(from as usize..to as usize),
            _ => None,
        }
    }

    /// A canvas for every page in `into`, placed and sized, and the ones between `top` and
    /// `bottom` drawn if they changed or the scale did. `ratio` is the screen's device pixels per
    /// CSS pixel, so a page is as sharp as the screen.
    pub fn draw(
        &mut self,
        document: &Document,
        into: &HtmlElement,
        (top, bottom): (f64, f64),
        scale: f64,
        ratio: f64,
    ) -> Result<(), JsValue> {
        let count = self.count();
        while self.canvases.len() > count {
            if let Some(canvas) = self.canvases.pop() {
                canvas.remove();
            }
        }
        while self.canvases.len() < count {
            let canvas: HtmlCanvasElement = document.create_element("canvas")?.dyn_into()?;
            canvas.set_class_name("sheet");
            into.append_child(&canvas)?;
            self.stale.insert(self.canvases.len());
            self.canvases.push(canvas);
        }
        let device = scale * ratio;
        if (device - self.drawn).abs() > 1e-9 {
            self.stale.extend(0..count);
            self.drawn = device;
        }
        for (page, canvas) in self.canvases.iter().enumerate() {
            let Some([x, y, width, height]) = self.sheet(page) else {
                continue;
            };
            let style = canvas.style();
            style.set_property("left", &format!("{x}px"))?;
            style.set_property("top", &format!("{y}px"))?;
            style.set_property("width", &format!("{width}px"))?;
            style.set_property("height", &format!("{height}px"))?;
        }
        for page in self.visible(top, bottom) {
            if !self.stale.remove(&page) {
                continue;
            }
            let Some(canvas) = self.canvases.get(page) else {
                continue;
            };
            // A page with no 2d context to draw on (a headless host) keeps its place and its
            // marks; only its pixels are missing.
            let Some(context) = canvas.get_context("2d")? else {
                continue;
            };
            let context: CanvasRenderingContext2d = context.dyn_into()?;
            let sheet = call(
                &self.pages,
                "render",
                &[(page as u32).into(), device.into()],
            )?;
            if sheet.is_undefined() {
                continue;
            }
            let number = |name: &str| {
                js_sys::Reflect::get(&sheet, &name.into())
                    .ok()
                    .and_then(|value| value.as_f64())
                    .unwrap_or(0.0) as u32
            };
            let (width, height) = (number("width"), number("height"));
            let rgba = js_sys::Reflect::get(&sheet, &"rgba".into())
                .map_or_default(|bytes| js_sys::Uint8Array::new(&bytes).to_vec());
            canvas.set_width(width);
            canvas.set_height(height);
            // A page is opaque — white paper under everything — so its premultiplied pixels are
            // the straight ones a canvas expects.
            let image = web_sys::ImageData::new_with_u8_clamped_array_and_sh(
                wasm_bindgen::Clamped(&rgba),
                width,
                height,
            )?;
            context.put_image_data(&image, 0.0, 0.0)?;
        }
        Ok(())
    }

    /// A different document arrived: set it whole, and draw every page.
    pub fn forget(&mut self) {
        self.seen = None;
        self.stale.extend(0..self.canvases.len());
    }
}
/// The printed pages, once they are set, are what the caret moves over by lines; before then a
/// motion by lines goes nowhere.
pub struct Pages<'a>(pub Option<&'a Paged>);

impl grind_text::caret::Lines for Pages<'_> {
    fn x(&self, at: Caret) -> Option<f32> {
        self.0?.spot(at).map(|[.., x]| x as f32)
    }

    fn step(&self, at: Caret, delta: isize, goal: f32) -> Caret {
        self.0
            .and_then(|paged| paged.step(at, delta, f64::from(goal)))
            .unwrap_or(at)
    }

    fn bounds(&self, at: Caret) -> Option<(Caret, Caret)> {
        self.0?.bounds(at)
    }
}
