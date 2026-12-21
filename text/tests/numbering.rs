// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! List labels — a list item's number or its style's bullet — derived from its list style and
//! its place in the list, and never stored (`grind_text::numbering`). Every expectation below is
//! what LibreOffice 26.8 drew for the same document (`doc/odt-format.md` §5c, facts 15 and 81).

use grind_text::{App, BlockKind, Caret, Form};

const LISTS: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1">
 <text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="1"/>
 <text:list-level-style-number text:level="2" style:num-suffix=")" style:num-format="a" text:display-levels="2"/>
 <text:list-level-style-number text:level="3" style:num-prefix="(" style:num-suffix=")" style:num-format="i"/>
</text:list-style>
<text:list-style style:name="L2">
 <text:list-level-style-bullet text:level="1" text:bullet-char="–"/>
 <text:list-level-style-number text:level="2" style:num-format="A" style:num-suffix="."/>
</text:list-style>
<text:list-style style:name="L3">
 <text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="I" text:start-value="4"/>
</text:list-style>
<text:list-style style:name="L4">
 <text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="001, 002, 003, ..." text:start-value="9"/>
</text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1">
 <text:list-item><text:p>one</text:p>
  <text:list><text:list-item><text:p>one-a</text:p></text:list-item><text:list-item><text:p>one-b</text:p>
   <text:list><text:list-item><text:p>deep1</text:p></text:list-item><text:list-item><text:p>deep2</text:p></text:list-item></text:list>
  </text:list-item></text:list></text:list-item>
 <text:list-item><text:p>two</text:p><text:p>two, again</text:p><text:list><text:list-item><text:p>two-a</text:p></text:list-item></text:list></text:list-item>
 <text:list-header><text:p>header</text:p></text:list-header>
 <text:list-item><text:p>three</text:p></text:list-item>
</text:list>
<text:p>between</text:p>
<text:list text:style-name="L1"><text:list-item><text:p>restart</text:p></text:list-item></text:list>
<text:list text:style-name="L1" text:continue-numbering="true"><text:list-item><text:p>continued</text:p></text:list-item></text:list>
<text:list text:style-name="L1"><text:list-item text:start-value="7"><text:p>seven</text:p></text:list-item><text:list-item><text:p>eight</text:p></text:list-item></text:list>
<text:list text:style-name="L2"><text:list-item><text:p>dash</text:p><text:list><text:list-item><text:p>capA</text:p></text:list-item></text:list></text:list-item></text:list>
<text:list text:style-name="L3"><text:list-item><text:p>four</text:p></text:list-item><text:list-item><text:p>five</text:p></text:list-item></text:list>
<text:list text:style-name="L4"><text:list-item><text:p>nine</text:p></text:list-item><text:list-item><text:p>ten</text:p></text:list-item></text:list>
<text:list><text:list-item><text:p>nostyle</text:p></text:list-item></text:list>
<text:list text:style-name="L1"><text:list-item><text:list><text:list-item><text:p>skipped</text:p></text:list-item></text:list></text:list-item></text:list>
</office:text></office:body></office:document>"#;

fn shown(app: &App) -> Vec<(String, Option<String>)> {
    app.get_viewport(0..app.block_count())
        .iter()
        .map(|view| (view.text.clone(), view.mark().map(str::to_owned)))
        .collect()
}

#[test]
fn every_label_is_the_one_libreoffice_draws() {
    let app = App::new();
    app.open_bytes("lists.fodt", LISTS.as_bytes())
        .expect("opens");
    let expected = [
        ("one", Some("1.")),
        ("one-a", Some("1.a)")),
        ("one-b", Some("1.b)")),
        ("deep1", Some("(i)")),
        ("deep2", Some("(ii)")),
        ("two", Some("2.")),
        ("two, again", None),
        ("two-a", Some("2.a)")),
        ("header", None),
        ("three", Some("3.")),
        ("between", None),
        ("restart", Some("1.")),
        ("continued", Some("2.")),
        ("seven", Some("7.")),
        ("eight", Some("8.")),
        ("dash", Some("–")),
        ("capA", Some("A.")),
        ("four", Some("IV.")),
        ("five", Some("V.")),
        // Zero-padded (fact 81).
        ("nine", Some("009.")),
        ("ten", Some("010.")),
        // LibreOffice draws nothing for a list naming no style; grind draws its own bullet, which
        // every list it writes would otherwise lose.
        ("nostyle", Some("\u{2022}")),
        ("skipped", Some("1.a)")),
    ];
    let got = shown(&app);
    let got: Vec<(&str, Option<&str>)> = got
        .iter()
        .map(|(t, m)| (t.as_str(), m.as_deref()))
        .collect();
    assert_eq!(got, expected);
}

/// An item made by editing has no list of its own in the file; it takes the one of the item
/// before it, so Enter in a numbered list numbers the new item and moves the rest along.
#[test]
fn a_new_item_numbers_itself_and_the_items_after_it_move() {
    let app = App::new();
    app.open_bytes("lists.fodt", LISTS.as_bytes())
        .expect("opens");
    let caret = grind_text::Caret {
        block: 0,
        offset: 3,
    };
    app.split_block(caret).expect("splits");
    let got = shown(&app);
    assert_eq!(got[1].1.as_deref(), Some("2."), "{got:?}");
    assert_eq!(got[6].0, "two");
    assert_eq!(got[6].1.as_deref(), Some("3."), "{got:?}");
}

