// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A note stands where its mark is: after an edit, [`App::notes`] says what saving the document
//! and opening it again says.

use grind_text::{App, Caret, CharStyle, Form};

const DOC: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
  <office:body>
    <office:text>
      <text:p>Alpha<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>First note.</text:p></text:note-body></text:note> beta.</text:p>
      <text:p>Gamma<text:note text:id="ftn2" text:note-class="endnote"><text:note-citation>i</text:note-citation><text:note-body><text:p>Second note.</text:p></text:note-body></text:note> delta.</text:p>
    </office:text>
  </office:body>
</office:document>"#;

/// Each note as listed: its block, the offset of its mark, its mark and whether it is an endnote.
fn listed(app: &App) -> Vec<(usize, usize, String, bool)> {
    app.notes()
        .into_iter()
        .map(|(at, note)| (at.block, at.offset, note.citation, note.endnote))
        .collect()
}

/// [`listed`] for `app` saved and opened again.
fn reopened(app: &App) -> Vec<(usize, usize, String, bool)> {
    let again = App::new();
    again
        .open_bytes("again.fodt", &app.save_bytes(Form::Flat).unwrap())
        .unwrap();
    listed(&again)
}

fn open() -> App {
    let app = App::new();
    app.open_bytes("notes.fodt", DOC.as_bytes()).unwrap();
    app
}

const fn at(block: usize, offset: usize) -> Caret {
    Caret { block, offset }
}

#[test]
fn as_read() {
    let app = open();
    assert_eq!(
        listed(&app),
        [(0, 5, "1".into(), false), (1, 5, "i".into(), true)]
    );
    assert_eq!(listed(&app), reopened(&app));
}

#[test]
fn typing_before_a_mark_moves_its_note() {
    let app = open();
    app.insert_text(at(0, 0), "Before ").unwrap();
    assert_eq!(listed(&app)[0], (0, 12, "1".into(), false));
    assert_eq!(listed(&app), reopened(&app));
}

#[test]
fn splitting_before_a_mark_takes_its_note_along() {
    let app = open();
    app.split_block(at(0, 2)).unwrap();
    assert_eq!(
        listed(&app),
        [(1, 3, "1".into(), false), (2, 5, "i".into(), true)]
    );
    assert_eq!(listed(&app), reopened(&app));
}

#[test]
fn erasing_a_mark_erases_its_note() {
    let app = open();
    app.erase(at(0, 5), at(0, 6)).unwrap();
    assert_eq!(listed(&app), [(1, 5, "i".into(), true)]);
    assert_eq!(listed(&app), reopened(&app));
}

#[test]
fn undoing_brings_a_note_back() {
    let app = open();
    app.erase(at(0, 5), at(0, 6)).unwrap();
    assert!(app.undo());
    assert_eq!(listed(&app), listed(&open()));
}

/// Markdown cites a note as `[^1]`, numbered as cited, and gives its text after the document's.
#[test]
fn markdown_cites_each_note_and_gives_its_text_after() {
    let app = open();
    let all = app
        .export_markdown(
            0..app.block_count(),
            &grind_text::commonmark::Pictures::Inline,
        )
        .unwrap()
        .markdown;
    assert_eq!(
        all,
        "Alpha[^1] beta.\n\nGamma[^2] delta.\n\n[^1]: First note.\n\n[^2]: Second note.\n"
    );
    let second = app
        .export_markdown(1..2, &grind_text::commonmark::Pictures::Inline)
        .unwrap()
        .markdown;
    assert_eq!(second, "Gamma[^1] delta.\n\n[^1]: Second note.\n");
}

