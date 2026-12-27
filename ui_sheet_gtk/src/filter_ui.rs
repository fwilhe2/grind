// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The autofilter's dropdown: a search field over the list of values behind a heading's button.
//! What is listed, ticked and kept is [`grind_sheet::filter::Picker`]'s; this draws it and forwards the
//! ticks. The list is read from the **document**, not from what is drawn: a value whose rows are
//! hidden must stay in it, or unticking it would be a one-way door.

use grind_core::{tr, tr_n};
use std::cell::{Cell, RefCell};
use std::rc::Rc;

use libadwaita::gtk;
use libadwaita::gtk::glib;
use libadwaita::prelude::*;

use grind_sheet::Filter;
use grind_sheet::filter::{Picker, Ticked};

use crate::geom::Rect;

/// The dropdown itself: one popover, reused for every field.
pub struct FilterMenu {
    popover: gtk::Popover,
    search: gtk::SearchEntry,
    list: gtk::ListBox,
    all: gtk::CheckButton,
    /// *Add to what is shown*, there only when a search has something to add to.
    add: gtk::CheckButton,
    /// How many values there was no room for.
    more: gtk::Label,
    apply: gtk::Button,
    /// The filter as it was when the list opened, and the list of one of its fields.
    open: RefCell<Option<(Filter, Picker)>>,
    #[expect(
        clippy::type_complexity,
        reason = "one field holds it, and a name for it would say no more"
    )]
    on_apply: RefCell<Option<Box<dyn Fn(Filter)>>>,
    /// Set while the code — rather than the user — is ticking boxes, so the handlers below do
    /// not chase each other round the "all" checkbox.
    settling: Cell<bool>,
}

impl FilterMenu {
    pub fn new(parent: &impl IsA<gtk::Widget>) -> Rc<Self> {
        let list = gtk::ListBox::new();
        list.set_selection_mode(gtk::SelectionMode::None);
        list.add_css_class("boxed-list");

        let scroller = gtk::ScrolledWindow::builder()
            .child(&list)
            .propagate_natural_height(true)
            .propagate_natural_width(true)
            .max_content_height(280)
            .min_content_width(220)
            .max_content_width(420)
            // The buttons stay where they are while a search shortens the list.
            .vexpand(true)
            .build();

        let search = gtk::SearchEntry::builder()
            .placeholder_text(tr!("Search"))
            .build();
        let all = gtk::CheckButton::with_label(tr!("Select all"));
        let add = gtk::CheckButton::with_label(tr!("Add to what is shown"));
        add.set_tooltip_text(Some(tr!("Keep the values shown now as well")));
        let more = gtk::Label::builder()
            .halign(gtk::Align::Start)
            .css_classes(["dim-label", "caption"])
            .build();
        let clear = gtk::Button::with_label(tr!("Clear"));
        clear.set_tooltip_text(Some(tr!("Show every row again")));
        let apply = gtk::Button::with_label(tr!("Apply"));
        apply.add_css_class("suggested-action");

        let buttons = gtk::Box::new(gtk::Orientation::Horizontal, 6);
        buttons.set_homogeneous(true);
        buttons.append(&clear);
        buttons.append(&apply);

        let content = gtk::Box::new(gtk::Orientation::Vertical, 6);
        content.append(&search);
        content.append(&all);
        content.append(&gtk::Separator::new(gtk::Orientation::Horizontal));
        content.append(&scroller);
        content.append(&more);
        content.append(&add);
        content.append(&buttons);

        let popover = gtk::Popover::builder()
            .child(&content)
            .has_arrow(true)
            .position(gtk::PositionType::Bottom)
            .build();
        popover.set_parent(parent);

        let menu = Rc::new(Self {
            popover,
            search,
            list,
            all,
            add,
            more,
            apply,
            open: RefCell::new(None),
            on_apply: RefCell::new(None),
            settling: Cell::new(false),
        });
        menu.wire(&clear);
        menu
    }

