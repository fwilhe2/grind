// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Saving (`doc/web-shell.md`, "Saving"): **Save puts the document where it lives, Download hands
//! over a copy**, and the button says the one it does. Beside the document's name stands what has
//! become of it, and the name itself is where it is changed.

use grind_core::tr;
use std::cell::Cell;
use std::fmt::Write as _;
use std::rc::Rc;

use wasm_bindgen::{JsCast, JsValue};
use wasm_bindgen_futures::{JsFuture, spawn_local};
use web_sys::{
    Document, Element, Event, HtmlButtonElement, HtmlDialogElement, HtmlElement, HtmlInputElement,
    KeyboardEvent, MouseEvent, Node,
};

use crate::command::Entry;
use crate::menu;
use crate::{
    DOCUMENT_TYPES, Mode, Shell, confirm, disk, element, form_of, keep_focus, listen, merge,
    recent, server,
};

/// Where the open document lives, and so where Save puts it.
#[derive(Clone, Default)]
pub(crate) enum Backend {
    /// In this tab: picked where the page may not write, made here or fetched.
    #[default]
    Local,
    /// A document in the server's library, at the version it was opened or last saved at.
    Remote {
        id: String,
        etag: String,
        /// That version, which a merge starts from; `None` for a draft whose version was not
        /// found again.
        base: Option<Rc<[u8]>>,
    },
    /// A file of this computer.
    Disk(disk::OnDisk),
}

impl Backend {
    /// Where a document that has just been read lives: an import is a new document, and a file
    /// that is not called what `mode` saves is not written over either.
    pub(crate) fn for_document(self, mode: Mode, name: &str, imported: bool) -> Self {
        let keeps_its_form = kinds(mode)
            .iter()
            .any(|kind| kind.extensions.iter().any(|ext| ends_with(name, ext)));
        match self {
            Backend::Disk(_) if imported || !keeps_its_form => Backend::Local,
            lives => lives,
        }
    }
}

/// What a document of `mode` may be saved as on this computer, as the Save dialog lists them.
fn kinds(mode: Mode) -> Vec<disk::Type> {
    let kind = |description, mime, extensions: &[&'static str]| disk::Type {
        description,
        mime,
        extensions: extensions.to_vec(),
    };
    let projection = kind(
        tr!("Grind projection"),
        "application/vnd.grind",
        &[".grind"],
    );
    match mode {
        Mode::Sheet => vec![
            kind(
                tr!("Flat ODF spreadsheet"),
                "application/vnd.oasis.opendocument.spreadsheet-flat-xml",
                &[".fods", ".xml"],
            ),
            kind(
                tr!("ODF spreadsheet"),
                "application/vnd.oasis.opendocument.spreadsheet",
                &[".ods"],
            ),
            projection,
        ],
        Mode::Text => vec![
            kind(
                tr!("Flat ODF text document"),
                "application/vnd.oasis.opendocument.text-flat-xml",
                &[".fodt", ".xml"],
            ),
            kind(
                tr!("ODF text document"),
                "application/vnd.oasis.opendocument.text",
                &[".odt"],
            ),
            kind("Markdown", "text/markdown", &[".md", ".markdown"]),
            projection,
        ],
        Mode::Welcome => Vec::new(),
    }
}

fn ends_with(name: &str, extension: &str) -> bool {
    name.to_ascii_lowercase().ends_with(extension)
}

/// What the name dialog is asking for.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Naming {
    /// Where on the server the document goes.
    Store,
    /// The same, for a version that is to stand beside the one there.
    Copy,
    Rename,
}

/// The chrome that is about saving alone.
pub(crate) struct Saving {
    /// What has become of the document, beside its name.
    state: HtmlElement,
    more: HtmlButtonElement,
    menu: HtmlElement,
    dialog: HtmlDialogElement,
    heading: HtmlElement,
    input: HtmlInputElement,
    problem: HtmlElement,
    /// How to name a folder, where a name can.
    hint: HtmlElement,
    agree: HtmlButtonElement,
    naming: Cell<Naming>,
}

impl Saving {
    pub(crate) fn find(document: &Document) -> Result<Self, JsValue> {
        Ok(Saving {
            state: element(document, "doc-state")?,
            more: element(document, "save-more")?,
            menu: element(document, "save-menu")?,
            dialog: element(document, "name-as")?,
            heading: element(document, "name-as-heading")?,
            input: element(document, "name-as-name")?,
            problem: element(document, "name-as-problem")?,
            hint: element(document, "name-as-hint")?,
            agree: element(document, "name-as-agree")?,
            naming: Cell::new(Naming::Store),
        })
    }
}

