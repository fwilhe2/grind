// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The grid's rows and cells as accessibility elements, which VoiceOver explores although they are
//! drawn (`doc/macos-shell.md`, decision 10). An element holds which part it is and asks the pane
//! for every answer, so what it says is what is on screen.

use std::collections::HashMap;

use grind_sheet::place::{Part, Scene};
use objc2::rc::{Retained, Weak};
use objc2::runtime::AnyObject;
use objc2::{DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send};
use objc2_app_kit::{NSAccessibilityCellRole, NSAccessibilityElement, NSAccessibilityRowRole};
use objc2_foundation::{NSArray, NSPoint, NSRange, NSRect, NSSize, NSString};

use crate::a11y;
use crate::grid_view::{GridView, Pane};
use crate::sheet::geom::Rect;

/// The elements asked for so far, kept while they are in view: VoiceOver knows one by its object.
pub type Explored = HashMap<Part, Retained<Element>>;

pub struct Of {
    view: Weak<GridView>,
    part: Part,
}

// SAFETY: `NSAccessibilityElement` is the real superclass, and each method below has the Rust types
// of its selector's Objective-C signature.
define_class!(
    #[unsafe(super(NSAccessibilityElement))]
    #[thread_kind = MainThreadOnly]
    #[name = "GrindGridPart"]
    #[ivars = Of]
    pub struct Element;

    impl Element {
        #[unsafe(method(isAccessibilityElement))]
        fn is_accessibility_element(&self) -> bool {
            true
        }

        #[unsafe(method_id(accessibilityRole))]
        fn role(&self) -> Option<Retained<NSString>> {
            // SAFETY: constants AppKit exports.
            let role = unsafe {
                match self.ivars().part {
                    Part::Row(_) => NSAccessibilityRowRole,
                    _ => NSAccessibilityCellRole,
                }
            };
            Some(role.retain())
        }

        #[unsafe(method_id(accessibilityLabel))]
        fn label(&self) -> Option<Retained<NSString>> {
            self.said().map(|said| NSString::from_str(&said))
        }

        #[unsafe(method(accessibilityFrame))]
        fn frame(&self) -> NSRect {
            let of = self.ivars();
            let nowhere = NSRect::new(NSPoint::new(0.0, 0.0), NSSize::new(0.0, 0.0));
            let on_screen = || {
                let view = of.view.load()?;
                let rect = view.explored_rect(of.part)?;
                let rect = view.convertRect_toView(rect, None);
                Some(view.window()?.convertRectToScreen(rect))
            };
            on_screen().unwrap_or(nowhere)
        }

        #[unsafe(method_id(accessibilityParent))]
        fn parent(&self) -> Option<Retained<AnyObject>> {
            self.inside()
        }

        #[unsafe(method_id(accessibilityChildren))]
        fn children(&self) -> Option<Retained<NSArray>> {
            self.cells()
        }

        #[unsafe(method(isAccessibilitySelected))]
        fn is_selected(&self) -> bool {
            let selected = self.ask(|scene| match self.ivars().part {
                Part::Cell(at) => scene.selection.contains(at.row, at.col),
                _ => false,
            });
            selected.unwrap_or(false)
        }

        #[unsafe(method(accessibilityIndex))]
        fn index(&self) -> isize {
            match self.ivars().part {
                Part::Row(row) => row as isize,
                Part::Cell(at) => at.col as isize,
                Part::Grid | Part::Column(_) => 0,
            }
        }

        #[unsafe(method(accessibilityRowIndexRange))]
        fn rows(&self) -> NSRange {
            self.span(|at, (rows, _)| NSRange::new(at.row as usize, rows as usize))
        }

        #[unsafe(method(accessibilityColumnIndexRange))]
        fn columns(&self) -> NSRange {
            self.span(|at, (_, cols)| NSRange::new(at.col as usize, cols as usize))
        }
    }
);