/// A new list is written with a bullet list style of its own — LibreOffice draws a list naming no
/// style with no mark (fact 15) — and reads back wearing the marks every window draws; a file's
/// own list keeps its style through the same save.
#[test]
fn a_new_list_is_written_with_a_style_that_draws_its_bullets() {
    let app = App::new();
    app.insert(1, BlockKind::bullet(1), "item")
        .expect("inserts");
    app.insert(2, BlockKind::bullet(2), "deeper")
        .expect("inserts");
    // Placed as LibreOffice places its own new list: a quarter inch further in per level, the
    // label hanging before a tab to the text.
    let views: Vec<_> = app.get_viewport(1..3).iter().cloned().collect();
    let indent = |view| app.level_indent(view).expect("a list level");
    let first = indent(&views[0]);
    assert_eq!(first.margin_left.as_deref(), Some("1.270cm"));
    assert_eq!(first.text_indent.as_deref(), Some("-0.635cm"));
    assert_eq!(first.tab.as_deref(), Some("1.270cm"));
    assert_eq!(first.followed_by.as_deref(), Some("listtab"));
    assert_eq!(indent(&views[1]).margin_left.as_deref(), Some("1.905cm"));
    let bytes = app.save_bytes(Form::Flat).expect("saves");
    let xml = String::from_utf8_lossy(&bytes);
    assert!(
        xml.contains(r#"<text:list text:style-name="Lgrind1">"#),
        "{xml}"
    );
    assert_eq!(
        xml.matches(r#"<text:list-style style:name="Lgrind1">"#)
            .count(),
        1
    );

    let back = App::new();
    back.open_bytes("new.fodt", &bytes).expect("reopens");
    let marks: Vec<Option<String>> = shown(&back).into_iter().map(|(_, m)| m).collect();
    assert_eq!(
        marks,
        [None, Some("\u{2022}".into()), Some("\u{25e6}".into())]
    );

    // Saved again with one more item, the style is declared once, not twice.
    back.insert(3, BlockKind::bullet(1), "more")
        .expect("inserts");
    let again = String::from_utf8_lossy(&back.save_bytes(Form::Flat).expect("saves")).into_owned();
    assert_eq!(
        again
            .matches(r#"<text:list-style style:name="Lgrind1">"#)
            .count(),
        1
    );

    let file = App::new();
    file.open_bytes("lists.fodt", LISTS.as_bytes())
        .expect("opens");
    file.insert(0, BlockKind::Paragraph, "before")
        .expect("inserts");
    let saved = String::from_utf8_lossy(&file.save_bytes(Form::Flat).expect("saves")).into_owned();
    assert!(
        saved.contains(r#"<text:list text:style-name="L3">"#),
        "{saved}"
    );
    // And it reads back numbered as it was: lists that followed one another stay several, a
    // header stays one, a start value and an item's second paragraph are kept. Each of the
    // three was lost by a regenerating save until the fold learnt them.
    let reread = App::new();
    reread
        .open_bytes("lists.fodt", saved.as_bytes())
        .expect("reopens");
    assert_eq!(shown(&reread), shown(&file));
    assert!(saved.contains("<text:list-header>") && saved.contains(r#"text:start-value="7""#));
}

/// A list made here is written one step further in per element, so the flat file reads and diffs
/// as an outline (`doc/flat-first.md`).
#[test]
fn a_new_list_is_written_indented_by_its_nesting() {
    let app = App::new();
    app.insert(1, BlockKind::bullet(1), "a").expect("inserts");
    app.insert(2, BlockKind::bullet(2), "b").expect("inserts");
    app.insert(3, BlockKind::bullet(2), "c").expect("inserts");
    app.insert(4, BlockKind::bullet(1), "d").expect("inserts");
    app.insert(5, BlockKind::number(1), "e").expect("inserts");
    app.insert(6, BlockKind::Paragraph, "f").expect("inserts");
    let xml = String::from_utf8(app.save_bytes(Form::Flat).expect("saves")).unwrap();
    let start = xml.find("    <text:p/>").expect("the body");
    let end = xml.find("  </office:text>").expect("its end");
    assert_eq!(
        &xml[start..end],
        r#"    <text:p/>
    <text:list text:style-name="Lgrind1">
     <text:list-item>
      <text:p>a</text:p>
      <text:list>
       <text:list-item>
        <text:p>b</text:p>
       </text:list-item>
       <text:list-item>
        <text:p>c</text:p>
       </text:list-item>
      </text:list>
     </text:list-item>
     <text:list-item>
      <text:p>d</text:p>
     </text:list-item>
    </text:list>
    <text:list text:style-name="Lgrind2">
     <text:list-item>
      <text:p>e</text:p>
     </text:list-item>
    </text:list>
    <text:p>f</text:p>
"#
    );
}

/// Nested lists and lists side by side, as LibreOffice numbers them (`doc/odt-format.md` §5c
/// fact 87): a nested list starts over whatever its style, and a list continues only one of its
/// own style that nothing but paragraphs separates it from.
#[test]
fn nested_lists_start_over_and_only_the_same_style_continues() {
    let body = r#"
<text:list text:style-name="N"><text:list-item><text:p>a1</text:p>
 <text:list text:style-name="B"><text:list-item><text:p>dot</text:p></text:list-item></text:list>
 <text:list text:style-name="N"><text:list-item><text:p>n1</text:p></text:list-item><text:list-item><text:p>n2</text:p></text:list-item></text:list>
 <text:list text:style-name="N"><text:list-item><text:p>over</text:p></text:list-item></text:list>
</text:list-item><text:list-item><text:p>a2</text:p></text:list-item></text:list>
<text:p>between</text:p>
<text:list text:style-name="N" text:continue-numbering="true"><text:list-item><text:p>a3</text:p></text:list-item></text:list>
<text:list text:style-name="B"><text:list-item><text:p>bullet</text:p></text:list-item></text:list>
<text:list text:style-name="N" text:continue-numbering="true"><text:list-item><text:p>anew</text:p></text:list-item></text:list>"#;
    let head = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="N"><text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="1"/><text:list-level-style-number text:level="2" style:num-suffix="." style:num-format="1"/></text:list-style>
<text:list-style style:name="B"><text:list-level-style-bullet text:level="1" text:bullet-char="•"/><text:list-level-style-bullet text:level="2" text:bullet-char="•"/></text:list-style>
</office:automatic-styles><office:body><office:text>"#;
    let app = App::new();
    let file = format!("{head}{body}</office:text></office:body></office:document>");
    app.open_bytes("n.fodt", file.as_bytes()).expect("opens");
    let marks: Vec<Option<String>> = shown(&app).into_iter().map(|(_, m)| m).collect();
    let want = ["1.", "•", "1.", "2.", "1.", "2.", "", "3.", "•", "1."]
        .map(|m| Some(m.to_owned()).filter(|m| !m.is_empty()));
    assert_eq!(marks, want);
}

/// A list numbered here is written with LibreOffice's own new numbered list (§5c fact 86).
#[test]
fn a_numbered_list_is_written_with_a_style_that_numbers_it() {
    let app = App::new();
    for (index, text) in ["one", "two", "deeper", "three"].iter().enumerate() {
        let depth = 1 + u32::from(*text == "deeper");
        app.insert(index, BlockKind::number(depth), text)
            .expect("inserts");
    }
    let bytes = app.save_bytes(Form::Flat).expect("saves");
    let xml = String::from_utf8_lossy(&bytes);
    assert!(
        xml.contains(r#"<text:list text:style-name="Lgrind2">"#),
        "{xml}"
    );
    assert!(
        !xml.contains("Lgrind1"),
        "no bullets, so no bullet style: {xml}"
    );
    let back = App::new();
    back.open_bytes("new.fodt", &bytes).expect("reopens");
    let marks: Vec<String> = shown(&back).into_iter().filter_map(|(_, m)| m).collect();
    assert_eq!(marks, ["1.", "2.", "1.", "3."]);
    assert_eq!(
        back.get_viewport(0..1).get(0).expect("a block").kind,
        BlockKind::number(1)
    );
}

/// Enter goes on numbering, Enter on an empty item ends the list, and a list typed after the
/// paragraph that follows starts again.
#[test]
fn a_typed_list_ends_and_the_next_starts_again() {
    let app = App::new();
    let type_at = |caret, text: &str| {
        text.chars().fold(caret, |at, c| {
            app.type_markdown(at, &c.to_string(), None)
                .expect("types")
                .caret
        })
    };
    let start = Caret {
        block: 0,
        offset: 0,
    };
    let one = type_at(start, "1. one");
    let two = type_at(app.enter(one).expect("enters"), "two");
    let empty = app.enter(two).expect("enters");
    let after = type_at(app.enter(empty).expect("ends the list"), "after");
    type_at(app.enter(after).expect("enters"), "1) again");
    let marks: Vec<Option<String>> = shown(&app).into_iter().map(|(_, m)| m).collect();
    let number = |n: &str| Some(n.to_owned());
    assert_eq!(marks, [number("1."), number("2."), None, number("1.")]);
}

/// A level the list's style leaves out counts with LibreOffice's `1.` (§5c fact 88).
#[test]
fn a_level_the_style_leaves_out_is_a_plain_number() {
    let app = App::new();
    let file = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:automatic-styles>
  <text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="A" style:num-suffix=")"/></text:list-style>
 </office:automatic-styles>
 <office:body><office:text>
  <text:list text:style-name="L1">
   <text:list-item><text:p>outer</text:p>
    <text:list><text:list-item><text:p>inner</text:p></text:list-item><text:list-item><text:p>next</text:p></text:list-item></text:list>
   </text:list-item>
  </text:list>
 </office:text></office:body>
</office:document>"#;
    app.open_bytes("levels.fodt", file.as_bytes())
        .expect("opens");
    let marks: Vec<Option<String>> = shown(&app).into_iter().map(|(_, mark)| mark).collect();
    let some = |mark: &str| Some(mark.to_owned());
    assert_eq!(marks, [some("A)"), some("1."), some("2.")]);
}

/// Switching a list switches every item beside the caret's, leaves the lists nested in it, and is
/// one undo step.
#[test]
fn a_list_switches_whole() {
    let app = App::new();
    app.open_bytes("lists.fodt", LISTS.as_bytes())
        .expect("opens");
    let before = shown(&app);
    app.set_list(5..6, false).expect("switches");
    let marks: Vec<Option<String>> = shown(&app).into_iter().map(|(_, m)| m).collect();
    let dot = Some("\u{2022}".to_owned());
    assert_eq!(
        (&marks[0], &marks[5], &marks[6], &marks[9]),
        (&dot, &dot, &None, &dot),
        "{marks:?}"
    );
    assert_eq!(marks[8], None, "a header stays one");
    assert_eq!(marks[1].as_deref(), Some("1.a)"), "{marks:?}");
    assert_eq!(
        marks[7].as_deref(),
        Some("2.a)"),
        "a list nested in a switched item still counts under it"
    );
    assert_eq!(marks[11].as_deref(), Some("1."), "the next list is another");
    assert!(app.undo());
    assert_eq!(shown(&app), before);

    app.set_list(10..11, true)
        .expect("a paragraph becomes an item");
    let view = app.get_viewport(10..11);
    assert_eq!(view.get(10).expect("a block").kind, BlockKind::number(1));
}

/// What is shown is what is saved: after any run of list edits, on a file's lists and on new
/// ones, the document read back wears the same marks.
#[test]
fn every_list_edit_reads_back_as_it_was_shown() {
    // A label showing the level above it (`2.a)`) loses that number when a paragraph comes
    // between the two (`odf::write`), so none does here.
    let file = LISTS.replace(r#" text:display-levels="2""#, "");
    let mut seed = 7u64;
    let mut next = |below: usize| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        (seed >> 33) as usize % below
    };
    for round in 0..1000 {
        let app = App::new();
        if round % 2 == 0 {
            app.open_bytes("lists.fodt", file.as_bytes())
                .expect("opens");
        } else {
            for index in 0..8 {
                app.insert(index, BlockKind::Paragraph, &format!("p{index}"))
                    .expect("inserts");
            }
        }
        let mut edits = Vec::new();
        for _ in 0..=next(6) {
            let index = next(app.block_count());
            let depth = 1 + next(3) as u32;
            let numbered = next(2) == 1;
            let edit = next(6);
            match edit {
                0 => app.set_kind(index, BlockKind::ListItem { depth, numbered }),
                1 => app.set_list(index..index + 1, numbered),
                2 => app.insert(index, BlockKind::ListItem { depth, numbered }, "new"),
                3 => app.insert(index, BlockKind::Paragraph, "new"),
                4 => app.delete(index..index + 1).map(|_| ()),
                _ => app.set_kind(index, BlockKind::Paragraph),
            }
            .expect("edits");
            edits.push((edit, index, depth, numbered));
        }
        let bytes = app.save_bytes(Form::Flat).expect("saves");
        let back = App::new();
        back.open_bytes("back.fodt", &bytes).expect("reopens");
        assert_eq!(
            shown(&back),
            shown(&app),
            "round {round}: {edits:?}\n{}",
            String::from_utf8_lossy(&bytes)
        );
    }
}

/// A numbered item put in a file's list, after a bulleted one at its depth, wears that list's style
/// and counts from its level's start, and is saved where it is shown.
#[test]
fn a_new_item_in_a_files_list_wears_its_style() {
    let app = App::new();
    app.open_bytes("lists.fodt", LISTS.as_bytes())
        .expect("opens");
    app.insert(1, BlockKind::bullet(2), "bullet")
        .expect("inserts");
    app.insert(2, BlockKind::number(2), "number")
        .expect("inserts");
    let shows = shown(&app);
    let marks: Vec<Option<&str>> = shows[..5].iter().map(|(_, m)| m.as_deref()).collect();
    assert_eq!(
        marks,
        [
            Some("1."),
            Some("\u{25e6}"),
            Some("1.a)"),
            Some("1.b)"),
            Some("1.c)")
        ]
    );
    let back = App::new();
    back.open_bytes("lists.fodt", &app.save_bytes(Form::Flat).expect("saves"))
        .expect("reopens");
    assert_eq!(shown(&back), shows);
}

/// A heading in a list is labelled only where an item's first paragraph is: not as the item's
/// later paragraph, and not in a list header.
#[test]
fn a_heading_in_a_list_is_labelled_only_where_an_item_starts() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1">
 <text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="1"/>
</text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1">
 <text:list-item><text:p>one</text:p><text:h text:outline-level="1">later</text:h></text:list-item>
 <text:list-header><text:h text:outline-level="1">header</text:h></text:list-header>
 <text:list-item><text:h text:outline-level="1">two</text:h></text:list-item>
 <text:list-item><text:p>three</text:p></text:list-item>
</text:list>
</office:text></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("headings.fodt", doc.as_bytes())
        .expect("opens");
    let labels: Vec<Option<String>> = app
        .get_viewport(0..app.block_count())
        .iter()
        .map(|view| view.label.clone())
        .collect();
    let some = |label: &str| Some(label.to_owned());
    assert_eq!(
        labels,
        [some("1."), some(""), some(""), some("2."), some("3.")]
    );
}

/// A heading read inside a list is numbered by the list (`doc/odt-format.md` §5c fact 23), and
/// a document written again after a structural edit keeps it there, numbered as before.
#[test]
fn a_heading_in_a_list_stays_in_it_when_the_body_is_written_again() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
  <office:styles>
    <text:list-style style:name="Outline">
      <text:list-level-style-number text:level="1" style:num-format="1" text:display-levels="1"/>
      <text:list-level-style-number text:level="2" style:num-format="1" text:display-levels="2"/>
    </text:list-style>
  </office:styles>
  <office:body>
    <office:text>
      <text:p>A paragraph to split.</text:p>
      <text:list text:style-name="Outline">
        <text:list-item>
          <text:h text:outline-level="3">First</text:h>
          <text:list><text:list-item><text:h text:outline-level="3">Second</text:h></text:list-item></text:list>
        </text:list-item>
        <text:list-item><text:h text:outline-level="3">Third</text:h></text:list-item>
      </text:list>
    </office:text>
  </office:body>
</office:document>"#;
    let labels = |app: &App| -> Vec<(String, Option<String>)> {
        app.get_viewport(0..app.block_count())
            .iter()
            .filter(|view| matches!(view.kind, BlockKind::Heading { .. }))
            .map(|view| (view.text.clone(), view.label.clone()))
            .collect()
    };
    let app = App::new();
    app.open_bytes("listed.fodt", doc.as_bytes()).unwrap();
    let read = labels(&app);
    assert_eq!(
        read,
        [
            ("First".into(), Some("1".into())),
            ("Second".into(), Some("1.1".into())),
            ("Third".into(), Some("2".into())),
        ]
    );
    app.split_block(Caret {
        block: 0,
        offset: 2,
    })
    .unwrap();
    assert_eq!(labels(&app), read);
    let again = App::new();
    again
        .open_bytes("again.fodt", &app.save_bytes(Form::Flat).unwrap())
        .unwrap();
    assert_eq!(labels(&again), read);
}

/// Headings each in a list of their own, every list after the first continuing the numbering
/// (`text:continue-numbering`, as LibreOffice writes a numbered heading style), count on after a
/// structural edit and a save.
#[test]
fn headings_in_lists_that_continue_count_on_when_written_again() {
    let list = |continues: bool, text: &str| {
        let attribute = if continues {
            r#" text:continue-numbering="true""#
        } else {
            ""
        };
        format!(
            r#"<text:list text:style-name="ABC"{attribute}><text:list-item><text:h text:style-name="Numbered" text:outline-level="1">{text}</text:h></text:list-item></text:list><text:p>Body of {text}.</text:p>"#
        )
    };
    let doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
  <office:styles>
    <style:style style:name="Numbered" style:family="paragraph" style:list-style-name="ABC"/>
    <text:list-style style:name="ABC"><text:list-level-style-number text:level="1" style:num-format="A"/></text:list-style>
  </office:styles>
  <office:body><office:text>{}{}{}</office:text></office:body>
</office:document>"#,
        list(false, "One"),
        list(true, "Two"),
        list(true, "Three")
    );
    let labels = |app: &App| -> Vec<Option<String>> {
        app.get_viewport(0..app.block_count())
            .iter()
            .filter(|view| matches!(view.kind, BlockKind::Heading { .. }))
            .map(|view| view.label.clone())
            .collect()
    };
    let app = App::new();
    app.open_bytes("continued.fodt", doc.as_bytes()).unwrap();
    let read = labels(&app);
    assert_eq!(read, [Some("A".into()), Some("B".into()), Some("C".into())]);
    app.split_block(Caret {
        block: 1,
        offset: 2,
    })
    .unwrap();
    assert_eq!(labels(&app), read);
    let saved = app.save_bytes(Form::Flat).unwrap();
    let again = App::new();
    again.open_bytes("again.fodt", &saved).unwrap();
    assert_eq!(labels(&again), read, "{}", String::from_utf8_lossy(&saved));
}

/// A heading split in a list leaves both halves in it, each an item of its own, as they are once
/// written and read again; undo takes the second out of the list with it.
#[test]
fn a_heading_split_in_a_list_stays_in_it_both_halves() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
  <office:styles>
    <text:list-style style:name="Outline">
      <text:list-level-style-number text:level="1" style:num-format="1" text:display-levels="1"/>
      <text:list-level-style-number text:level="2" style:num-format="1" text:display-levels="2"/>
    </text:list-style>
  </office:styles>
  <office:body>
    <office:text>
      <text:list text:style-name="Outline">
        <text:list-item>
          <text:h text:outline-level="3">First</text:h>
          <text:list><text:list-item><text:h text:outline-level="3">Second</text:h></text:list-item></text:list>
        </text:list-item>
        <text:list-item><text:h text:outline-level="3">Third</text:h></text:list-item>
      </text:list>
    </office:text>
  </office:body>
</office:document>"#;
    let labels = |app: &App| -> Vec<(String, Option<String>)> {
        app.get_viewport(0..app.block_count())
            .iter()
            .map(|view| (view.text.clone(), view.label.clone()))
            .collect()
    };
    let reopened = |app: &App| {
        let again = App::new();
        again
            .open_bytes("again.fodt", &app.save_bytes(Form::Flat).unwrap())
            .unwrap();
        labels(&again)
    };
    let app = App::new();
    app.open_bytes("listed.fodt", doc.as_bytes()).unwrap();
    let read = labels(&app);
    for at in [(0, 2), (1, 3), (2, 1)] {
        app.split_block(Caret {
            block: at.0,
            offset: at.1,
        })
        .unwrap();
        let split = labels(&app);
        assert_eq!(split, reopened(&app), "split at {at:?}");
        assert!(split.iter().all(|(_, label)| label.is_some()), "{split:?}");
        assert!(app.undo());
        assert_eq!(labels(&app), read);
        assert!(app.redo());
        assert_eq!(labels(&app), split);
        assert!(app.undo());
    }
    app.break_page(Caret {
        block: 0,
        offset: 2,
    })
    .unwrap();
    assert_eq!(labels(&app), reopened(&app));
}

/// An item made a heading leaves its list; the items after it are written in a list that continues
/// the one before, so every level counts on as it did (`doc/odt-format.md` §5c fact 90).
#[test]
fn the_items_after_one_made_a_heading_count_on_when_written_again() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
<office:automatic-styles>
<text:list-style style:name="L1">
 <text:list-level-style-number text:level="1" style:num-suffix="." style:num-format="1"/>
 <text:list-level-style-number text:level="2" style:num-suffix="." style:num-format="1" text:display-levels="2"/>
 <text:list-level-style-number text:level="3" style:num-suffix="." style:num-format="1" text:display-levels="3"/>
</text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1">
 <text:list-item><text:p>one</text:p></text:list-item>
 <text:list-item><text:p>two</text:p>
  <text:list>
   <text:list-item><text:p>two-a</text:p></text:list-item>
   <text:list-item><text:p>two-b</text:p>
    <text:list><text:list-item><text:p>deep</text:p></text:list-item></text:list>
   </text:list-item>
   <text:list-item><text:p>two-c</text:p></text:list-item>
  </text:list>
 </text:list-item>
 <text:list-item><text:p>three</text:p></text:list-item>
</text:list>
</office:text></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("items.fodt", doc.as_bytes()).unwrap();
    app.set_kind(3, BlockKind::Heading { level: 2 }).unwrap();
    let edited = shown(&app);
    assert_eq!(
        edited,
        [
            ("one".into(), Some("1.".into())),
            ("two".into(), Some("2.".into())),
            ("two-a".into(), Some("2.1.".into())),
            ("two-b".into(), None),
            ("deep".into(), Some("2.1.1.".into())),
            ("two-c".into(), Some("2.2.".into())),
            ("three".into(), Some("3.".into())),
        ]
    );
    let saved = app.save_bytes(Form::Flat).unwrap();
    let again = App::new();
    again.open_bytes("again.fodt", &saved).unwrap();
    assert_eq!(shown(&again), edited, "{}", String::from_utf8_lossy(&saved));
}

/// Switching a list stops where the list does: at an item of the other kind at its depth, and at
/// the edge of its table cell.
#[test]
fn a_switch_stops_at_the_list_of_the_other_kind() {
    let app = App::new();
    app.insert(1, BlockKind::bullet(1), "a").expect("inserts");
    app.insert(2, BlockKind::number(1), "b").expect("inserts");
    app.insert(3, BlockKind::bullet(1), "c").expect("inserts");
    app.set_list(1..2, true).expect("switches");
    let kinds: Vec<BlockKind> = app
        .get_viewport(1..4)
        .iter()
        .map(|v| v.kind.clone())
        .collect();
    assert_eq!(
        kinds,
        [
            BlockKind::number(1),
            BlockKind::number(1),
            BlockKind::bullet(1)
        ]
    );

    let cells = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:body><office:text><table:table table:name="T"><table:table-column table:number-columns-repeated="2"/><table:table-row>
<table:table-cell><text:list><text:list-item><text:p>left</text:p></text:list-item></text:list></table:table-cell>
<table:table-cell><text:list><text:list-item><text:p>right</text:p></text:list-item></text:list></table:table-cell>
</table:table-row></table:table></office:text></office:body></office:document>"#;
    let table = App::new();
    table
        .open_bytes("cells.fodt", cells.as_bytes())
        .expect("opens");
    let before = table.get_viewport(1..2).iter().next().unwrap().kind.clone();
    table
        .set_list(
            0..1,
            !matches!(before, BlockKind::ListItem { numbered: true, .. }),
        )
        .expect("switches");
    assert_eq!(table.get_viewport(1..2).iter().next().unwrap().kind, before);
}

/// A list level's picture bullet and its label's character style are what the level names
/// (`doc/odt-format.md` §5c facts 41 and 85).
#[test]
fn a_level_names_its_picture_and_its_labels_style() {
    let doc = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:styles>
<style:style style:name="Red" style:family="text"><style:text-properties fo:color="#ff0000"/></style:style>
</office:styles>
<office:automatic-styles>
<text:list-style style:name="L1">
 <text:list-level-style-image text:level="1"><style:list-level-properties fo:width="0.3cm" fo:height="0.3cm"/><office:binary-data>iVBORw0KGgo=</office:binary-data></text:list-level-style-image>
 <text:list-level-style-number text:level="2" text:style-name="Red" style:num-format="1" style:num-suffix="."/>
</text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1"><text:list-item><text:p>pictured</text:p>
<text:list><text:list-item><text:p>red</text:p></text:list-item></text:list></text:list-item></text:list>
</office:text></office:body></office:document>"##;
    let app = App::new();
    app.open_bytes("levels.fodt", doc.as_bytes())
        .expect("opens");
    let views: Vec<_> = app.get_viewport(0..2).iter().cloned().collect();
    let picture = app.level_picture(&views[0]).expect("a picture bullet");
    assert!(!picture.data.is_empty());
    assert_eq!(picture.width.as_deref(), Some("0.3cm"));
    assert_eq!(app.level_picture(&views[1]), None);
    let look = app.label_look(&views[1]).expect("the level names a style");
    assert_eq!(look.color.as_deref(), Some("#ff0000"));
    assert_eq!(app.label_look(&views[0]), None);
}

/// A picture bullet in a package is the part its level names.
#[test]
fn a_level_picture_in_a_package_is_the_part_it_names() {
    let content = br#"<?xml version="1.0"?>
<office:document-content xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:version="1.4">
<office:automatic-styles><text:list-style style:name="L1"><text:list-level-style-image text:level="1" xlink:href="Pictures/dot.png"/></text:list-style></office:automatic-styles>
<office:body><office:text><text:list text:style-name="L1"><text:list-item><text:p>pictured</text:p></text:list-item></text:list></office:text></office:body>
</office:document-content>"#;
    let png = b"\x89PNG\r\n\x1a\nrest";
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in [
        ("mimetype", &b"application/vnd.oasis.opendocument.text"[..]),
        ("content.xml", &content[..]),
        ("Pictures/dot.png", &png[..]),
    ] {
        zip.start_file(name, stored).unwrap();
        std::io::Write::write_all(&mut zip, bytes).unwrap();
    }
    let app = App::new();
    app.open_bytes("levels.odt", &zip.finish().unwrap().into_inner())
        .expect("opens");
    let view = app.get_viewport(0..1).iter().next().cloned().unwrap();
    let picture = app.level_picture(&view).expect("a picture bullet");
    assert_eq!(*picture.data, png);
}

/// A heading split in a list makes its second half an item of its own that counts on: not
/// restarting at the first half's start value, and an item even where the first half was an
/// item's later paragraph. A nested one stays nested, and a split paragraph item is two items.
#[test]
fn the_second_half_of_a_split_heading_counts_on() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4">
<office:automatic-styles><text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-number text:level="2" style:num-format="a" style:num-suffix=")"/></text:list-style></office:automatic-styles>
<office:body><office:text><text:list text:style-name="L1">
<text:list-item text:start-value="5"><text:h text:outline-level="1">Five</text:h></text:list-item>
<text:list-item><text:p>item</text:p><text:h text:outline-level="1">Later</text:h></text:list-item>
<text:list-item><text:p>plain</text:p><text:list><text:list-item><text:h text:outline-level="2">Deep</text:h></text:list-item></text:list></text:list-item>
<text:list-item><text:p>last</text:p></text:list-item>
</text:list></office:text></office:body></office:document>"#;
    let labels = |app: &App| -> Vec<String> {
        app.get_viewport(0..app.block_count())
            .iter()
            .map(|view| view.label.clone().unwrap_or_default())
            .collect()
    };
    let split = |block, offset| {
        let app = App::new();
        app.open_bytes("split.fodt", doc.as_bytes()).unwrap();
        app.split_block(Caret { block, offset }).unwrap();
        let again = App::new();
        again
            .open_bytes("again.fodt", &app.save_bytes(Form::Flat).unwrap())
            .unwrap();
        assert_eq!(labels(&again), labels(&app), "saved as shown");
        labels(&app)
    };
    assert_eq!(split(0, 2), ["5.", "6.", "7.", "", "8.", "a)", "9."]);
    assert_eq!(split(2, 2), ["5.", "6.", "", "7.", "8.", "a)", "9."]);
    assert_eq!(split(3, 2), ["5.", "6.", "", "7.", "8.", "a)", "9."]);
    assert_eq!(split(4, 2), ["5.", "6.", "", "7.", "a)", "b)", "8."]);
}

/// A list that names another by its `xml:id` in `text:continue-list` (rng:17517) counts on from it,
/// whatever lies between.
#[test]
fn a_list_continues_the_one_it_names() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xml="http://www.w3.org/XML/1998/namespace" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/></text:list-style>
<text:list-style style:name="L2"><text:list-level-style-number text:level="1" style:num-format="a" style:num-suffix=")"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list xml:id="first" text:style-name="L1"><text:list-item><text:p>one</text:p></text:list-item><text:list-item><text:p>two</text:p></text:list-item></text:list>
<text:list text:style-name="L2"><text:list-item><text:p>other</text:p></text:list-item></text:list>
<text:list text:continue-list="first" text:style-name="L1"><text:list-item><text:p>three</text:p></text:list-item></text:list>
</office:text></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("continued.fodt", doc.as_bytes())
        .expect("opens");
    let marks: Vec<Option<String>> = shown(&app).into_iter().map(|(_, m)| m).collect();
    let some = |mark: &str| Some(mark.to_owned());
    assert_eq!(marks, [some("1."), some("2."), some("a)"), some("3.")]);
}

