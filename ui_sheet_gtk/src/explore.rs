// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The grid's headings and cells as accessible objects, which a screen reader can go through
//! although they are drawn and no widgets (`doc/sheet-shell.md`, "Theme, accessibility"). Which
//! there are is `grind_sheet::place::Scene`'s to say. They are made when something asks.

use crate::grid::Grid;
use grind_sheet::place::{Part, Scene};
use libadwaita::gtk::{self, glib, prelude::*, subclass::prelude::*};

glib::wrapper! {
    pub struct Element(ObjectSubclass<imp::Element>) @implements gtk::Accessible;
}

impl Element {
    pub fn new(grid: &Grid, part: Part) -> Self {
        let element: Self = glib::Object::new();
        let imp = element.imp();
        imp.grid.set(Some(grid));
        imp.part.set(Some(part));
        let role = match part {
            Part::Column(_) => gtk::AccessibleRole::ColumnHeader,
            Part::Row(_) => gtk::AccessibleRole::RowHeader,
            Part::Grid | Part::Cell(_) => gtk::AccessibleRole::GridCell,
        };
        imp.role.set(Some(role));
        let context = gtk::ATContext::create(role, &element, &grid.display());
        *imp.context.borrow_mut() = context;
        element
    }

    /// Say what the part says now. A cell says all of it in its name, headings included, since
    /// GTK has no table for a screen reader to find them by.
    pub fn describe(&self, scene: &Scene) {
        let Some(part) = self.imp().part.get() else {
            return;
        };
        let name = match part {
            Part::Cell(at) => scene.sentence(at),
            _ => scene.name(part),
        };
        self.update_property(&[gtk::accessible::Property::Label(&name)]);
        if let Part::Cell(at) = part {
            let selected = scene.selection.contains(at.row, at.col);
            self.update_state(&[gtk::accessible::State::Selected(Some(selected))]);
        }
    }
}

mod imp {
    use super::{Grid, Part, glib, gtk};
    use glib::prelude::*;
    use gtk::subclass::prelude::*;
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    pub struct Element {
        pub grid: glib::WeakRef<Grid>,
        pub part: Cell<Option<Part>>,
        pub role: Cell<Option<gtk::AccessibleRole>>,
        pub context: RefCell<Option<gtk::ATContext>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for Element {
        const NAME: &'static str = "SheetGridPart";
        type Type = super::Element;
        type Interfaces = (gtk::Accessible,);
    }

    impl ObjectImpl for Element {
        fn properties() -> &'static [glib::ParamSpec] {
            static PROPERTIES: std::sync::OnceLock<Vec<glib::ParamSpec>> =
                std::sync::OnceLock::new();
            PROPERTIES.get_or_init(|| {
                vec![glib::ParamSpecOverride::for_interface::<gtk::Accessible>(
                    "accessible-role",
                )]
            })
        }

        fn set_property(&self, _id: usize, value: &glib::Value, _: &glib::ParamSpec) {
            self.role.set(value.get().ok());
        }

        fn property(&self, _id: usize, _: &glib::ParamSpec) -> glib::Value {
            let role = self.role.get().unwrap_or(gtk::AccessibleRole::GridCell);
            role.to_value()
        }
    }

    impl AccessibleImpl for Element {
        fn platform_state(&self, state: gtk::AccessiblePlatformState) -> bool {
            let grid = self.grid.upgrade();
            grid.zip(self.part.get()).is_some_and(|(grid, part)| {
                let here = grid.imp().selected_part() == Some(part);
                match state {
                    gtk::AccessiblePlatformState::Focusable => matches!(part, Part::Cell(_)),
                    gtk::AccessiblePlatformState::Focused => {
                        here && gtk::prelude::WidgetExt::has_focus(&grid)
                    }
                    _ => false,
                }
            })
        }

        fn bounds(&self) -> Option<(i32, i32, i32, i32)> {
            let rect = self.grid.upgrade()?.imp().part_rect(self.part.get()?)?;
            let whole = |value: f64| value.round() as i32;
            Some((whole(rect.x), whole(rect.y), whole(rect.w), whole(rect.h)))
        }

        fn at_context(&self) -> Option<gtk::ATContext> {
            self.context.borrow().clone()
        }

        fn accessible_parent(&self) -> Option<gtk::Accessible> {
            self.grid.upgrade().map(Cast::upcast)
        }

        fn first_accessible_child(&self) -> Option<gtk::Accessible> {
            None
        }

        fn next_accessible_sibling(&self) -> Option<gtk::Accessible> {
            self.grid.upgrade()?.imp().part_after(self.part.get()?)
        }
    }
}