/// What a document of `mode` may be called on the server, the flat form first.
fn stored_as(mode: Mode) -> &'static [&'static str] {
    match mode {
        Mode::Sheet => &["fods", "ods"],
        Mode::Text => &["fodt", "odt"],
        Mode::Welcome => &[],
    }
}

/// `typed` with an extension out of `allowed`: the one it has, else `current`'s, else the first.
fn with_extension(typed: &str, current: &str, allowed: &[&str]) -> String {
    let extension = |name: &str| {
        let (stem, ext) = name.rsplit_once('.')?;
        let known = allowed.iter().find(|a| a.eq_ignore_ascii_case(ext))?;
        (!stem.is_empty()).then_some(*known)
    };
    if extension(typed).is_some() {
        return typed.to_owned();
    }
    match extension(current).or(allowed.first().copied()) {
        Some(ext) => format!("{typed}.{ext}"),
        None => typed.to_owned(),
    }
}

/// A file name out of a title: what no file system refuses, at most sixty characters, cut at a
/// word.
fn name_from(title: &str) -> Option<String> {
    const LONGEST: usize = 60;
    let plain: String = title
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                ' '
            } else {
                c
            }
        })
        .collect();
    let mut name = String::new();
    for word in plain.split_whitespace() {
        let longer = name.chars().count() + usize::from(!name.is_empty()) + word.chars().count();
        if longer > LONGEST {
            break;
        }
        if !name.is_empty() {
            name.push(' ');
        }
        name.push_str(word);
    }
    let name = name.trim_matches(['.', ' ']);
    (!name.is_empty()).then(|| name.to_owned())
}

impl Shell {
    /// Whether the document has somewhere to be saved; without it Save is a download and says so.
    pub(crate) fn can_save(&self) -> bool {
        self.offers.borrow().is_some() || disk::available()
    }

    /// Save: back to where the document lives, or the question of where that shall be.
    pub(crate) fn save(self: &Rc<Self>) {
        if self.mode.get() == Mode::Welcome {
            return self.set_message(tr!("There is no document to save yet").to_owned());
        }
        let backend = self.backend.borrow().clone();
        match backend {
            Backend::Remote { .. } => spawn_local(self.clone().save_remote()),
            Backend::Disk(file) => spawn_local(self.clone().save_on_disk(file)),
            Backend::Local => self.save_as(),
        }
    }

    /// Save as…: a place of its own for what is on screen, which is then where Save goes.
    pub(crate) fn save_as(self: &Rc<Self>) {
        if self.offers.borrow().is_some() {
            self.ask_name(Naming::Store);
        } else if disk::available() {
            spawn_local(self.clone().save_as_on_disk());
        } else {
            self.download_copy();
        }
    }

    /// Open…, where the browser lets the page write the file back.
    pub(crate) async fn open_from_disk(self: Rc<Self>) {
        let documents = disk::Type {
            description: tr!("Documents"),
            mime: "application/vnd.oasis.opendocument.text",
            extensions: DOCUMENT_TYPES.split(',').collect(),
        };
        let (on_disk, file) = match disk::open(documents).await {
            Ok(picked) => picked,
            Err(disk::Failed::Cancelled) => return,
            // The dialog every browser has.
            Err(_) => return self.open_picker(),
        };
        let name = on_disk.name();
        let Ok(buffer) = JsFuture::from(file.array_buffer()).await else {
            return self.set_message(tr!("Could not read {name}", name = name));
        };
        let bytes = js_sys::Uint8Array::new(&buffer).to_vec();
        let _ = self.open_from(name, &bytes, Backend::Disk(on_disk));
    }

    async fn save_as_on_disk(self: Rc<Self>) {
        let mode = self.mode.get();
        let mut kinds = kinds(mode);
        let allowed: Vec<&str> = kinds
            .iter()
            .flat_map(|kind| {
                kind.extensions
                    .iter()
                    .map(|ext| ext.trim_start_matches('.'))
            })
            .collect();
        let name = self.suggested_name();
        let name = with_extension(&name, &name, &allowed);
        // The first is the one the dialog starts with.
        kinds.sort_by_key(|kind| !kind.extensions.iter().any(|ext| ends_with(&name, ext)));
        match disk::save_as(&name, &kinds).await {
            Ok(file) => {
                let name = file.name();
                if self.write_to(&file, &name, true).await {
                    *self.name.borrow_mut() = name;
                    self.lives_in(Backend::Disk(file));
                    self.refresh_saving();
                }
            }
            Err(disk::Failed::Cancelled) => {}
            Err(_) => self.download_copy(),
        }
    }

