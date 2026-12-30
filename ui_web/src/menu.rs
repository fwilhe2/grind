// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The right-click menu. One element, filled for whatever was pressed: the panes say what they
//! have there as sections of [`Row`]s, each a command id with its palette title, and the shell
//! runs the one chosen. Held with Shift, the browser's own menu opens instead.

use grind_core::tr;
use std::cell::Cell;
use std::rc::Rc;

use wasm_bindgen::prelude::*;
use web_sys::{Document, Element, Event, HtmlButtonElement, HtmlElement, KeyboardEvent};
use web_sys::{MouseEvent, Node};

use crate::command::{self, Command};
use crate::{Mode, Shell, element, keep_focus, listen};

/// The row every menu ends on: the palette has everything a menu leaves out.
pub(crate) const PALETTE: &str = "palette.open";

/// One line of a menu. Without an `id` it is something to read rather than to choose.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Row {
    pub id: String,
    pub title: String,
    pub keys: &'static str,
    /// For one of several a thing can be: whether it is this one.
    pub checked: Option<bool>,
}

impl Row {
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> Self {
        Row {
            id: id.into(),
            title: title.into(),
            ..Row::default()
        }
    }
}

/// Rows between two separators.
pub(crate) type Section = Vec<Row>;

const CLIPBOARD: &[&str] = &["edit.cut", "edit.copy", "edit.paste"];

/// What a right click on the cells offers.
pub(crate) const CELLS: &[&[&str]] = &[
    CLIPBOARD,
    &["edit.clear", "edit.fill-down", "edit.fill-right"],
    &[
        "edit.insert-rows",
        "edit.insert-rows-below",
        "edit.insert-cols",
        "edit.insert-cols-right",
        "edit.delete-rows",
        "edit.delete-cols",
    ],
    &[
        "edit.sort-ascending",
        "edit.sort-descending",
        "sheet.filter",
        "sheet.format-table",
    ],
    &[
        "edit.merge",
        "edit.unmerge",
        "sheet.comment",
        "sheet.choose",
        "sheet.today",
        "sheet.pick-date",
        "sheet.accept",
        "sheet.link",
        "sheet.follow-link",
        "name.define",
        "rule.add",
        "bar.edit",
        "chart.preview",
    ],
];

/// On a row's number.
pub(crate) const ROWS: &[&[&str]] = &[
    &[
        "edit.insert-rows",
        "edit.insert-rows-below",
        "edit.delete-rows",
    ],
    CLIPBOARD,
    &["edit.clear"],
    &[
        "sheet.row-height",
        "sheet.fit-rows",
        "sheet.hide-rows",
        "sheet.unhide-rows",
    ],
];

/// On a column's letter.
pub(crate) const COLS: &[&[&str]] = &[
    &[
        "edit.insert-cols",
        "edit.insert-cols-right",
        "edit.delete-cols",
    ],
    CLIPBOARD,
    &["edit.clear"],
    &["edit.sort-ascending", "edit.sort-descending", "bar.edit"],
    &[
        "sheet.col-width",
        "sheet.fit-cols",
        "sheet.hide-cols",
        "sheet.unhide-cols",
    ],
];

/// On a sheet's tab.
pub(crate) const TABS: &[&[&str]] = &[
    &["sheet.rename", "sheet.hide", "sheet.show", "sheet.delete"],
    &["sheet.add"],
];

/// Under the tool row's *Insert*.
const INSERT: &[&[&str]] = &[
    &["edit.insert-rows", "edit.insert-rows-below"],
    &["edit.insert-cols", "edit.insert-cols-right"],
    &["chart.preview", "sheet.add"],
    &["edit.delete-rows", "edit.delete-cols"],
];

/// On the status bar's sum.
const TOTALS: &[&[&str]] = &[
    &["edit.copy-total"],
    &[
        "edit.insert-sum",
        "edit.insert-count",
        "edit.insert-average",
    ],
];

/// On the page of a text document, the picture, table and link rows apart ([`PICTURE`],
/// [`TABLE`], [`UNLINK`]).
pub(crate) const PAGE: &[&[&str]] = &[
    &["edit.cut", "edit.copy", "edit.paste", "edit.select-all"],
    &["char.bold", "char.italic", "char.underline", "char.clear"],
    &["char.link"],
    &[
        "block.up",
        "block.down",
        "block.delete",
        "block.bookmark",
        "block.style",
    ],
];
pub(crate) const PICTURE: &[&[&str]] = &[&["block.alt", "block.replace-picture"]];
pub(crate) const TABLE: &[&[&str]] = &[
    &[
        "block.header-row",
        "block.equal-columns",
        "block.merge-cells",
        "block.unmerge-cells",
    ],
    &[
        "block.insert-rows",
        "block.insert-rows-below",
        "block.insert-cols",
        "block.insert-cols-right",
        "block.delete-rows",
        "block.delete-cols",
    ],
];
pub(crate) const UNLINK: &str = "char.unlink";