/// Splicing an edited list: items the file held in one list stay in one, and a list the file
/// opened once keeps its id on the first part written, not on each.
#[test]
fn an_edited_list_keeps_its_items_together_and_its_id_once() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xml="http://www.w3.org/XML/1998/namespace" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-number text:level="2" style:num-format="a" style:num-suffix=")"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list xml:id="list1" text:style-name="L1">
 <text:list-item>
  <text:p>level1</text:p>
  <text:list>
   <text:list-item>
    <text:p>level2</text:p>
   </text:list-item>
  </text:list>
 </text:list-item>
</text:list>
</office:text></office:body></office:document>"#;
    let open = || {
        let app = App::new();
        app.open_bytes("nested.fodt", doc.as_bytes()).unwrap();
        app
    };
    let body = |app: &App| {
        let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        let start = xml.find("<office:text>").unwrap();
        let end = xml.find("</office:text>").unwrap();
        xml[start..end].to_owned()
    };

    let app = open();
    app.set_kind(0, BlockKind::number(2)).unwrap();
    let written = body(&app);
    assert_eq!(written.matches("<text:list>").count(), 1, "{written}");
    assert!(!written.contains("start-value"), "{written}");

    let app = open();
    app.insert(1, BlockKind::bullet(1), "new").unwrap();
    let written = body(&app);
    assert_eq!(written.matches("xml:id=\"list1\"").count(), 1, "{written}");
}

