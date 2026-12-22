// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A paragraph's style resolved for layout (`doc/pdf-export.md`): the block's own style, its
//! `style:parent-style-name` chain, and the default paragraph style under all of them — read, and
//! never written.

use std::path::Path;

use grind_text::{App, read_bytes};

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
  office:mimetype="application/vnd.oasis.opendocument.text""#;

fn app(styles: &str, body: &str) -> App {
    let bytes = format!(
        "<office:document {NS}>{styles}<office:body><office:text>{body}</office:text></office:body></office:document>"
    );
    let app = App::new();
    app.open_bytes("x.fodt", bytes.as_bytes()).unwrap();
    app
}

const CHAIN: &str = r#"
<office:font-face-decls><style:font-face style:name="LS" svg:font-family="'Liberation Sans'"/></office:font-face-decls>
<office:styles>
  <style:default-style style:family="paragraph">
    <style:paragraph-properties fo:widows="2" fo:orphans="2"/>
    <style:text-properties fo:font-size="12pt"/>
  </style:default-style>
  <style:style style:name="Standard" style:family="paragraph">
    <style:text-properties style:font-name="LS"/>
  </style:style>
  <style:style style:name="Heading" style:family="paragraph" style:parent-style-name="Standard">
    <style:paragraph-properties fo:margin-top="0.423cm" fo:margin-bottom="0.212cm" fo:keep-with-next="always"/>
    <style:text-properties fo:font-size="14pt"/>
  </style:style>
  <style:style style:name="Heading_20_1" style:display-name="Heading 1" style:family="paragraph" style:parent-style-name="Heading">
    <style:text-properties fo:font-size="130%" fo:font-weight="bold"/>
  </style:style>
  <style:style style:name="Loop_A" style:family="paragraph" style:parent-style-name="Loop_B"/>
  <style:style style:name="Loop_B" style:family="paragraph" style:parent-style-name="Loop_A"/>
</office:styles>
<office:automatic-styles>
  <style:style style:name="P1" style:family="paragraph" style:parent-style-name="Standard">
    <style:paragraph-properties fo:text-align="center" fo:text-indent="1cm"/>
  </style:style>
</office:automatic-styles>"#;

#[test]
fn a_heading_takes_its_chain_and_a_percentage_is_of_its_parents_size() {
    let app = app(
        CHAIN,
        r#"<text:h text:style-name="Heading_20_1" text:outline-level="1">Title</text:h>"#,
    );
    let props = app.paragraph(0).unwrap().props;
    assert_eq!(
        props.font_size.as_deref(),
        Some("18.2pt"),
        "130% of Heading's 14pt"
    );
    assert_eq!(props.font_weight.as_deref(), Some("bold"));
    assert_eq!(
        props.font_family.as_deref(),
        Some("Liberation Sans"),
        "through font-face-decls"
    );
    assert_eq!(props.margin_top.as_deref(), Some("0.423cm"));
    assert_eq!(props.keep_with_next.as_deref(), Some("always"));
    assert_eq!(
        props.widows.as_deref(),
        Some("2"),
        "from the default style at the root"
    );
}

#[test]
fn an_automatic_style_layers_over_its_named_parent() {
    let app = app(CHAIN, r#"<text:p text:style-name="P1">centred</text:p>"#);
    let props = app.paragraph(0).unwrap().props;
    assert!(app.paragraph(0).unwrap().declared);
    assert_eq!(props.text_align.as_deref(), Some("center"));
    assert_eq!(props.text_indent.as_deref(), Some("1cm"));
    assert_eq!(props.font_family.as_deref(), Some("Liberation Sans"));
    assert_eq!(props.font_size.as_deref(), Some("12pt"));
}

#[test]
fn a_paragraph_naming_no_style_has_the_default_styles_props() {
    let app = app(CHAIN, "<text:p>plain</text:p>");
    let props = app.paragraph(0).unwrap().props;
    assert_eq!(props.font_size.as_deref(), Some("12pt"));
    assert_eq!(props.text_align, None);
}

#[test]
fn a_style_naming_nothing_declared_or_a_cycle_resolves_without_looping() {
    let app = app(
        CHAIN,
        r#"<text:p text:style-name="Nowhere">a</text:p><text:p text:style-name="Loop_A">b</text:p>"#,
    );
    assert_eq!(
        app.paragraph(0).unwrap().props.font_size.as_deref(),
        Some("12pt")
    );
    assert_eq!(
        app.paragraph(1).unwrap().props.font_size.as_deref(),
        Some("12pt")
    );
    assert!(app.paragraph(2).is_none(), "no third block");
}

#[test]
fn a_document_with_no_styles_resolves_to_nothing_stated() {
    let app = app("", "<text:p>a</text:p>");
    assert_eq!(
        app.paragraph(0).unwrap().props,
        grind_text::paragraph::ParagraphProps::default()
    );
    assert!(!app.paragraph(0).unwrap().declared);
}

#[test]
fn writers_own_title_is_centred_by_its_style() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data/edited-default-paragraph-style.fodt");
    let doc = read_bytes("x.fodt", &std::fs::read(&path).unwrap()).unwrap();
    let title = doc
        .blocks
        .iter()
        .position(|b| b.style.as_deref() == Some("Title"))
        .unwrap();
    let app = App::new();
    app.open_bytes("x.fodt", &std::fs::read(&path).unwrap())
        .unwrap();
    let props = app.paragraph(title).unwrap().props;
    assert_eq!(props.text_align.as_deref(), Some("center"));
    assert_eq!(
        props.margin_top.as_deref(),
        Some("0.423cm"),
        "from Heading, its parent"
    );
}