impl Element {
    fn new(view: &GridView, part: Part, mtm: MainThreadMarker) -> Retained<Self> {
        let view = Weak::from_retained(&view.retain());
        let this = Self::alloc(mtm).set_ivars(Of { view, part });
        // SAFETY: `init` is the superclass's designated initialiser and takes nothing.
        unsafe { msg_send![super(this), init] }
    }

    fn said(&self) -> Option<String> {
        self.ask(|scene| match self.ivars().part {
            Part::Cell(at) => scene.sentence(at),
            part => scene.name(part),
        })
    }

    fn inside(&self) -> Option<Retained<AnyObject>> {
        let view = self.ivars().view.load()?;
        Some(match self.ivars().part {
            Part::Cell(at) => view.explored(Part::Row(at.row)).into(),
            _ => view.into(),
        })
    }

    fn cells(&self) -> Option<Retained<NSArray>> {
        let Part::Row(row) = self.ivars().part else {
            return None;
        };
        let cells = self.ask(|scene| {
            let first = |&part: &Part| matches!(part, Part::Cell(at) if scene.cell(at) == part);
            let cells = (scene.cols.iter()).map(|&col| Part::Cell(grind_sheet::Pos::new(row, col)));
            cells.filter(first).collect::<Vec<_>>()
        })?;
        Some(self.ivars().view.load()?.elements(&cells))
    }

    fn ask<T>(&self, f: impl FnOnce(&Scene) -> T) -> Option<T> {
        Some(self.ivars().view.load()?.scene(f))
    }

    fn span(&self, f: impl FnOnce(grind_sheet::Pos, (u32, u32)) -> NSRange) -> NSRange {
        let Part::Cell(at) = self.ivars().part else {
            return NSRange::new(0, 0);
        };
        self.ask(|scene| f(at, scene.span(at)))
            .unwrap_or(NSRange::new(0, 0))
    }
}

impl GridView {
    /// The spreadsheet as it is on the screen.
    pub fn scene<T>(&self, f: impl FnOnce(&Scene) -> T) -> T {
        let pane: &Pane = self.ivars();
        let view = a11y::in_view(&pane.grid.borrow(), self.shown());
        let (selection, overlays) = (pane.selection.get(), pane.overlays.get());
        f(&Scene::new(
            &pane.app,
            pane.sheet.get(),
            view,
            selection,
            overlays,
        ))
    }

    fn shown(&self) -> Rect {
        let shown = self.visibleRect();
        Rect::new(
            shown.origin.x,
            shown.origin.y,
            shown.size.width,
            shown.size.height,
        )
    }

    fn explored_rect(&self, part: Part) -> Option<NSRect> {
        let grid = &self.ivars().grid;
        let rect =
            self.scene(|scene| a11y::part_rect(scene, &grid.borrow(), self.shown(), part))?;
        let origin = NSPoint::new(rect.x, rect.y);
        Some(NSRect::new(origin, NSSize::new(rect.w, rect.h)))
    }

    fn explored(&self, part: Part) -> Retained<Element> {
        let mut explored = self.ivars().explored.borrow_mut();
        let new = || Element::new(self, part, self.mtm());
        explored.entry(part).or_insert_with(new).clone()
    }

    fn elements(&self, parts: &[Part]) -> Retained<NSArray> {
        let elements: Vec<Retained<AnyObject>> = (parts.iter())
            .map(|&part| self.explored(part).into())
            .collect();
        NSArray::from_retained_slice(&elements)
    }

    /// The rows in view, which let go of what no longer is.
    pub fn explored_rows(&self) -> Retained<NSArray> {
        let rows = self.scene(|scene| {
            let mut explored = self.ivars().explored.borrow_mut();
            explored.retain(|&part, _| match part {
                Part::Row(row) => scene.rows.contains(&row),
                Part::Cell(at) => scene.rows.contains(&at.row) && scene.cols.contains(&at.col),
                Part::Grid | Part::Column(_) => false,
            });
            scene.headings(false)
        });
        self.elements(&rows)
    }

    pub fn explored_selection(&self) -> Retained<NSArray> {
        self.scene(|scene| self.elements(&scene.selected()))
    }
}