    async fn save_on_disk(self: Rc<Self>, file: disk::OnDisk) {
        let name = self.document_name();
        self.write_to(&file, &name, false).await;
    }

    /// Write the open document to `file` and say so; whether it was.
    async fn write_to(&self, file: &disk::OnDisk, name: &str, over: bool) -> bool {
        let bytes = match self.document_bytes(name) {
            Ok(bytes) => bytes,
            Err(error) => {
                self.set_message(error);
                return false;
            }
        };
        let edits = self.edits(self.mode.get());
        let mut written = file.write(&bytes, over).await;
        if matches!(written, Err(disk::Failed::Changed))
            && confirm(&tr!(
                "Another program changed {name} since you opened it. Replace that version with \
                 yours?",
                name = name
            ))
        {
            written = file.write(&bytes, true).await;
        }
        match written {
            Ok(()) => {
                self.saved.set(edits);
                recent::note(name, &bytes);
                self.set_message(tr!("Saved {name}", name = name));
                self.refresh_saving();
                true
            }
            Err(disk::Failed::Said(why)) => {
                self.set_message(tr!("Not saved: {why}", why = why));
                false
            }
            Err(disk::Failed::Cancelled | disk::Failed::Changed) => {
                self.set_message(tr!("{name} is not saved", name = name));
                false
            }
        }
    }

    /// Hand over a copy. The form follows the name, and R6's splicing writer is underneath, so an
    /// edited document comes back as the file it was with those paragraphs replaced.
    pub(crate) fn download_copy(&self) {
        let name = self.document_name();
        let bytes = match self.document_bytes(&name) {
            Ok(bytes) => bytes,
            Err(error) => return self.set_message(error),
        };
        match self.download(&name, &bytes) {
            Ok(()) => {
                // A copy of a document that lives somewhere is not that document saved.
                if matches!(*self.backend.borrow(), Backend::Local) {
                    self.saved.set(self.edits(self.mode.get()));
                    recent::note(&name, &bytes);
                }
                self.set_message(tr!("Downloaded {name}", name = name));
                self.refresh_saving();
            }
            Err(_) => self.set_message(tr!("The browser refused to download {name}", name = name)),
        }
    }

    /// The open document written in the form `name` asks for, or the one it was opened in when the
    /// name asks for none.
    pub(crate) fn document_bytes(&self, name: &str) -> Result<Vec<u8>, String> {
        let opened = match self.mode.get() {
            Mode::Sheet => self.sheet.app.source_form(),
            Mode::Text => self.text.app.source_form(),
            Mode::Welcome => None,
        };
        let form = form_of(name, opened);
        match self.mode.get() {
            Mode::Sheet => self.sheet.save_bytes(form),
            Mode::Text => self.text.save_bytes(name, form),
            // The palette has no row for it here and the button is off the bar: only Ctrl+S.
            Mode::Welcome => Err(tr!("There is no document to save yet").to_owned()),
        }
    }

    async fn save_remote(self: Rc<Self>) {
        if self.undisturbed(self.save_until_saved()).await.is_none() {
            self.save_after();
        }
    }