/// A heading the file marks as a list header outside any list is in the outline unnumbered, and
/// the next heading numbers on as if it were not there; split, its second half is numbered.
#[test]
fn an_outline_header_is_unnumbered_and_counts_nothing() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:styles><text:outline-style style:name="Outline"><text:outline-level-style text:level="1" style:num-format="1" style:num-suffix="."/></text:outline-style></office:styles>
<office:body><office:text>
<text:h text:outline-level="1">first</text:h>
<text:h text:outline-level="1" text:is-list-header="true">aside</text:h>
<text:h text:outline-level="1">second</text:h>
</office:text></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("outline.fodt", doc.as_bytes()).unwrap();
    let labels: Vec<Option<String>> = app
        .get_viewport(0..app.block_count())
        .iter()
        .map(|view| view.label.clone())
        .collect();
    let some = |label: &str| Some(label.to_owned());
    assert_eq!(labels, [some("1."), some(""), some("2.")]);
    let views = app.get_viewport(0..3);
    let numbers: Vec<Option<&str>> = views.iter().map(grind_text::BlockView::number).collect();
    assert_eq!(numbers, [Some("1."), None, Some("2.")]);
    let unnumbered: Vec<bool> = views
        .iter()
        .map(grind_text::BlockView::unnumbered)
        .collect();
    assert_eq!(unnumbered, [false, true, false]);

    // Split, the header's second half is a heading of the outline, numbered as one.
    app.split_block(Caret {
        block: 1,
        offset: 2,
    })
    .unwrap();
    let labels: Vec<Option<String>> = app
        .get_viewport(0..app.block_count())
        .iter()
        .map(|view| view.label.clone())
        .collect();
    assert_eq!(labels, [some("1."), some(""), some("2."), some("3.")]);
}

