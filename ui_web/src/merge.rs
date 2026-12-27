// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Two people in one document of the server's (`doc/web-shell.md`, "Two people in one document"):
//! the page hears of the other's save, and brings the two versions together with the cores' merge
//! (`doc/merge.md`). What both changed is asked about here, and until that is answered the page
//! keeps its own version as it is.

use grind_core::tr;
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use grind_core::odf::Form;
use grind_core::{Clash, DocumentKind, Outcome, Side};
use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Document, Element, Event, HtmlButtonElement, HtmlDialogElement, HtmlElement, HtmlInputElement,
};

use crate::save::Backend;
use crate::{Mode, Shell, element, listen, server};

pub(crate) struct Meeting {
    dialog: HtmlDialogElement,
    heading: HtmlElement,
    intro: HtmlElement,
    clashes: HtmlElement,
    /// The two buttons that answer every question one way.
    all: HtmlElement,
    problem: HtmlElement,
    agree: HtmlButtonElement,
    notice: HtmlElement,
    notice_text: HtmlElement,
    notice_go: HtmlButtonElement,
    /// Something is on its way to the server, or being asked about.
    busy: Cell<bool>,
    /// Save was pressed meanwhile.
    again: Cell<bool>,
    /// What the open question is answered through.
    asking: RefCell<Option<js_sys::Function>>,
    /// The last thing heard meanwhile.
    heard: RefCell<Option<server::Happened>>,
    /// Who saved the version last heard of, and its tag.
    last: RefCell<Option<(String, String)>>,
    stream: RefCell<Option<server::Events>>,
}

impl Meeting {
    pub(crate) fn find(document: &Document) -> Result<Self, JsValue> {
        Ok(Meeting {
            dialog: element(document, "merge")?,
            heading: element(document, "merge-heading")?,
            intro: element(document, "merge-intro")?,
            clashes: element(document, "merge-clashes")?,
            all: element(document, "merge-all")?,
            problem: element(document, "merge-problem")?,
            agree: element(document, "merge-agree")?,
            notice: element(document, "server-notice")?,
            notice_text: element(document, "server-notice-text")?,
            notice_go: element(document, "server-notice-go")?,
            busy: Cell::new(false),
            again: Cell::new(false),
            asking: RefCell::new(None),
            heard: RefCell::new(None),
            last: RefCell::new(None),
            stream: RefCell::new(None),
        })
    }

    /// Who saved the version `etag`, as far as this page heard.
    fn who(&self, etag: &str) -> String {
        match &*self.last.borrow() {
            Some((tag, who)) if tag == etag => who.clone(),
            _ => tr!("somebody").to_owned(),
        }
    }

    fn answer(&self, with: &str) {
        if let Some(resolve) = self.asking.borrow_mut().take() {
            self.dialog.close();
            let _ = resolve.call1(&JsValue::NULL, &with.into());
        }
    }

    /// The side chosen for each clash listed, `None` where none is.
    fn chosen(&self) -> Vec<Option<Side>> {
        let rows = self.clashes.children();
        (0..rows.length())
            .filter_map(|n| rows.item(n))
            .map(|row| {
                let picked = row.query_selector("input:checked").ok().flatten()?;
                match picked.get_attribute("value").as_deref() {
                    Some("mine") => Some(Side::Mine),
                    _ => Some(Side::Theirs),
                }
            })
            .collect()
    }
}

/// What a person made of the clashes.
enum Answer {
    Settled(Vec<Side>),
    /// Keep both: mine under a name of its own.
    Copy,
    Cancel,
}

/// What the other version brought.
pub(crate) struct Brought {
    pub(crate) who: String,
    /// What the merge left for a person to bring up to date.
    pub(crate) stale: Vec<String>,
}

/// What the other version is brought in for.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum For {
    /// The save that was refused because of it, and goes on with it.
    Save,
    /// *Merge now*.
    Asked,
    /// Nobody asked: only while there is nothing here it could disturb.
    Reload,
}

struct Merged {
    outcome: Outcome,
    bytes: Vec<u8>,
}

type Answers = [(Clash, Side)];

