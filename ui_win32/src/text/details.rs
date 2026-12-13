// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the Details pane says over text (`doc/native-chrome.md` §4.1): `grind_text::inspect`'s
//! answer as `crate::details`'s rows.

use grind_text::inspect::{Fact, Inspection, State, Subject};
use grind_text::markdown::Emphasis;
use grind_text::model::BlockKind;

use crate::details::Row;

/// The pane for `seen`.
pub fn rows(seen: &Inspection) -> Vec<Row> {
    let title = match seen.subject {
        Subject::Caret => "Insertion point",
        Subject::Text => "Selected text",
        Subject::Picture => "Picture",
    };
    let mut out = vec![Row::Title(title.to_owned())];
    let mut facts = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Kind(kind) => facts.push(Row::Field("Paragraph", kind_name(kind))),
            Fact::Counted { words, characters } => {
                facts.push(Row::Field("Words", words.to_string()));
                facts.push(Row::Field("Characters", characters.to_string()));
            }
            Fact::Blocks(n) => facts.push(Row::Field("Paragraphs", n.to_string())),
            Fact::InTable { row, column } => facts.push(Row::Field(
                "Table cell",
                format!("Row {}, column {}", row + 1, column + 1),
            )),
            Fact::Link(href) => facts.push(Row::Field("Link", href.clone())),
            Fact::Description(text) => facts.push(Row::Field("Description", text.clone())),
        }
    }
    out.push(Row::Section("Contents"));
    out.extend(facts);
    if !seen.properties.is_empty() {
        out.push(Row::Section("Formatting"));
        for (emphasis, state) in &seen.properties {
            let value = match state {
                State::On => "Yes",
                State::Off => "No",
                State::Mixed => "Some text",
            };
            out.push(Row::Field(emphasis_name(*emphasis), value.to_owned()));
        }
    }
    out
}

fn kind_name(kind: &BlockKind) -> String {
    match kind {
        BlockKind::Paragraph => "Body text".to_owned(),
        BlockKind::Heading { level } => format!("Heading {level}"),
        BlockKind::ListItem { numbered, .. } => BlockKind::item_name(1, *numbered),
    }
}

/// An emphasis by the Format menu's name for it.
fn emphasis_name(emphasis: Emphasis) -> &'static str {
    match emphasis {
        Emphasis::Bold => "Bold",
        Emphasis::Italic => "Italic",
        Emphasis::Underline => "Underline",
        Emphasis::Strike => "Strikethrough",
        Emphasis::Code => "Code",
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
