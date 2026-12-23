// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A page break made here (`doc/page-model.md`): Ctrl+Enter splits the paragraph and starts a
//! page with the second part, written as Writer writes it — an automatic paragraph style over the
//! paragraph's own with `fo:break-before="page"` (`doc/odt-format.md` §5c fact 58).

use grind_text::{App, BlockKind, Caret, Form};

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0""#;

fn open(automatic: &str, body: &str) -> App {
    let bytes = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?><office:document {NS} office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text"><office:styles><style:style style:name="Standard" style:family="paragraph"/><style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph"/></office:styles><office:automatic-styles>{automatic}</office:automatic-styles><office:body><office:text>{body}</office:text></office:body></office:document>"#
    );
    let app = App::new();
    app.open_bytes("a.fodt", bytes.as_bytes()).unwrap();
    app
}

fn reopened(app: &App) -> (App, String) {
    let bytes = app.save_bytes(Form::Flat).unwrap();
    let back = App::new();
    back.open_bytes("a.fodt", &bytes).unwrap();
    (back, String::from_utf8(bytes).unwrap())
}

fn texts(app: &App) -> Vec<String> {
    app.get_viewport(0..app.block_count())
        .iter()
        .map(|block| block.text.clone())
        .collect()
}

#[test]
fn ctrl_enter_splits_and_starts_a_page_with_the_second_part() {
    let app = open("", r#"<text:p text:style-name="Standard">onetwo</text:p>"#);
    app.break_page(Caret {
        block: 0,
        offset: 3,
    })
    .unwrap();
    assert_eq!(texts(&app), ["one", "two"]);
    assert!(!app.starts_page(0));
    assert!(app.starts_page(1));

    let (back, xml) = reopened(&app);
    assert_eq!(texts(&back), ["one", "two"]);
    assert!(back.starts_page(1), "{xml}");
    assert!(
        xml.contains(r#"style:parent-style-name="Standard"><style:paragraph-properties fo:break-before="page"/>"#),
        "{xml}"
    );

    // One undo step takes both the split and the break back.
    assert!(app.undo());
    assert_eq!(texts(&app), ["onetwo"]);
    assert!(!app.starts_page(0));
}

#[test]
fn a_break_keeps_what_the_paragraphs_own_automatic_style_says() {
    let app = open(
        r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:margin-left="2cm"/></style:style>"#,
        r#"<text:p>one</text:p><text:p text:style-name="P1">two</text:p>"#,
    );
    app.set_page_break(1, true).unwrap();
    let (back, xml) = reopened(&app);
    assert!(back.starts_page(1), "{xml}");
    let props = back.paragraph(1).unwrap().props;
    assert_eq!(props.margin_left.as_deref(), Some("2cm"), "{xml}");
    assert_eq!(texts(&back), ["one", "two"]);
}

#[test]
fn writers_own_page_break_comes_out_with_its_style() {
    let app = open(
        r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:break-before="page"/></style:style>"#,
        r#"<text:p text:style-name="Standard">one</text:p><text:p text:style-name="P1">two</text:p>"#,
    );
    assert!(app.starts_page(1));
    app.set_page_break(1, false).unwrap();
    assert!(!app.starts_page(1));
    let (back, _) = reopened(&app);
    assert!(!back.starts_page(1));
    assert_eq!(
        back.get_viewport(1..2)
            .get(1)
            .and_then(|block| block.style.clone())
            .as_deref(),
        Some("Standard")
    );
}

#[test]
fn a_break_a_named_style_carries_is_the_styles_to_change() {
    let app = open(
        r#"<style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard"><style:paragraph-properties fo:break-before="page" fo:margin-left="1cm"/></style:style>"#,
        r#"<text:p>one</text:p><text:p text:style-name="P1">two</text:p>"#,
    );
    assert!(app.set_page_break(1, false).is_err());
    assert!(app.starts_page(1), "refused, so nothing changed");
}

#[test]
fn a_heading_broken_in_two_stays_a_heading_on_both_pages() {
    let app = open(
        "",
        r#"<text:h text:style-name="Heading_20_1" text:outline-level="1">headingtail</text:h>"#,
    );
    app.break_page(Caret {
        block: 0,
        offset: 7,
    })
    .unwrap();
    let (back, xml) = reopened(&app);
    let blocks = back.get_viewport(0..2);
    assert_eq!(
        blocks.get(1).map(|block| block.kind.clone()),
        Some(BlockKind::Heading { level: 1 }),
        "{xml}"
    );
    assert!(back.starts_page(1));
    assert!(
        xml.contains(r#"style:parent-style-name="Heading_20_1""#),
        "{xml}"
    );
}

/// A style of nothing but a break is shared with a paragraph that wears it, and left alone when
/// none does.
#[test]
fn only_a_break_style_somebody_wears_is_worn_again() {
    let broken = r#"<style:style style:name="Left" style:family="paragraph"><style:paragraph-properties fo:break-before="page"/></style:style>"#;
    for (first, worn) in [
        ("<text:p>one</text:p>", r#"<text:p text:style-name="P1">"#),
        (
            r#"<text:p text:style-name="Left">one</text:p>"#,
            r#"<text:p text:style-name="Left">"#,
        ),
    ] {
        let app = open(broken, &format!("{first}<text:p>two</text:p>"));
        app.set_page_break(1, true).unwrap();
        let (back, xml) = reopened(&app);
        assert!(back.starts_page(1), "{xml}");
        assert!(xml.contains(&format!("{worn}two")), "{xml}");
    }
}

/// A break's style takes a name nothing in the file has: not an automatic style of another kind,
/// not a named style, not another break's.
#[test]
fn a_breaks_style_takes_a_name_nothing_else_has() {
    let app = open(
        r#"<style:style style:name="P1" style:family="text"/>"#,
        r#"<text:p text:style-name="Standard">one</text:p><text:p>two</text:p><text:p text:style-name="Standard">three</text:p>"#,
    );
    let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let named = xml.replace(
        "</office:styles>",
        r#"<style:style style:name="P2" style:family="paragraph"/></office:styles>"#,
    );
    app.open_bytes("a.fodt", named.as_bytes()).unwrap();
    app.set_page_break(1, true).unwrap();
    app.set_page_break(2, true).unwrap();
    let (back, xml) = reopened(&app);
    assert!(back.starts_page(1) && back.starts_page(2), "{xml}");
    let worn: Vec<&str> = xml
        .match_indices("<text:p text:style-name=\"")
        .map(|(at, tag)| xml[at + tag.len()..].split('"').next().unwrap())
        .collect();
    assert_eq!(worn, ["Standard", "P3", "P4"], "{xml}");
}

/// A break made in each of several sessions — one `grind text break` at a time — is written
/// under the one style the first made, not a copy per session.
#[test]
fn breaks_made_one_save_at_a_time_share_one_style() {
    let mut bytes = {
        let app = open("", "<text:p>a</text:p><text:p>b</text:p><text:p>c</text:p>");
        app.save_bytes(Form::Flat).unwrap()
    };
    for index in [1, 2] {
        let app = App::new();
        app.open_bytes("a.fodt", &bytes).unwrap();
        app.set_page_break(index, true).unwrap();
        bytes = app.save_bytes(Form::Flat).unwrap();
    }
    let xml = String::from_utf8(bytes.clone()).unwrap();
    assert_eq!(xml.matches("fo:break-before").count(), 1, "{xml}");
    let app = App::new();
    app.open_bytes("a.fodt", &bytes).unwrap();
    for index in [1, 2] {
        let resolved = app.paragraph(index).unwrap();
        assert_eq!(
            resolved.props.break_before.as_deref(),
            Some("page"),
            "{index}"
        );
    }
    assert_eq!(app.paragraph(0).unwrap().props.break_before, None);
}

/// A break set on an unstyled paragraph is written as an automatic style saying nothing else; read
/// back, the paragraph is still set as an unstyled one, not by a style stating no spacing.
#[test]
fn a_break_on_an_unstyled_paragraph_is_spaced_as_unstyled_when_read_back() {
    let app = open(
        "",
        "<text:p>one</text:p><text:p>two</text:p><text:p>three</text:p>",
    );
    app.set_page_break(1, true).unwrap();
    let shown = |app: &App| {
        (0..app.block_count())
            .map(|index| {
                let resolved = app.paragraph(index).unwrap();
                (app.starts_page(index), resolved.declared, resolved.props)
            })
            .collect::<Vec<_>>()
    };
    let edited = shown(&app);
    assert!(edited[1].0 && !edited[1].1);
    let (back, xml) = reopened(&app);
    assert_eq!(shown(&back), edited, "{xml}");
    back.set_page_break(1, false).unwrap();
    assert!(!back.starts_page(1));
    assert_eq!(back.get_viewport(1..2).get(1).unwrap().style, None);
}