/// An empty list nested in an item restarts nothing: the item after it counts on.
#[test]
fn an_empty_nested_list_restarts_nothing() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1"><text:list-item><text:p>a</text:p><text:list/></text:list-item><text:list-item><text:p>b</text:p></text:list-item></text:list>
</office:text></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("empty.fodt", doc.as_bytes()).unwrap();
    let marks: Vec<Option<String>> = shown(&app).into_iter().map(|(_, m)| m).collect();
    let some = |mark: &str| Some(mark.to_owned());
    assert_eq!(marks, [some("1."), some("2.")]);
}

/// Items switched to the other kind are a list of their own making: two lists the file had
/// side by side, numbered together, are written as one, and switched items nested under another
/// list's item continue the list open around them.
#[test]
fn switched_items_are_written_as_the_list_they_now_make() {
    let side_by_side = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1"><text:list-level-style-bullet text:level="1" text:bullet-char="•"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1"><text:list-item><text:p>a</text:p></text:list-item><text:list-item><text:p>b</text:p></text:list-item></text:list>
<text:list text:style-name="L1"><text:list-item><text:p>c</text:p></text:list-item></text:list>
</office:text></office:body></office:document>"#;
    let nested = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1"/><text:list-level-style-number text:level="2" style:num-format="1"/></text:list-style>
<text:list-style style:name="L2"><text:list-level-style-number text:level="1" style:num-format="1"/><text:list-level-style-number text:level="2" style:num-format="1"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1"><text:list-item><text:p>m</text:p></text:list-item><text:list-item><text:p>n</text:p></text:list-item></text:list>
<text:list text:style-name="L2"><text:list-item><text:list><text:list-item><text:p>a</text:p></text:list-item><text:list-item><text:p>b</text:p></text:list-item></text:list></text:list-item></text:list>
</office:text></office:body></office:document>"#;
    let saved = |doc: &str, blocks: std::ops::Range<usize>, numbered: bool| {
        let app = App::new();
        app.open_bytes("lists.fodt", doc.as_bytes()).unwrap();
        app.set_list(blocks, numbered).unwrap();
        let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        let start = xml.find("<office:text>").unwrap();
        xml[start..].to_owned()
    };

    let written = saved(side_by_side, 0..3, true);
    assert_eq!(written.matches("<text:list ").count(), 1, "{written}");
    assert!(!written.contains("start-value"), "{written}");

    let written = saved(nested, 2..3, false);
    let lists = written.matches("<text:list ").count() + written.matches("<text:list>").count();
    assert_eq!(
        lists, 2,
        "a and b inside n's item, in a list of their own: {written}"
    );
}

