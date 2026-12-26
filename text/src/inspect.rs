// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a selection is, as data (`doc/native-chrome.md`): its subject, facts about it, the
//! emphases it has, wholly or in part, and the verbs that apply to it. Every shell reads it and
//! picks its own words and its own surface.

use crate::markdown::Emphasis;
use crate::model::{BlockKind, Run};
use crate::{App, Caret, Error, Result, loc};
use grind_core::tr;

/// What is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Subject {
    /// Nothing: a caret between two characters.
    Caret,
    /// A span of text, within one block or across several.
    Text,
    /// Exactly one picture.
    Picture,
}

/// Something true of the selection, worth saying without being asked.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fact {
    /// The kind of the block the selection starts in.
    Kind(BlockKind),
    /// How many words and characters the selection holds — for [`Subject::Text`] only.
    Counted { words: usize, characters: usize },
    /// How many blocks it spans, when more than one.
    Blocks(usize),
    /// The cell of a table it is in: 0-based row and column.
    InTable { row: u32, column: u32 },
    /// The link it is on, by its target.
    Link(String),
    /// A picture's description, as read aloud.
    Description(String),
}

/// Whether a property holds over the selection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    On,
    Off,
    /// On some of it, off the rest.
    Mixed,
}

/// Something that can be done to the selection. A verb that needs no selection (Insert Table)
/// is offered at a caret only; a shell may also put it in a document-wide menu.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Verb {
    Cut,
    Copy,
    Paste,
    ClearFormatting,
    Link,
    EditLink,
    RemoveLink,
    InsertTable,
    InsertPicture,
    InsertBookmark,
    DescribePicture,
}

/// The whole answer.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Inspection {
    pub subject: Subject,
    pub facts: Vec<Fact>,
    /// Each emphasis, in `Emphasis::ALL`'s order: over a caret, what the next character takes.
    pub properties: Vec<(Emphasis, State)>,
    pub verbs: Vec<Verb>,
}

const EMPHASES: [Emphasis; 5] = [
    Emphasis::Bold,
    Emphasis::Italic,
    Emphasis::Underline,
    Emphasis::Strike,
    Emphasis::Code,
];

/// Inspect the span from `from` to `to`; equal carets are a caret.
pub fn at(app: &App, from: Caret, to: Caret) -> Result<Inspection> {
    if to < from {
        return Err(Error::Refused(tr!("that range runs backwards").to_owned()));
    }
    let counted = app.counts_between(from, to);
    let state = app.state.read().unwrap();
    let block = |index| {
        state
            .doc
            .block(index)
            .ok_or_else(|| Error::Refused(tr!("no block {address}", address = loc::format(index))))
    };
    let first = block(from.block)?;
    block(to.block)?;
    let picture = (from.block == to.block && to.offset == from.offset + 1)
        .then(|| run_at(&first.runs, from.offset))
        .flatten()
        .and_then(|run| match run {
            Run::Image {
                title, description, ..
            } => Some(
                title
                    .clone()
                    .or_else(|| description.clone())
                    .unwrap_or_default(),
            ),
            _ => None,
        });
    let subject = match (&picture, from == to) {
        (Some(_), _) => Subject::Picture,
        (None, true) => Subject::Caret,
        (None, false) => Subject::Text,
    };

    let mut facts = vec![Fact::Kind(first.kind.clone())];
    if subject == Subject::Text {
        facts.push(Fact::Counted {
            words: counted.words,
            characters: counted.characters,
        });
    }
    if to.block > from.block {
        facts.push(Fact::Blocks(to.block - from.block + 1));
    }
    if let Some(cell) = &first.cell {
        facts.push(Fact::InTable {
            row: cell.row,
            column: cell.column,
        });
    }
    let link = (from.block == to.block)
        .then(|| link_over(&first.runs, from.offset, to.offset))
        .flatten();
    if let Some(href) = &link {
        facts.push(Fact::Link(href.clone()));
    }
    if let Some(alt) = picture.as_ref().filter(|alt| !alt.is_empty()) {
        facts.push(Fact::Description(alt.clone()));
    }

    let mut styles = Vec::new();
    for index in from.block..=to.block {
        let block = block(index)?;
        let start = if index == from.block { from.offset } else { 0 };
        let end = if index == to.block {
            to.offset
        } else {
            block.len()
        };
        styles.extend(crate::spanned(block, start, end));
    }
    let properties = if subject == Subject::Picture {
        Vec::new()
    } else {
        EMPHASES
            .into_iter()
            .map(|emphasis| {
                let on = styles
                    .iter()
                    .filter(|style| crate::format::has(style, emphasis))
                    .count();
                let state = match on {
                    0 => State::Off,
                    on if on == styles.len() => State::On,
                    _ => State::Mixed,
                };
                (emphasis, state)
            })
            .collect()
    };

    let verbs = match subject {
        Subject::Caret => {
            let mut verbs = vec![Verb::Paste];
            if link.is_some() {
                verbs.extend([Verb::EditLink, Verb::RemoveLink]);
            }
            verbs.extend([Verb::InsertTable, Verb::InsertPicture, Verb::InsertBookmark]);
            verbs
        }
        Subject::Text => {
            let mut verbs = vec![Verb::Cut, Verb::Copy, Verb::Paste, Verb::ClearFormatting];
            if link.is_some() {
                verbs.extend([Verb::EditLink, Verb::RemoveLink]);
            } else {
                verbs.push(Verb::Link);
            }
            verbs
        }
        Subject::Picture => vec![Verb::Cut, Verb::Copy, Verb::DescribePicture],
    };
    Ok(Inspection {
        subject,
        facts,
        properties,
        verbs,
    })
}