macro_rules! merger {
    ($name:ident, $app:ty) => {
        fn $name(
            base: &[u8],
            mine: &[u8],
            theirs: &[u8],
            answers: &Answers,
        ) -> Result<Merged, String> {
            let opened = |bytes: &[u8]| {
                let app = <$app>::new();
                app.open_bytes("", bytes).map_err(|e| e.to_string())?;
                Ok::<_, String>(app)
            };
            let app = opened(theirs)?;
            let settle = |clash: &Clash| settled(answers, clash);
            let outcome = app
                .merge_changes(&opened(base)?, &opened(mine)?, &settle)
                .map_err(|e| e.to_string())?;
            let bytes = if outcome.changed {
                let form = app.source_form().unwrap_or(Form::Flat);
                app.save_bytes(form).map_err(|e| e.to_string())?
            } else {
                theirs.to_vec()
            };
            Ok(Merged { outcome, bytes })
        }
    };
}

merger!(merged_sheet, grind_sheet::App);
merger!(merged_text, grind_text::App);

fn settled(answers: &Answers, clash: &Clash) -> Option<Side> {
    let answer = answers.iter().find(|(asked, _)| asked == clash);
    answer.map(|(_, side)| *side)
}

/// Why the bytes are no document of this kind. The readers are tolerant, so bytes of the other
/// kind would read as a document somebody emptied.
fn unreadable(kind: DocumentKind, bytes: &[u8]) -> Option<String> {
    if grind_core::kind(bytes) != Some(kind) {
        return Some(tr!("it is not the document it was").to_owned());
    }
    match kind {
        DocumentKind::Spreadsheet => grind_sheet::App::new()
            .open_bytes("", bytes)
            .err()
            .map(|e| e.to_string()),
        _ => grind_text::App::new()
            .open_bytes("", bytes)
            .err()
            .map(|e| e.to_string()),
    }
}

/// `mine` brought into `theirs`; or, where the two cannot be compared, all of one or the other.
fn merge(
    kind: DocumentKind,
    base: Option<&[u8]>,
    mine: &[u8],
    theirs: &[u8],
    answers: &Answers,
) -> Merged {
    let whole = |what: &str, theirs_says: String| {
        let clash = Clash {
            at: "document".to_owned(),
            what: what.to_owned(),
            mine: vec![tr!("the document as it is on this page").to_owned()],
            theirs: vec![theirs_says],
        };
        let side = settled(answers, &clash);
        Merged {
            outcome: Outcome {
                clashes: vec![clash],
                settled: side.is_some(),
                changed: side == Some(Side::Mine),
                stale: Vec::new(),
            },
            bytes: if side == Some(Side::Mine) {
                mine
            } else {
                theirs
            }
            .to_vec(),
        }
    };
    if let Some(why) = unreadable(kind, theirs) {
        return whole(UNREADABLE, tr!("cannot be read: {why}", why = why));
    }
    let on_server = || tr!("the document as it is on the server").to_owned();
    let Some(base) = base else {
        return whole(NO_BASE, on_server());
    };
    let merged = match kind {
        DocumentKind::Spreadsheet => merged_sheet(base, mine, theirs, answers),
        _ => merged_text(base, mine, theirs, answers),
    };
    merged.unwrap_or_else(|why| whole(&why, on_server()))
}

/// What a clash about all of the document is about, where it is not the core's to say.
const UNREADABLE: &str = grind_core::tr_later!("the version on the server cannot be read");
const NO_BASE: &str = grind_core::tr_later!("the version both were made from is gone");

/// Where a clash of titles, authors and the like is.
const PROPERTIES: &str = grind_core::tr_later!("document properties");

/// Where a clash is, as its heading says it.
fn heading(clash: &Clash) -> String {
    match clash.at.as_str() {
        "document" => tr!(
            "The whole document — {what}",
            what = grind_core::said(&clash.what)
        ),
        at if at == PROPERTIES => {
            let [at, what] = [PROPERTIES, &clash.what].map(grind_core::said);
            format!("{at} — {what}")
        }
        at => format!("{at} — {}", grind_core::said(&clash.what)),
    }
}

/// `trip/budget.fods` as `trip/budget copy.fods`.
pub(crate) fn copy_name(name: &str) -> String {
    if let Some((stem, extension)) = name.rsplit_once('.') {
        tr!(
            "{stem} copy.{extension}",
            stem = stem,
            extension = extension
        )
    } else {
        tr!("{name} copy", name = name)
    }
}