    /// Write the open document over the version it was opened at. When somebody saved another
    /// first, theirs is brought in here and the two are saved over it together.
    async fn save_until_saved(&self) {
        let mut brought: Option<merge::Brought> = None;
        loop {
            let Some((id, etag)) = self.remote() else {
                return self.save_no_more();
            };
            let document = self.drafts.document();
            let name = self.document_name();
            let bytes = match self.document_bytes(&name) {
                Ok(bytes) => bytes,
                Err(error) => {
                    self.save_no_more();
                    return self.set_message(error);
                }
            };
            let edits = self.edits(self.mode.get());
            let written = server::put(&id, &etag, &bytes).await;
            if self.drafts.document() != document {
                // Another document is open by now, and this one was let go of.
                self.save_no_more();
                return self.set_message(match written {
                    Ok(doc) => self.saved_on_server(&name, &doc),
                    Err(refused) => tr!(
                        "{name} was not saved: {why}",
                        name = name,
                        why = refused.why()
                    ),
                });
            }
            match written {
                Ok(doc) => {
                    let mut says = self.saved_on_server(&name, &doc);
                    self.lives_in(Backend::Remote {
                        id,
                        etag: doc.etag,
                        base: Some(bytes.into()),
                    });
                    self.saved.set(edits);
                    if let Some(brought) = brought.take() {
                        says = tr!(
                            "{saved}, together with what {who} saved",
                            saved = says,
                            who = brought.who
                        );
                        for line in brought.stale {
                            let _ = write!(says, ". {line}");
                        }
                    }
                    self.set_message(says);
                    self.refresh_saving();
                    self.refresh_library().await;
                    if !self.asked_again()
                        || self.drafts.document() != document
                        || !self.unsaved(self.mode.get())
                    {
                        return;
                    }
                }
                Err(server::Refused::Stale) => {
                    let Some(theirs) = self.bring_in(merge::For::Save).await else {
                        return self.save_no_more();
                    };
                    if !self.unsaved(self.mode.get()) {
                        self.save_no_more();
                        return self.set_message(tr!(
                            "{name} is now as {who} saved it, with nothing of yours to add",
                            name = name,
                            who = theirs.who
                        ));
                    }
                    brought = Some(theirs);
                }
                Err(server::Refused::Gone) => {
                    self.save_no_more();
                    return self.gone(tr!("somebody"));
                }
                Err(server::Refused::Said(why)) => {
                    self.save_no_more();
                    return self.set_message(tr!("Not saved: {why}", why = why));
                }
            }
        }
    }

    /// What a save to the server says, with the name it went under when the server knows it.
    fn saved_on_server(&self, name: &str, doc: &server::Doc) -> String {
        let mut says = if let Some(server::Who::Named(who)) =
            self.offers.borrow().as_ref().map(|offers| &offers.who)
        {
            tr!(
                "Saved {name} on the server as {who}",
                name = name,
                who = who
            )
        } else {
            tr!("Saved {name} on the server", name = name)
        };
        if let Some(why) = &doc.behind {
            says = tr!(
                "{saved}, but not in its history yet ({why})",
                saved = says,
                why = why
            );
        }
        says
    }

    /// Put the open document on the server as a new one, which is then where Save goes.
    async fn store_as(&self, name: &str) -> Result<(), String> {
        let document = self.drafts.document();
        let bytes = self.document_bytes(name)?;
        let edits = self.edits(self.mode.get());
        let doc = server::create(name, &bytes).await?;
        if self.drafts.document() != document {
            return Ok(());
        }
        self.saved.set(edits);
        self.versions.borrow_mut().clear();
        self.set_message(self.saved_on_server(&doc.name, &doc));
        self.lives_at(doc, Some(bytes.into()));
        self.refresh_library().await;
        Ok(())
    }

    async fn rename_to(&self, name: &str) -> Result<(), String> {
        let current = self.document_name();
        if name == current {
            return Ok(());
        }
        let Backend::Remote { id, etag, base } = self.backend.borrow().clone() else {
            name.clone_into(&mut self.name.borrow_mut());
            self.refresh_saving();
            return Ok(());
        };
        match server::rename(&id, &etag, name).await {
            Ok(doc) => {
                self.set_message(tr!("Renamed to {name}", name = doc.name));
                self.lives_at(doc, base);
                self.refresh_library().await;
                Ok(())
            }
            Err(server::Refused::Stale) => Err(tr!(
                "Somebody saved {name} since you opened it. Save first, which brings the two \
                 together, and then rename it.",
                name = current
            )),
            Err(refused) => Err(refused.why()),
        }
    }

    fn lives_at(&self, doc: server::Doc, base: Option<Rc<[u8]>>) {
        *self.name.borrow_mut() = doc.name;
        self.lives_in(Backend::Remote {
            id: doc.id,
            etag: doc.etag,
            base,
        });
        self.refresh_saving();
    }

