// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The navigation pane: the document's headings beside the page, indented by level, the section
//! the caret is in marked, and a click a jump to its heading. `App::outline` is the whole of it;
//! the rows are made again only when the headings change.

use std::cell::RefCell;

use grind_text::App;
use libadwaita as adw;
use libadwaita::gtk;
use libadwaita::prelude::*;

pub struct Pane {
    pub widget: gtk::Widget,
    list: gtk::ListBox,
    scroller: gtk::ScrolledWindow,
    empty: gtk::Label,
    /// What the rows show: each heading's block, level and text.
    shown: RefCell<Vec<(usize, u32, String)>>,
}

impl Pane {
    pub fn new() -> Self {
        let list = gtk::ListBox::builder()
            .selection_mode(gtk::SelectionMode::Single)
            .build();
        list.add_css_class("navigation-sidebar");
        let empty = gtk::Label::builder()
            .label("No headings yet")
            .wrap(true)
            .margin_top(24)
            .margin_start(12)
            .margin_end(12)
            .build();
        empty.add_css_class("dim-label");
        let column = gtk::Box::new(gtk::Orientation::Vertical, 0);
        column.append(&empty);
        column.append(&list);
        let scroller = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .vexpand(true)
            .child(&column)
            .build();
        let header = adw::HeaderBar::builder()
            .title_widget(&adw::WindowTitle::new("Outline", ""))
            .show_end_title_buttons(false)
            .build();
        let view = adw::ToolbarView::builder().content(&scroller).build();
        view.add_top_bar(&header);
        Pane {
            widget: view.upcast(),
            list,
            scroller,
            empty,
            shown: RefCell::default(),
        }
    }

    /// Call `go` with a heading's block when its row is chosen.
    pub fn connect_go(&self, go: impl Fn(usize) + 'static) {
        self.list.connect_row_activated(move |_, row| {
            if let Ok(block) = row.widget_name().parse() {
                go(block);
            }
        });
    }

    /// Bring the rows up to the document's headings, and mark the section `caret` is in.
    pub fn update(&self, app: &App, caret: usize) {
        let headings: Vec<(usize, u32, String)> = app
            .outline()
            .into_iter()
            .map(|heading| (heading.index, heading.level, heading.text))
            .collect();
        if *self.shown.borrow() != headings {
            while let Some(row) = self.list.row_at_index(0) {
                self.list.remove(&row);
            }
            for (block, level, text) in &headings {
                let label = gtk::Label::builder()
                    .label(text)
                    .xalign(0.0)
                    .ellipsize(gtk::pango::EllipsizeMode::End)
                    .tooltip_text(text)
                    .margin_start(((level.min(&6) - 1) * 14) as i32)
                    .build();
                if *level == 1 {
                    label.add_css_class("heading");
                }
                let row = gtk::ListBoxRow::builder().child(&label).build();
                row.set_widget_name(&block.to_string());
                self.list.append(&row);
            }
            self.empty.set_visible(headings.is_empty());
            self.shown.replace(headings);
        }
        // The last heading at or before the caret is the section it is in.
        let at = self
            .shown
            .borrow()
            .iter()
            .rposition(|(block, ..)| *block <= caret);
        match at.and_then(|at| self.list.row_at_index(at as i32)) {
            Some(row) if self.list.selected_row().as_ref() != Some(&row) => {
                self.list.select_row(Some(&row));
                self.reveal(&row);
            }
            Some(_) => {}
            None => self.list.unselect_all(),
        }
    }

    /// Scroll the pane so `row` is in it, a third of the way down when it was not — once the
    /// rows have places, which a row just made has not.
    fn reveal(&self, row: &gtk::ListBoxRow) {
        let (scroller, row) = (self.scroller.clone(), row.clone());
        gtk::glib::idle_add_local_once(move || {
            let Some(bounds) = row.compute_bounds(&scroller) else {
                return;
            };
            let adjustment = scroller.vadjustment();
            let page = adjustment.page_size();
            let (top, bottom) = (
                f64::from(bounds.y()),
                f64::from(bounds.y() + bounds.height()),
            );
            if top < 0.0 || bottom > page {
                adjustment.set_value(adjustment.value() + top - page / 3.0);
            }
        });
    }
}
