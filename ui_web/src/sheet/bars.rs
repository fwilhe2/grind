// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The data bars of the selected cells, in a popover beside them: the colours as small bars, the
//! rest behind *More options*. Every choice is made in the document at once, so the cells are the
//! preview; which cells they are is [`BarChoice`]'s to say.

use std::cell::RefCell;
use std::rc::Rc;

use grind_core::{said, tr};
use grind_sheet::{App, BarAxis, BarChoice, BarEnd, BarSide, DataBar};
use wasm_bindgen::prelude::*;
use web_sys::{
    Document, Element, Event, HtmlButtonElement, HtmlElement, HtmlInputElement, HtmlSelectElement,
    KeyboardEvent,
};

use super::{Ui, bar_css};
use crate::{element, ink, listen};

/// The list and the field of each end of the bars.
const ENDS: [(BarSide, &str, &str); 2] = [
    (BarSide::Shortest, "bars-from", "bars-from-value"),
    (BarSide::Longest, "bars-to", "bars-to-value"),
];

pub(super) struct BarsMenu {
    document: Document,
    root: HtmlElement,
    open: RefCell<Option<BarChoice>>,
}

impl BarsMenu {
    pub(super) fn find(document: &Document) -> Result<Self, JsValue> {
        Ok(BarsMenu {
            document: document.clone(),
            root: element(document, "bars-menu")?,
            open: RefCell::new(None),
        })
    }

    pub(super) fn is_open(&self) -> bool {
        !self.root.hidden()
    }

    pub(super) fn close(&self) {
        self.root.set_hidden(true);
        self.open.take();
    }

    /// Offer the bars of `choice` beside the selected cells.
    pub(super) fn open(&self, choice: BarChoice) -> Result<(), JsValue> {
        self.show(choice)?;
        self.root.set_hidden(false);
        self.place()?;
        let colors: Element = element(&self.document, "bars-colors")?;
        let pressed = colors.query_selector("[aria-pressed=true]")?;
        let first = pressed.or_else(|| colors.first_element_child());
        if let Some(first) = first.and_then(|first| first.dyn_into::<HtmlElement>().ok()) {
            first.focus()?;
        }
        Ok(())
    }

    /// To the right of the selection, or as near as the window has room.
    fn place(&self) -> Result<(), JsValue> {
        let window = web_sys::window().ok_or("no window")?;
        let size = |side: Result<JsValue, JsValue>| side.ok()?.as_f64();
        let wide = size(window.inner_width()).unwrap_or(0.0);
        let tall = size(window.inner_height()).unwrap_or(0.0);
        let (mut right, mut top) = (0.0_f64, tall);
        for class in ["active", "selected"] {
            let cells = self.document.get_elements_by_class_name(class);
            for cell in (0..cells.length()).filter_map(|at| cells.item(at)) {
                if cell.class_list().contains("cell") {
                    let at = cell.get_bounding_client_rect();
                    (right, top) = (right.max(at.right()), top.min(at.top()));
                }
            }
        }
        let own = self.root.get_bounding_client_rect();
        let left = (right + 8.0).min(wide - own.width() - 8.0).max(8.0);
        let top = top.min(tall - own.height() - 8.0).max(8.0);
        let style = self.root.style();
        style.set_property("left", &format!("{left}px"))?;
        style.set_property("top", &format!("{top}px"))
    }

    fn input(&self, id: &str) -> Result<HtmlInputElement, JsValue> {
        element(&self.document, id)
    }

    fn list(&self, id: &str) -> Result<HtmlSelectElement, JsValue> {
        element(&self.document, id)
    }

    fn hide(&self, id: &str, hidden: bool) -> Result<(), JsValue> {
        element::<HtmlElement>(&self.document, id)?.set_hidden(hidden);
        Ok(())
    }

    fn refuse(&self, why: Option<&str>) -> Result<(), JsValue> {
        let wrong: HtmlElement = element(&self.document, "bars-wrong")?;
        wrong.set_text_content(why);
        wrong.set_hidden(why.is_none());
        Ok(())
    }

    /// Fill the lists once: what they offer never changes.
    fn fill(&self) -> Result<(), JsValue> {
        let axes = BarAxis::ALL.map(BarAxis::label);
        self.options("bars-axis", &axes)?;
        for (which, list, _) in ENDS {
            self.options(list, &BarEnd::kinds(which))?;
        }
        Ok(())
    }

