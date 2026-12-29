// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Opening a large file without the page standing still (`doc/web-shell.md`, "Opening a large
//! file"): an import runs in a Web Worker (`worker.js`), a spreadsheet is read here in turns, and
//! a dialog with Cancel stands over the page meanwhile.

use std::cell::Cell;
use std::future::poll_fn;
use std::pin::pin;
use std::task::Poll;

use grind_core::tr;
use grind_open::Imported;
use js_sys::{Array, Promise, Uint8Array};
use wasm_bindgen::prelude::*;
use wasm_bindgen_futures::JsFuture;
use web_sys::{
    Document, HtmlDialogElement, HtmlElement, KeyboardEvent, MessageChannel, MessageEvent, Worker,
    WorkerOptions, WorkerType,
};

use crate::element;

/// The most milliseconds of reading between two chances for the page to answer.
pub(crate) const SLICE: f64 = 40.0;

/// A smaller file is imported on the page, sooner than a worker has started.
const WORTH_A_WORKER: usize = 128 * 1024;

pub(crate) struct Cancelled;

pub(crate) struct Opening {
    dialog: HtmlDialogElement,
    what: HtmlElement,
    busy: Cell<bool>,
}

impl Opening {
    pub(crate) fn find(document: &Document) -> Result<Opening, JsValue> {
        let dialog: HtmlDialogElement = element(document, "opening-dialog")?;
        // The page's shortcuts are for the document that is about to go. The browser's own Esc and
        // Enter still reach the dialog; the window hears a key before anything on the page does.
        let over = dialog.clone();
        let listener = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
            if over.open() {
                event.stop_propagation();
            }
        });
        web_sys::window()
            .ok_or("no window")?
            .add_event_listener_with_callback_and_bool(
                "keydown",
                listener.as_ref().unchecked_ref(),
                true,
            )?;
        listener.forget();
        Ok(Opening {
            dialog,
            what: element(document, "opening-what")?,
            busy: Cell::new(false),
        })
    }

    /// Begin opening `name`; `None` while another file is being opened.
    pub(crate) fn begin(&self, name: &str) -> Option<Waiting<'_>> {
        (!self.busy.replace(true)).then(|| Waiting {
            opening: self,
            name: name.to_owned(),
            shown: Cell::new(false),
        })
    }
}

/// A file being opened. Dropped, it takes the dialog away.
pub(crate) struct Waiting<'a> {
    opening: &'a Opening,
    name: String,
    shown: Cell<bool>,
}

impl Drop for Waiting<'_> {
    fn drop(&mut self) {
        if self.opening.dialog.open() {
            self.opening.dialog.close();
        }
        self.opening.busy.set(false);
    }
}

impl Waiting<'_> {
    /// The dialog, which the stylesheet keeps out of sight for a moment, so that what is quick
    /// does not flicker.
    fn show(&self) {
        if self.shown.replace(true) {
            return;
        }
        let what = tr!("Opening {name}…", name = self.name);
        self.opening.what.set_text_content(Some(&what));
        if let Err(error) = self.opening.dialog.show_modal() {
            web_sys::console::error_1(&error);
            self.shown.set(false);
        }
    }

    fn cancelled(&self) -> bool {
        self.shown.get() && !self.opening.dialog.open()
    }

    /// `grind_open::import`, in a worker when the file is large and the browser has one.
    pub(crate) async fn import(
        &self,
        bytes: &[u8],
    ) -> Result<Option<Result<Imported, String>>, Cancelled> {
        if bytes.len() >= WORTH_A_WORKER
            && grind_core::kind(bytes).is_none()
            && let Ok(worker) = worker()
        {
            self.show();
            let answer = self.answer(&worker, bytes).await;
            worker.terminate();
            if self.cancelled() {
                return Err(Cancelled);
            }
            if let Some(imported) = answer.and_then(|answer| received(&self.name, &answer)) {
                return Ok(imported);
            }
        }
        Ok(grind_open::import(&self.name, bytes))
    }

    /// What the worker makes of the file; `None` when it could not start or the wait was given up.
    async fn answer(&self, worker: &Worker, bytes: &[u8]) -> Option<JsValue> {
        let settings = crate::settings::load();
        let language = settings.value("language").unwrap_or_default();
        let question = Array::of3(
            &language.into(),
            &self.name.as_str().into(),
            &Uint8Array::from(bytes),
        );
        worker.post_message(&question).ok()?;
        let dialog = &self.opening.dialog;
        let first = Promise::new(&mut |resolve, _| {
            worker.set_onmessage(Some(&resolve));
            worker.set_onerror(Some(&resolve));
            dialog.set_onclose(Some(&resolve));
        });
        let event = JsFuture::from(first).await;
        dialog.set_onclose(None);
        Some(event.ok()?.dyn_into::<MessageEvent>().ok()?.data())
    }

    /// `grind_sheet::read_bytes`, with the page answering in between.
    pub(crate) async fn read_sheet(
        &self,
        name: &str,
        bytes: &[u8],
    ) -> Result<grind_sheet::Result<grind_sheet::Document>, Cancelled> {
        let mut since = js_sys::Date::now();
        let mut pause = async || {
            if js_sys::Date::now() - since >= SLICE {
                self.show();
                next_turn().await;
                since = js_sys::Date::now();
            }
        };
        let mut reading = pin!(grind_sheet::read_bytes_in_turns(name, bytes, &mut pause));
        poll_fn(|context| {
            if self.cancelled() {
                return Poll::Ready(Err(Cancelled));
            }
            reading.as_mut().poll(context).map(Ok)
        })
        .await
    }
}

fn worker() -> Result<Worker, JsValue> {
    let options = WorkerOptions::new();
    options.set_type(WorkerType::Module);
    Worker::new_with_options("worker.js", &options)
}

/// Wait until the browser has done what it had waiting: a message, since a timer in a tab nobody
/// looks at is held back a second.
pub(crate) async fn next_turn() {
    let Ok(channel) = MessageChannel::new() else {
        return;
    };
    let (here, there) = (channel.port1(), channel.port2());
    let turn = Promise::new(&mut |resolve, _| {
        here.set_onmessage(Some(&resolve));
        let _ = there.post_message(&JsValue::NULL);
    });
    let _ = JsFuture::from(turn).await;
    here.close();
}

/// What `worker.js` runs: `grind_open::import`, answered as what a message can carry. A text is
/// why it failed, an empty list a file that needs no import.
#[wasm_bindgen]
#[must_use]
pub fn import_in_worker(language: &str, name: &str, bytes: &[u8]) -> JsValue {
    grind_open::speak(Some(language));
    match grind_open::import(name, bytes) {
        None => Array::new().into(),
        Some(Err(why)) => why.into(),
        Some(Ok(imported)) => Array::of4(
            &imported.name.into(),
            &Uint8Array::from(imported.odf.as_slice()),
            &imported.warning.into(),
            &imported.report.into(),
        )
        .into(),
    }
}

/// [`import_in_worker`]'s answer, read back; `None` for a worker that could not load.
fn received(name: &str, answer: &JsValue) -> Option<Option<Result<Imported, String>>> {
    if let Some(why) = answer.as_string() {
        return Some(Some(Err(why)));
    }
    let parts: &Array = answer.dyn_ref()?;
    if parts.length() == 0 {
        return Some(None);
    }
    let odf = parts.get(1).dyn_into::<Uint8Array>().ok()?.to_vec();
    Some(Some(Ok(Imported {
        kind: grind_open::kind(name, &odf)?,
        name: parts.get(0).as_string()?,
        odf,
        warning: parts.get(2).as_string(),
        report: parts.get(3).as_string()?,
    })))
}