/// Two notes alike to the byte are two notes: each listed where it is cited, each with its own
/// label in Markdown.
#[test]
fn two_notes_alike_are_two_notes() {
    let note = r#"<text:note text:note-class="footnote"><text:note-citation>*</text:note-citation><text:note-body><text:p>Same.</text:p></text:note-body></text:note>"#;
    let doc = DOC
        .replace(
            "<text:note text:id=\"ftn1\"",
            &format!("{note}<text:note text:id=\"ftn1\""),
        )
        .replace("Gamma", &format!("Gamma{note}"));
    let app = App::new();
    app.open_bytes("alike.fodt", doc.as_bytes()).unwrap();
    assert_eq!(
        listed(&app),
        [
            (0, 5, "*".into(), false),
            (0, 6, "1".into(), false),
            (1, 5, "*".into(), false),
            (1, 6, "i".into(), true)
        ]
    );
    let markdown = app
        .export_markdown(
            0..app.block_count(),
            &grind_text::commonmark::Pictures::Inline,
        )
        .unwrap()
        .markdown;
    assert!(
        markdown.starts_with("Alpha[^1][^2] beta.\n\nGamma[^3][^4] delta.\n"),
        "{markdown}"
    );
}

/// The text of the note marked at `mark`, paragraph by paragraph.
fn note_text(app: &App, mark: Caret) -> Vec<String> {
    let notes = app.notes();
    let (_, note) = notes.iter().find(|(at, _)| *at == mark).unwrap();
    note.paragraphs.iter().map(|p| p.text(1, 1)).collect()
}

/// A note's text is edited with the body's actions; saving writes the note again and nothing
/// else, and the file opened again says what the edit did. A paragraph that named no style is
/// written in the one Writer gives it (`doc/odt-format.md` §5c fact 94).
#[test]
fn a_note_is_edited_with_the_bodys_actions() {
    let app = open();
    let before = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    app.in_note(at(0, 5), |note| {
        note.insert_text(at(0, 6), "and only ")?;
        note.split_block(at(0, 20))
    })
    .unwrap();
    assert_eq!(note_text(&app, at(0, 5)), ["First and only note.", ""]);
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let changed: Vec<(&str, &str)> = before
        .lines()
        .zip(saved.lines())
        .filter(|(a, b)| a != b)
        .collect();
    assert_eq!(changed.len(), 1, "{saved}");
    assert!(
        changed[0].1.contains(
            r#"<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name="Footnote">First and only note.</text:p><text:p text:style-name="Footnote"/></text:note-body></text:note>"#
        ),
        "{saved}"
    );
    let again = App::new();
    again.open_bytes("again.fodt", saved.as_bytes()).unwrap();
    assert_eq!(note_text(&again, at(0, 5)), ["First and only note.", ""]);
    assert_eq!(listed(&again), listed(&app));
}

/// Undoing a note's edit is one step, and the note is written as the file spelled it again.
#[test]
fn undoing_a_note_edit_brings_its_element_back() {
    let app = open();
    app.in_note(at(1, 5), |note| note.insert_text(at(0, 0), "A "))
        .unwrap();
    assert_eq!(note_text(&app, at(1, 5)), ["A Second note."]);
    assert!(app.undo());
    assert_eq!(note_text(&app, at(1, 5)), ["Second note."]);
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let element = &DOC[DOC.find("<text:note text:id=\"ftn2\"").unwrap()..];
    let element = &element[..element.find("</text:note>").unwrap()];
    assert!(saved.contains(element), "{saved}");
}

/// A note holding what a paragraph of the body cannot is not edited, and says why; nor is a
/// place with no mark.
#[test]
fn a_note_with_a_field_is_not_edited() {
    let doc = DOC.replace(
        "<text:p>First note.</text:p>",
        "<text:p>First note, page <text:page-number>1</text:page-number>.</text:p>",
    );
    let app = App::new();
    app.open_bytes("field.fodt", doc.as_bytes()).unwrap();
    let before = app.save_bytes(Form::Flat).unwrap();
    let refused = app
        .in_note(at(0, 5), |note| note.insert_text(at(0, 0), "x"))
        .unwrap_err();
    assert!(refused.to_string().contains("field"), "{refused}");
    assert!(app.in_note(at(0, 4), |_| Ok(())).is_err());
    assert_eq!(app.save_bytes(Form::Flat).unwrap(), before);
}

/// Typing in a note undoes as typing, and making its words bold as formatting.
#[test]
fn a_note_edit_is_named_for_what_it_did() {
    let app = open();
    app.in_note(at(0, 5), |note| note.insert_text(at(0, 0), "A "))
        .unwrap();
    assert_eq!(app.undo_name(), Some("Typing"));
    let bold = grind_text::CharStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    app.in_note(at(0, 5), |note| {
        note.set_char_style(at(0, 0), at(0, 1), &bold).map(|_| ())
    })
    .unwrap();
    assert_eq!(app.undo_name(), Some("Formatting"));
}