    fn options(&self, id: &str, labels: &[&str]) -> Result<(), JsValue> {
        let list = self.list(id)?;
        for (at, label) in labels.iter().enumerate() {
            let option = self.document.create_element("option")?;
            option.set_attribute("value", &at.to_string())?;
            option.set_text_content(Some(label));
            list.append_child(&option)?;
        }
        Ok(())
    }

    fn colors(&self, choice: &BarChoice) -> Result<(), JsValue> {
        let colors: Element = element(&self.document, "bars-colors")?;
        let dark = ink::page_is_dark();
        for (at, (name, color, _)) in DataBar::COLORS.into_iter().enumerate() {
            let tile = if let Some(tile) = colors.children().item(at as u32) {
                tile
            } else {
                let tile = self.document.create_element("button")?;
                tile.set_attribute("type", "button")?;
                tile.set_attribute("data-color", color)?;
                tile.set_attribute("title", said(name))?;
                tile.set_attribute("aria-label", said(name))?;
                colors.append_child(&tile)?;
                tile
            };
            let pressed = choice.there && choice.look.color == color;
            tile.set_attribute("aria-pressed", if pressed { "true" } else { "false" })?;
            tile.set_text_content(None);
            for bar in choice.look.sample(color) {
                let row = self.document.create_element("i")?;
                row.set_attribute("style", &bar_css(&bar, None, dark))?;
                tile.append_child(&row)?;
            }
        }
        Ok(())
    }

    fn show(&self, choice: BarChoice) -> Result<(), JsValue> {
        let look = &choice.look;
        self.refuse(None)?;
        self.colors(&choice)?;
        let cells: HtmlElement = element(&self.document, "bars-cells")?;
        let text = if choice.numbers {
            choice.cells.clone()
        } else {
            tr!("{cells}: no numbers yet", cells = choice.cells)
        };
        cells.set_text_content(Some(&text));
        cells.set_title(&choice.cells);
        self.input("bars-custom")?.set_value(&look.color);
        let negative = look.negative.as_ref().unwrap_or(&look.color);
        self.input("bars-negative")?.set_value(negative);
        self.input("bars-gradient")?.set_checked(look.gradient);
        self.input("bars-number")?.set_checked(look.show_value);
        self.input("bars-together")?.set_checked(choice.together);
        self.hide("bars-together-row", choice.columns < 2)?;
        let axis = BarAxis::ALL.iter().position(|axis| *axis == look.axis);
        self.list("bars-axis")?
            .set_selected_index(axis.unwrap_or(0) as i32);
        for ((_, list, field), end) in ENDS.into_iter().zip([&look.ends.0, &look.ends.1]) {
            self.list(list)?.set_selected_index(end.kind() as i32);
            self.input(field)?.set_value(&end.value());
            self.hide(field, end.value().is_empty())?;
        }
        self.hide("bars-lengths", look.axis != BarAxis::None)?;
        for (id, length) in [
            ("bars-short", look.lengths.0),
            ("bars-long", look.lengths.1),
        ] {
            self.input(id)?.set_value(&length.to_string());
        }
        self.input("bars-range")?.set_value(&choice.cells);
        element::<HtmlButtonElement>(&self.document, "bars-remove")?.set_disabled(!choice.there);
        *self.open.borrow_mut() = Some(choice);
        Ok(())
    }

    /// Do `act`, and show what the document has then, or why not.
    fn apply(
        &self,
        app: &App,
        act: impl FnOnce(&BarChoice) -> grind_sheet::Result<()>,
    ) -> Result<(), JsValue> {
        let done = match self.open.borrow().as_ref() {
            Some(choice) => act(choice).and_then(|()| choice.again(app)),
            None => return Ok(()),
        };
        match done {
            Ok(choice) => self.show(choice),
            Err(why) => self.refuse(Some(&why.to_string())),
        }
    }

