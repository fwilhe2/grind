// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The find bar — Ctrl+F. A `gtk::SearchBar` under the format bar, as every GNOME editor finds: it
//! searches as typed, Enter and Shift+Enter (or Ctrl+G and Shift+Ctrl+G) walk the hits, and Escape
//! returns the keyboard to the document with the last hit still selected, so typing replaces it.
//!
//! **It ignores case** (`App::find_ignoring_case`): somebody typing `appendix` is looking for
//! *Appendix*. The hits are asked for again at every step, since the document may have changed
//! between two presses of Enter; [`step`] decides which is next, and is pure.

use grind_core::{tr, tr_n};
use std::rc::Rc;
use std::sync::Arc;

use libadwaita::gtk;
use libadwaita::prelude::*;

use grind_text::App;
use grind_text::find::{Towards, end_of, hits, step};
use gtk::glib;

use crate::view::Doc;

/// The bar and the two widgets in it anything outside needs.
pub struct Find {
    pub bar: gtk::SearchBar,
    entry: gtk::SearchEntry,
    count: gtk::Label,
    with: gtk::Entry,
    app: Arc<App>,
    doc: Doc,
}

impl Find {
    pub fn new(app: &Arc<App>, doc: &Doc) -> Rc<Self> {
        let entry = gtk::SearchEntry::builder()
            .placeholder_text(tr!("Find in the document"))
            .hexpand(true)
            .build();
        // Wide where there is room and narrow where there is not: a fixed width here was the
        // narrowest the whole window could be.
        entry.set_width_chars(8);
        entry.set_max_width_chars(36);
        let count = gtk::Label::new(None);
        count.add_css_class("dim-label");
        count.add_css_class("numeric");
        let previous = gtk::Button::builder()
            .icon_name("go-up-symbolic")
            .tooltip_text(tr!("Previous (Shift+Enter)"))
            .build();
        let next = gtk::Button::builder()
            .icon_name("go-down-symbolic")
            .tooltip_text(tr!("Next (Enter)"))
            .build();
        let arrows = gtk::Box::new(gtk::Orientation::Horizontal, 0);
        arrows.add_css_class("linked");
        arrows.append(&previous);
        arrows.append(&next);

        let row = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        row.append(&entry);
        row.append(&count);
        row.append(&arrows);
        // The second row: the replacement, and the one button that writes. `App::replace` is every
        // occurrence, exact in case, in one undo step, so "Replace All" is the whole vocabulary.
        let with = gtk::Entry::builder()
            .placeholder_text(tr!("Replace with"))
            .hexpand(true)
            .width_chars(8)
            .build();
        let replace_all = gtk::Button::with_label(tr!("Replace All"));
        replace_all.set_tooltip_text(Some(tr!(
            "Replace every occurrence, exactly as typed (Ctrl+Z undoes it)"
        )));
        let second = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        second.append(&with);
        second.append(&replace_all);
        let rows = gtk::Box::new(gtk::Orientation::Vertical, 6);
        rows.append(&row);
        rows.append(&second);
        let bar = gtk::SearchBar::builder()
            .child(&rows)
            .show_close_button(true)
            .build();
        bar.connect_entry(&entry);

        let find = Rc::new(Self {
            bar,
            entry,
            count,
            with,
            app: app.clone(),
            doc: doc.clone(),
        });
        let go = |find: &Rc<Self>, towards| {
            let find = Rc::downgrade(find);
            move || {
                if let Some(find) = find.upgrade() {
                    find.go(towards);
                }
            }
        };
        let (here, forward, back) = (
            go(&find, Towards::Here),
            go(&find, Towards::Next),
            go(&find, Towards::Previous),
        );
        find.entry.connect_search_changed(move |_| here());
        let f = forward.clone();
        find.entry.connect_activate(move |_| f());
        let f = forward.clone();
        find.entry.connect_next_match(move |_| f());
        let b = back.clone();
        find.entry.connect_previous_match(move |_| b());
        next.connect_clicked(move |_| forward());
        previous.connect_clicked(move |_| back());

        let weak = Rc::downgrade(&find);
        let replace = move || {
            if let Some(find) = weak.upgrade() {
                find.replace_all();
            }
        };
        let r = replace.clone();
        find.with.connect_activate(move |_| r());
        replace_all.connect_clicked(move |_| replace());

        // Shift+Enter is not one of the entry's own bindings, and it is the key a hand already
        // holding Enter reaches for.
        let keys = gtk::EventControllerKey::new();
        let b = go(&find, Towards::Previous);
        keys.connect_key_pressed(move |_, key, _, state| {
            let enter = matches!(key, gtk::gdk::Key::Return | gtk::gdk::Key::KP_Enter);
            if enter && state.contains(gtk::gdk::ModifierType::SHIFT_MASK) {
                b();
                glib::Propagation::Stop
            } else {
                glib::Propagation::Proceed
            }
        });
        find.entry.add_controller(keys);

        // Escape, or the close button: the keyboard goes back to the page, the hit still
        // selected under it.
        let weak = Rc::downgrade(&find);
        find.bar.connect_search_mode_enabled_notify(move |bar| {
            if !bar.is_search_mode()
                && let Some(find) = weak.upgrade()
            {
                find.doc.set_found(None);
                find.doc.grab_focus();
            }
        });
        find
    }

