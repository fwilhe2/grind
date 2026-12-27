// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the Details pane says over text (`doc/native-chrome.md` §4.1): `grind_text::inspect`'s
//! answer as `crate::details`'s rows.

use grind_core::tr;
use grind_text::inspect::{Fact, Inspection, State, Subject};
use grind_text::markdown::Emphasis;
use grind_text::model::BlockKind;

use crate::details::Row;

/// The pane for `seen`.
pub fn rows(seen: &Inspection) -> Vec<Row> {
    let title = match seen.subject {
        Subject::Caret => tr!("Insertion point"),
        Subject::Text => tr!("Selected text"),
        Subject::Picture => tr!("Picture"),
    };
    let mut out = vec![Row::Title(title.to_owned())];
    let mut facts = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Kind(kind) => facts.push(Row::Field(tr!("Paragraph"), kind_name(kind))),
            Fact::Counted { words, characters } => {
                facts.push(Row::Field(tr!("Words"), words.to_string()));
                facts.push(Row::Field(tr!("Characters"), characters.to_string()));
            }
            Fact::Blocks(n) => facts.push(Row::Field(tr!("Paragraphs"), n.to_string())),
            Fact::InTable { row, column } => facts.push(Row::Field(
                tr!("Table cell"),
                tr!(
                    "Row {row}, column {column}",
                    row = row + 1,
                    column = column + 1
                ),
            )),
            Fact::Link(href) => facts.push(Row::Field(tr!("Link"), href.clone())),
            Fact::Description(text) => facts.push(Row::Field(tr!("Description"), text.clone())),
        }
    }
    out.push(Row::Section(tr!("Contents")));
    out.extend(facts);
    if !seen.properties.is_empty() {
        out.push(Row::Section(tr!("Formatting")));
        for (emphasis, state) in &seen.properties {
            let value = match state {
                State::On => tr!("Yes"),
                State::Off => tr!("No"),
                State::Mixed => tr!("Some text"),
            };
            out.push(Row::Field(emphasis_name(*emphasis), value.to_owned()));
        }
    }
    out
}

fn kind_name(kind: &BlockKind) -> String {
    match kind {
        BlockKind::Paragraph => tr!("Body text").to_owned(),
        BlockKind::Heading { level } => tr!("Heading {level}", level = level),
        BlockKind::ListItem { numbered, .. } => BlockKind::item_name(1, *numbered),
    }
}

/// An emphasis by the Format menu's name for it.
fn emphasis_name(emphasis: Emphasis) -> &'static str {
    match emphasis {
        Emphasis::Bold => tr!("Bold"),
        Emphasis::Italic => tr!("Italic"),
        Emphasis::Underline => tr!("Underline"),
        Emphasis::Strike => tr!("Strikethrough"),
        Emphasis::Code => tr!("Code"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_text::{App, Caret};

    #[test]
    fn a_span_is_counted_and_its_emphases_listed() {
        let app = App::new();
        app.set_text(0, "Some words here.").unwrap();
        let seen = grind_text::inspect::at(
            &app,
            Caret {
                block: 0,
                offset: 0,
            },
            Caret {
                block: 0,
                offset: 10,
            },
        )
        .unwrap();
        let rows = rows(&seen);
        assert_eq!(rows[0], Row::Title("Selected text".into()));
        assert!(rows.contains(&Row::Field("Paragraph", "Body text".into())));
        assert!(rows.contains(&Row::Field("Words", "2".into())));
        assert!(rows.contains(&Row::Field("Bold", "No".into())));
    }
}
