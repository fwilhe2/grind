// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A long read-only text in a dialog that scrolls: the import report.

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