/// Find reads a note's text and names a hit by its mark and its place in the note, in document
/// order: after its paragraph's hits up to the mark.
#[test]
fn find_names_a_hit_in_a_note_by_its_mark() {
    let app = open();
    let found: Vec<String> = app
        .find("e")
        .iter()
        .map(grind_text::Match::address)
        .collect();
    assert_eq!(
        found,
        ["p1+5/p1+9", "p1+8", "p2+5/p1+1", "p2+5/p1+10", "p2+8"],
        "Alpha¹ beta. / First note. / Gamma^i delta. / Second note."
    );
    let folded: Vec<String> = app
        .find_ignoring_case("second")
        .iter()
        .map(grind_text::Match::address)
        .collect();
    assert_eq!(folded, ["p2+5/p1+0"]);
    assert_eq!(
        grind_text::find::hits(&app, "note"),
        [],
        "a find bar's caret stays in the body"
    );
}

/// Replace reaches into notes, in the same undo step as the body, and leaves a note holding a
/// field as it is.
#[test]
fn replace_reaches_into_notes() {
    let doc = DOC.replace(
        "<text:p>Second note.</text:p>",
        "<text:p>Second note, page <text:page-number>1</text:page-number>.</text:p>",
    );
    let app = App::new();
    app.open_bytes("replace.fodt", doc.as_bytes()).unwrap();
    assert_eq!(app.replace("note", "remark").unwrap(), 1);
    assert_eq!(note_text(&app, at(0, 5)), ["First remark."]);
    assert_eq!(note_text(&app, at(1, 5)), ["Second note, page 1."]);
    let again = App::new();
    again
        .open_bytes("again.fodt", &app.save_bytes(Form::Flat).unwrap())
        .unwrap();
    assert_eq!(note_text(&again, at(0, 5)), ["First remark."]);
    assert!(app.undo());
    assert_eq!(note_text(&app, at(0, 5)), ["First note."]);
}

/// The words of [`DOC`] less `note`, which its first note misspells as `nnote`.
struct Words;

impl grind_text::Lexicon for Words {
    fn knows(&self, word: &str) -> bool {
        [
            "alpha", "beta", "gamma", "delta", "first", "second", "note", "the",
        ]
        .contains(&word.to_lowercase().as_str())
    }
    fn suggest(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn language(&self) -> &'static str {
        "en-US"
    }
}

/// Spelling reads a note's text, marked by the note's mark and its place in it, and only for the
/// notes cited in the blocks asked about; the body's own list stays the body's.
#[test]
fn a_misspelling_in_a_note_is_named_by_its_mark() {
    let doc = DOC.replace(
        "<text:p>First note.</text:p>",
        "<text:p>First nnote.</text:p>",
    );
    let app = App::new();
    app.open_bytes("spelling.fodt", doc.as_bytes()).unwrap();
    app.set_lexicon(Some(std::sync::Arc::new(Words)));
    assert_eq!(app.misspellings(0..2), []);
    let wrong: Vec<(String, String)> = app
        .note_misspellings(0..2)
        .into_iter()
        .map(|w| (w.address(), w.word))
        .collect();
    assert_eq!(wrong, [("p1+5/p1+6".to_owned(), "nnote".to_owned())]);
    assert_eq!(app.note_misspellings(1..2), []);
    let report = app.lint(&grind_core::lint::Options::default());
    let misspelt: Vec<&str> = report
        .diagnostics
        .iter()
        .filter(|d| d.rule == "misspelt")
        .map(|d| d.at.as_str())
        .collect();
    assert_eq!(misspelt, ["p1+5/p1+6"]);
    assert_eq!(
        app.caret_of("p1+5/p1+6"),
        Ok(at(0, 5)),
        "a window goes to the mark"
    );
}