    /// Where the open document is from now on, which a server is told of its own.
    pub(crate) fn lives_in(&self, backend: Backend) {
        let id = |remote: Option<(String, String)>| remote.map(|(id, _)| id);
        let before = id(self.remote());
        *self.backend.borrow_mut() = backend;
        self.hide_notice();
        self.listen_in();
        match (before, id(self.remote())) {
            (before, now) if before == now => {}
            // One page has one document open, so opening another closes the last.
            (_, Some(now)) => spawn_local(server::opened(now)),
            (Some(before), None) => spawn_local(server::closed(before)),
            (None, None) => {}
        }
    }

    pub(crate) fn say_it_is_open(&self) {
        if let Some((id, _)) = self.remote() {
            spawn_local(server::opened(id));
        }
        self.listen_in();
    }

    // --- the name dialog ---

    pub(crate) fn rename(&self) {
        // A page may write a file it was given, not move it.
        if !matches!(*self.backend.borrow(), Backend::Disk(_)) {
            self.ask_name(Naming::Rename);
        }
    }

    /// Ask what this page's version is to be called beside the one on the server.
    pub(crate) fn ask_for_copy(&self) {
        self.ask_name(Naming::Copy);
    }

    fn ask_name(&self, naming: Naming) {
        let (heading, agree) = match naming {
            Naming::Store => (tr!("Save on the server"), tr!("Save")),
            Naming::Copy => (tr!("Save yours as a copy"), tr!("Save")),
            Naming::Rename => (tr!("Rename the document"), tr!("Rename")),
        };
        let dom = &self.saving;
        dom.naming.set(naming);
        dom.heading.set_text_content(Some(heading));
        dom.agree.set_text_content(Some(agree));
        dom.agree.set_disabled(false);
        dom.problem.set_text_content(None);
        // On the server a name is a path, whose folders are made as they are named.
        let folders = naming != Naming::Rename || self.remote().is_some();
        dom.hint.set_hidden(!folders);
        let mut name = if self.remote().is_some() {
            self.document_name()
        } else {
            self.suggested_name()
        };
        if naming == Naming::Store {
            let stem = name
                .rsplit_once('.')
                .map_or(name.as_str(), |(stem, _)| stem);
            name = with_extension(stem, &name, stored_as(self.mode.get()));
        } else if naming == Naming::Copy {
            name = merge::copy_name(&name);
        }
        dom.input.set_value(&name);
        if let Err(error) = dom.dialog.show_modal() {
            web_sys::console::error_1(&error);
        }
        // The stem alone, so typing replaces the name and leaves the folder and the kind of file.
        let units = |text: &str| u32::try_from(text.encode_utf16().count()).unwrap_or(0);
        let folder = name.len() - file_part(&name).len();
        let stem = name
            .rsplit_once('.')
            .map_or(name.as_str(), |(stem, _)| stem);
        let _ = dom.input.focus();
        let _ = dom
            .input
            .set_selection_range(units(&name[..folder]), units(stem));
    }

    /// The name dialog was agreed to. It stays, with the reason, until the name is taken.
    async fn name_given(self: Rc<Self>) {
        let dom = &self.saving;
        let typed = dom.input.value().trim().to_owned();
        if typed.is_empty() {
            return dom.problem.set_text_content(Some(tr!("It needs a name.")));
        }
        dom.agree.set_disabled(true);
        let mode = self.mode.get();
        let current = self.document_name();
        let naming = dom.naming.get();
        let done = self.undisturbed(async {
            match naming {
                Naming::Store | Naming::Copy => {
                    self.store_as(&with_extension(&typed, &current, stored_as(mode)))
                        .await
                }
                Naming::Rename => {
                    // Its own extension, whatever that is: renaming does not convert.
                    let own = current.rsplit_once('.').map(|(_, ext)| ext);
                    self.rename_to(&with_extension(&typed, &current, own.as_slice()))
                        .await
                }
            }
        });
        let done = (done.await)
            .unwrap_or_else(|| Err(tr!("Still busy with the server; try again.").to_owned()));
        dom.agree.set_disabled(false);
        match done {
            Ok(()) => {
                dom.dialog.close();
                let _ = self.show(self.mode.get());
            }
            Err(why) => dom.problem.set_text_content(Some(&why)),
        }
    }

    /// The document's own file name, or for one never named what it calls itself.
    fn suggested_name(&self) -> String {
        let name = self.document_name();
        if !self.name.borrow().is_empty() {
            return file_part(&name).to_owned();
        }
        let title = match self.mode.get() {
            Mode::Sheet => self.sheet.app.meta().title.or_else(|| self.sheet_title()),
            _ => self.text.app.meta().title.or_else(|| self.text_title()),
        };
        match title.as_deref().and_then(name_from) {
            Some(stem) => with_extension(&stem, &name, stored_as(self.mode.get())),
            None => name,
        }
    }

