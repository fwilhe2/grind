// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A table of contents made here: what it lists, how it links, how it is written and read back,
//! and that it is made again rather than edited (`doc/table-of-contents.md`).

use grind_text::{App, BlockKind, Form};

fn outline() -> App {
    let app = App::new();
    app.set_text(0, "Introduction").unwrap();
    app.set_kind(0, BlockKind::Heading { level: 1 }).unwrap();
    app.insert(1, BlockKind::Paragraph, "Words.").unwrap();
    app.insert(2, BlockKind::Heading { level: 2 }, "Background")
        .unwrap();
    app.insert(3, BlockKind::Heading { level: 3 }, "Too deep")
        .unwrap();
    app.insert(4, BlockKind::Heading { level: 1 }, "Results")
        .unwrap();
    app
}

fn texts(app: &App) -> Vec<String> {
    app.get_viewport(0..app.block_count())
        .iter()
        .map(|b| b.text.clone())
        .collect()
}

/// A tab or a line break in a heading separates its words in the entry too.
#[test]
fn a_broken_headings_words_stay_apart() {
    let app = App::new();
    let source = r#"<office:document
        xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
        xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
        office:mimetype="application/vnd.oasis.opendocument.text"><office:body><office:text>
        <text:h text:outline-level="1">One<text:tab/>two<text:line-break/>three</text:h>
        </office:text></office:body></office:document>"#;
    app.open_bytes("a.fodt", source.as_bytes()).unwrap();
    app.insert_contents(0, 1, "Contents").unwrap();
    assert_eq!(texts(&app)[1], "One two three\t");
}

#[test]
fn a_table_lists_the_headings_to_its_depth_and_links_each_to_its_heading() {
    let app = outline();
    app.insert_contents(0, 2, "Contents").unwrap();
    let view = app.get_viewport(0..4);
    let rows: Vec<_> = view.iter().map(|b| (b.text.clone(), b.generated)).collect();
    assert_eq!(
        rows,
        vec![
            ("Contents".to_owned(), true),
            ("Introduction\t".to_owned(), true),
            ("Background\t".to_owned(), true),
            ("Results\t".to_owned(), true),
        ]
    );
    // Each entry is a link to a bookmark the heading now carries.
    let href = view.iter().nth(1).unwrap().runs[0].href.clone().unwrap();
    let name = href.strip_prefix('#').unwrap();
    let at = app
        .resolve(&grind_text::loc::parse(&href).unwrap())
        .unwrap();
    assert_eq!(texts(&app)[at], "Introduction");
    assert!(name.starts_with("__RefHeading___Toc"));
    // One step undoes all of it, bookmarks included.
    assert!(app.undo());
    assert_eq!(texts(&app)[0], "Introduction");
    assert!(!app.has_contents());
}

#[test]
fn page_numbers_come_from_the_caller_and_an_update_follows_the_outline() {
    let app = outline();
    app.insert_contents(0, 2, "Contents").unwrap();
    let page = |_| Some("7".to_owned());
    assert!(app.update_contents(&page).unwrap());
    assert_eq!(texts(&app)[1], "Introduction\t7");
    assert!(!app.update_contents(&page).unwrap(), "nothing changed");
    // A renamed heading and a new one reach the table at the next update.
    let results = texts(&app).iter().position(|t| t == "Results").unwrap();
    app.set_text(results, "Findings").unwrap();
    app.insert(results + 1, BlockKind::Heading { level: 2 }, "Detail")
        .unwrap();
    assert!(app.update_contents(&page).unwrap());
    assert_eq!(
        texts(&app)[..6],
        [
            "Contents",
            "Introduction\t7",
            "Background\t7",
            "Findings\t7",
            "Detail\t7",
            "Introduction"
        ]
    );
}