impl Shell {
    // --- one thing at a time ---

    /// Do `work` with the server and nothing else beside it: what is heard meanwhile, of this
    /// page's own doing for one, waits until the page knows what became of it. `None` when
    /// something else is still being done.
    pub(crate) async fn undisturbed<T>(
        self: &Rc<Self>,
        work: impl Future<Output = T>,
    ) -> Option<T> {
        let meeting = &self.meeting;
        if meeting.busy.replace(true) {
            return None;
        }
        let done = work.await;
        meeting.busy.set(false);
        if let Some(happened) = meeting.heard.take() {
            self.heard(happened);
        }
        if meeting.again.take() && self.unsaved(self.mode.get()) {
            self.save();
        }
        Some(done)
    }

    /// Save, pressed while the last one is still under way: it is done again after it.
    pub(crate) fn save_after(&self) {
        if self.meeting.asking.borrow().is_none() {
            self.meeting.again.set(true);
            self.set_message(tr!("Still busy with the server; this is saved next").to_owned());
        }
    }

    /// The save under way did not happen, so the one waiting for it does not either.
    pub(crate) fn save_no_more(&self) {
        self.meeting.again.set(false);
    }

    /// Whether Save was pressed since, which is then done.
    pub(crate) fn asked_again(&self) -> bool {
        self.meeting.again.take()
    }

    // --- what the server says ---

    /// Listen to the server about the open document while the page is in view. A browser gives a
    /// site six connections for all its tabs, so one that nobody sees lets go of its own; it is
    /// told how the document is when it listens again.
    pub(crate) fn listen_in(&self) {
        let wanted = (self.remote())
            .map(|(id, _)| id)
            .filter(|_| !self.dom.document.hidden());
        let stream = &self.meeting.stream;
        let now = (stream.borrow().as_ref())
            .filter(|stream| stream.is_open())
            .map(|stream| stream.id.clone());
        if now == wanted {
            return;
        }
        *stream.borrow_mut() = None;
        let Some(id) = wanted else { return };
        // Not while the event is still being handed over: hearing it may end the stream.
        *stream.borrow_mut() = server::events(id, |happened| {
            spawn_local(async move { crate::with_rc_shell(|shell| shell.heard(happened)) });
        });
    }

    pub(crate) fn stop_listening(&self) {
        *self.meeting.stream.borrow_mut() = None;
    }

    fn heard(self: &Rc<Self>, happened: server::Happened) {
        let Backend::Remote { id, etag, base } = self.backend.borrow().clone() else {
            return;
        };
        if happened.id != id {
            return;
        }
        let who = (happened.by.clone()).unwrap_or_else(|| tr!("somebody").to_owned());
        if let Some(now) = &happened.now {
            *self.meeting.last.borrow_mut() = Some((now.etag.clone(), who.clone()));
        }
        if self.meeting.busy.get() {
            *self.meeting.heard.borrow_mut() = Some(happened);
            return;
        }
        let Some(now) = happened.now else {
            return self.gone(&who);
        };
        if now.name != self.document_name() {
            self.set_message(tr!(
                "{who} renamed this document to {name}",
                who = who,
                name = now.name
            ));
            *self.name.borrow_mut() = now.name;
            self.refresh_saving();
        }
        if now.etag == etag {
            self.hide_notice();
            if base.is_none() {
                spawn_local(self.clone().find_base());
            }
            return;
        }
        if !self.unsaved(self.mode.get()) && !self.is_occupied() {
            return spawn_local(self.clone().merge_now(For::Reload));
        }
        self.show_notice(&who);
    }

    /// Say that `who` saved another version, and offer it.
    fn show_notice(&self, who: &str) {
        let name = self.document_name();
        let (text, go) = if self.unsaved(self.mode.get()) {
            (
                tr!(
                    "{who} saved {name} on the server. What you changed is here and not saved yet.",
                    who = who,
                    name = name
                ),
                tr!("Merge now"),
            )
        } else {
            (
                tr!("{who} saved {name} on the server.", who = who, name = name),
                tr!("Show it"),
            )
        };
        let text = sentence(&text);
        let meeting = &self.meeting;
        meeting.notice_text.set_text_content(Some(&text));
        meeting.notice_go.set_text_content(Some(go));
        meeting.notice.set_hidden(false);
    }

