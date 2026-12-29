// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Drafts: what is not saved yet, kept in this browser's `localStorage` while it is being edited,
//! and offered on the welcome pane once its tab is gone. A draft goes when its document is saved
//! or let go of. Nothing here is ever an error on screen: the page asks before it closes with
//! unsaved work either way.

use grind_core::tr;
use std::cell::Cell;
use std::rc::Rc;
use std::time::Duration;

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use grind_open::{ago, recovery_pause};
use js_sys::{Array, Function, Object, Promise, Reflect};
use wasm_bindgen::closure::Closure;
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{Element, HtmlButtonElement, HtmlElement, MouseEvent};

use crate::save::Backend;
use crate::{Mode, Shell, confirm, element, embedded, listen, recent, storage, with_rc_shell};

/// A draft is kept under this, its tab and its place among that tab's documents.
const DRAFT: &str = "grind.draft.";
/// The lock a tab holds for as long as it lives.
const TAB: &str = "grind.tab.";

/// This tab's draft.
pub(crate) struct Drafts {
    tab: String,
    document: Cell<u32>,
    /// The edits the draft holds.
    kept: Cell<Option<u64>>,
    waiting: Cell<bool>,
    pause: Cell<Duration>,
}

impl Drafts {
    pub(crate) fn new() -> Self {
        // Unique among the tabs open at once is enough.
        let tab = format!("{:x}", (js_sys::Math::random() * 2f64.powi(48)) as u64);
        hold(&format!("{TAB}{tab}"));
        Drafts {
            tab,
            document: Cell::new(0),
            kept: Cell::new(None),
            waiting: Cell::new(false),
            pause: Cell::new(recovery_pause(Duration::ZERO)),
        }
    }

    /// Which of the documents this tab has had is open: a number that changes with each one.
    pub(crate) fn document(&self) -> u32 {
        self.document.get()
    }

    fn key(&self) -> String {
        format!("{DRAFT}{}.{}", self.tab, self.document.get())
    }
}

/// A draft as it is stored: a line for each field, the document's bytes the last.
struct Draft {
    name: String,
    /// When it was written, in milliseconds since 1970.
    at: f64,
    /// Its place on the server, when it has one.
    remote: Option<(String, String)>,
    bytes: String,
}

impl Draft {
    fn write(&self) -> String {
        let (id, etag) = self.remote.clone().unwrap_or_default();
        format!("{}\n{}\n{id}\n{etag}\n{}", self.name, self.at, self.bytes)
    }

    fn read(text: &str) -> Option<Self> {
        let mut fields = text.splitn(5, '\n');
        let mut field = || fields.next().map(str::to_owned);
        let (name, at, id, etag) = (field()?, field()?.parse().ok()?, field()?, field()?);
        Some(Draft {
            name,
            at,
            remote: (!id.is_empty()).then_some((id, etag)),
            bytes: field()?,
        })
    }
}

fn minutes(now: f64, then: f64) -> u64 {
    ((now - then) / 60_000.0).max(0.0) as u64
}

/// `navigator.locks`, which a browser gives a page over HTTPS or from this computer.
fn locks() -> Option<(JsValue, impl Fn(&str) -> Option<Function>)> {
    let navigator = web_sys::window()?.navigator();
    let locks = Reflect::get(&navigator, &"locks".into()).ok()?;
    let found = locks.clone();
    locks.is_object().then_some((locks, move |name: &str| {
        Reflect::get(&found, &name.into()).ok()?.dyn_into().ok()
    }))
}

/// Hold the lock `name` until the tab is gone.
fn hold(name: &str) {
    let Some((locks, method)) = locks() else {
        return;
    };
    let for_ever = Closure::once_into_js(|_: JsValue| Promise::new(&mut |_, _| {}));
    if let Some(request) = method("request") {
        let _ = request.call2(&locks, &name.into(), &for_ever);
    }
}

/// The tabs that are open. ponytail: where a page gets no locks (plain HTTP from another
/// computer) none are, so a tab offers what another is still editing.
async fn open_tabs() -> Vec<String> {
    let query = async {
        let (locks, method) = locks()?;
        let asked: Promise = method("query")?.call0(&locks).ok()?.dyn_into().ok()?;
        let answer = JsFuture::from(asked).await.ok()?;
        Some(Array::from(&Reflect::get(&answer, &"held".into()).ok()?))
    };
    let held = query.await.unwrap_or_default();
    held.iter()
        .filter_map(|lock| Reflect::get(&lock, &"name".into()).ok()?.as_string())
        .filter_map(|name| name.strip_prefix(TAB).map(str::to_owned))
        .collect()
}