/// A note's misspelling is placed by its own note's mark, in whichever block that is, and lint
/// reports every one.
#[test]
fn every_misspelling_in_the_notes_is_reported_where_it_is_cited() {
    let doc = DOC
        .replace(
            "<text:p>First note.</text:p>",
            "<text:p>First nnote.</text:p>",
        )
        .replace(
            "<text:p>Second note.</text:p>",
            "<text:p>Secnd note.</text:p>",
        );
    let app = App::new();
    app.open_bytes("spelling.fodt", doc.as_bytes()).unwrap();
    app.set_lexicon(Some(std::sync::Arc::new(Words)));
    let report = app.lint(&grind_core::lint::Options::default());
    let misspelt: Vec<&str> = report
        .diagnostics
        .iter()
        .filter(|d| d.rule == "misspelt")
        .map(|d| d.at.as_str())
        .collect();
    assert_eq!(misspelt, ["p1+5/p1+6", "p2+5/p1+0"]);
}

/// A checker that flags every `the` followed by another.
struct Twice;

impl grind_text::grammar::Checker for Twice {
    fn check(
        &self,
        paragraph: &grind_text::grammar::Paragraph,
    ) -> Vec<grind_text::grammar::Finding> {
        paragraph
            .text
            .match_indices("the the")
            .map(|(at, _)| grind_text::grammar::Finding {
                range: at..at + 7,
                rule: "twice".into(),
                kind: grind_text::grammar::Kind::Grammar,
                message: "the twice".into(),
                replacements: Vec::new(),
                url: None,
            })
            .collect()
    }
}

/// Grammar reads a note's text as it reads the body's, each finding marked by the note's mark.
#[test]
fn a_grammar_finding_in_a_note_is_named_by_its_mark() {
    let doc = DOC.replace(
        "<text:p>Second note.</text:p>",
        "<text:p>See the the note.</text:p>",
    );
    let app = App::new();
    app.open_bytes("grammar.fodt", doc.as_bytes()).unwrap();
    app.set_checker(Some(std::sync::Arc::new(Twice)));
    assert_eq!(app.grammar(0..2), []);
    let flags = app.note_grammar(0..2);
    let found: Vec<String> = flags
        .iter()
        .map(grind_text::grammar::Flag::address)
        .collect();
    assert_eq!(found, ["p2+5/p1+4"]);
    assert_eq!(flags[0].caret(), at(1, 5));
    assert_eq!(app.note_grammar(0..1), []);
    let report = app.lint(&grind_core::lint::Options::default());
    assert!(
        report.diagnostics.iter().any(|d| d.at == "p2+5/p1+4"),
        "{report:?}"
    );
}

/// The word count counts what a note says as Writer does (`doc/odt-format.md` §5c fact 93): its
/// words and characters, but no block of the body.
#[test]
fn the_word_count_reads_notes() {
    let app = open();
    let counts = app.counts();
    assert_eq!(
        (counts.blocks, counts.words, counts.characters),
        (2, 8, 25 + 11 + 12),
        "Alpha¹ beta. / Gamma^i delta. and two notes of two words"
    );
    app.in_note(at(0, 5), |note| note.insert_text(at(0, 0), "The "))
        .unwrap();
    assert_eq!(app.counts().words, 9, "an edit in a note counts again");
}

/// A new note is cited where asked, numbered with the rest in one undo step, and written as
/// Writer writes one: an id no other note has, its paragraph in Writer's style for its class.
#[test]
fn a_new_note_is_counted_with_the_rest() {
    let app = open();
    app.insert_note(at(0, 0), false, "New.").unwrap();
    assert_eq!(
        listed(&app),
        [
            (0, 0, "1".into(), false),
            (0, 6, "2".into(), false),
            (1, 5, "i".into(), true)
        ]
    );
    assert_eq!(app.undo_name(), Some("Insert Footnote"));
    assert_eq!(note_text(&app, at(0, 0)), ["New."]);
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains(
            r#"<text:p><text:note text:id="ftn3" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p text:style-name="Footnote">New.</text:p></text:note-body></text:note>Alpha<text:note text:id="ftn1" text:note-class="footnote"><text:note-citation>2</text:note-citation>"#
        ),
        "{saved}"
    );
    assert_eq!(reopened(&app), listed(&app));
    app.insert_note(at(1, 13), true, "Last.").unwrap();
    assert_eq!(app.undo_name(), Some("Insert Endnote"));
    assert_eq!(listed(&app)[3], (1, 13, "ii".into(), true));
    assert!(app.undo());
    assert!(app.undo());
    assert_eq!(listed(&app), listed(&open()));
}