    pub(crate) fn hide_notice(&self) {
        self.meeting.notice.set_hidden(true);
    }

    /// Whether something is open or being typed that another version would pull the ground from
    /// under.
    fn is_occupied(&self) -> bool {
        self.sheet.is_editing()
            || self.palette.is_open()
            || self.previewing.get()
            || (self.dom.document.query_selector("dialog[open]")).is_ok_and(|open| open.is_some())
    }

    /// The document is on the server no more. What is on screen is then the only one there is.
    pub(crate) fn gone(&self, who: &str) {
        let name = self.document_name();
        self.lives_in(Backend::Local);
        self.nowhere_saved();
        self.versions.borrow_mut().clear();
        self.set_message(sentence(&tr!(
            "{who} deleted {name} from the server. It is still open here; Save puts it back.",
            who = who,
            name = name
        )));
        self.refresh_saving();
        // The draft said it was the server's.
        self.keep_draft_anew();
    }

    /// The version a draft was made from, while the server still has it.
    async fn find_base(self: Rc<Self>) {
        let Some((id, etag)) = self.remote() else {
            return;
        };
        let Ok((bytes, now)) = server::get(&id).await else {
            return;
        };
        if now == etag
            && let Backend::Remote {
                id: open,
                etag: tag,
                base: base @ None,
            } = &mut *self.backend.borrow_mut()
            && (&*open, &*tag) == (&id, &now)
        {
            *base = Some(bytes.into());
        }
    }

    // --- the merge ---

    /// *Merge now*, and a new version shown in place where nothing is unsaved.
    async fn merge_now(self: Rc<Self>, why: For) {
        if why == For::Asked && self.mode.get() == Mode::Sheet && !self.sheet.settled() {
            // It has said why.
            return;
        }
        let work = async {
            let was_unsaved = self.unsaved(self.mode.get());
            let Some(brought) = self.bring_in(why).await else {
                return self.save_no_more();
            };
            let name = self.document_name();
            let who = brought.who;
            let mut says = if let (true, true) = (was_unsaved, self.unsaved(self.mode.get())) {
                tr!(
                    "What {who} saved is in {name} now, with your changes. Save keeps both",
                    who = who,
                    name = name
                )
            } else {
                tr!("{name} is now as {who} saved it", name = name, who = who)
            };
            for line in brought.stale {
                says = format!("{says}. {line}");
            }
            self.set_message(sentence(&says));
        };
        if self.undisturbed(work).await.is_none() {
            self.set_message(tr!("Still busy with the server").to_owned());
        }
    }