/// On a page that cannot be edited: the user guide.
pub(crate) const READ_ONLY: &[&[&str]] = &[&["edit.copy", "edit.select-all"]];

/// The row for a verb of `table`, titled as the palette titles it.
pub(crate) fn row(table: &[Command], id: &str) -> Option<Row> {
    let command = table.iter().find(|command| command.id == id)?;
    Some(Row {
        keys: command.keys,
        ..Row::new(id, grind_core::said(command.title))
    })
}

pub(crate) fn sections(table: &[Command], ids: &[&[&str]]) -> Vec<Section> {
    ids.iter()
        .map(|ids| ids.iter().filter_map(|id| row(table, id)).collect())
        .collect()
}

/// Whether a press is the one that opens a menu, which must neither select nor drag: the right
/// button, or on a Mac Ctrl with the left.
pub(crate) fn opens(event: &MouseEvent) -> bool {
    event.button() == 2
        || (event.button() == 0
            && event.ctrl_key()
            && web_sys::window()
                .and_then(|window| window.navigator().platform().ok())
                .is_some_and(|platform| platform.starts_with("Mac")))
}

pub(crate) struct ContextMenu {
    document: Document,
    root: HtmlElement,
    /// Whether the Menu key or Shift+F10 asked: the browser's event does not say so in a way
    /// every browser agrees on.
    by_key: Cell<bool>,
}

impl ContextMenu {
    pub fn find(document: &Document) -> Result<Self, JsValue> {
        Ok(ContextMenu {
            document: document.clone(),
            root: element(document, "context-menu")?,
            by_key: Cell::new(false),
        })
    }

    pub fn close(&self) {
        self.root.set_hidden(true);
    }

    /// Open on `sections` at a point of the window, moved as far as it takes to fit.
    fn open(&self, sections: &[Section], (x, y): (f64, f64), by_key: bool) -> Result<(), JsValue> {
        self.root.set_text_content(None);
        for section in sections.iter().filter(|section| !section.is_empty()) {
            if self.root.has_child_nodes() {
                self.root
                    .append_child(&*self.document.create_element("hr")?)?;
            }
            for row in section {
                self.root.append_child(&*self.drawn(row)?)?;
            }
        }
        if !self.root.has_child_nodes() {
            return Ok(());
        }
        self.root.set_hidden(false);
        self.root.set_scroll_top(0);
        let size = self.root.get_bounding_client_rect();
        let window = |length: Result<JsValue, JsValue>| {
            length.ok().and_then(|l| l.as_f64()).unwrap_or(f64::MAX)
        };
        let (wide, tall) = web_sys::window().map_or((f64::MAX, f64::MAX), |w| {
            (window(w.inner_width()), window(w.inner_height()))
        });
        let style = self.root.style();
        let left = x.min(wide - size.width() - 4.0).max(4.0);
        let top = y.min(tall - size.height() - 4.0).max(4.0);
        style.set_property("left", &format!("{left}px"))?;
        style.set_property("top", &format!("{top}px"))?;
        // Opened by a pointer nothing is picked yet; opened by a key the first row is.
        if by_key {
            step(&self.root, Step::First);
            Ok(())
        } else {
            self.root.focus()
        }
    }

    fn drawn(&self, row: &Row) -> Result<Element, JsValue> {
        if row.id.is_empty() {
            let said = self.document.create_element("p")?;
            said.set_text_content(Some(&row.title));
            return Ok(said);
        }
        let button = self.document.create_element("button")?;
        button.set_attribute("type", "button")?;
        button.set_attribute("data-command", &row.id)?;
        match row.checked {
            None => button.set_attribute("role", "menuitem")?,
            Some(checked) => {
                button.set_attribute("role", "menuitemradio")?;
                button.set_attribute("aria-checked", if checked { "true" } else { "false" })?;
            }
        }
        let title = self.document.create_element("span")?;
        title.set_text_content(Some(&row.title));
        button.append_child(&title)?;
        if !row.keys.is_empty() {
            let keys = self.document.create_element("kbd")?;
            keys.set_text_content(Some(&grind_core::said_keys(row.keys)));
            button.append_child(&keys)?;
        }
        Ok(button)
    }
}

