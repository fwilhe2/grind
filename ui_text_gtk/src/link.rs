// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Insert ▸ Link… (Ctrl+K) — one entry in a popover at the caret. What it links is
//! `App::link_span`'s, fixed as it opens; the write is `App::link_here`.

use grind_core::tr;
use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use libadwaita::gtk;
use libadwaita::prelude::*;

use grind_text::{App, Caret};
use gtk::glib;

use crate::view::Doc;

pub struct Editor {
    app: Arc<App>,
    doc: Doc,
    popover: gtk::Popover,
    entry: gtk::Entry,
    remove: gtk::Button,
    /// The selection, or the caret twice, when the popover opened.
    span: Cell<(Caret, Caret)>,
}

impl Editor {
    pub fn new(app: &Arc<App>, doc: &Doc) -> Rc<Self> {
        let entry = gtk::Entry::builder()
            .placeholder_text(tr!("https://… or #bookmark"))
            .width_chars(32)
            .build();
        let apply = gtk::Button::with_label(tr!("Link"));
        apply.add_css_class("suggested-action");
        let remove = gtk::Button::with_label(tr!("Remove"));
        remove.add_css_class("destructive-action");
        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&entry);
        row.append(&apply);
        row.append(&remove);

        let popover = gtk::Popover::builder().child(&row).build();
        popover.set_parent(doc);
        popover.set_position(gtk::PositionType::Bottom);

        let editor = Rc::new(Self {
            app: app.clone(),
            doc: doc.clone(),
            popover,
            entry,
            remove,
            span: Cell::new({
                let caret = doc.caret();
                (caret, caret)
            }),
        });
        entry_activates(&editor, &apply);
        editor.remove.connect_clicked(glib::clone!(
            #[weak]
            editor,
            move |_| editor.unlink()
        ));
        editor.entry.connect_changed(|entry| {
            entry.remove_css_class("error");
            entry.set_tooltip_text(None);
        });
        editor.popover.connect_closed(glib::clone!(
            #[weak]
            editor,
            move |_| {
                editor.doc.grab_focus();
            }
        ));
        editor
    }

    /// Open on the selection, the link at the caret, or nothing.
    pub fn open(&self) {
        self.prepare();
        if let Some(rect) = self.doc.caret_rect() {
            self.popover.set_pointing_to(Some(&rect));
        }
        self.popover.popup();
        self.entry.grab_focus();
    }

    /// Decide what the popover is about, and fill the entry with the target already there —
    /// everything [`Editor::open`] does short of showing it.
    pub(crate) fn prepare(&self) {
        let caret = self.doc.caret();
        let span = self.doc.selection().unwrap_or((caret, caret));
        let href = self
            .app
            .link_span(span.0, span.1)
            .ok()
            .flatten()
            .and_then(|(from, to)| self.app.link(from, to).ok().flatten());
        self.span.set(span);
        self.entry.set_text(href.as_deref().unwrap_or(""));
        self.entry.select_region(0, -1);
        self.remove.set_visible(href.is_some());
    }

    fn apply(&self) {
        let href = self.entry.text().trim().to_owned();
        match self.link_to(&href) {
            Ok(()) => self.popover.popdown(),
            Err(why) => self.refuse(&why),
        }
    }

    /// Link what the popover opened on to `href` — the entry's Enter, without the entry.
    pub(crate) fn link_to(&self, href: &str) -> Result<(), String> {
        if href.is_empty() {
            return Err(tr!("A link needs somewhere to point").to_owned());
        }
        let (from, to) = self.span.get();
        let end = self
            .app
            .link_here(from, to, href)
            .map_err(|error| error.to_string())?;
        self.doc.go_to(end);
        Ok(())
    }

    pub(crate) fn unlink(&self) {
        let (from, to) = self.span.get();
        if let Ok(Some((from, to))) = self.app.link_span(from, to) {
            let _ = self.app.set_link(from, to, None);
        }
        self.popover.popdown();
    }

    /// Said in the box, which is where the reader is looking; the popover stays to be fixed.
    fn refuse(&self, why: &str) {
        self.entry.add_css_class("error");
        self.entry.set_tooltip_text(Some(why));
    }
}

fn entry_activates(editor: &Rc<Editor>, apply: &gtk::Button) {
    editor.entry.connect_activate(glib::clone!(
        #[weak]
        editor,
        move |_| editor.apply()
    ));
    apply.connect_clicked(glib::clone!(
        #[weak]
        editor,
        move |_| editor.apply()
    ));
}