    /// Bring what is on the server into the document here, which is then one made from that
    /// version. `None` when it did not come to that, having said why: nothing here has changed.
    pub(crate) async fn bring_in(&self, why: For) -> Option<Brought> {
        let document = self.drafts.document();
        let (id, _) = self.remote()?;
        let got = server::get(&id).await;
        // Another document is open by now, which this is not about.
        if self.drafts.document() != document {
            return None;
        }
        let (theirs, etag) = match got {
            Ok(got) => got,
            Err(server::Refused::Gone) => {
                self.gone(tr!("somebody"));
                return None;
            }
            Err(refused) => {
                let name = self.document_name();
                self.set_message(tr!(
                    "{name} changed on the server, and could not be fetched: {why}. What is here \
                     is as you left it",
                    name = name,
                    why = refused.why()
                ));
                return None;
            }
        };
        let who = self.meeting.who(&etag);
        let mut answers = Vec::new();
        // Read again after each answer: it is what is on screen now that must not be lost.
        loop {
            if why == For::Reload && (self.unsaved(self.mode.get()) || self.is_occupied()) {
                self.show_notice(&who);
                return None;
            }
            // Half a cell is neither to be stored nor to be thrown away.
            if self.sheet.is_editing() {
                self.show_notice(&who);
                self.set_message(sentence(&tr!("{who} saved another version. Finish the cell you are typing in, then save again", who = who)));
                return None;
            }
            let Backend::Remote {
                etag: from, base, ..
            } = self.backend.borrow().clone()
            else {
                return None;
            };
            let stale = Vec::new();
            if from == etag {
                return Some(Brought { who, stale });
            }
            let mode = self.mode.get();
            let kind = mode.kind()?;
            let name = self.document_name();
            let base_here = base.as_deref();
            if !self.unsaved(mode) {
                if let Some(why) = unreadable(kind, &theirs) {
                    self.set_message(tr!(
                        "{who} saved a version of {name} that cannot be read ({why}). This is the \
                         one before",
                        who = who,
                        name = name,
                        why = why
                    ));
                    return None;
                }
                return self
                    .put_in_place(&theirs, &etag, &theirs, false)
                    .then_some(Brought { who, stale });
            }
            let mine = match self.document_bytes(&name) {
                Ok(mine) => mine,
                Err(why) => {
                    self.set_message(why);
                    return None;
                }
            };
            let merged = merge(kind, base_here, &mine, &theirs, &answers);
            if merged.outcome.settled {
                return self
                    .put_in_place(&merged.bytes, &etag, &theirs, merged.outcome.changed)
                    .then_some(Brought {
                        who,
                        stale: merged.outcome.stale,
                    });
            }
            let open: Vec<Clash> = (merged.outcome.clashes.into_iter())
                .filter(|clash| settled(&answers, clash).is_none())
                .collect();
            match self.ask(&open, &who, why == For::Save).await {
                Answer::Settled(sides) => answers.extend(open.into_iter().zip(sides)),
                Answer::Copy => {
                    self.set_message(tr!(
                        "{name} on the server is as {who} saved it",
                        name = name,
                        who = who
                    ));
                    self.ask_for_copy();
                    return None;
                }
                Answer::Cancel => {
                    self.set_message(tr!(
"{name} is not saved. Your changes are still here, and the version of {who} is on the server", name = name, who = who));
                    return None;
                }
            }
        }
    }

    /// Show `bytes` where the document was, made from the server's version `etag`, which is
    /// `theirs`.
    fn put_in_place(&self, bytes: &[u8], etag: &str, theirs: &[u8], unsaved: bool) -> bool {
        let (mode, name) = (self.mode.get(), self.document_name());
        let Some((id, _)) = self.remote() else {
            return false;
        };
        let opened = match mode {
            Mode::Sheet => self.sheet.open_again(&name, bytes),
            Mode::Text => self.text.open_again(&name, bytes),
            Mode::Welcome => return false,
        };
        if let Err(why) = opened {
            self.set_message(format!("{name}: {why}"));
            return false;
        }
        let backend = Backend::Remote {
            id,
            etag: etag.to_owned(),
            base: Some(theirs.into()),
        };
        *self.problems.borrow_mut() = None;
        self.previewing.set(false);
        self.arrived(mode, name, backend, String::new());
        if unsaved {
            self.nowhere_saved();
            self.keep_draft();
        }
        self.refresh_saving();
        true
    }

    /// Ask which side each clash is settled for.
    async fn ask(&self, clashes: &[Clash], who: &str, saving: bool) -> Answer {
        let meeting = &self.meeting;
        let whole = clashes.iter().any(|clash| clash.at == "document");
        let only_mine = clashes.iter().any(|clash| clash.what == UNREADABLE);
        meeting.heading.set_text_content(Some(if whole {
            tr!("These two versions cannot be merged by themselves")
        } else {
            tr!("You both changed the same thing")
        }));
        let saved = sentence(&tr!(
            "{who} saved {name} meanwhile.",
            who = who,
            name = self.document_name()
        ));
        let what = if whole {
            tr!(
                "What the whole document is chosen from drops what the other side did there. To \
                 keep both, save yours as a copy."
            )
        } else {
            tr!("Everything else goes together; for these, choose which one stays.")
        };
        (meeting.intro).set_text_content(Some(&format!("{saved} {what}")));
        meeting.all.set_hidden(clashes.len() < 2 || only_mine);
        meeting.problem.set_text_content(None);
        meeting.agree.set_text_content(Some(if saving {
            tr!("Merge and save")
        } else {
            tr!("Merge")
        }));
        meeting.clashes.set_inner_html("");
        for (n, clash) in clashes.iter().enumerate() {
            let row = self.clash_row(n, clash, who, only_mine);
            if let Err(error) = row.and_then(|row| meeting.clashes.append_child(&row)) {
                web_sys::console::error_1(&error);
                return Answer::Cancel;
            }
        }
        let asked = js_sys::Promise::new(&mut |resolve, _| {
            *meeting.asking.borrow_mut() = Some(resolve);
        });
        if let Err(error) = meeting.dialog.show_modal() {
            web_sys::console::error_1(&error);
        }
        let answer = JsFuture::from(asked).await.ok().and_then(|a| a.as_string());
        let sides: Option<Vec<Side>> = meeting.chosen().into_iter().collect();
        let _ = self.show(self.mode.get());
        match (answer.as_deref(), sides) {
            (Some("merge"), Some(sides)) => Answer::Settled(sides),
            (Some("copy"), _) => Answer::Copy,
            _ => Answer::Cancel,
        }
    }