/// No note is cited in a table cell, whose footnotes are not set on the page, nor in a Markdown
/// document, which keeps its footnotes as source.
#[test]
fn a_note_is_not_inserted_where_it_could_not_be_kept() {
    let app = App::new();
    app.open_bytes("cell.md", b"| a | b |\n|---|---|\n| c | d |\n")
        .unwrap();
    assert!(app.insert_note(at(0, 0), false, "x").is_err());
    let doc = DOC.replace(
        "<text:p>Gamma",
        r#"<table:table xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" table:name="T"><table:table-column/><table:table-row><table:table-cell><text:p>cell</text:p></table:table-cell></table:table-row></table:table><text:p>Gamma"#,
    );
    let app = App::new();
    app.open_bytes("table.fodt", doc.as_bytes()).unwrap();
    let before = app.save_bytes(Form::Flat).unwrap();
    let refused = app.insert_note(at(1, 0), false, "x").unwrap_err();
    assert!(refused.to_string().contains("table cell"), "{refused}");
    assert_eq!(app.save_bytes(Form::Flat).unwrap(), before);
}

/// A paragraph per note for counting them as Writer does (`doc/odt-format.md` §5c fact 92): `f`
/// a footnote stored as `9`, `e` an endnote stored as `7`, anything else a footnote with that
/// label, and `configuration` before the body.
fn counting(notes: &[&str], configuration: &str) -> App {
    use std::fmt::Write;
    let mut body = String::new();
    for (n, note) in notes.iter().enumerate() {
        let (class, citation) = match *note {
            "f" => (
                "footnote",
                "<text:note-citation>9</text:note-citation>".to_owned(),
            ),
            "e" => (
                "endnote",
                "<text:note-citation>7</text:note-citation>".to_owned(),
            ),
            label => (
                "footnote",
                format!(r#"<text:note-citation text:label="{label}">{label}</text:note-citation>"#),
            ),
        };
        let _ = write!(
            body,
            r#"<text:p>Block {n}<text:note text:id="n{n}" text:note-class="{class}">{citation}<text:note-body><text:p>Note {n}.</text:p></text:note-body></text:note> ends.</text:p>"#
        );
    }
    let doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">{configuration}<office:body><office:text>{body}</office:text></office:body></office:document>"#
    );
    let app = App::new();
    app.open_bytes("counting.fodt", doc.as_bytes()).unwrap();
    app
}

fn marks(app: &App) -> Vec<String> {
    app.notes()
        .into_iter()
        .map(|(_, note)| note.citation)
        .collect()
}

/// Opening and typing change no mark, though Writer would count them; taking a note out counts
/// them all, per class, a label keeping its own and taking no number. One undo step puts back
/// the note and every mark, and the saved file says what is shown.
#[test]
fn taking_a_note_out_counts_the_rest() {
    let app = counting(&["f", "e", "*", "f", "e", "f"], "");
    assert_eq!(marks(&app), ["9", "7", "*", "9", "7", "9"]);
    app.insert_text(at(0, 0), "Typed ").unwrap();
    assert_eq!(marks(&app), ["9", "7", "*", "9", "7", "9"]);
    app.erase(at(0, 13), at(0, 14)).unwrap();
    assert_eq!(marks(&app), ["i", "*", "1", "ii", "2"]);
    assert_eq!(app.undo_name(), Some("Typing"));
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains(r#"<text:note text:id="n3" text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>Note 3.</text:p></text:note-body></text:note>"#),
        "{saved}"
    );
    let again = App::new();
    again.open_bytes("again.fodt", saved.as_bytes()).unwrap();
    assert_eq!(marks(&again), marks(&app));
    assert!(app.undo());
    assert_eq!(marks(&app), ["9", "7", "*", "9", "7", "9"]);
}