/// A list style whose name the file escapes is still the list around its items: rewriting the
/// list keeps them in one list, with no second list continuing the first.
#[test]
fn a_list_style_with_an_escaped_name_stays_one_list() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="A&amp;B"><text:list-level-style-number text:level="1" style:num-format="1"/><text:list-level-style-number text:level="2" style:num-format="a"/></text:list-style>
<text:list-style style:name="C"><text:list-level-style-number text:level="1" style:num-format="I"/><text:list-level-style-number text:level="2" style:num-format="i"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="A&amp;B"><text:list-item><text:p>a</text:p><text:list><text:list-item><text:p>a1</text:p></text:list-item></text:list></text:list-item><text:list-item><text:p>b</text:p></text:list-item></text:list>
<text:list text:style-name="C"><text:list-item><text:p>c</text:p><text:list text:style-name="A&amp;B"><text:list-item><text:p>c1</text:p></text:list-item><text:list-item><text:p>c2</text:p></text:list-item></text:list></text:list-item></text:list>
</office:text></office:body></office:document>"#;
    let saved = |edit: &dyn Fn(&App)| {
        let app = App::new();
        app.open_bytes("escaped.fodt", doc.as_bytes()).unwrap();
        edit(&app);
        let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        let start = xml.find("<office:text>").unwrap();
        xml[start..].to_owned()
    };
    let written = saved(&|app| app.insert(0, BlockKind::number(1), "new").unwrap());
    assert!(!written.contains("continue-numbering"), "{written}");
    let written = saved(&|app| {
        app.move_blocks(4..5, 3).unwrap();
    });
    assert!(!written.contains("continue-numbering"), "{written}");
}