#[test]
fn a_table_is_written_as_an_index_and_read_back_as_one() {
    let app = outline();
    app.insert_contents(0, 2, "Contents").unwrap();
    app.update_contents(&|_| Some("3".to_owned())).unwrap();
    let bytes = app.save_bytes(Form::Flat).unwrap();
    let xml = String::from_utf8(bytes.clone()).unwrap();
    assert!(
        xml.contains("<text:table-of-content text:name=\"Contents\">"),
        "{xml}"
    );
    assert!(xml.contains("<text:table-of-content-source text:outline-level=\"2\">"));
    assert!(xml.contains("<text:index-title text:name=\"Contents_Head\">"));
    assert!(
        xml.contains("style:name=\"Cgrind1\""),
        "its styles are declared"
    );
    assert!(xml.contains("style:leader-text=\".\""));

    let again = App::new();
    again.open_bytes("toc.fodt", &bytes).unwrap();
    assert_eq!(texts(&again), texts(&app));
    assert!(again.has_contents());
    // Saved untouched, the element goes back as it was.
    assert_eq!(again.save_bytes(Form::Flat).unwrap(), bytes);
    // Read back, a table already right is left alone, and so the file is too.
    assert!(!again.update_contents(&|_| Some("3".to_owned())).unwrap());
    // And it can be made again after reading.
    assert!(again.update_contents(&|_| Some("4".to_owned())).unwrap());
    let xml = String::from_utf8(again.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(xml.matches("<text:table-of-content ").count(), 1, "{xml}");
    assert!(xml.contains("<text:tab/><text:a xlink:type=\"simple\" xlink:href=\"#__RefHeading___Toc1\">4</text:a>"), "{xml}");
}

#[test]
fn an_entry_cannot_be_typed_into() {
    let app = outline();
    app.insert_contents(0, 1, "Contents").unwrap();
    let before = texts(&app);
    let refused = app.set_text(1, "edited").unwrap_err().to_string();
    assert!(
        refused.starts_with("p2 is an entry of a table of contents"),
        "{refused}"
    );
    assert_eq!(texts(&app), before);
}

/// Replace All leaves the table alone: it is made again from the headings.
#[test]
fn replacing_leaves_an_entry_as_it_was_made() {
    let app = outline();
    app.insert_contents(0, 1, "Contents").unwrap();
    assert_eq!(app.replace("Results", "Findings").unwrap(), 1);
    assert_eq!(texts(&app)[2], "Results\t");
}

#[test]
fn markdown_leaves_a_table_of_contents_out() {
    let app = outline();
    app.insert_contents(0, 2, "Contents").unwrap();
    let md = app
        .export_markdown(
            0..app.block_count(),
            &grind_text::commonmark::Pictures::Inline,
        )
        .unwrap()
        .markdown;
    assert!(md.starts_with("# Introduction"), "{md}");
    assert!(!md.contains("Contents"), "{md}");
}

/// A table made again from a file dresses each entry's text in the link style its level's
/// template names, as a Writer document's `Internet_20_link`; its number and page stay plain.
#[test]
fn a_made_entry_wears_its_templates_link_style() {
    let fodt = r##"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:mimetype="application/vnd.oasis.opendocument.text">
    <office:styles><style:style style:name="Internet_20_link" style:family="text"><style:text-properties fo:color="#000080" style:text-underline-style="solid"/></style:style>
    <text:outline-style style:name="Outline"><text:outline-level-style text:level="1" style:num-format="1" style:num-suffix="."/></text:outline-style></office:styles>
    <office:body><office:text>
    <text:table-of-content text:name="T"><text:table-of-content-source text:outline-level="1">
    <text:table-of-content-entry-template text:outline-level="1"><text:index-entry-link-start text:style-name="Internet_20_link"/><text:index-entry-text/><text:index-entry-link-end/><text:index-entry-tab-stop style:type="right"/><text:index-entry-page-number/></text:table-of-content-entry-template>
    </text:table-of-content-source><text:index-body><text:p>Old<text:tab/>9</text:p></text:index-body></text:table-of-content>
    <text:h text:outline-level="1">Introduction</text:h>
    </office:text></office:body></office:document>"##;
    let app = App::new();
    app.open_bytes("toc.fodt", fodt.as_bytes()).unwrap();
    assert!(app.update_contents(&|_| Some("1".to_owned())).unwrap());
    let view = app.get_viewport(0..1);
    let entry = view.iter().next().unwrap();
    assert_eq!(entry.text, "1. Introduction\t1");
    let styles: Vec<_> = entry.runs.iter().map(|run| run.style.as_deref()).collect();
    assert_eq!(styles, [None, Some("Internet_20_link"), None, None]);
    let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(
        xml.contains("<text:index-entry-link-start text:style-name=\"Internet_20_link\"/>"),
        "{xml}"
    );
}

fn xml(app: &App) -> String {
    String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
}

/// Each level's entries stand further in than the one above, their numbers at the text's edge.
#[test]
fn the_styles_a_table_wears_are_declared_level_by_level() {
    let app = outline();
    app.insert_contents(0, 2, "Contents").unwrap();
    let xml = xml(&app);
    let style = |name: &str| {
        let from = xml.find(&format!("<style:style style:name=\"{name}\""));
        let rest = &xml[from.unwrap()..];
        rest[..rest.find("</style:style>").unwrap()].to_owned()
    };
    assert_eq!(
        style("Cgrind0"),
        "<style:style style:name=\"Cgrind0\" style:family=\"paragraph\">\
         <style:paragraph-properties fo:margin-top=\"0.42cm\" fo:margin-bottom=\"0.21cm\" \
         fo:keep-with-next=\"always\"/>\
         <style:text-properties fo:font-size=\"16pt\" fo:font-weight=\"bold\"/>"
    );
    let stop = |position: &str| {
        format!(
            "<style:tab-stops><style:tab-stop style:position=\"{position}\" style:type=\"right\" \
             style:leader-style=\"dotted\" style:leader-text=\".\"/></style:tab-stops>\
             </style:paragraph-properties>"
        )
    };
    assert_eq!(
        style("Cgrind1"),
        "<style:style style:name=\"Cgrind1\" style:family=\"paragraph\">\
         <style:paragraph-properties fo:margin-left=\"0.00cm\" fo:margin-top=\"0.21cm\" \
         fo:margin-bottom=\"0.05cm\">"
            .to_owned()
            + &stop("17.00cm")
            + "<style:text-properties fo:font-weight=\"bold\"/>"
    );
    assert_eq!(
        style("Cgrind2"),
        "<style:style style:name=\"Cgrind2\" style:family=\"paragraph\">\
         <style:paragraph-properties fo:margin-left=\"0.50cm\" fo:margin-top=\"0cm\" \
         fo:margin-bottom=\"0.05cm\">"
            .to_owned()
            + &stop("16.50cm")
    );
    for (style, text) in [("1", "Introduction"), ("2", "Background"), ("1", "Results")] {
        let entry = xml
            .split("<text:p ")
            .find(|p| p.contains(&format!("\">{text}</text:a>")));
        let named = format!("text:style-name=\"Cgrind{style}\"");
        assert!(entry.unwrap().starts_with(&named), "{text}: {xml}");
    }
}

#[test]
fn two_tables_side_by_side_stay_two() {
    let app = outline();
    app.insert_contents(0, 1, "First").unwrap();
    app.insert_contents(3, 2, "Second").unwrap();
    assert!(app.update_contents(&|_| Some("1".to_owned())).unwrap());
    assert_eq!(
        texts(&app)[..7],
        [
            "First",
            "Introduction\t1",
            "Results\t1",
            "Second",
            "Introduction\t1",
            "Background\t1",
            "Results\t1"
        ]
    );
    let saved = xml(&app);
    assert_eq!(saved.matches("<text:table-of-content ").count(), 2);
}

#[test]
fn a_heading_over_two_lines_is_one_entry_and_its_bookmark_is_not_listed() {
    let app = outline();
    app.set_text(0, "Intro\nand\tmore").unwrap();
    app.insert_contents(0, 1, "").unwrap();
    assert_eq!(texts(&app)[0], "Intro and more\t");
    assert_eq!(app.bookmarks().len(), 0);
}

#[test]
fn a_read_only_document_refuses_an_update() {
    let app = outline();
    app.insert_contents(0, 1, "Contents").unwrap();
    let shown = App::new();
    shown
        .open_read_only("toc.fodt", &app.save_bytes(Form::Flat).unwrap())
        .unwrap();
    assert!(matches!(
        shown.update_contents(&|_| Some("1".to_owned())),
        Err(grind_text::Error::ReadOnly)
    ));
}

/// A file's entries may wear styles its templates do not name: the ones they wore are kept.
#[test]
fn an_entry_made_again_wears_what_its_level_wore() {
    let fodt = r##"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" office:mimetype="application/vnd.oasis.opendocument.text">
    <office:body><office:text>
    <text:table-of-content text:name="T"><text:table-of-content-source text:outline-level="2"><text:index-title-template>Inside</text:index-title-template></text:table-of-content-source><text:index-body>
    <text:index-title text:name="T_Head"><text:p text:style-name="Top">Inside</text:p></text:index-title>
    <text:p text:style-name="Outer">1 <text:a xlink:type="simple" xlink:href="#one">Old</text:a></text:p>
    <text:p text:style-name="Inner"><text:a xlink:type="simple" xlink:href="#two">Old</text:a></text:p>
    </text:index-body></text:table-of-content>
    <text:h text:outline-level="1"><text:bookmark text:name="one"/>One</text:h>
    <text:h text:outline-level="2"><text:bookmark text:name="two"/>Two</text:h>
    <text:h text:outline-level="1">Three</text:h>
    </office:text></office:body></office:document>"##;
    let app = App::new();
    app.open_bytes("toc.fodt", fodt.as_bytes()).unwrap();
    assert!(app.update_contents(&|_| Some("5".to_owned())).unwrap());
    let view = app.get_viewport(0..4);
    let worn: Vec<_> = view
        .iter()
        .map(|b| (b.text.as_str(), b.style.as_deref()))
        .collect();
    assert_eq!(
        worn,
        [
            ("Inside", Some("Top")),
            ("One\t5", Some("Outer")),
            ("Two\t5", Some("Inner")),
            ("Three\t5", Some("Outer")),
        ]
    );
}

/// Text edited throughout a file and its table of contents made again: every element the model
/// does not read, the sections and what the file's own elements say stay as and where they were.
#[test]
fn a_body_written_again_differs_only_where_it_was_edited() {
    const BEFORE: &str = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:xlink="http://www.w3.org/1999/xlink" xmlns:v="urn:v" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:styles>
  <style:style style:name="Entry" style:family="paragraph"/>
 </office:styles>
 <office:body>
  <office:text>
   <text:h text:outline-level="1"><text:bookmark text:name="one"/>One</text:h>
   <text:table-of-content text:name="T" text:protected="false" v:k="toc">
    <text:table-of-content-source text:outline-level="1" text:use-index-marks="false"><text:index-title-template>In</text:index-title-template></text:table-of-content-source>
    <text:index-body>
     <text:index-title text:name="T_Head">
      <text:p>In</text:p>
     </text:index-title>
     <text:p text:style-name="Entry"><text:a xlink:type="simple" xlink:href="#one">Old</text:a><v:mark/></text:p>
    </text:index-body>
   </text:table-of-content>
   <v:after-contents/>
   <text:p v:k="1">edited</text:p>
   <text:p>left</text:p>
   <v:after-left/>
   <text:p>edited</text:p>
   <text:section text:name="outer">
   <text:p>edited</text:p>
   <text:section text:name="first">
   <text:p>edited</text:p>
   </text:section>
   <text:section text:name="second">
   <text:p>edited</text:p>
   </text:section>
   </text:section>
   <text:p>edited</text:p>
  </office:text>
 </office:body>
</office:document>
"##;
    let app = App::new();
    app.open_bytes("toc.fodt", BEFORE.as_bytes()).unwrap();
    for (index, text) in texts(&app).iter().enumerate() {
        if text == "edited" {
            app.set_text(index, "changed").unwrap();
        }
    }
    assert!(app.update_contents(&|_| Some("5".to_owned())).unwrap());
    let entry = r##"<text:a xlink:type="simple" xlink:href="#one">One</text:a><text:tab/><text:a xlink:type="simple" xlink:href="#one">5</text:a>"##;
    let after = BEFORE.replace("edited", "changed").replace(
        r##"<text:a xlink:type="simple" xlink:href="#one">Old</text:a><v:mark/>"##,
        entry,
    );
    assert_eq!(xml(&app), after);
}
