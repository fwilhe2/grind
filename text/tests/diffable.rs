// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! **R6 for text documents**: writing changes as little of the XML as it can.
//!
//! `doc/suite.md` calls this differentiator #1 — *a word processor whose files live in git* —
//! and this file is what decides whether that sentence is true. The properties are the ones
//! `sheet/tests/kb.rs` holds the spreadsheet to:
//!
//! 1. Opening a document and saving it unchanged returns **exactly** its bytes. That is what
//!    makes reading a `.fodt` not show up as a commit.
//! 2. Editing one paragraph changes **one element**, and nothing else — indentation, unknown
//!    markup and other vendors' extensions included.
//! 3. Everything the model does not carry survives, precisely because the writer never
//!    regenerated it and therefore never had to understand it.
//! 4. The boundaries are asserted directly rather than left to be inferred. A fallback that
//!    fires silently would make the requirement untestable.

use grind_text::model::BlockKind;
use grind_text::{App, Form, odf};

/// A document with more in it than the model holds: change tracking, a section, an index, an
/// annotation, a vendor's own element, and attributes on the paragraphs. `doc/text-core.md` puts
/// ten of `text-content`'s sixteen alternatives out of scope, and R6 is why that is a product
/// decision rather than data loss.
const RICH: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document
  xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:vendor="urn:example:vendor"
  office:mimetype="application/vnd.oasis.opendocument.text"
  office:version="1.4">
  <office:body>
    <office:text>
      <text:tracked-changes><text:changed-region text:id="c1"/></text:tracked-changes>
      <text:h text:outline-level="1" text:style-name="Heading_20_1" xml:id="h1">Title</text:h>
      <text:p text:style-name="Standard" text:class-names="a b" xml:id="p1">First paragraph.</text:p>
      <text:section text:name="s1"><text:p>Inside a section.</text:p></text:section>
      <text:table-of-content><text:index-body><text:p>TOC</text:p></text:index-body></text:table-of-content>
      <text:p vendor:tracking="7">Second paragraph.</text:p>
      <office:annotation><text:p>a comment</text:p></office:annotation>
    </office:text>
  </office:body>
</office:document>
"#;

fn open(bytes: &[u8]) -> App {
    let app = App::new();
    app.open_bytes("rich.fodt", bytes).expect("opens");
    app
}

/// Lines that differ between two documents, as a unified-ish list.
fn changed_lines(before: &str, after: &str) -> (Vec<String>, Vec<String>) {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let removed = a
        .iter()
        .filter(|l| !b.contains(l))
        .map(|l| (*l).to_owned())
        .collect();
    let added = b
        .iter()
        .filter(|l| !a.contains(l))
        .map(|l| (*l).to_owned())
        .collect();
    (removed, added)
}

/// The property a `.fodt` in version control cares about most: opening a document to look at
/// it must not show up as a commit.
#[test]
fn saving_an_unedited_document_returns_its_bytes_exactly() {
    let app = open(RICH.as_bytes());
    let out = app.save_bytes(Form::Flat).expect("saves");
    assert_eq!(
        String::from_utf8_lossy(&out),
        RICH,
        "an unedited save is not the same file"
    );
}

/// R6 proper.
#[test]
fn editing_one_paragraph_changes_one_line() {
    let app = open(RICH.as_bytes());
    // "First paragraph." is the third block: the heading, then it, then the one inside the section
    // — which is read past — then "Second paragraph.".
    let index = app
        .get_viewport(0..app.block_count())
        .iter()
        .position(|b| b.text == "First paragraph.")
        .expect("the paragraph is there");
    app.set_text(index, "First paragraph, edited.")
        .expect("edits");

    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    let (removed, added) = changed_lines(RICH, &out);
    assert_eq!(removed.len(), 1, "removed: {removed:#?}");
    assert_eq!(added.len(), 1, "added: {added:#?}");
    assert!(added[0].contains("First paragraph, edited."), "{added:#?}");

    // Everything the model does not carry is still there, untouched.
    for kept in [
        "text:tracked-changes",
        "text:section",
        "text:table-of-content",
        "office:annotation",
        "vendor:tracking=\"7\"",
        "xmlns:vendor",
    ] {
        assert!(out.contains(kept), "{kept} was lost:\n{out}");
    }
}