    fn wire(self: &Rc<Self>, clear: &gtk::Button) {
        // `changed`, not `search-changed`: that waits a moment, and Enter would not.
        self.search.connect_changed(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |search| {
                menu.with(|picker| picker.search(&search.text()));
                menu.list_rows();
            }
        ));
        self.search.connect_activate(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |_| menu.finish(Picker::apply)
        ));
        self.search.connect_stop_search(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |_| menu.popover.popdown()
        ));
        let keys = gtk::EventControllerKey::new();
        keys.connect_key_pressed(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            #[upgrade_or]
            glib::Propagation::Proceed,
            move |_, key, _, _| {
                let first = menu.list.row_at_index(0).and_then(|row| row.child());
                if key == gtk::gdk::Key::Down && first.is_some_and(|check| check.grab_focus()) {
                    return glib::Propagation::Stop;
                }
                glib::Propagation::Proceed
            }
        ));
        self.search.add_controller(keys);

        self.all.connect_toggled(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |all| {
                if !menu.settling.get() {
                    menu.with(|picker| picker.tick_all(all.is_active()));
                    menu.list_rows();
                }
            }
        ));
        self.add.connect_toggled(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |add| {
                menu.with(|picker| picker.add(add.is_active()));
            }
        ));
        clear.connect_clicked(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |_| menu.finish(|picker, filter| Some(picker.clear(filter)))
        ));
        self.apply.connect_clicked(glib::clone!(
            #[weak(rename_to = menu)]
            self,
            move |_| menu.finish(Picker::apply)
        ));
    }

    /// What to do with the filter the dropdown made. Set once.
    pub fn connect_apply(&self, f: impl Fn(Filter) + 'static) {
        *self.on_apply.borrow_mut() = Some(Box::new(f));
    }

    /// A popover has to be unparented before its parent goes away.
    pub fn dispose(&self) {
        self.popover.unparent();
    }

    pub fn is_visible(&self) -> bool {
        self.popover.is_visible()
    }

    /// Show the list of one field of `filter` under its button, the keyboard in its search.
    pub fn open(self: &Rc<Self>, at: Rect, filter: Filter, picker: Picker) {
        *self.open.borrow_mut() = Some((filter, picker));
        self.add.set_active(false);
        self.search.set_text("");
        self.list_rows();
        self.popover.set_pointing_to(Some(&gtk::gdk::Rectangle::new(
            at.x as i32,
            at.y as i32,
            at.w as i32,
            at.h as i32,
        )));
        self.popover.popup();
        self.search.grab_focus();
    }

    fn with(&self, f: impl FnOnce(&mut Picker)) {
        if let Some((_, picker)) = self.open.borrow_mut().as_mut() {
            f(picker);
        }
    }

    /// Draw the rows the picker lists.
    fn list_rows(self: &Rc<Self>) {
        self.list.remove_all();
        if let Some((_, picker)) = self.open.borrow().as_ref() {
            for row in picker.rows() {
                let check = gtk::CheckButton::with_label(row.label);
                check.set_active(row.ticked);
                if row.empty
                    && let Some(label) = check.last_child().and_downcast::<gtk::Label>()
                {
                    // Italic, so "(empty)" cannot be confused with a cell that literally says it.
                    label.set_markup(&format!("<i>{}</i>", glib::markup_escape_text(row.label)));
                }
                check.set_margin_start(6);
                check.set_margin_end(6);
                let at = row.at;
                check.connect_toggled(glib::clone!(
                    #[weak(rename_to = menu)]
                    self,
                    move |check| {
                        menu.with(|picker| picker.tick(at, check.is_active()));
                        menu.settle();
                    }
                ));
                self.list.append(&check);
            }
            let more = picker.unlisted();
            self.more.set_visible(more > 0);
            self.more.set_label(&tr_n!(
                "{count} more value, search to find it",
                "{count} more values, search to find them",
                more
            ));
            self.add.set_visible(picker.can_add());
        }
        self.settle();
    }

    /// The "Select all" box reflects the rows — all, none, or the inconsistent state in between —
    /// and *Apply* says no to nothing: that would hide every row, a document that has apparently
    /// emptied itself.
    fn settle(&self) {
        let open = self.open.borrow();
        let Some((_, picker)) = open.as_ref() else {
            return;
        };
        let ticked = picker.ticked();
        self.settling.set(true);
        self.all.set_inconsistent(ticked == Ticked::Some);
        self.all.set_active(ticked == Ticked::All);
        self.settling.set(false);
        let any = ticked != Ticked::None;
        self.apply.set_sensitive(any);
        self.apply.set_tooltip_text(if any {
            None
        } else {
            Some(tr!("Keep at least one value, or Clear to show every row"))
        });
    }

    /// Close with the filter `make` makes, or stay open when it makes none.
    fn finish(&self, make: impl FnOnce(&Picker, &Filter) -> Option<Filter>) {
        let next = (self.open.borrow().as_ref()).and_then(|(filter, picker)| make(picker, filter));
        let Some(next) = next else { return };
        self.popover.popdown();
        if let Some(f) = self.on_apply.borrow().as_ref() {
            f(next);
        }
    }
}
