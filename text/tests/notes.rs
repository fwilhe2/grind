// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A note stands where its mark is: after an edit, [`App::notes`] says what saving the document
//! and opening it again says.

use grind_text::{App, Caret, Form};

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
