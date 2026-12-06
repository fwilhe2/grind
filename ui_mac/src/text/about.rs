// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The top of the inspector over a text document: what is selected, in words, and what
//! `grind_text::inspect` found in it. The emphases are the controls under it.

use grind_text::inspect::{Fact, Inspection, Subject};

use crate::tools::Heading;

/// The heading for `seen`; `paragraph` is the paragraph pop-up's name for the caret's block,
/// which knows Title and Subtitle where the inspection knows only the kind.
pub fn heading(seen: &Inspection, paragraph: Option<&str>) -> Heading {
    let title = match seen.subject {
        Subject::Caret => "Insertion Point",
        Subject::Text => "Selected Text",
        Subject::Picture => "Picture",
    };
    let mut facts = Vec::new();
    for fact in &seen.facts {
        match fact {
            Fact::Kind(_) => {
                if let Some(name) = paragraph {
                    facts.push(("Paragraph", name.to_owned()));
                }
            }
            Fact::Counted { words, characters } => {
                facts.push(("Words", words.to_string()));
                facts.push(("Characters", characters.to_string()));
            }
            Fact::Blocks(n) => facts.push(("Paragraphs", n.to_string())),
            Fact::InTable { row, column } => facts.push((
                "Table Cell",
                format!("Row {}, Column {}", row + 1, column + 1),
            )),
            Fact::Link(href) => facts.push(("Link", href.clone())),
            Fact::Description(text) => facts.push(("Description", text.clone())),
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
        heading(
            &grind_text::inspect::at(&app, from, to).unwrap(),
            Some("Body"),
        )
    }

    #[test]
    fn a_span_is_counted_under_its_paragraph() {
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
            [
                ("Paragraph", "Body".to_owned()),
                ("Words", "2".to_owned()),
                ("Characters", "9".to_owned()),
            ]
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