/// R6 for a **keystroke**, which is the version of it that has to hold once a shell exists.
///
/// `set_text` above is what a script does; typing is what a person does, and if a single
/// character cost a regenerated document then differentiator #1 would be true only of
/// batch editing. It splices for the same reason `set_text` does — [`grind_text::App`]'s
/// caret edits are `SetBlock` actions underneath — and this is what says so out loud.
#[test]
fn typing_one_character_changes_one_line() {
    let app = open(RICH.as_bytes());
    let at = app
        .resolve_caret(&grind_text::loc::parse("p2+5").expect("parses"))
        .expect("resolves");
    app.insert_text(at, "X").expect("types");

    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    let (removed, added) = changed_lines(RICH, &out);
    assert_eq!(removed.len(), 1, "removed: {removed:#?}");
    assert_eq!(added.len(), 1, "added: {added:#?}");
    assert!(added[0].contains("FirstX paragraph."), "{added:#?}");
    // And the surrounding attributes survive, same as any other splice.
    assert!(added[0].contains("xml:id=\"p1\""), "{added:#?}");
}

/// Erasing across a block boundary removes a block, so it is **structural** and regenerates —
/// the same stated rule `inserting_a_block_regenerates_rather_than_splicing` records. Worth its
/// own test because "backspace at the front of a paragraph" is the commonest way a user reaches
/// a structural edit without meaning to, and a reader of the R6 figures should know it costs
/// the whole file rather than one line.
#[test]
fn erasing_across_a_block_boundary_regenerates() {
    let app = open(RICH.as_bytes());
    let (from, to) = app
        .resolve_caret_range(&grind_text::loc::parse_range("p1+5:p2+0").expect("parses"))
        .expect("resolves");
    app.erase(from, to).expect("erases");

    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    let (removed, _) = changed_lines(RICH, &out);
    assert!(
        removed.len() > 1,
        "a structural change regenerates; splicing it would be the surprise: {removed:#?}"
    );
    // Regenerating is not licence to lose anything the reader kept, though — the blocks
    // outside the edit are still there.
    assert!(out.contains("Second paragraph."), "{out}");
}

/// The load-bearing half of the splice: a replaced element keeps the attributes the model does
/// not model. Dropping `xml:id` and `text:class-names` because the writer re-derived the start
/// tag would be a worse bug than a large diff.
#[test]
fn a_spliced_element_keeps_the_attributes_the_model_does_not_carry() {
    let app = open(RICH.as_bytes());
    let index = app
        .get_viewport(0..app.block_count())
        .iter()
        .position(|b| b.text == "First paragraph.")
        .expect("there");
    app.set_text(index, "the new content").expect("edits");

    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    let line = out
        .lines()
        .find(|l| l.contains("the new content"))
        .expect("the edited line");
    assert!(line.contains("xml:id=\"p1\""), "{line}");
    assert!(line.contains("text:class-names=\"a b\""), "{line}");
    // And what the writer *does* produce is not doubled.
    assert_eq!(line.matches("text:style-name").count(), 1, "{line}");
}

/// Editing a heading has to keep its level and its own attributes too.
#[test]
fn editing_a_heading_keeps_its_level() {
    let app = open(RICH.as_bytes());
    app.set_text(0, "Retitled").expect("edits");
    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");

    let (removed, added) = changed_lines(RICH, &out);
    assert_eq!(removed.len(), 1, "removed: {removed:#?}");
    assert_eq!(added.len(), 1, "added: {added:#?}");
    assert!(added[0].contains("text:outline-level=\"1\""), "{added:#?}");
    assert!(added[0].contains("xml:id=\"h1\""), "{added:#?}");
    // And it reads back as a heading.
    let back = open(out.as_bytes());
    assert_eq!(back.outline().len(), 1);
    assert_eq!(back.outline()[0].text, "Retitled");
}

// --- the boundaries, asserted rather than inferred -------------------------------------------

/// Everything in [`RICH`] the model does not read, which a save must carry whatever was edited.
const UNMODELLED: [&str; 8] = [
    "<text:tracked-changes>",
    "<text:section text:name=\"s1\">",
    "<text:table-of-content>",
    "<office:annotation>",
    "vendor:tracking=\"7\"",
    "xml:id=\"p1\"",
    "text:class-names=\"a b\"",
    "Inside a section.",
];