/// `style:font-family-generic` on a font declaration says what kind of face a family is — what a
/// printer falls back on when the family itself is not installed.
#[test]
fn a_fonts_generic_family_is_read_from_its_declaration() {
    let app = app(
        r#"<office:font-face-decls>
             <style:font-face style:name="Adwaita Sans" svg:font-family="'Adwaita Sans'" style:font-family-generic="swiss"/>
             <style:font-face style:name="Odd" svg:font-family="Odd"/>
           </office:font-face-decls>"#,
        "<text:p>a</text:p>",
    );
    let generics = app.font_generics();
    assert_eq!(
        generics.get("Adwaita Sans").map(String::as_str),
        Some("swiss")
    );
    assert_eq!(generics.get("Odd"), None);
}

/// A named character style on a span — `<text:span text:style-name="BoldRun">` — is shown as
/// that style says: the run keeps the name (nothing about writing changes), and the view hands
/// a painter the formatting the name stands for, under the run's own.
#[test]
fn a_named_character_style_is_shown_and_measured_as_it_says() {
    let app = app(
        r##"<office:styles>
             <style:style style:name="Strong" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
             <style:style style:name="Red" style:family="text" style:parent-style-name="Strong"><style:text-properties fo:color="#ad4c41"/></style:style>
           </office:styles>"##,
        r#"<text:p>a <text:span text:style-name="Red">red</text:span> word</text:p>"#,
    );
    let view = app.get_viewport(0..1);
    let run = view
        .get(0)
        .unwrap()
        .runs
        .iter()
        .find(|r| r.text == "red")
        .unwrap()
        .clone();
    assert_eq!(run.style.as_deref(), Some("Red"), "the name is kept");
    assert_eq!(run.props.font_weight, None, "nothing direct");
    assert_eq!(
        run.shown.font_weight.as_deref(),
        Some("bold"),
        "from Red's parent"
    );
    assert_eq!(run.shown.color.as_deref(), Some("#ad4c41"));
    let plain = view
        .get(0)
        .unwrap()
        .runs
        .iter()
        .find(|r| r.text == "a ")
        .unwrap()
        .clone();
    assert_eq!(plain.shown, plain.props);
}

#[test]
fn a_paragraphs_border_padding_and_background_resolve_side_by_side() {
    let app = app(
        r##"<office:styles>
  <style:style style:name="Boxed" style:family="paragraph">
    <style:paragraph-properties fo:border="2pt solid #ff0000" fo:padding="0.2cm" fo:background-color="#0000ff"/>
  </style:style>
</office:styles>
<office:automatic-styles>
  <style:style style:name="P1" style:family="paragraph" style:parent-style-name="Boxed">
    <style:paragraph-properties fo:border-top="none" fo:padding-left="0.5cm" style:join-border="false"/>
  </style:style>
</office:automatic-styles>"##,
        r#"<text:p text:style-name="Boxed">a</text:p><text:p text:style-name="P1">b</text:p>"#,
    );
    let boxed = app.paragraph(0).unwrap().props;
    let look = boxed.look().expect("a box");
    assert_eq!(look.border[0].as_deref(), Some("2pt solid #ff0000"));
    assert_eq!(look.border[3].as_deref(), Some("2pt solid #ff0000"));
    assert_eq!(look.padding, [2.0; 4]);
    assert_eq!(look.background.as_deref(), Some("#0000ff"));
    assert!(boxed.joins());
    let own = app.paragraph(1).unwrap().props;
    let look = own.look().expect("a box");
    assert_eq!(look.border[0].as_deref(), Some("none"), "its own top");
    assert_eq!(
        look.border[2].as_deref(),
        Some("2pt solid #ff0000"),
        "the parent's bottom"
    );
    assert_eq!(look.padding, [2.0, 2.0, 2.0, 5.0]);
    assert!(!own.joins());
}