    /// Open the bar, seeded with the selection when it is a few words on one line — the
    /// thing somebody selected before pressing Ctrl+F is very often the thing they want found.
    pub fn open(&self) {
        if let Some((from, to)) = self.doc.selection()
            && from.block == to.block
            && to.offset - from.offset <= 64
        {
            let text: String = self
                .app
                .input_text(from.block)
                .unwrap_or_default()
                .chars()
                .skip(from.offset)
                .take(to.offset - from.offset)
                .collect();
            self.entry.set_text(&text);
        }
        self.bar.set_search_mode(true);
        self.entry.grab_focus();
        self.entry.select_region(0, -1);
    }

    /// Search for `needle` as though it had been typed — for the widget test, which has no
    /// main loop to deliver `search-changed`'s debounce.
    #[cfg(test)]
    pub fn search(&self, needle: &str) {
        self.entry.set_text(needle);
        self.go(Towards::Here);
    }

    /// Type a replacement and press Replace All.
    #[cfg(test)]
    pub fn replace_with(&self, with: &str) {
        self.with.set_text(with);
        self.replace_all();
    }

    /// Enter.
    #[cfg(test)]
    pub fn next(&self) {
        self.go(Towards::Next);
    }

    /// Every occurrence of the search word becomes the replacement, in one undo step.
    fn replace_all(&self) {
        let needle = self.entry.text().to_string();
        if needle.is_empty() {
            return;
        }
        self.entry.remove_css_class("error");
        match self.app.replace(&needle, self.with.text().as_str()) {
            Ok(0) => {
                self.entry.add_css_class("error");
                self.count.set_text(tr!("No exact match"));
            }
            Ok(n) => self.count.set_text(&tr_n!(
                "Replaced in {count} paragraph",
                "Replaced in {count} paragraphs",
                n
            )),
            Err(error) => self.count.set_text(&error.to_string()),
        }
    }

    fn go(&self, towards: Towards) {
        let needle = self.entry.text().to_string();
        self.entry.remove_css_class("error");
        self.doc.set_found(Some(&needle));
        if needle.is_empty() {
            self.count.set_text("");
            return;
        }
        let hits = hits(&self.app, &needle);
        // From the selection's start when there is one — it is usually the last hit — and the
        // caret otherwise.
        let at = self
            .doc
            .selection()
            .map_or_else(|| self.doc.caret(), |(from, _)| from);
        let Some(index) = step(&hits, at, towards) else {
            self.entry.add_css_class("error");
            self.count.set_text(tr!("No results"));
            return;
        };
        let from = hits[index];
        self.doc.select(from, end_of(from, &needle));
        self.count
            .set_text(&tr!("{at} of {count}", at = index + 1, count = hits.len()));
    }
}