/// An edit to a list writes what it needs and no more: a start value only where a list opens,
/// and a new list's style on its outermost element and on the list that holds the items.
#[test]
fn an_edited_list_names_its_style_and_numbers_only_where_needed() {
    let saved = |edit: &dyn Fn(&App)| {
        let app = App::new();
        app.open_bytes("lists.fodt", LISTS.as_bytes()).unwrap();
        edit(&app);
        let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
        let start = xml.find("<office:text>").unwrap();
        xml[start..].to_owned()
    };
    let written = saved(&|app| app.insert(0, BlockKind::number(1), "new").unwrap());
    assert_eq!(
        written.matches("text:start-value").count(),
        1,
        "only the file's own `7`: {written}"
    );

    let written = saved(&|app| app.insert(0, BlockKind::number(2), "new").unwrap());
    let first = written.find("<text:list").unwrap();
    assert!(
        written[first..].starts_with("<text:list text:style-name="),
        "{written}"
    );

    let written = saved(&|app| app.set_kind(2, BlockKind::bullet(1)).unwrap());
    let deep = written.find("deep1").unwrap();
    let holder = ["<text:list ", "<text:list>"]
        .iter()
        .filter_map(|open| written[..deep].rfind(open))
        .max()
        .unwrap();
    assert!(
        written[holder..].starts_with("<text:list text:style-name=\"L1\">"),
        "{written}"
    );
}