/// Where the arrows take the focus in a menu.
#[derive(Clone, Copy)]
pub(crate) enum Step {
    By(isize),
    First,
    Last,
}

impl Step {
    /// What a key means in an open menu, if it moves.
    pub fn of(key: &str) -> Option<Self> {
        Some(match key {
            "ArrowDown" => Step::By(1),
            "ArrowUp" => Step::By(-1),
            "Home" => Step::First,
            "End" => Step::Last,
            _ => return None,
        })
    }

    /// The row to focus of `count`, `at` being the focused one; round the ends.
    fn to(self, at: Option<usize>, count: usize) -> Option<usize> {
        let last = count.checked_sub(1)?;
        Some(match (self, at) {
            (Step::First, _) => 0,
            (Step::Last, _) => last,
            (Step::By(by), None) => {
                if by < 0 {
                    last
                } else {
                    0
                }
            }
            (Step::By(by), Some(at)) => (at.cast_signed() + by)
                .rem_euclid(count.cast_signed())
                .cast_unsigned(),
        })
    }
}

/// Move the focus among the rows of `menu` that are shown.
pub(crate) fn step(menu: &HtmlElement, step: Step) {
    let found = menu.children();
    let rows: Vec<HtmlButtonElement> = (0..found.length())
        .filter_map(|n| found.item(n)?.dyn_into().ok())
        .filter(|row: &HtmlButtonElement| !row.hidden())
        .collect();
    let focused = menu.owner_document().and_then(|d| d.active_element());
    let at = rows
        .iter()
        .position(|row| focused.as_ref() == Some(row.as_ref()));
    if let Some(row) = step.to(at, rows.len()).and_then(|next| rows.get(next)) {
        let _ = row.focus();
    }
}

impl Shell {
    /// A right click, the Menu key or Shift+F10, or a finger held down: the menu of what is
    /// there, or where there is none of ours, the browser's.
    fn context_menu(&self, event: &MouseEvent) -> Result<(), JsValue> {
        let by_key = self.menu.by_key.take();
        let Some(target) = event.target().and_then(|t| t.dyn_into::<Element>().ok()) else {
            return Ok(());
        };
        if self.menu.root.contains(Some(&target)) {
            event.prevent_default();
            return Ok(());
        }
        self.menu.close();
        if event.shift_key() && !by_key {
            return Ok(());
        }
        let found = match self.mode.get() {
            Mode::Sheet if target.closest("#summary")?.is_some() => {
                Some(sections(command::SHEET, TOTALS))
            }
            Mode::Sheet => self.sheet.context(&target, by_key)?,
            Mode::Text => self.text.context(event, &target, by_key)?,
            Mode::Welcome => None,
        };
        let Some(found) = found else {
            return Ok(());
        };
        event.prevent_default();
        let at = match (by_key, self.mode.get()) {
            (true, Mode::Sheet) => self.sheet.context_spot(),
            (true, Mode::Text) => self.text.context_spot(),
            _ => None,
        };
        let pointer = (f64::from(event.client_x()), f64::from(event.client_y()));
        self.offer(found, at.unwrap_or(pointer), by_key)
    }

    fn offer(&self, mut rows: Vec<Section>, at: (f64, f64), by_key: bool) -> Result<(), JsValue> {
        self.swatches.close();
        self.sheet.close_filter_menu();
        rows.push(vec![Row {
            keys: "Ctrl+K",
            ..Row::new(PALETTE, tr!("All commands…"))
        }]);
        self.menu.open(&rows, at, by_key)
    }

    /// The menu a right click on `arrow`'s header opens, under the arrow.
    pub(crate) fn menu_under(&self, arrow: &Element) {
        // The place is read first: selecting the header may replace the arrow.
        let at = below(arrow);
        let opened = self
            .sheet
            .context(arrow, false)
            .and_then(|found| match found {
                Some(found) => self.offer(found, at, false),
                None => Ok(()),
            });
        if let Err(error) = opened {
            web_sys::console::error_1(&error);
        }
    }
}

/// Just under an element, where a menu asked for by a key opens.
pub(crate) fn below(element: &Element) -> (f64, f64) {
    let place = element.get_bounding_client_rect();
    (place.left(), place.bottom())
}