/// Every draft no open tab is writing, the newest first.
async fn left_behind(own: &Drafts) -> Vec<(String, Draft)> {
    let Some(storage) = storage() else {
        return Vec::new();
    };
    let open = open_tabs().await;
    let own = own.key();
    let mut drafts: Vec<(String, Draft)> = Object::keys(&storage)
        .iter()
        .filter_map(|key| key.as_string())
        .filter(|key| *key != own)
        .filter_map(|key| {
            let (tab, _) = key.strip_prefix(DRAFT)?.split_once('.')?;
            if open.iter().any(|open| open == tab) {
                return None;
            }
            let draft = Draft::read(&storage.get_item(&key).ok()??)?;
            Some((key, draft))
        })
        .collect();
    drafts.sort_by(|(_, a), (_, b)| b.at.total_cmp(&a.at));
    drafts
}

impl Shell {
    /// Called whenever the chrome is brought up to date: an unsaved document gets a draft once
    /// its edits have had a moment to settle, a saved one loses it.
    pub(crate) fn watch_draft(&self) {
        let mode = self.mode.get();
        let drafts = &self.drafts;
        if !self.unsaved(mode) {
            if drafts.kept.take().is_some()
                && let Some(storage) = storage()
            {
                let _ = storage.remove_item(&drafts.key());
            }
            return;
        }
        let edits = self.edits(mode).map(|(_, edits)| edits);
        if drafts.waiting.get() || drafts.kept.get() == edits || embedded() {
            return;
        }
        let Some(window) = web_sys::window() else {
            return;
        };
        drafts.waiting.set(true);
        let later = Closure::once_into_js(|| with_rc_shell(|shell| shell.keep_draft()));
        let _ = window.set_timeout_with_callback_and_timeout_and_arguments_0(
            later.unchecked_ref(),
            drafts.pause.get().as_millis() as i32,
        );
    }

    /// Write the draft, if there is anything new to keep.
    pub(crate) fn keep_draft(&self) {
        let mode = self.mode.get();
        let drafts = &self.drafts;
        drafts.waiting.set(false);
        // Writing it would finish the recalculation at once; the repaint after it asks again.
        if mode == Mode::Sheet && self.sheet.is_recalculating() {
            return;
        }
        let edits = self.edits(mode).map(|(_, edits)| edits);
        if !self.unsaved(mode) || drafts.kept.get() == edits || embedded() {
            return;
        }
        let began = js_sys::Date::now();
        let name = self.document_name();
        let Some((storage, bytes)) = storage().zip(self.document_bytes(&name).ok()) else {
            return;
        };
        let draft = Draft {
            name: name.replace('\n', " "),
            at: began,
            remote: self.remote(),
            bytes: STANDARD.encode(bytes),
        }
        .write();
        // Work nobody saved goes before copies of files there are.
        while storage.set_item(&drafts.key(), &draft).is_err() && recent::drop_oldest() {}
        drafts.kept.set(edits);
        let took = (js_sys::Date::now() - began).max(0.0) as u64;
        let pause = recovery_pause(Duration::from_millis(took));
        drafts.pause.set(pause);
    }

    /// Write the draft again although nothing was edited: where it belongs has changed.
    pub(crate) fn keep_draft_anew(&self) {
        self.drafts.kept.set(None);
        self.keep_draft();
    }

    /// Another document is on screen, and the last one was saved or let go of.
    pub(crate) fn drop_draft(&self) {
        if self.drafts.kept.take().is_some()
            && let Some(storage) = storage()
        {
            let _ = storage.remove_item(&self.drafts.key());
        }
        self.drafts.document.set(self.drafts.document.get() + 1);
        self.drafts.pause.set(recovery_pause(Duration::ZERO));
    }