/// Deleting a paragraph with a note in it counts the rest, and undoes as what it was.
#[test]
fn deleting_a_paragraph_counts_and_keeps_its_name() {
    let app = counting(&["f", "f", "f"], "");
    app.erase(at(0, 7), at(0, 8)).unwrap();
    assert_eq!(marks(&app), ["1", "2"]);
    app.delete(1..2).unwrap();
    assert_eq!(marks(&app), ["1"]);
    assert_eq!(app.undo_name(), Some("Delete Paragraph"));
}

/// Moving paragraphs counts their notes in their new order.
#[test]
fn moving_notes_counts_them_in_their_new_order() {
    let app = counting(&["f", "f", "f"], "");
    app.erase(at(0, 7), at(0, 8)).unwrap();
    app.move_blocks(2..3, 0).unwrap();
    assert_eq!(
        app.notes()
            .into_iter()
            .map(|(_, note)| (note.citation, note.paragraphs[0].text(1, 1)))
            .collect::<Vec<_>>(),
        [
            ("1".to_owned(), "Note 2.".to_owned()),
            ("2".into(), "Note 1.".into())
        ]
    );
}

/// The configuration's format and start, counted from 0, apply with `office:master-styles` in
/// the document, and only then.
#[test]
fn the_configuration_counts_when_the_document_has_master_styles() {
    let configuration = r#"<office:styles><text:notes-configuration text:note-class="footnote" style:num-format="a" text:start-value="3"/></office:styles>"#;
    let masters = "<office:master-styles/>";
    let app = counting(&["f", "f", "f"], &format!("{configuration}{masters}"));
    app.erase(at(0, 7), at(0, 8)).unwrap();
    assert_eq!(marks(&app), ["d", "e"]);
    let app = counting(&["f", "f", "f"], configuration);
    app.erase(at(0, 7), at(0, 8)).unwrap();
    assert_eq!(marks(&app), ["1", "2"]);
}

/// Where Writer counts a class again on every page, a new note of it is refused: its number
/// needs the pages. The other class is still inserted.
#[test]
fn a_note_counted_by_the_page_is_not_inserted() {
    let configuration = r#"<office:styles><text:notes-configuration text:note-class="footnote" text:start-numbering-at="page"/></office:styles><office:master-styles/>"#;
    let app = counting(&["f", "e"], configuration);
    let refused = app.insert_note(at(0, 0), false, "x").unwrap_err();
    assert!(refused.to_string().contains("every page"), "{refused}");
    app.insert_note(at(0, 0), true, "x").unwrap();
    assert_eq!(marks(&app), ["i", "9", "ii"]);
}

/// A note's class, own mark and number, and its paragraphs' styles and text.
type Spelled = (bool, Option<String>, String, Vec<(Option<String>, String)>);

fn spelled_out(app: &App) -> Vec<Spelled> {
    app.notes()
        .into_iter()
        .map(|(_, note)| {
            let paragraphs = note
                .paragraphs
                .iter()
                .map(|p| (p.style.clone(), p.text(1, 1)))
                .collect();
            (note.endnote, note.label, note.citation, paragraphs)
        })
        .collect()
}