    /// One clash: where it is, and both versions side by side to choose from.
    fn clash_row(
        &self,
        n: usize,
        clash: &Clash,
        who: &str,
        only_mine: bool,
    ) -> Result<Element, JsValue> {
        let document = &self.dom.document;
        let row = document.create_element("fieldset")?;
        let legend = document.create_element("legend")?;
        legend.set_text_content(Some(&heading(clash)));
        row.append_child(&legend)?;
        let theirs = match who {
            who if who == tr!("somebody") => tr!("Theirs").to_owned(),
            who => tr!("Theirs ({who})", who = who),
        };
        for (value, title, lines) in [
            ("mine", tr!("Yours"), &clash.mine),
            ("theirs", theirs.as_str(), &clash.theirs),
        ] {
            let label = document.create_element("label")?;
            label.set_class_name("merge-side");
            let radio: HtmlInputElement = document.create_element("input")?.dyn_into()?;
            radio.set_type("radio");
            radio.set_name(&format!("clash-{n}"));
            radio.set_value(value);
            radio.set_disabled(only_mine && value == "theirs");
            label.append_child(&radio)?;
            let side = document.create_element("span")?;
            side.set_class_name("merge-title");
            side.set_text_content(Some(title));
            label.append_child(&side)?;
            let said = document.create_element("span")?;
            said.set_class_name("merge-text");
            said.set_text_content(Some(&match lines.as_slice() {
                [] if clash.at == "document" => tr!("nothing of the kind").to_owned(),
                [] => tr!("taken out").to_owned(),
                lines => lines.join("\n"),
            }));
            label.append_child(&said)?;
            row.append_child(&label)?;
        }
        Ok(row)
    }
}

/// `text` with a capital, for a name that may stand first or a "somebody" that does.
fn sentence(text: &str) -> String {
    match text.strip_prefix(tr!("somebody")) {
        Some(rest) => format!("{}{rest}", tr!("Somebody")),
        None => text.to_owned(),
    }
}