    /// The welcome pane's list of what was never saved.
    pub(crate) async fn offer_drafts(self: Rc<Self>) {
        let found = left_behind(&self.drafts).await;
        let filled = || -> Result<(), JsValue> {
            let document = &self.dom.document;
            let section: HtmlElement = element(document, "welcome-drafts")?;
            let list: HtmlElement = element(document, "welcome-drafts-list")?;
            section.set_hidden(found.is_empty());
            list.set_inner_html("");
            for (key, draft) in &found {
                let row = document.create_element("div")?;
                row.set_class_name("draft");
                let open: HtmlButtonElement = document.create_element("button")?.dyn_into()?;
                open.set_type("button");
                open.set_text_content(Some(&draft.name));
                open.dataset().set("draft", key)?;
                let when = document.create_element("span")?;
                when.set_class_name("draft-when");
                when.set_text_content(Some(&ago(minutes(js_sys::Date::now(), draft.at))));
                open.append_child(&when)?;
                let discard: HtmlButtonElement = document.create_element("button")?.dyn_into()?;
                discard.set_type("button");
                discard.set_class_name("draft-discard");
                discard.set_text_content(Some(tr!("Discard")));
                discard.set_attribute("aria-label", &tr!("Discard {name}", name = draft.name))?;
                discard.dataset().set("discard", key)?;
                row.append_child(&open)?;
                row.append_child(&discard)?;
                list.append_child(&row)?;
            }
            Ok(())
        };
        if let Err(error) = filled() {
            web_sys::console::error_1(&error);
        }
    }

    /// Go on with a draft: the document as it was left, still not saved, and still the same
    /// document of the server's when it was one.
    async fn open_draft(self: Rc<Self>, key: String) {
        let read = || {
            let draft = Draft::read(&storage()?.get_item(&key).ok()??)?;
            let bytes = STANDARD.decode(&draft.bytes).ok()?;
            Some((draft, bytes))
        };
        let Some((draft, bytes)) = read() else {
            return self.set_message(tr!("That draft is no longer kept").to_owned());
        };
        let backend = match draft.remote {
            Some((id, etag)) if self.offers.borrow().is_some() => Backend::Remote {
                id,
                etag,
                base: None,
            },
            _ => Backend::Local,
        };
        if self.open_from(draft.name, &bytes, backend).await.is_err() {
            return;
        }
        self.nowhere_saved();
        self.keep_draft();
        // Only once this tab has it.
        if let Some(storage) = storage()
            && storage
                .get_item(&self.drafts.key())
                .is_ok_and(|own| own.is_some())
        {
            let _ = storage.remove_item(&key);
        }
        self.refresh_saving();
    }
}

pub(crate) fn wire(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let list: HtmlElement = element(&shell.dom.document, "welcome-drafts-list")?;
    let rows = shell.clone();
    listen(&list, "click", move |event: MouseEvent| {
        let button = event
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|t| t.closest("button").ok().flatten());
        let Some(button) = button else { return };
        if let Some(key) = button.get_attribute("data-draft") {
            spawn_local(rows.clone().open_draft(key));
        } else if let Some(key) = button.get_attribute("data-discard")
            && confirm(tr!("Discard this work? It is kept nowhere else."))
        {
            if let Some(storage) = storage() {
                let _ = storage.remove_item(&key);
            }
            spawn_local(rows.clone().offer_drafts());
        }
    })?;

    // The last moments a page is sure to get.
    let window = web_sys::window().ok_or("no window")?;
    let leaving = shell.clone();
    listen(&window, "pagehide", move |_: web_sys::Event| {
        leaving.keep_draft();
    })?;
    let hiding = shell.clone();
    listen(
        &shell.dom.document,
        "visibilitychange",
        move |_: web_sys::Event| {
            if hiding.mode.get() != Mode::Welcome {
                hiding.keep_draft();
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_draft_reads_back_as_it_was_written() {
        for remote in [
            None,
            Some(("plans/a.fods".to_owned(), "\"1-2\"".to_owned())),
        ] {
            let draft = Draft {
                name: "Ferien 2026.fods".to_owned(),
                at: 1_765_000_000_123.0,
                remote: remote.clone(),
                bytes: "QUJD".to_owned(),
            };
            let read = Draft::read(&draft.write()).unwrap();
            assert_eq!(read.name, draft.name);
            assert_eq!(read.at.to_bits(), draft.at.to_bits());
            assert_eq!(read.remote, remote);
            assert_eq!(read.bytes, draft.bytes);
        }
        assert!(Draft::read("no draft").is_none());
    }

    #[test]
    fn a_clock_set_back_makes_a_draft_new() {
        assert_eq!(minutes(150_000.0, 0.0), 2);
        assert_eq!(minutes(0.0, 60_000.0), 0);
    }
}