    /// The first row with anything in it, when that is one text: a title, not column headings.
    fn sheet_title(&self) -> Option<String> {
        let cells = self.sheet.app.get_viewport(0, 0..20, 0..20).ok()?;
        (0..20).find_map(|row| {
            let filled: Vec<u32> = (0..20)
                .filter(|col| cells.text(row, *col).is_some_and(|text| !text.is_empty()))
                .collect();
            match filled.as_slice() {
                [] => None,
                [only]
                    if matches!(cells.get(row, *only), Some(grind_sheet::CellValue::Text(_))) =>
                {
                    Some(cells.text(row, *only).map(str::to_owned))
                }
                _ => Some(None),
            }
        })?
    }

    fn text_title(&self) -> Option<String> {
        let blocks = self.text.app.get_viewport(0..20);
        let found = blocks.iter().find(|block| !block.text.trim().is_empty());
        found.map(|block| block.text.clone())
    }

    // --- what the chrome says ---

    /// What has become of the document, in the words beside its name.
    fn state(&self) -> &'static str {
        let mode = self.mode.get();
        if mode == Mode::Welcome || (mode == Mode::Text && self.text.app.is_read_only()) {
            return "";
        }
        match (&*self.backend.borrow(), self.unsaved(mode)) {
            (Backend::Local, true) => tr!("Not saved yet"),
            (Backend::Local, false) if self.saved.get().is_some() => tr!("Downloaded"),
            (Backend::Local, false) => "",
            (_, true) => tr!("Edited"),
            (Backend::Remote { .. }, false) => tr!("Saved on the server"),
            (Backend::Disk(_), false) => tr!("Saved to your computer"),
        }
    }

    /// The name, its state and the button's word, which change without the document changing.
    pub(crate) fn refresh_saving(&self) {
        self.dom.name.set_text_content(Some(&self.document_name()));
        let on_disk = matches!(*self.backend.borrow(), Backend::Disk(_));
        self.dom.name.set_disabled(on_disk);
        self.dom
            .name
            .set_title(if on_disk { "" } else { tr!("Rename") });
        let state = self.state();
        // Written only when it differs: it is read out when it changes.
        if self.saving.state.text_content().as_deref() != Some(state) {
            self.saving.state.set_text_content(Some(state));
        }
        let (word, hint) = if self.can_save() {
            (tr!("Save"), tr!("Save (Ctrl+S)"))
        } else {
            (tr!("Download"), tr!("Download a copy (Ctrl+S)"))
        };
        self.dom.save.set_text_content(Some(word));
        let _ = self.dom.save.set_attribute("title", hint);
        // With nothing but a download and no PDF there is no menu to open.
        let nothing_more = !self.can_save() && self.mode.get() != Mode::Text;
        self.saving
            .more
            .set_hidden(nothing_more || self.mode.get() == Mode::Welcome);
        self.watch_draft();
    }

    /// The palette's rows about saving, as this document and this page can do them.
    pub(crate) fn fit_saving_rows(&self, entries: &mut Vec<Entry>) {
        if matches!(*self.backend.borrow(), Backend::Disk(_)) {
            entries.retain(|entry| entry.id != "doc.rename");
        }
        if self.can_save() {
            return;
        }
        entries.retain(|entry| !matches!(entry.id.as_str(), "doc.save" | "doc.save-as"));
        for entry in entries {
            if entry.id == "doc.download" {
                "Ctrl+S".clone_into(&mut entry.keys);
            }
        }
    }

    // --- the menu beside Save ---

    fn open_save_menu(&self) -> Result<(), JsValue> {
        let menu = &self.saving.menu;
        let history = self
            .offers
            .borrow()
            .as_ref()
            .is_some_and(|offers| offers.history);
        for (id, shown) in [
            ("doc.save-as", self.can_save()),
            ("doc.download", self.can_save()),
            ("doc.export-pdf", self.mode.get() != Mode::Welcome),
            ("server.history", history && self.remote().is_some()),
        ] {
            let row = menu.query_selector(&format!("[data-command=\"{id}\"]"))?;
            if let Some(row) = row {
                row.unchecked_into::<HtmlElement>().set_hidden(!shown);
            }
        }
        let place = self.saving.more.get_bounding_client_rect();
        let style = menu.style();
        style.set_property("left", &format!("{}px", self.dom.save.offset_left()))?;
        style.set_property("top", &format!("{}px", place.bottom() + 4.0))?;
        menu.set_hidden(false);
        self.saving.more.set_attribute("aria-expanded", "true")?;
        menu::step(menu, menu::Step::First);
        Ok(())
    }

    fn close_save_menu(&self) {
        self.saving.menu.set_hidden(true);
        let _ = self.saving.more.set_attribute("aria-expanded", "false");
    }
}

