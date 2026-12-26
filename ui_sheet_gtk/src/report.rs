// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A long text that scrolls (the import report), and the document's properties. Both
//! GNOME windows compile this one file (`#[path]`, `doc/suite.md`).

use adw::prelude::*;
use grind_core::tr;
use libadwaita as adw;
use libadwaita::gtk;

/// `text` under a header bar titled `title`, selectable so it can be copied.
pub fn dialog(title: &str, text: &str) -> adw::Dialog {
    let view = gtk::TextView::builder()
        .editable(false)
        .cursor_visible(false)
        .wrap_mode(gtk::WrapMode::WordChar)
        .top_margin(12)
        .bottom_margin(12)
        .left_margin(12)
        .right_margin(12)
        .build();
    view.buffer().set_text(text);
    let scrolled = gtk::ScrolledWindow::builder()
        .hscrollbar_policy(gtk::PolicyType::Never)
        .vexpand(true)
        .child(&view)
        .build();
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&scrolled));
    adw::Dialog::builder()
        .title(title)
        .content_width(640)
        .content_height(520)
        .child(&toolbar)
        .build()
}

/// The document's properties: the [`grind_core::odf::Meta::editable`] ones as entries, the rest
/// read-only. Closing it hands `edited` what changed, when anything did.
pub fn properties(
    meta: &grind_core::odf::Meta,
    edited: impl Fn(grind_core::odf::MetaChanges) + 'static,
) -> adw::Dialog {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    let entries: Vec<adw::EntryRow> = meta
        .editable()
        .into_iter()
        .map(|(label, value)| {
            let row = adw::EntryRow::builder()
                .title(grind_core::said(label))
                .text(value)
                .build();
            group.add(&row);
            row
        })
        .collect();
    page.add(&group);
    let rows = meta.read_only_rows();
    if !rows.is_empty() {
        let saved = adw::PreferencesGroup::new();
        for (label, value) in rows {
            let row = adw::ActionRow::builder()
                .title(grind_core::said(label))
                .subtitle(glib_escape(&value))
                .subtitle_selectable(true)
                .build();
            row.add_css_class("property");
            saved.add(&row);
        }
        page.add(&saved);
    }
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    let dialog = adw::Dialog::builder()
        .title(tr!("Document Properties"))
        .content_width(480)
        .content_height(520)
        .child(&toolbar)
        .build();
    let meta = meta.clone();
    dialog.connect_closed(move |_| {
        let fields: [String; 5] = std::array::from_fn(|i| {
            entries
                .get(i)
                .map_or_else(String::new, |e| e.text().to_string())
        });
        let changes = grind_core::odf::MetaChanges::edited(&meta, fields);
        if !changes.is_empty() {
            edited(changes);
        }
    });
    dialog
}

/// A subtitle is Pango markup: `&` and `<` in a title must not be read as markup.
fn glib_escape(text: &str) -> String {
    libadwaita::glib::markup_escape_text(text).to_string()
}