/// Typing in a list item rewrites that paragraph and leaves every other byte of the file as it
/// was, the lists around it included.
#[test]
fn typing_in_a_list_item_splices_only_its_paragraph() {
    let app = App::new();
    app.open_bytes("lists.fodt", LISTS.as_bytes()).unwrap();
    app.insert_text(
        Caret {
            block: 0,
            offset: 3,
        },
        "!",
    )
    .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(saved.contains("<text:p>one!</text:p>"), "{saved}");
    let untouched = r#"<text:list text:style-name="L1"><text:list-item><text:p>restart</text:p></text:list-item></text:list>"#;
    assert!(saved.contains(untouched), "{saved}");
}

/// An item's later paragraph moved out a level is an item of that level, not another paragraph of
/// the item above it.
#[test]
fn a_later_paragraph_moved_out_is_an_item_of_its_own() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles>
<text:list-style style:name="L1"><text:list-level-style-number text:level="1" style:num-format="1" style:num-suffix="."/><text:list-level-style-number text:level="2" style:num-format="a" style:num-suffix=")"/></text:list-style>
</office:automatic-styles>
<office:body><office:text>
<text:list text:style-name="L1"><text:list-item><text:p>a</text:p><text:list><text:list-item><text:p>b</text:p><text:p>b, again</text:p></text:list-item></text:list></text:list-item></text:list>
</office:text></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("later.fodt", doc.as_bytes()).unwrap();
    app.set_kind(2, BlockKind::number(1)).unwrap();
    let back = App::new();
    back.open_bytes("back.fodt", &app.save_bytes(Form::Flat).unwrap())
        .unwrap();
    let marks: Vec<Option<String>> = shown(&back).into_iter().map(|(_, m)| m).collect();
    let some = |mark: &str| Some(mark.to_owned());
    assert_eq!(marks, [some("1."), some("a)"), some("2.")]);
}

/// A level in the older `label-width-and-position` mode keeps its place for the printer, and
/// one in `label-alignment` has none (`doc/odt-format.md` §5c fact 60).
#[test]
fn a_level_in_the_older_mode_keeps_its_width_and_position() {
    let doc = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:automatic-styles><text:list-style style:name="L1">
 <text:list-level-style-number text:level="1" style:num-format="1"><style:list-level-properties text:space-before="1cm" text:min-label-width="0.5cm" text:min-label-distance="0.1cm"/></text:list-level-style-number>
 <text:list-level-style-number text:level="2" style:num-format="1"><style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment fo:margin-left="2cm"/></style:list-level-properties></text:list-level-style-number>
</text:list-style></office:automatic-styles>
<office:body><office:text><text:list text:style-name="L1"><text:list-item><text:p>one</text:p></text:list-item></text:list></office:text></office:body></office:document>"#;
    let doc = grind_text::read_bytes("x.fodt", doc.as_bytes()).expect("reads");
    let indents = &doc.list_styles["L1"].indents;
    let place = indents[&1].width_and_position.as_ref().expect("older mode");
    assert_eq!(place.space_before.as_deref(), Some("1cm"));
    assert_eq!(place.min_label_width.as_deref(), Some("0.5cm"));
    assert_eq!(place.min_label_distance.as_deref(), Some("0.1cm"));
    assert_eq!(indents[&2].width_and_position, None);
    assert_eq!(indents[&2].margin_left.as_deref(), Some("2cm"));
}
