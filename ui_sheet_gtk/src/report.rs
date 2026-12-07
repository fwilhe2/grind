// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Read-only dialogs: a long text that scrolls (the import report), and the document's
//! properties as a list.

use adw::prelude::*;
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

/// The document's properties (`grind_core::odf::Meta::rows`), one row each, the value
/// selectable; [`grind_core::odf::Meta::NONE`] when it states none.
pub fn properties(meta: &grind_core::odf::Meta) -> adw::Dialog {
    let page = adw::PreferencesPage::new();
    let group = adw::PreferencesGroup::new();
    let rows = meta.rows();
    if rows.is_empty() {
        group.set_description(Some(grind_core::odf::Meta::NONE));
    }
    for (label, value) in rows {
        let row = adw::ActionRow::builder()
            .title(label)
            .subtitle(glib_escape(&value))
            .subtitle_selectable(true)
            .build();
        row.add_css_class("property");
        group.add(&row);
    }
    page.add(&group);
    let toolbar = adw::ToolbarView::new();
    toolbar.add_top_bar(&adw::HeaderBar::new());
    toolbar.set_content(Some(&page));
    adw::Dialog::builder()
        .title("Document Properties")
        .content_width(480)
        .content_height(420)
        .child(&toolbar)
        .build()
}

/// A subtitle is Pango markup: `&` and `<` in a title must not be read as markup.
fn glib_escape(text: &str) -> String {
    libadwaita::glib::markup_escape_text(text).to_string()
}