pub(crate) fn wire(shell: &Rc<Shell>) -> Result<(), JsValue> {
    let document = &shell.dom.document;
    let asked = shell.clone();
    listen(document, "contextmenu", move |event: MouseEvent| {
        if let Err(error) = asked.context_menu(&event) {
            web_sys::console::error_1(&error);
        }
    })?;
    // Asked by a key: in the capture phase, before a pane can answer it. Some systems open the
    // menu as the key comes up, so it stays noted until a pointer presses.
    let keys = shell.clone();
    let noted = Closure::<dyn FnMut(KeyboardEvent)>::new(move |event: KeyboardEvent| {
        let key = event.key();
        keys.menu
            .by_key
            .set(key == "ContextMenu" || (key == "F10" && event.shift_key()));
    });
    document.add_event_listener_with_callback_and_bool(
        "keydown",
        noted.as_ref().unchecked_ref(),
        true,
    )?;
    noted.forget();

    let insert: HtmlButtonElement = element(document, "s-insert")?;
    keep_focus(&insert)?;
    let inserting = shell.clone();
    let under = insert.clone();
    listen(&insert, "click", move |event: MouseEvent| {
        if !inserting.menu.root.hidden() {
            return inserting.menu.close();
        }
        // A click made by Enter or Space counts none.
        let by_key = event.detail() == 0;
        let rows = sections(command::SHEET, INSERT);
        if let Err(error) = inserting.offer(rows, below(&under), by_key) {
            web_sys::console::error_1(&error);
        }
    })?;

    // A press anywhere else closes it, as does the wheel or leaving the window.
    let outside = shell.clone();
    let pressed = Closure::<dyn FnMut(Event)>::new(move |event: Event| {
        outside.menu.by_key.set(false);
        // *Insert* closes its own menu with its click.
        let inside = event
            .target()
            .and_then(|t| t.dyn_into::<Node>().ok())
            .is_some_and(|node| {
                outside.menu.root.contains(Some(&node)) || insert.contains(Some(&node))
            });
        if !inside {
            outside.menu.close();
        }
    });
    for event in ["mousedown", "pointerdown", "wheel"] {
        document.add_event_listener_with_callback_and_bool(
            event,
            pressed.as_ref().unchecked_ref(),
            true,
        )?;
    }
    pressed.forget();
    if let Some(window) = web_sys::window() {
        for event in ["blur", "resize"] {
            let left = shell.clone();
            listen(&window, event, move |_: Event| left.menu.close())?;
        }
    }

    let rows = shell.clone();
    listen(&shell.menu.root, "click", move |event: MouseEvent| {
        let Some(id) = event
            .target()
            .and_then(|t| t.dyn_into::<Element>().ok())
            .and_then(|t| t.closest("button[data-command]").ok().flatten())
            .and_then(|button| button.get_attribute("data-command"))
        else {
            return;
        };
        rows.menu.close();
        // The document has the keyboard again before the command runs, which may hand it on.
        let _ = rows.show(rows.mode.get());
        if id == PALETTE {
            rows.open_palette();
        } else {
            rows.run(&id);
        }
    })?;
    let steps = shell.clone();
    listen(&shell.menu.root, "keydown", move |event: KeyboardEvent| {
        let key = event.key();
        if let Some(to) = Step::of(&key) {
            step(&steps.menu.root, to);
        } else if matches!(key.as_str(), "Escape" | "Tab") {
            steps.menu.close();
            let _ = steps.show(steps.mode.get());
        } else {
            return;
        }
        event.prevent_default();
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_row_is_a_command_of_its_pane() {
        for (table, menus) in [
            (
                command::SHEET,
                &[CELLS, ROWS, COLS, TABS, TOTALS, INSERT][..],
            ),
            (command::TEXT, &[PAGE, PICTURE, READ_ONLY, &[&[UNLINK]]][..]),
        ] {
            for id in menus.iter().flat_map(|menu| menu.iter().copied().flatten()) {
                assert!(row(table, id).is_some(), "{id} is no command");
            }
        }
    }

    #[test]
    fn the_arrows_go_round_the_ends() {
        assert_eq!(Step::By(1).to(None, 3), Some(0));
        assert_eq!(Step::By(-1).to(None, 3), Some(2));
        assert_eq!(Step::By(1).to(Some(2), 3), Some(0));
        assert_eq!(Step::By(-1).to(Some(0), 3), Some(2));
        assert_eq!(Step::Last.to(Some(0), 3), Some(2));
        assert_eq!(Step::By(1).to(None, 0), None);
    }
}