fn file_part(name: &str) -> &str {
    name.rsplit('/').next().unwrap_or(name)
}

pub(crate) fn wire(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let dom = &shell.saving;

    let form: HtmlElement = element(&shell.dom.document, "name-as-form")?;
    let given = shell.clone();
    listen(&form, "submit", move |event: Event| {
        event.prevent_default();
        spawn_local(given.clone().name_given());
    })?;
    let cancel: HtmlButtonElement = element(&shell.dom.document, "name-as-cancel")?;
    let cancelled = shell.clone();
    listen(&cancel, "click", move |_: Event| {
        cancelled.saving.dialog.close();
        let _ = cancelled.show(cancelled.mode.get());
    })?;

    let opening = shell.clone();
    listen(&dom.more, "click", move |_: Event| {
        if !opening.saving.menu.hidden() {
            return opening.close_save_menu();
        }
        if let Err(error) = opening.open_save_menu() {
            web_sys::console::error_1(&error);
        }
    })?;
    keep_focus(&dom.more)?;

    let rows = shell.clone();
    listen(&dom.menu, "click", move |event: MouseEvent| {
        let command = event
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|t| t.closest("button[data-command]").ok().flatten())
            .and_then(|button| button.get_attribute("data-command"));
        if let Some(command) = command {
            rows.close_save_menu();
            let _ = rows.show(rows.mode.get());
            rows.run(&command);
        }
    })?;
    let keys = shell.clone();
    listen(&dom.menu, "keydown", move |event: KeyboardEvent| {
        let key = event.key();
        if let Some(to) = menu::Step::of(&key) {
            menu::step(&keys.saving.menu, to);
        } else if matches!(key.as_str(), "Escape" | "Tab") {
            keys.close_save_menu();
            let _ = keys.show(keys.mode.get());
        } else {
            return;
        }
        event.prevent_default();
    })?;
    // A press anywhere else closes it; on its own button, the button does.
    let outside = shell.clone();
    listen(
        &shell.dom.document,
        "mousedown",
        move |event: MouseEvent| {
            let Some(node) = event.target().and_then(|t| t.dyn_into::<Node>().ok()) else {
                return;
            };
            let saving = &outside.saving;
            if !saving.menu.contains(Some(&node)) && !saving.more.contains(Some(&node)) {
                outside.close_save_menu();
            }
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_typed_name_keeps_the_kind_of_file_it_is() {
        let sheet = stored_as(Mode::Sheet);
        assert_eq!(with_extension("plan", "budget.ods", sheet), "plan.ods");
        assert_eq!(
            with_extension("plan.fods", "budget.ods", sheet),
            "plan.fods"
        );
        assert_eq!(with_extension("plan.ODS", "budget.fods", sheet), "plan.ODS");
        assert_eq!(
            with_extension("Q1.2026", "untitled.fods", sheet),
            "Q1.2026.fods"
        );
        // What the server does not keep becomes the flat form it does.
        assert_eq!(
            with_extension("notes", "notes.md", stored_as(Mode::Text)),
            "notes.fodt"
        );
        assert_eq!(with_extension("notes", "notes", &[]), "notes");
    }

    #[test]
    fn a_title_becomes_a_name_every_file_system_takes() {
        assert_eq!(
            name_from("Budget 2026/27: final?").as_deref(),
            Some("Budget 2026 27 final")
        );
        assert_eq!(
            name_from("  Ferien\tin\nBöblingen. ").as_deref(),
            Some("Ferien in Böblingen")
        );
        assert_eq!(name_from(" ./ "), None);
        let long = name_from(&"word ".repeat(30)).unwrap();
        assert!(long.len() <= 60 && long.ends_with("word"), "{long}");
    }
}
