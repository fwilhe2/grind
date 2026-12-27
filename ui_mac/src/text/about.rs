// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The top of the inspector over a text document: what is selected, in words, and what
//! `grind_text::inspect` found in it. The paragraph and the emphases are the controls under it.

use grind_core::tr;
use grind_text::inspect::{Fact, Inspection, Subject};

use crate::tools::Heading;

/// The heading for `seen`.
pub fn heading(seen: &Inspection) -> Heading {
    let title = match seen.subject {
        Subject::Caret => tr!("Insertion Point"),
        Subject::Text => tr!("Selected Text"),
        Subject::Picture => tr!("Picture"),
    };
    let mut facts = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Kind(_) => {}
            Fact::Counted { words, characters } => {
                facts.push((tr!("Words"), words.to_string()));
                facts.push((tr!("Characters"), characters.to_string()));
            }
            Fact::Blocks(n) => facts.push((tr!("Paragraphs"), n.to_string())),
            Fact::InTable { row, column } => facts.push((
                tr!("Table Cell"),
                tr!(
                    "Row {row}, column {column}",
                    row = row + 1,
                    column = column + 1
                ),
            )),
            Fact::Link(href) => facts.push((tr!("Link"), href.clone())),
            Fact::Description(text) => facts.push((tr!("Description"), text.clone())),
        }
    }
    Heading {
        title: title.to_owned(),
        facts,
        formatted: seen.subject != Subject::Picture,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use grind_text::{App, Caret};

    fn about(markdown: &str, from: Caret, to: Caret) -> Heading {
        let app = App::new();
        app.import_markdown(0, markdown, &grind_text::commonmark::nowhere)
            .unwrap();
        heading(&grind_text::inspect::at(&app, from, to).unwrap())
    }

    #[test]
    fn a_span_is_counted() {
        let from = Caret {
            block: 1,
            offset: 0,
        };
        let to = Caret {
            block: 1,
            offset: 9,
        };
        let seen = about("# Title\n\nSome **bold** words.\n", from, to);
        assert_eq!(seen.title, "Selected Text");
        assert_eq!(
            seen.facts,
            [("Words", "2".to_owned()), ("Characters", "9".to_owned()),]
        );
        assert!(seen.formatted);
    }

    #[test]
    fn a_caret_on_a_link_names_it() {
        let at = Caret {
            block: 0,
            offset: 6,
        };
        let seen = about("See [the guide](https://example.org/guide) now.\n", at, at);
        assert_eq!(seen.title, "Insertion Point");
        assert!(
            seen.facts
                .contains(&("Link", "https://example.org/guide".to_owned()))
        );
    }
}