/// A projection spells a note as `^[…]` (`doc/projection-text.md`): paragraphs a line each, a line
/// break escaped, a `]` escaped, a style that is not the class's own named, a lone empty
/// paragraph's too; and reading it counts the number. What a body says that looks like the
/// notation stays text.
#[test]
fn a_projection_keeps_a_note() {
    let doc = DOC
        .replace(
            "<text:p>First note.</text:p>",
            r#"<text:p>First [x] note<text:line-break/>broken.</text:p><text:p text:style-name="P9">{Second} para.</text:p>"#,
        )
        .replace(
            "<text:note-citation>i</text:note-citation><text:note-body><text:p>Second note.</text:p>",
            r#"<text:note-citation text:label="*">*</text:note-citation><text:note-body><text:p/>"#,
        )
        .replace(" beta.", " beta^[not a note].");
    let app = App::new();
    app.open_bytes("projected.fodt", doc.as_bytes()).unwrap();
    let projected = String::from_utf8(app.save_bytes(Form::Projection).unwrap()).unwrap();
    assert!(
        projected.contains(r#"p "Alpha^[First \\[x\\] note\\\nbroken.\n{style=P9}{Second} para.] beta\\^\\[not a note].""#),
        "{projected}"
    );
    assert!(
        projected.contains("Gamma^[{style=Endnote}]{endnote=#true mark=*} delta."),
        "{projected}"
    );
    let again = App::new();
    again
        .open_bytes("again.grind", projected.as_bytes())
        .unwrap();
    assert_eq!(spelled_out(&again), spelled_out(&app));
    assert_eq!(again.input_text(0).unwrap(), "Alpha1 beta^[not a note].");
    let written = String::from_utf8(again.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        written.contains(r#"<text:note text:id="ftn1" text:note-class="footnote">"#),
        "{written}"
    );
}

/// Setting a note's text gives it exactly that text, whatever it shares with the old one, in
/// whichever paragraph the change is; a note cited after several runs is found all the same.
#[test]
fn a_notes_new_text_is_exactly_what_was_set() {
    let app = open();
    for text in [
        "Fx",
        "xFirst note.",
        "First note.\nSecond.",
        "First note.\nSecund.",
        "First\nnote.\nSecund.",
        "Last.",
    ] {
        app.set_note_text(at(0, 5), text).unwrap();
        assert_eq!(note_text(&app, at(0, 5)).join("\n"), text);
    }
    let bold = grind_text::CharStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    app.set_char_style(at(0, 2), at(0, 5), &bold).unwrap();
    app.set_note_text(at(0, 5), "After a bold run.").unwrap();
    assert_eq!(note_text(&app, at(0, 5)), ["After a bold run."]);
}

/// An edit that leaves a note holding more than text, tabs and line breaks is refused, and a
/// note read holding a link is not offered for editing at all.
#[test]
fn a_note_holds_text_and_nothing_more() {
    let app = open();
    let before = note_text(&app, at(0, 5));
    assert!(
        app.in_note(at(0, 5), |note| note
            .set_kind(0, grind_text::BlockKind::Heading { level: 1 }))
            .is_err()
    );
    assert!(
        app.in_note(at(0, 5), |note| note
            .set_link(at(0, 0), at(0, 5), Some("https://example.org"))
            .map(|_| ()))
            .is_err()
    );
    assert_eq!(note_text(&app, at(0, 5)), before);

    let spanned = App::new();
    spanned
        .open_bytes(
            "span.fodt",
            DOC.replace(
                "<text:p>First note.</text:p>",
                "<text:p>First <text:span>note</text:span>.</text:p>",
            )
            .as_bytes(),
        )
        .unwrap();
    assert!(
        spanned.in_note(at(0, 5), |_| Ok(())).is_ok(),
        "a span is text"
    );
    let linked = App::new();
    linked
        .open_bytes(
            "link.fodt",
            DOC.replace(
                "<text:p>First note.</text:p>",
                r#"<text:p>First <text:a xlink:href="https://example.org">note</text:a>.</text:p>"#,
            )
            .replace(
                "xmlns:text=",
                r#"xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:text="#,
            )
            .as_bytes(),
        )
        .unwrap();
    assert!(
        linked.in_note(at(0, 5), |_| Ok(())).is_err(),
        "a link is more"
    );
}

/// A note's citation is raised as LibreOffice sets it where no style for it is declared
/// (`doc/odt-format.md` §5c fact 67).
#[test]
fn a_citation_is_raised_where_no_style_says_otherwise() {
    let app = App::new();
    app.open_bytes("doc.fodt", DOC.as_bytes()).unwrap();
    let view = app.get_viewport(0..1);
    let citation = view
        .iter()
        .next()
        .unwrap()
        .runs
        .iter()
        .find(|run| run.text == "1")
        .expect("the citation");
    assert_eq!(citation.shown.text_position.as_deref(), Some("super 58%"));
}

/// A note typed into a projection may hold brackets in pairs, an escaped `]`, a line break and a
/// paragraph that starts with an escaped `{`: it ends at the `]` that closes its own `[`.
#[test]
fn a_typed_note_ends_at_its_own_bracket() {
    let app = App::new();
    app.open_bytes("doc.fodt", DOC.as_bytes()).unwrap();
    let projected = String::from_utf8(app.save_bytes(Form::Projection).unwrap()).unwrap();
    let typed = projected.replace(
        "Alpha^[First note.]",
        r"Alpha^[see [this] and \\] that\\\nbroken\n\\{plain}]",
    );
    assert_ne!(typed, projected, "{projected}");
    let again = App::new();
    again.open_bytes("typed.grind", typed.as_bytes()).unwrap();
    assert_eq!(again.input_text(0).unwrap(), "Alpha1 beta.");
    let written = String::from_utf8(again.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        written.contains(r#"see [this] and ] that<text:line-break/>broken</text:p><text:p text:style-name="Footnote">{plain}</text:p>"#),
        "{written}"
    );
}

/// A reference showing a note's number as text follows the note when it is counted again, in the
/// same undo step (`doc/odt-format.md` §5c fact 92); one in any other format is left as it is.
#[test]
fn a_reference_to_a_note_shows_its_new_number() {
    let doc = DOC.replace(
        "<text:p>Gamma",
        r#"<text:p>Also<text:note text:id="ftn3" text:note-class="footnote"><text:note-citation>2</text:note-citation><text:note-body><text:p>Third.</text:p></text:note-body></text:note> see <text:note-ref text:note-class="footnote" text:reference-format="text" text:ref-name="ftn3">2</text:note-ref> and <text:note-ref text:note-class="footnote" text:reference-format="page" text:ref-name="ftn3">1</text:note-ref>.</text:p><text:p>Gamma"#,
    );
    let app = App::new();
    app.open_bytes("refs.fodt", doc.as_bytes()).unwrap();
    assert_eq!(app.input_text(1).unwrap(), "Also2 see 2 and 1.");
    app.erase(at(0, 5), at(0, 6)).unwrap();
    assert_eq!(app.input_text(1).unwrap(), "Also1 see 1 and 1.");
    assert_eq!(app.undo_name(), Some("Typing"));
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains(r#"text:reference-format="text" text:ref-name="ftn3">1</text:note-ref>"#),
        "{saved}"
    );
    assert!(app.undo());
    assert_eq!(app.input_text(1).unwrap(), "Also2 see 2 and 1.");
}

/// Edit Note offers the note cited at the caret or just before it, and setting its text changes
/// only what differs, so a bold word the edit does not touch stays bold.
#[test]
fn a_note_is_edited_as_text() {
    let app = open();
    assert_eq!(app.note_near(at(0, 0)), None);
    assert_eq!(
        app.note_near(at(0, 5)),
        Some((at(0, 5), "First note.".into()))
    );
    assert_eq!(
        app.note_near(at(0, 6)),
        Some((at(0, 5), "First note.".into()))
    );
    assert_eq!(app.note_near(at(0, 7)), None);
    let bold = grind_text::CharStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    app.in_note(at(0, 5), |note| {
        note.set_char_style(at(0, 0), at(0, 5), &bold).map(|_| ())
    })
    .unwrap();
    app.set_note_text(at(0, 5), "First longer note.\nSecond.")
        .unwrap();
    assert_eq!(note_text(&app, at(0, 5)), ["First longer note.", "Second."]);
    let bold_runs: Vec<String> = app.notes()[0].1.paragraphs[0]
        .looks
        .iter()
        .zip(&app.notes()[0].1.paragraphs[0].parts)
        .filter(|(look, _)| look.props.font_weight.as_deref() == Some("bold"))
        .map(|(_, part)| format!("{part:?}"))
        .collect();
    assert_eq!(bold_runs, [r#"Text("First")"#]);
    assert!(app.undo());
    assert_eq!(note_text(&app, at(0, 5)), ["First note."]);
    app.set_note_text(at(0, 5), "Short.").unwrap();
    assert_eq!(note_text(&app, at(0, 5)), ["Short."]);
    assert!(app.set_note_text(at(0, 0), "x").is_err());
}

/// A note made bold where it was edited declares the style its bold text names.
#[test]
fn an_edited_notes_formatting_is_declared() {
    let app = open();
    let bold = CharStyle {
        font_weight: Some("bold".to_owned()),
        ..CharStyle::default()
    };
    app.in_note(at(0, 5), |note| {
        note.set_char_style(at(0, 0), at(0, 5), &bold)
    })
    .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(saved.contains("fo:font-weight=\"bold\""), "{saved}");
}
