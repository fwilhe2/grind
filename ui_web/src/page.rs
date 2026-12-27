// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `index.html`'s own words in the person's language: the page is written in English, and every
//! text and label of it is looked up once, as the page starts (`doc/translation.md`).

use grind_core::{said, tr};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{Document, Element, Node};

/// The attributes a person reads or is read.
const READ: [&str; 4] = ["title", "aria-label", "placeholder", "label"];

/// Say the page in the language the settings name, or the browser's.
pub(crate) fn speak(document: &Document) -> Result<(), JsValue> {
    let settings = crate::settings::load();
    let language = settings.value("language").unwrap_or_default();
    if !grind_open::speak(Some(language)) {
        return Ok(());
    }
    if let Some(root) = document.document_element() {
        root.set_attribute("lang", language)?;
    }
    // Its inline script has put a document's name in this one.
    if let Some(opening) = document.get_element_by_id("opening") {
        let text = opening.text_content().unwrap_or_default();
        let name = text
            .strip_prefix("Opening ")
            .and_then(|t| t.strip_suffix('…'));
        if let Some(name) = name {
            opening.set_text_content(Some(&tr!("Opening {name}…", name = name)));
        }
    }
    document.body().map_or(Ok(()), |body| translate(&body))
}

fn translate(node: &Node) -> Result<(), JsValue> {
    if let Some(element) = node.dyn_ref::<Element>() {
        for name in READ {
            if let Some(english) = element.get_attribute(name) {
                element.set_attribute(name, said(&english))?;
            }
        }
    }
    let mut next = node.first_child();
    while let Some(child) = next {
        next = child.next_sibling();
        if child.node_type() == Node::TEXT_NODE {
            let text = child.node_value().unwrap_or_default();
            if let Some(words) = in_place(&text) {
                child.set_node_value(Some(&words));
            }
        } else {
            translate(&child)?;
        }
    }
    Ok(())
}

/// `text` translated, its line breaks being only how the file is written; `None` for one that
/// nobody has translated.
fn in_place(text: &str) -> Option<String> {
    let english = text.split_whitespace().collect::<Vec<_>>().join(" ");
    let words = said(&english);
    let space = |blank: bool| if blank { " " } else { "" };
    (words != english).then(|| {
        format!(
            "{}{words}{}",
            space(text.starts_with(char::is_whitespace)),
            space(text.ends_with(char::is_whitespace))
        )
    })
}