/// Inserting a block changes the **sequence**, which no splice describes, so the body
/// regenerates — and a regenerated body is written *for the file it came from*: every block
/// nobody edited is its own bytes, and every element the model has no block for goes back after
/// the block it followed. One new paragraph is one new line, and nothing else moves.
#[test]
fn inserting_a_block_adds_one_line_and_keeps_everything_else() {
    let app = open(RICH.as_bytes());
    app.insert(0, BlockKind::Paragraph, "new first")
        .expect("inserts");
    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");

    for kept in UNMODELLED {
        assert!(out.contains(kept), "{kept} did not survive:\n{out}");
    }
    let (removed, added) = changed_lines(RICH, &out);
    assert!(removed.is_empty(), "removed: {removed:#?}");
    assert_eq!(added, ["      <text:p>new first</text:p>"], "{out}");
    // Ahead of the heading and after the prelude it followed, as in the file.
    assert!(out.find("new first") > out.find("</text:tracked-changes>"));
    assert!(out.find("new first") < out.find("Title"));
}

/// Deleting one is the same rule the other way: one line goes, and the section that followed
/// the block before it is still exactly where it was.
#[test]
fn deleting_a_block_removes_one_line_and_keeps_everything_else() {
    let app = open(RICH.as_bytes());
    app.delete(0..1).expect("deletes");
    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    for kept in UNMODELLED {
        assert!(out.contains(kept), "{kept} did not survive:\n{out}");
    }
    let (removed, added) = changed_lines(RICH, &out);
    assert_eq!(removed.len(), 1, "removed: {removed:#?}");
    assert!(removed[0].contains("Title"));
    assert!(added.is_empty(), "added: {added:#?}");
}

/// Saving into the *other* form is a save into the document's own form moved across
/// (`grind_core::odf::forms`), so what the model never saw survives a trip through the package and
/// back as it survives an edit.
#[test]
fn converting_between_forms_carries_what_the_model_does_not_read() {
    let app = open(RICH.as_bytes());
    let packaged = app.save_bytes(Form::Package).expect("saves");
    let reopened = open(&packaged);
    let flat = String::from_utf8(reopened.save_bytes(Form::Flat).expect("saves")).unwrap();
    for kept in UNMODELLED {
        assert!(flat.contains(kept), "{kept} did not survive:\n{flat}");
    }
    assert_eq!(reopened.outline().len(), 1);
}

/// A document this program authored has no file to splice into, and saving it must still work.
#[test]
fn a_new_document_has_nothing_to_splice_and_writes_anyway() {
    let app = App::new();
    app.insert(0, BlockKind::Heading { level: 1 }, "Fresh")
        .expect("inserts");
    let out = app.save_bytes(Form::Flat).expect("saves");
    let back = odf::read(&out).expect("reads");
    assert_eq!(back.blocks[0].text(), "Fresh");
}

/// Two edits in one document are two lines, not a rewrite — and they must come out in file
/// order however they were made.
#[test]
fn two_edits_are_two_lines_and_stay_in_file_order() {
    let app = open(RICH.as_bytes());
    let view = app.get_viewport(0..app.block_count());
    let second = view
        .iter()
        .position(|b| b.text == "Second paragraph.")
        .expect("there");
    let first = view
        .iter()
        .position(|b| b.text == "First paragraph.")
        .expect("there");

    // Edited last-first on purpose: the patch list has to sort by position, not by edit order.
    app.set_text(second, "Second, edited.").expect("edits");
    app.set_text(first, "First, edited.").expect("edits");

    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    let (removed, added) = changed_lines(RICH, &out);
    assert_eq!(removed.len(), 2, "removed: {removed:#?}");
    assert_eq!(added.len(), 2, "added: {added:#?}");
    assert!(
        out.find("First, edited.") < out.find("Second, edited."),
        "the two edits landed out of order:\n{out}"
    );
}