pub(crate) fn wire(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let document = &shell.dom.document;
    let form: HtmlElement = element(document, "merge-form")?;
    let agreeing = shell.clone();
    listen(&form, "submit", move |event: Event| {
        event.prevent_default();
        let meeting = &agreeing.meeting;
        match meeting
            .chosen()
            .iter()
            .filter(|side| side.is_none())
            .count()
        {
            0 => meeting.answer("merge"),
            1 => (meeting.problem).set_text_content(Some(tr!("One is still to be chosen."))),
            n => {
                (meeting.problem)
                    .set_text_content(Some(&tr!("{n} are still to be chosen.", n = n)));
            }
        }
    })?;
    for (id, answer) in [("merge-cancel", "cancel"), ("merge-copy", "copy")] {
        let button: HtmlButtonElement = element(document, id)?;
        let answering = shell.clone();
        listen(&button, "click", move |_: Event| {
            answering.meeting.answer(answer);
        })?;
    }
    // Esc.
    let leaving = shell.clone();
    listen(&shell.meeting.dialog, "cancel", move |event: Event| {
        event.prevent_default();
        leaving.meeting.answer("cancel");
    })?;
    for (id, value) in [("merge-all-mine", "mine"), ("merge-all-theirs", "theirs")] {
        let button: HtmlButtonElement = element(document, id)?;
        let choosing = shell.clone();
        listen(&button, "click", move |_: Event| {
            let rows = choosing.meeting.clashes.children();
            for row in (0..rows.length()).filter_map(|n| rows.item(n)) {
                let radio = row.query_selector(&format!("input[value=\"{value}\"]"));
                if let Some(radio) = radio.ok().flatten() {
                    radio.unchecked_into::<HtmlInputElement>().set_checked(true);
                }
            }
        })?;
    }

    let going = shell.clone();
    listen(&shell.meeting.notice_go, "click", move |_: Event| {
        spawn_local(going.clone().merge_now(For::Asked));
    })?;
    let close: HtmlButtonElement = element(document, "server-notice-close")?;
    let closing = shell.clone();
    listen(&close, "click", move |_: Event| {
        closing.hide_notice();
        let _ = closing.show(closing.mode.get());
    })?;
    let seen = shell.clone();
    listen(document, "visibilitychange", move |_: Event| {
        seen.listen_in();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A cell of the first row.
    fn pos(at: &str) -> grind_sheet::Pos {
        let col = at.as_bytes()[0] - b'A';
        grind_sheet::Pos::new(0, col.into())
    }

    fn sheet(cells: &[(&str, &str)], from: Option<&[u8]>) -> Vec<u8> {
        let app = grind_sheet::App::new();
        if let Some(from) = from {
            app.open_bytes("", from).unwrap();
        }
        for (at, input) in cells {
            app.enter(0, pos(at), input, grind_sheet::RecalcMode::Document)
                .unwrap();
        }
        app.save_bytes(Form::Flat).unwrap()
    }

    fn cell(bytes: &[u8], at: &str) -> String {
        let app = grind_sheet::App::new();
        app.open_bytes("", bytes).unwrap();
        app.input_text(0, pos(at)).unwrap()
    }

    const SHEET: DocumentKind = DocumentKind::Spreadsheet;

    #[test]
    fn a_clash_waits_for_its_answer_and_the_rest_goes_together() {
        let base = sheet(&[("A1", "1"), ("B1", "1")], None);
        let mine = sheet(&[("A1", "2"), ("C1", "3")], Some(&base));
        let theirs = sheet(&[("A1", "4"), ("B1", "5")], Some(&base));
        let asked = merge(SHEET, Some(&base), &mine, &theirs, &[]);
        assert!(!asked.outcome.settled);
        let [clash] = asked.outcome.clashes.as_slice() else {
            panic!("{:?}", asked.outcome.clashes);
        };
        assert_eq!(heading(clash), "Sheet1.A1 — value");
        let done = merge(
            SHEET,
            Some(&base),
            &mine,
            &theirs,
            &[(clash.clone(), Side::Mine)],
        );
        assert!(done.outcome.settled);
        let cells = ["A1", "B1", "C1"].map(|at| cell(&done.bytes, at));
        assert_eq!(cells, ["2", "5", "3"]);
    }

    #[test]
    fn what_cannot_be_compared_is_one_question_about_all_of_it() {
        let mine = sheet(&[("A1", "1")], None);
        let theirs = sheet(&[("A1", "2")], None);
        let letter = grind_text::App::new().save_bytes(Form::Flat).unwrap();
        for (base, theirs, what) in [
            (None, &theirs, NO_BASE),
            (Some(&*mine), &b"<office:document".to_vec(), UNREADABLE),
            // Which the tolerant reader would take for a spreadsheet with nothing in it.
            (Some(&*mine), &letter, UNREADABLE),
        ] {
            let asked = merge(SHEET, base, &mine, theirs, &[]);
            assert!(!asked.outcome.settled);
            let clash = asked.outcome.clashes[0].clone();
            assert_eq!(clash.what, what);
            let kept = merge(SHEET, base, &mine, theirs, &[(clash.clone(), Side::Mine)]);
            assert_eq!((kept.outcome.changed, kept.bytes == mine), (true, true));
            let dropped = merge(SHEET, base, &mine, theirs, &[(clash, Side::Theirs)]);
            assert_eq!((dropped.outcome.changed, &dropped.bytes), (false, theirs));
        }
    }

    #[test]
    fn a_copy_stays_in_its_folder_and_keeps_its_kind() {
        assert_eq!(copy_name("trip/a.b.fods"), "trip/a.b copy.fods");
        assert_eq!(sentence("somebody saved it"), "Somebody saved it");
        assert_eq!(sentence("anna saved it"), "anna saved it");
    }
}
