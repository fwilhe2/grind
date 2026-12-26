// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The utility pane (`doc/native-chrome.md` §4.3), as the spreadsheet window has it: trailing,
//! overlaying the page when the window is narrow, off at first. It says what is selected and what
//! `grind_text::inspect` found in it, as boxed lists.

use grind_core::tr;
use std::cell::RefCell;

use adw::prelude::*;
use grind_text::inspect::{Fact, Inspection, State, Subject};
use grind_text::markdown::Emphasis;
use grind_text::{App, Caret};
use libadwaita as adw;
use libadwaita::gtk;

/// The pane's words for one inspection: a title, then a group's title and its rows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Words {
    pub title: &'static str,
    pub groups: Vec<(&'static str, Vec<(&'static str, String)>)>,
}

/// The words for `seen`.
pub fn words(seen: &Inspection) -> Words {
    let title = match seen.subject {
        Subject::Caret => tr!("Insertion Point"),
        Subject::Text => tr!("Selected Text"),
        Subject::Picture => tr!("Picture"),
    };
    let mut contents = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Kind(kind) => contents.push((tr!("Paragraph"), crate::describe_kind(kind, None))),
            Fact::Counted { words, characters } => {
                contents.push((tr!("Words"), words.to_string()));
                contents.push((tr!("Characters"), characters.to_string()));
            }
            Fact::Blocks(n) => contents.push((tr!("Paragraphs"), n.to_string())),
            Fact::InTable { row, column } => contents.push((
                tr!("Table Cell"),
                tr!(
                    "Row {row}, column {column}",
                    row = row + 1,
                    column = column + 1
                ),
            )),
            Fact::Link(href) => contents.push((tr!("Link"), href.clone())),
            Fact::Description(text) => contents.push((tr!("Description"), text.clone())),
        }
    }
    let formatting: Vec<(&'static str, String)> = seen
        .properties
        .iter()
        .map(|(emphasis, state)| {
            let value = match state {
                State::On => tr!("On"),
                State::Off => tr!("Off"),
                State::Mixed => tr!("Some Text"),
            };
            (emphasis_name(*emphasis), value.to_owned())
        })
        .collect();
    let mut groups = Vec::new();
    if !contents.is_empty() {
        groups.push((tr!("Contents"), contents));
    }
    if !formatting.is_empty() {
        groups.push((tr!("Formatting"), formatting));
    }
    Words { title, groups }
}

/// An emphasis by the format bar's tooltip for it.
fn emphasis_name(emphasis: Emphasis) -> &'static str {
    match emphasis {
        Emphasis::Bold => tr!("Bold"),
        Emphasis::Italic => tr!("Italic"),
        Emphasis::Underline => tr!("Underline"),
        Emphasis::Strike => tr!("Strikethrough"),
        Emphasis::Code => tr!("Code"),
    }
}

/// The pane's widgets.
pub struct Utility {
    pub widget: gtk::ScrolledWindow,
    page: adw::PreferencesPage,
    groups: RefCell<Vec<adw::PreferencesGroup>>,
}

impl Utility {
    pub fn new() -> Self {
        let page = adw::PreferencesPage::new();
        let widget = gtk::ScrolledWindow::builder()
            .hscrollbar_policy(gtk::PolicyType::Never)
            .width_request(280)
            .child(&page)
            .build();
        Self {
            widget,
            page,
            groups: RefCell::new(Vec::new()),
        }
    }

    /// Say what the span from `from` to `to` is; equal carets are the insertion point.
    pub fn show(&self, app: &App, from: Caret, to: Caret) {
        let Ok(seen) = grind_text::inspect::at(app, from, to) else {
            return;
        };
        let said = words(&seen);
        for group in self.groups.borrow_mut().drain(..) {
            self.page.remove(&group);
        }
        let mut made = Vec::new();
        let heading = adw::PreferencesGroup::builder().title(said.title).build();
        self.page.add(&heading);
        made.push(heading);
        for (title, rows) in said.groups {
            let group = adw::PreferencesGroup::builder().title(title).build();
            for (label, value) in rows {
                let row = adw::ActionRow::builder()
                    .title(label)
                    .subtitle(&value)
                    .subtitle_selectable(true)
                    .build();
                row.add_css_class("property");
                group.add(&row);
            }
            self.page.add(&group);
            made.push(group);
        }
        *self.groups.borrow_mut() = made;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn said(markdown: &str, from: Caret, to: Caret) -> Words {
        let app = App::new();
        app.import_markdown(0, markdown, &grind_text::commonmark::nowhere)
            .unwrap();
        words(&grind_text::inspect::at(&app, from, to).unwrap())
    }

    #[test]
    fn a_span_is_counted_and_half_bold_is_some_text() {
        let from = Caret {
            block: 1,
            offset: 0,
        };
        let to = Caret {
            block: 1,
            offset: 9,
        };
        let words = said("# Title\n\nSome **bold** words.\n", from, to);
        assert_eq!(words.title, "Selected Text");
        let (title, contents) = &words.groups[0];
        assert_eq!(*title, "Contents");
        assert!(contents.contains(&("Paragraph", "Paragraph".into())));
        assert!(contents.contains(&("Words", "2".into())));
        assert!(words.groups[1].1.contains(&("Bold", "Some Text".into())));
    }

    #[test]
    fn a_caret_names_its_paragraph_and_its_link() {
        let at = Caret {
            block: 0,
            offset: 6,
        };
        let words = said("See [the guide](https://example.org/guide) now.\n", at, at);
        assert_eq!(words.title, "Insertion Point");
        assert!(
            words.groups[0]
                .1
                .contains(&("Link", "https://example.org/guide".into()))
        );
    }
}