/// The run holding the character at `offset`.
fn run_at(runs: &[Run], offset: usize) -> Option<&Run> {
    let mut at = 0;
    runs.iter().find(|run| {
        let len = run.len();
        let here = at <= offset && offset < at + len;
        at += len;
        here
    })
}

/// The link every character from `start` to `end` is in; over an empty span, the one the
/// character to its left, else to its right, is in — as `App::link_at` decides.
fn link_over(runs: &[Run], start: usize, end: usize) -> Option<String> {
    let href = |run: &Run| match run {
        Run::Text { href, .. } => href.clone(),
        _ => None,
    };
    if start == end {
        return start
            .checked_sub(1)
            .and_then(|left| run_at(runs, left))
            .and_then(href)
            .or_else(|| run_at(runs, start).and_then(href));
    }
    let mut found: Option<String> = None;
    for offset in start..end {
        let here = run_at(runs, offset).and_then(href)?;
        if found.as_ref().is_some_and(|seen| *seen != here) {
            return None;
        }
        found = Some(here);
    }
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(markdown: &str) -> App {
        let app = App::new();
        app.import_markdown(0, markdown, &crate::commonmark::nowhere)
            .unwrap();
        app
    }

    fn caret(block: usize, offset: usize) -> Caret {
        Caret { block, offset }
    }

    #[test]
    fn a_caret_offers_what_can_be_put_there() {
        let app = doc("# Title\n\nSome **bold** words.\n");
        let seen = at(&app, caret(1, 2), caret(1, 2)).unwrap();
        assert_eq!(seen.subject, Subject::Caret);
        assert_eq!(seen.facts, [Fact::Kind(BlockKind::Paragraph)]);
        assert!(seen.verbs.contains(&Verb::InsertTable));
        assert!(!seen.verbs.contains(&Verb::Cut));
        assert!(seen.properties.contains(&(Emphasis::Bold, State::Off)));
    }

    #[test]
    fn a_span_is_counted_and_half_bold_is_mixed() {
        let app = doc("# Title\n\nSome **bold** words.\n");
        let seen = at(&app, caret(1, 0), caret(1, 9)).unwrap();
        assert_eq!(seen.subject, Subject::Text);
        assert!(seen.facts.contains(&Fact::Counted {
            words: 2,
            characters: 9
        }));
        assert!(seen.properties.contains(&(Emphasis::Bold, State::Mixed)));
        assert!(seen.properties.contains(&(Emphasis::Italic, State::Off)));
        let bold = at(&app, caret(1, 5), caret(1, 9)).unwrap();
        assert!(bold.properties.contains(&(Emphasis::Bold, State::On)));
        assert!(bold.verbs.contains(&Verb::Link));
    }

    #[test]
    fn a_span_across_blocks_says_how_many_and_starts_with_the_first_kind() {
        let app = doc("# Title\n\nSome words.\n");
        let seen = at(&app, caret(0, 2), caret(1, 4)).unwrap();
        assert_eq!(seen.facts[0], Fact::Kind(BlockKind::Heading { level: 1 }));
        assert!(seen.facts.contains(&Fact::Blocks(2)));
        let three = doc("One.\n\nTwo.\n\nThree.\n\nFour.\n");
        let later = at(&three, caret(1, 0), caret(3, 2)).unwrap();
        assert!(later.facts.contains(&Fact::Blocks(3)), "{:?}", later.facts);
        assert!(seen.facts.contains(&Fact::Counted {
            words: 2,
            characters: 7
        }));
    }

    #[test]
    fn a_link_is_named_and_can_be_removed() {
        let app = doc("See [the guide](https://example.org/guide) now.\n");
        let seen = at(&app, caret(0, 6), caret(0, 6)).unwrap();
        assert!(
            seen.facts
                .contains(&Fact::Link("https://example.org/guide".into()))
        );
        assert!(seen.verbs.contains(&Verb::RemoveLink));
        let inside = at(&app, caret(0, 5), caret(0, 9)).unwrap();
        assert!(
            inside
                .facts
                .contains(&Fact::Link("https://example.org/guide".into()))
        );
        let over = at(&app, caret(0, 0), caret(0, 8)).unwrap();
        assert!(!over.facts.iter().any(|fact| matches!(fact, Fact::Link(_))));
    }

    #[test]
    fn one_picture_is_a_picture_with_nothing_to_emphasise() {
        let app = doc("A picture: here.\n");
        app.insert_image(
            caret(0, 11),
            "image/png".into(),
            vec![0; 8],
            Some("2cm".into()),
            Some("1cm".into()),
        )
        .unwrap();
        let seen = at(&app, caret(0, 11), caret(0, 12)).unwrap();
        assert_eq!(seen.subject, Subject::Picture);
        assert_eq!(seen.properties, []);
        assert_eq!(seen.verbs, [Verb::Cut, Verb::Copy, Verb::DescribePicture]);
        assert!(
            !seen
                .facts
                .iter()
                .any(|fact| matches!(fact, Fact::Description(_))),
            "an undescribed picture says nothing about a description"
        );
        let more = at(&app, caret(0, 11), caret(0, 14)).unwrap();
        assert_eq!(more.subject, Subject::Text, "a picture and words around it");
    }

    #[test]
    fn backwards_is_refused() {
        let app = doc("Words.\n");
        assert!(at(&app, caret(0, 3), caret(0, 1)).is_err());
    }
}