    /// What was used, and what it says now.
    fn used(&self, app: &App, id: &str) -> Result<(), JsValue> {
        let change = |change: &dyn Fn(&mut DataBar)| self.apply(app, |c| c.change(app, change));
        let checked = || Ok::<_, JsValue>(self.input(id)?.checked());
        let value = || Ok::<_, JsValue>(self.input(id)?.value());
        match id {
            "bars-custom" => {
                let color = value()?;
                change(&|bar| bar.set_color(color.clone()))
            }
            "bars-negative" => {
                let color = value()?;
                change(&|bar| bar.negative = Some(color.clone()))
            }
            "bars-gradient" => {
                let on = checked()?;
                change(&|bar| bar.gradient = on)
            }
            "bars-number" => {
                let on = checked()?;
                change(&|bar| bar.show_value = on)
            }
            "bars-together" => {
                let on = checked()?;
                self.apply(app, |choice| choice.together(app, on))
            }
            "bars-axis" => {
                let at = self.list(id)?.selected_index() as usize;
                let axis = BarAxis::ALL.get(at).copied().unwrap_or(BarAxis::Automatic);
                change(&|bar| bar.axis = axis)
            }
            "bars-short" | "bars-long" => {
                let length = value()?.trim().parse().unwrap_or(f64::NAN);
                change(&|bar| {
                    if id == "bars-short" {
                        bar.lengths.0 = length;
                    } else {
                        bar.lengths.1 = length;
                    }
                })
            }
            "bars-range" => {
                let cells = value()?;
                self.apply(app, |choice| choice.over(app, &cells))
            }
            _ => self.end_used(app, id),
        }
    }

    fn end_used(&self, app: &App, id: &str) -> Result<(), JsValue> {
        let Some((which, list, field)) = (ENDS.into_iter()).find(|(_, l, f)| *l == id || *f == id)
        else {
            return Ok(());
        };
        let kind = self.list(list)?.selected_index() as usize;
        let end = if id == list {
            let Some(end) = BarEnd::first(kind, which) else {
                // A formula is there once it is typed.
                self.hide(field, false)?;
                self.input(field)?.set_value("=");
                return self.input(field)?.focus();
            };
            Ok(end)
        } else {
            BarEnd::typed(kind, &self.input(field)?.value(), which)
        };
        match end {
            Ok(end) => self.apply(app, |choice| {
                choice.change(app, |bar| match which {
                    BarSide::Shortest => bar.ends.0 = end.clone(),
                    BarSide::Longest => bar.ends.1 = end.clone(),
                })
            }),
            Err(why) => self.refuse(Some(&why.to_string())),
        }
    }
}

pub(super) fn wire(ui: &Rc<Ui>) -> Result<(), JsValue> {
    ui.bars.fill()?;
    let report = |done: Result<(), JsValue>| {
        if let Err(error) = done {
            web_sys::console::error_1(&error);
        }
    };
    let used = ui.clone();
    listen(&ui.bars.root, "change", move |event: Event| {
        if let Some(target) = (event.target()).and_then(|at| at.dyn_into::<Element>().ok()) {
            report(used.bars.used(&used.app, &target.id()));
            used.request_repaint();
        }
    })?;
    let clicked = ui.clone();
    listen(&ui.bars.root, "click", move |event: Event| {
        let button = (event.target())
            .and_then(|at| at.dyn_into::<Element>().ok())
            .and_then(|at| at.closest("button").ok()?);
        let Some(button) = button else { return };
        let (bars, app) = (&clicked.bars, &clicked.app);
        if let Some(color) = button.get_attribute("data-color") {
            let color = |bar: &mut DataBar| bar.set_color(color.clone());
            report(bars.apply(app, |choice| choice.change(app, color)));
        } else {
            report(bars.apply(app, |choice| choice.remove(app)));
            bars.close();
            report(clicked.dom.focus_grid());
        }
        clicked.request_repaint();
    })?;
    let keys = ui.clone();
    listen(&ui.bars.root, "keydown", move |event: KeyboardEvent| {
        event.stop_propagation();
        if event.key() == "Escape" {
            event.prevent_default();
            keys.bars.close();
            report(keys.dom.focus_grid());
        }
    })?;
    // Opened, the options need more room than was left below.
    let more = ui.clone();
    let details: Element = element(&ui.bars.document, "bars-more")?;
    listen(&details, "toggle", move |_: Event| {
        if more.bars.is_open() {
            report(more.bars.place());
        }
    })
}