#[test]
fn a_paragraph_with_no_border_padding_or_background_has_no_box() {
    let plain = app(CHAIN, r#"<text:p text:style-name="P1">plain</text:p>"#);
    assert_eq!(plain.paragraph(0).unwrap().props.look(), None);
    let transparent = app(
        r#"<office:automatic-styles><style:style style:name="T" style:family="paragraph"><style:paragraph-properties fo:background-color="transparent" fo:border="none" fo:padding="0cm"/></style:style></office:automatic-styles>"#,
        r#"<text:p text:style-name="T">plain</text:p>"#,
    );
    assert_eq!(transparent.paragraph(0).unwrap().props.look(), None);
}

/// §5c fact 31: the space above, the space below and contextual spacing are inherited as one.
#[test]
fn space_above_and_below_and_contextual_spacing_are_inherited_together() {
    let app = app(
        r#"<office:styles>
  <style:style style:name="N" style:family="paragraph">
    <style:paragraph-properties fo:margin-top="0.5cm" fo:margin-bottom="1cm" fo:margin-left="2cm" fo:margin-right="3cm" fo:text-indent="1cm"/>
  </style:style>
  <style:style style:name="Top" style:family="paragraph" style:parent-style-name="N">
    <style:paragraph-properties fo:margin-top="0.3cm" fo:margin-left="4cm"/>
  </style:style>
  <style:style style:name="Flag" style:family="paragraph" style:parent-style-name="N">
    <style:paragraph-properties style:contextual-spacing="true"/>
  </style:style>
</office:styles>
<office:automatic-styles>
  <style:style style:name="P1" style:family="paragraph" style:parent-style-name="Flag">
    <style:paragraph-properties fo:text-align="end"/>
  </style:style>
</office:automatic-styles>"#,
        r#"<text:p text:style-name="Top">a</text:p><text:p text:style-name="P1">b</text:p><text:p text:style-name="N">c</text:p>"#,
    );
    let top = app.paragraph(0).unwrap().props;
    assert_eq!(top.margin_top.as_deref(), Some("0.3cm"));
    assert_eq!(top.margin_bottom, None, "not the parent's 1cm");
    assert_eq!(top.margin_left.as_deref(), Some("4cm"));
    assert_eq!(
        top.margin_right.as_deref(),
        Some("3cm"),
        "inherited on its own"
    );
    assert_eq!(
        top.text_indent.as_deref(),
        Some("1cm"),
        "inherited on its own"
    );
    let flagged = app.paragraph(1).unwrap();
    assert_eq!(flagged.props.margin_top, None);
    assert_eq!(flagged.props.margin_bottom, None);
    assert!(flagged.props.contextual());
    assert_eq!(
        flagged.named.as_deref(),
        Some("Flag"),
        "an automatic style's parent"
    );
    let plain = app.paragraph(2).unwrap();
    assert!(!plain.props.contextual());
    assert_eq!(plain.named.as_deref(), Some("N"));
}

#[test]
fn a_style_read_again_is_resolved_again() {
    let centred = r#"<office:automatic-styles><style:style style:name="P1" style:family="paragraph"><style:paragraph-properties fo:text-align="center"/></style:style></office:automatic-styles>"#;
    let body = r#"<text:p text:style-name="P1">x</text:p>"#;
    let app = app(centred, body);
    assert_eq!(
        app.paragraph(0).unwrap().props.text_align.as_deref(),
        Some("center")
    );
    let bytes = format!(
        "<office:document {NS}>{}<office:body><office:text>{body}</office:text></office:body></office:document>",
        centred.replace("center", "end")
    );
    app.open_bytes("y.fodt", bytes.as_bytes()).unwrap();
    assert_eq!(
        app.paragraph(0).unwrap().props.text_align.as_deref(),
        Some("end"),
        "what was resolved for the first document is not the second's"
    );
}

#[test]
fn letter_spacing_and_kerning_are_read_from_a_paragraph_style_and_a_run() {
    let styles = r#"<office:automatic-styles>
  <style:style style:name="P1" style:family="paragraph"><style:text-properties fo:letter-spacing="0.1cm"/></style:style>
  <style:style style:name="T1" style:family="text"><style:text-properties style:letter-kerning="false"/></style:style>
</office:automatic-styles>"#;
    let app = app(
        styles,
        r#"<text:p text:style-name="P1">wide <text:span text:style-name="T1">tight</text:span></text:p>"#,
    );
    let props = app.paragraph(0).unwrap().props;
    assert_eq!(props.letter_spacing.as_deref(), Some("0.1cm"));
    let view = app.get_viewport(0..1);
    let run = view
        .get(0)
        .unwrap()
        .runs
        .iter()
        .find(|run| run.text == "tight")
        .unwrap();
    assert_eq!(run.props.letter_kerning.as_deref(), Some("false"));
}

/// A paragraph naming its style by the style's display name wears that style, as Writer reads it,
/// and is written under the style's name (`doc/odt-format.md` §5c fact 91).
#[test]
fn a_style_named_by_its_display_name_is_found() {
    let styles = r#"<office:styles>
  <style:style style:name="My_20_Grey" style:display-name="My Grey" style:family="paragraph"/>
  <style:style style:name="Other" style:display-name="My Plain" style:family="paragraph"/>
</office:styles>"#;
    let body = r#"<text:p text:style-name="My Grey">by display name</text:p>
<text:p text:style-name="My_20_Grey">by name</text:p>
<text:p text:style-name="My Plain">by the display name of a style named otherwise</text:p>
<text:p text:style-name="My_20_Plain">by the encoded display name</text:p>
<text:h text:style-name="My Grey" text:outline-level="1">a heading</text:h>"#;
    let styles_of = |app: &App| -> Vec<Option<String>> {
        app.get_viewport(0..app.block_count())
            .iter()
            .map(|view| view.style.clone())
            .collect()
    };
    let app = app(styles, body);
    let read = styles_of(&app);
    assert_eq!(
        read,
        [
            Some("My_20_Grey".into()),
            Some("My_20_Grey".into()),
            Some("Other".into()),
            Some("My_20_Plain".into()),
            Some("My_20_Grey".into()),
        ]
    );
    app.split_block(grind_text::Caret {
        block: 0,
        offset: 2,
    })
    .unwrap();
    let again = App::new();
    again
        .open_bytes(
            "again.fodt",
            &app.save_bytes(grind_text::Form::Flat).unwrap(),
        )
        .unwrap();
    assert_eq!(styles_of(&again), styles_of(&app));
}

/// Writer's own note styles, when a document leaves them out, set a note's paragraphs as Writer
/// does (`doc/odt-format.md` §5c fact 94); one the document declares is its own, with nothing of
/// Writer's under it.
#[test]
fn a_note_style_the_document_leaves_out_is_writers() {
    let plain = app("", "<text:p>x</text:p>");
    for name in ["Footnote", "Endnote"] {
        let props = plain.resolve_style(Some(name)).props;
        assert_eq!(props.margin_left.as_deref(), Some("0.6cm"), "{name}");
        assert_eq!(props.text_indent.as_deref(), Some("-0.6cm"), "{name}");
        assert_eq!(props.font_size.as_deref(), Some("10pt"), "{name}");
    }
    let declared = app(
        r#"<office:styles><style:style style:name="Footnote" style:family="paragraph">
  <style:paragraph-properties fo:margin-left="1cm"/></style:style></office:styles>"#,
        "<text:p>x</text:p>",
    );
    let props = declared.resolve_style(Some("Footnote")).props;
    assert_eq!(props.margin_left.as_deref(), Some("1cm"));
    assert_eq!(props.text_indent, None);
}

/// An automatic style is declared like any other, unless it is the one this suite writes for a
/// page break alone.
#[test]
fn an_automatic_style_with_more_than_a_break_is_declared() {
    let styled = app(CHAIN, r#"<text:p text:style-name="P1">x</text:p>"#);
    assert!(styled.resolve_style(Some("P1")).declared);
}

/// `text:outline-level` is a positive integer; a heading stating 0, or nothing, is at level 1.
#[test]
fn a_heading_at_level_zero_or_none_is_at_level_one() {
    let doc = read_bytes(
        "x.fodt",
        format!(
            "<office:document {NS}><office:body><office:text>\
             <text:h text:outline-level=\"0\">a</text:h><text:h>b</text:h>\
             <text:h text:outline-level=\"3\">c</text:h></office:text></office:body></office:document>"
        )
        .as_bytes(),
    )
    .unwrap();
    let levels: Vec<_> = doc
        .blocks
        .iter()
        .map(|block| match block.kind {
            grind_text::BlockKind::Heading { level } => level,
            _ => 0,
        })
        .collect();
    assert_eq!(levels, [1, 1, 3]);
}

/// What the document says about itself besides its blocks, as a page is set by.
#[test]
fn the_settings_and_looks_a_page_is_set_by_are_the_files() {
    const FILE: &str = r#"
<office:settings><config:config-item-set xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0" config:name="ooo:configuration-settings">
  <config:config-item config:name="AddParaTableSpacing" config:type="boolean">false</config:config-item>
  <config:config-item config:name="TabOverMargin" config:type="boolean">true</config:config-item>
</config:config-item-set></office:settings>
<office:styles>
  <text:outline-style style:name="Outline">
    <text:outline-level-style text:level="1" style:num-prefix="(" style:num-suffix=")" style:num-format="1"/>
  </text:outline-style>
  <text:notes-configuration text:note-class="footnote" text:citation-style-name="Foot" style:num-format="1"/>
</office:styles>"#;
    let set = app(
        FILE,
        r#"<table:table xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" table:name="T"><table:table-header-rows><table:table-row><table:table-cell><text:p>a</text:p></table:table-cell></table:table-row></table:table-header-rows></table:table>"#,
    );
    let plain = app("", "<text:p>a</text:p>");
    assert!(plain.paragraph_spaces_add());
    assert!(!set.paragraph_spaces_add());
    assert!(!plain.tab_over_margin());
    assert!(set.tab_over_margin());
    assert_eq!(set.outline_affixes(1), ("(".to_owned(), ")".to_owned()));
    assert_eq!(set.outline_affixes(2), (String::new(), String::new()));
    assert_eq!(set.note_look().footnote.note.as_deref(), Some("Foot"));
    assert_eq!(
        set.table_look("T").map(|look| look.header_rows.len()),
        Some(1)
    );
    assert!(set.table_look("U").is_none());
    assert_ne!(set.styles_generation(), plain.styles_generation());
}

#[test]
fn the_fonts_a_document_names_are_the_runs_then_the_styles_each_once() {
    let app = app(
        CHAIN,
        r#"<text:p text:style-name="P1">a</text:p><text:p text:style-name="Heading">b</text:p><text:p>c</text:p>"#,
    );
    assert_eq!(app.font_families(), ["Liberation Sans"]);
    let at = |block, offset| grind_text::Caret { block, offset };
    let style = |family: &str| grind_text::CharStyle {
        font_family: Some(family.to_owned()),
        ..Default::default()
    };
    app.set_char_style(at(1, 0), at(1, 1), &style("Second"))
        .unwrap();
    app.set_char_style(at(0, 0), at(0, 1), &style("First"))
        .unwrap();
    assert_eq!(app.font_families(), ["First", "Second", "Liberation Sans"]);
}

#[test]
fn every_picture_is_handed_over_with_its_type() {
    let app = App::new();
    let at = grind_text::Caret {
        block: 0,
        offset: 0,
    };
    app.insert_image(at, "image/png".into(), vec![1, 2], None, None)
        .unwrap();
    let mut seen = Vec::new();
    app.visit_pictures(&mut |mime, data| seen.push((mime.to_owned(), data.to_vec())));
    assert_eq!(seen, [("image/png".to_owned(), vec![1, 2])]);
}

/// A named style's own indents place a list item only when the style names the list style.
#[test]
fn an_item_is_placed_by_its_style_only_where_that_names_the_list() {
    let margin = |list: &str| {
        let styles = format!(
            r#"<office:styles>
  <style:style style:name="Item" style:family="paragraph" style:list-style-name="{list}">
    <style:paragraph-properties fo:margin-left="3cm"/>
  </style:style>
  <text:list-style style:name="L"><text:list-level-style-bullet text:level="1" text:bullet-char="-">
    <style:list-level-properties text:list-level-position-and-space-mode="label-alignment"><style:list-level-label-alignment text:label-followed-by="listtab" fo:margin-left="1cm"/></style:list-level-properties>
  </text:list-level-style-bullet></text:list-style>
</office:styles>"#
        );
        let app = app(
            &styles,
            r#"<text:list text:style-name="L"><text:list-item><text:p text:style-name="Item">a</text:p></text:list-item></text:list>"#,
        );
        let view = app.get_viewport(0..1).get(0).unwrap().clone();
        app.level_indent(&view).unwrap().margin_left
    };
    assert_eq!(margin("L").as_deref(), Some("3cm"));
    assert_eq!(margin("").as_deref(), Some("1cm"));
}