/// **A footnote is a run the model keeps** (`Run::Note`): typing beside one rewrites the paragraph
/// from the model, and the note goes back as the file's own bytes, where the edit left it. Erasing
/// it — replacing the whole paragraph's text — is an edit like any other.
#[test]
fn typing_beside_a_footnote_keeps_it() {
    let note = "<text:note text:note-class=\"footnote\"><text:note-citation>1</text:note-citation>\
                <text:note-body><text:p>The note.</text:p></text:note-body></text:note>";
    let with_note = RICH.replace(
        "Second paragraph.</text:p>",
        &format!("Second{note} paragraph.</text:p>"),
    );
    let app = open(with_note.as_bytes());
    let view = app.get_viewport(0..app.block_count());
    let second = view
        .iter()
        .position(|b| b.text.starts_with("Second"))
        .expect("there");
    assert_eq!(
        view.get(second).unwrap().text,
        "Second1 paragraph.",
        "the mark is shown"
    );
    app.insert_text(
        grind_text::Caret {
            block: second,
            offset: 0,
        },
        "The ",
    )
    .expect("types");
    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    assert!(out.contains(&format!("The Second{note}")), "{out}");

    let app = open(with_note.as_bytes());
    app.set_text(second, "Second, edited.").expect("edits");
    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    assert!(
        !out.contains("text:note "),
        "erased with the text it stood in"
    );

    // A structural edit elsewhere leaves that paragraph's bytes alone, footnote and all.
    let app = open(with_note.as_bytes());
    app.insert(0, BlockKind::Paragraph, "new first")
        .expect("inserts");
    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    assert!(out.contains("<text:note-body><text:p>The note.</text:p></text:note-body>"));
}

/// A comment and the end of the range it covers are kept runs too, showing nothing — typing in
/// the paragraph that holds one writes both back.
#[test]
fn typing_beside_a_comment_keeps_it() {
    let comment =
        "<office:annotation office:name=\"c1\"><text:p>Check this.</text:p></office:annotation>";
    let with_comment = RICH.replace(
        "Second paragraph.</text:p>",
        &format!("Second {comment}para<office:annotation-end office:name=\"c1\"/>graph.</text:p>"),
    );
    let app = open(with_comment.as_bytes());
    let view = app.get_viewport(0..app.block_count());
    let second = view
        .iter()
        .position(|b| b.text.starts_with("Second"))
        .expect("there");
    assert_eq!(
        view.get(second).unwrap().text,
        "Second paragraph.",
        "a comment shows nothing"
    );
    app.insert_text(
        grind_text::Caret {
            block: second,
            offset: 0,
        },
        "The ",
    )
    .expect("types");
    let out = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8");
    assert!(out.contains(comment), "{out}");
    assert!(
        out.contains("<office:annotation-end office:name=\"c1\"/>"),
        "{out}"
    );
}

/// Text after a span whose style says nothing the model reads (a revision id) is not taken into
/// the span: typing at its end writes the span round what it held, and the text after it outside.
#[test]
fn text_after_a_span_stays_outside_it() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:officeooo="http://openoffice.org/2009/office" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
  <office:automatic-styles><style:style style:name="T1" style:family="text"><style:text-properties officeooo:rsid="000b4fa9"/></style:style></office:automatic-styles>
  <office:body>
    <office:text>
      <text:p><text:span text:style-name="T1">Revised</text:span> and kept.</text:p>
    </office:text>
  </office:body>
</office:document>"#;
    let app = open(doc.as_bytes());
    app.insert_text(
        grind_text::Caret {
            block: 0,
            offset: 17,
        },
        "!",
    )
    .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        saved.contains(r#"<text:p><text:span text:style-name="T1">Revised</text:span><text:s/>and kept.!</text:p>"#),
        "{saved}"
    );
}

/// A flat document of `body`, in one line, declaring `namespaces` beside the usual two.
fn one_line(namespaces: &str, body: &str) -> String {
    format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:vendor="urn:vendor" {namespaces} office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text"><office:automatic-styles></office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document>"#
    )
}

fn saved(app: &App) -> String {
    String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).expect("utf-8")
}

