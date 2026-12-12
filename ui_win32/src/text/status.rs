// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the text pane's status bar says — a pure function: what the caret is in and how long the
//! document is, built from numbers the core answers, nothing decided in a paint.

use grind_text::Counts;

/// The status bar in words: what the caret is in, how long the document is and how much of it
/// is selected — `Heading 1  ·  90 words  ·  1 min read`, `Paragraph — Text body  ·  90 words  ·
/// 1 min read  ·  12 words selected`. A selection without a word is counted in characters. The
/// caret's address is Go To's (F5 opens holding it); the style name is decoded by
/// `grind_text::style::readable_name`.
pub fn status_line(here: &str, selected: Counts, counts: Counts) -> String {
    let mut parts = Vec::new();
    if !here.is_empty() {
        parts.push(here.to_owned());
    }
    parts.push(format!(
        "{} {}",
        counts.words,
        plural(counts.words, "word", "words")
    ));
    if counts.reading_minutes() > 0 {
        parts.push(format!("{} min read", counts.reading_minutes()));
    }
    match (selected.words, selected.characters) {
        (_, 0) => {}
        (0, n) => parts.push(format!(
            "{n} {} selected",
            plural(n, "character", "characters")
        )),
        (n, _) => parts.push(format!("{n} {} selected", plural(n, "word", "words"))),
    }
    parts.join("  \u{00b7}  ")
}

/// What a block is, for [`status_line`] — its kind, and a named style after it.
pub fn describe(kind: &grind_text::BlockKind, style: Option<&str>) -> String {
    use grind_text::BlockKind;
    let name = match (kind, style) {
        (BlockKind::Paragraph, Some(named @ ("Title" | "Subtitle"))) => return named.to_owned(),
        (BlockKind::Paragraph, _) => "Paragraph".to_owned(),
        (BlockKind::Heading { level }, _) => format!("Heading {level}"),
        (BlockKind::ListItem { depth: 1 }, _) => "List item".to_owned(),
        (BlockKind::ListItem { depth }, _) => format!("List item, level {depth}"),
    };
    match style {
        Some(style) => format!(
            "{name} \u{2014} {}",
            grind_text::style::readable_name(style)
        ),
        None => name,
    }
}

fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    match n {
        1 => one,
        _ => many,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn counts(words: usize, blocks: usize) -> Counts {
        Counts {
            words,
            characters: 0,
            blocks,
            headings: 0,
        }
    }

    #[test]
    fn the_bar_says_what_the_caret_is_in_and_how_long_the_document_is() {
        let line = status_line("Heading 1", Counts::default(), counts(120, 9));
        assert_eq!(line, "Heading 1  \u{00b7}  120 words  \u{00b7}  1 min read");
        assert!(
            !line.contains("block"),
            "a block is the model's word: {line}"
        );
    }

    #[test]
    fn reading_time_is_said_only_when_there_is_something_to_read() {
        assert_eq!(status_line("", Counts::default(), counts(0, 1)), "0 words");
        assert!(status_line("", Counts::default(), counts(460, 9)).ends_with("2 min read"));
    }

    #[test]
    fn a_selection_is_mentioned_only_when_there_is_one() {
        let selected = |words, characters| Counts {
            words,
            characters,
            ..Counts::default()
        };
        let line = status_line("Paragraph", selected(7, 42), counts(5, 1));
        assert!(line.ends_with("7 words selected"), "{line}");
        assert!(status_line("", selected(1, 4), counts(1, 1)).ends_with("1 word selected"));
        assert!(status_line("", selected(0, 1), counts(1, 1)).ends_with("1 character selected"));
    }

    #[test]
    fn a_block_is_named_the_way_a_reader_would() {
        use grind_text::BlockKind;
        assert_eq!(
            describe(&BlockKind::Heading { level: 2 }, None),
            "Heading 2"
        );
        assert_eq!(describe(&BlockKind::Paragraph, Some("Title")), "Title");
        assert_eq!(
            describe(&BlockKind::Paragraph, Some("Text_20_body")),
            "Paragraph \u{2014} Text body"
        );
    }
}