/// However close together the paragraphs stand, each edited one is replaced where it was.
#[test]
fn every_paragraph_edited_is_replaced_in_place() {
    for between in ["", "  <vendor:mark/>  "] {
        let body = |texts: &[&str]| {
            let paragraphs: Vec<String> = texts
                .iter()
                .map(|text| format!(r#"<text:p vendor:k="1">{text}</text:p>"#))
                .collect();
            one_line("", &paragraphs.join(between))
        };
        let app = open(body(&["a", "b"]).as_bytes());
        app.set_text(0, "x").unwrap();
        app.set_text(1, "y").unwrap();
        assert_eq!(saved(&app), body(&["x", "y"]));

        let alone = open(body(&["a"]).as_bytes());
        alone.set_text(0, "x").unwrap();
        assert_eq!(saved(&alone), body(&["x"]));
    }
}

const XLINK: &str = r#"xmlns:xlink="http://www.w3.org/1999/xlink""#;

#[test]
fn a_link_is_spliced_into_a_file_that_can_spell_one_and_regenerates_one_that_cannot() {
    let body = r#"<text:p vendor:k="1">here</text:p>  <text:p>other</text:p>"#;
    let linked = |namespaces: &str| {
        let app = open(one_line(namespaces, body).as_bytes());
        let caret = |offset| grind_text::Caret { block: 0, offset };
        app.set_link(caret(0), caret(4), Some("http://a.b/"))
            .unwrap();
        saved(&app)
    };
    assert_eq!(
        linked(XLINK),
        one_line(
            XLINK,
            r#"<text:p vendor:k="1"><text:a xlink:type="simple" xlink:href="http://a.b/">here</text:a></text:p>  <text:p>other</text:p>"#
        )
    );
    let regenerated = linked("");
    assert!(regenerated.contains(XLINK), "{regenerated}");
    let back = open(regenerated.as_bytes());
    let view = back.get_viewport(0..1);
    let href = view.iter().next().unwrap().runs[0].href.clone();
    assert_eq!(href.as_deref(), Some("http://a.b/"));
}

/// A break is a style of `style:` and `fo:` prefixes, spliced only where the file has both.
#[test]
fn a_page_break_reads_back_whatever_the_file_calls_its_namespaces() {
    const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
    const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
    let body = r#"<text:p vendor:k="1">one</text:p>   <text:p>two</text:p>"#;
    for (style, fo) in [("style", "fo"), ("s", "fo"), ("style", "f"), ("s", "f")] {
        let namespaces = format!(r#"xmlns:{style}="{STYLE}" xmlns:{fo}="{FO}""#);
        let app = open(one_line(&namespaces, body).as_bytes());
        app.set_page_break(1, true).unwrap();
        let out = saved(&app);
        let back = open(out.as_bytes());
        assert!(back.starts_page(1) && !back.starts_page(0), "{out}");
        assert_eq!(
            out.contains(r#"vendor:k="1">one</text:p>   <text:p"#),
            (style, fo) == ("style", "fo"),
            "spliced: {out}"
        );
    }
}

/// A look the file has no style for is one of ours beside the file's own, under a name none of
/// them has, spliced only where the file has both prefixes.
#[test]
fn a_new_look_reads_back_whatever_the_file_calls_its_namespaces() {
    const STYLE: &str = "urn:oasis:names:tc:opendocument:xmlns:style:1.0";
    const FO: &str = "urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0";
    for (style, fo) in [("style", "fo"), ("s", "fo"), ("style", "f"), ("s", "f")] {
        let namespaces = format!(r#"xmlns:{style}="{STYLE}" xmlns:{fo}="{FO}""#);
        let italic = format!(
            r#"<{style}:style {style}:name="T1" {style}:family="text"><{style}:text-properties {fo}:font-style="italic"/></{style}:style>"#
        );
        let file = |styles: &str, one: &str| {
            let body = format!(r#"<text:p vendor:k="1">{one}</text:p>   <text:p>two</text:p>"#);
            one_line(&namespaces, &body).replace(
                "<office:automatic-styles>",
                &format!("<office:automatic-styles>{styles}"),
            )
        };
        let app = open(file(&italic, "one").as_bytes());
        let caret = |offset| grind_text::Caret { block: 0, offset };
        let bold = grind_text::CharStyle {
            font_weight: Some("bold".to_owned()),
            ..grind_text::CharStyle::default()
        };
        app.set_char_style(caret(0), caret(3), &bold).unwrap();
        let out = saved(&app);
        let look = open(out.as_bytes()).char_style(caret(0), caret(3)).unwrap();
        assert_eq!(look.font_weight.as_deref(), Some("bold"), "{out}");
        if (style, fo) == ("style", "fo") {
            let ours = r#"<style:style style:name="T2" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>"#;
            assert_eq!(
                out,
                file(
                    &format!("{italic}{ours}"),
                    r#"<text:span text:style-name="T2">one</text:span>"#
                )
            );
        }
    }
}

/// A document declares the prefixes it spells and no others.
#[test]
fn a_document_that_formats_nothing_declares_no_style_prefixes() {
    let app = App::new();
    app.set_text(0, "plain").unwrap();
    let out = saved(&app);
    assert!(
        !out.contains("xmlns:style=") && !out.contains("xmlns:fo="),
        "{out}"
    );
}
