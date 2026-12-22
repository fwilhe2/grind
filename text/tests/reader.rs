// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What the ODT reader takes from the elements around the text: settings, headers and footers,
//! styles, tables, indexes and frames.

use grind_text::marginal::{Marginal, Part};
use grind_text::model::{BlockKind, Document, Run};
use grind_text::{App, Form, read_bytes};

const NS: &str = r#"xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
  xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0"
  xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  xmlns:config="urn:oasis:names:tc:opendocument:xmlns:config:1.0"
  xmlns:xlink="http://www.w3.org/1999/xlink""#;

const MIME: &str = "application/vnd.oasis.opendocument.text";

const PNG: &str =
    "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAIAAACQd1PeAAAADElEQVR4nGP4z8AAAAMBAQDJ/pLvAAAAAElFTkSuQmCC";

fn flat(before: &str, body: &str) -> Vec<u8> {
    format!(
        r#"<office:document {NS} office:version="1.4" office:mimetype="{MIME}">{before}<office:body><office:text>{body}</office:text></office:body></office:document>"#
    )
    .into_bytes()
}

fn read(before: &str, body: &str) -> Document {
    read_bytes("x.fodt", &flat(before, body)).unwrap()
}

/// A page layout with `layout` inside it, and a `Standard` master page holding `master`.
fn page(automatic: &str, layout: &str, master: &str) -> String {
    format!(
        r#"<office:automatic-styles>{automatic}<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"/>{layout}</style:page-layout></office:automatic-styles>
        <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1">{master}</style:master-page></office:master-styles>"#
    )
}

fn words(marginal: Option<&Marginal>) -> Option<Vec<String>> {
    marginal.map(|m| m.paragraphs.iter().map(|p| p.text(1, 1)).collect())
}

#[test]
fn the_documents_own_settings_are_read_and_the_windows_are_not() {
    let settings = |set: &str, items: &[(&str, &str)]| {
        let items = items.iter().map(|(name, value)| {
            format!(
                r#"<config:config-item config:name="{name}" config:type="boolean"> {value} </config:config-item>"#
            )
        });
        let items = items.collect::<Vec<_>>().concat();
        let doc = read(
            &format!(
                r#"<office:settings><config:config-item-set config:name="{set}">{items}</config:config-item-set></office:settings>"#
            ),
            "<text:p/>",
        );
        (
            doc.paragraph_spaces_add,
            doc.tab_over_margin,
            doc.note_look.continuous,
        )
    };
    let ours = "ooo:configuration-settings";
    let plain = settings(ours, &[]);
    assert_eq!(plain, (true, false, false));
    assert_eq!(
        settings(ours, &[("AddParaTableSpacing", "false")]),
        (false, false, false)
    );
    assert_eq!(settings(ours, &[("AddParaTableSpacing", "true")]), plain);
    assert_eq!(
        settings(ours, &[("TabOverMargin", "true")]),
        (true, true, false)
    );
    assert_eq!(
        settings(ours, &[("ContinuousEndnotes", "true")]),
        (true, false, true)
    );
    let off = [("TabOverMargin", "false"), ("ContinuousEndnotes", "false")];
    assert_eq!(settings(ours, &off), plain);
    assert_eq!(settings(ours, &[("PrintBlankPages", "true")]), plain);
    assert_eq!(
        settings("ooo:view-settings", &[("TabOverMargin", "true")]),
        plain
    );
}

/// A header a first or left page has of its own is that page's; one it lacks is the page's own
/// on a left page and none on a first.
#[test]
fn each_page_kind_keeps_the_header_and_footer_it_states() {
    let master = |own: &str| {
        let all = format!(
            "<style:header><text:p>H</text:p></style:header>{own}<style:footer><text:p>F</text:p></style:footer>"
        );
        let doc = read(&page("", "", &all), "<text:p/>");
        let of = |pair: &Option<(Option<Marginal>, Option<Marginal>)>| {
            pair.as_ref()
                .map(|(header, footer)| [words(header.as_ref()), words(footer.as_ref())])
        };
        let master = &doc.masters["Standard"];
        (of(&master.first), of(&master.left))
    };
    let some = |text: &str| Some(vec![text.to_owned()]);
    let one = |name: &str| format!("<style:{name}><text:p>{name}</text:p></style:{name}>");
    assert_eq!(master(""), (None, None));
    assert_eq!(
        master(&one("header-first")),
        (Some([some("header-first"), None]), None)
    );
    assert_eq!(
        master(&one("footer-first")),
        (Some([None, some("footer-first")]), None)
    );
    assert_eq!(
        master(&one("header-left")),
        (None, Some([some("header-left"), some("F")]))
    );
    assert_eq!(
        master(&one("footer-left")),
        (None, Some([some("H"), some("footer-left")]))
    );
}

#[test]
fn a_table_inside_a_headers_table_leaves_the_outer_ones_cells_where_they_were() {
    let inner = r#"<table:table table:name="I"><table:table-column table:number-columns-repeated="3"/><table:table-row><table:table-cell><text:p>in</text:p></table:table-cell></table:table-row></table:table>"#;
    let header = format!(
        r#"<style:header><table:table table:name="O"><table:table-column table:number-columns-repeated="2"/>
        <table:table-row><table:table-cell>{inner}{inner}</table:table-cell><table:table-cell><text:p>b</text:p></table:table-cell></table:table-row>
        <table:table-row table:style-name="Tall"><table:table-cell><text:p>c</text:p></table:table-cell></table:table-row></table:table></style:header>"#
    );
    let tall = r#"<style:style style:name="Tall" style:family="table-row"><style:table-row-properties style:min-row-height="2cm"/></style:style>"#;
    let doc = read(&page(tall, "", &header), "<text:p/>");
    let cells: Vec<_> = doc.header.unwrap().paragraphs;
    let cells: Vec<_> = cells
        .iter()
        .map(|p| {
            let cell = p.cell.as_ref().unwrap();
            (p.text(1, 1), cell.table.as_str(), cell.row, cell.column)
        })
        .collect();
    let at = |text: &str, row, column| (text.to_owned(), "O", row, column);
    assert_eq!(
        cells,
        [at("in", 0, 0), at("in", 0, 0), at("b", 0, 1), at("c", 1, 0)]
    );
    let look = &doc.table_looks["O"];
    assert_eq!((look.columns.len(), look.rows), (2, 2));
    assert_eq!(look.row_heights.iter().collect::<Vec<_>>(), [(&1, &20.0)]);
}

#[test]
fn a_headers_spaces_links_fields_and_text_boxes_are_its_text() {
    let parts = |content: &str| {
        let header = format!("<style:header><text:p>{content}</text:p></style:header>");
        read(&page("", "", &header), "<text:p/>")
            .header
            .unwrap()
            .paragraphs[0]
            .parts
            .clone()
    };
    let text = |text: &str| vec![Part::Text(text.to_owned())];
    assert_eq!(
        parts(r#"a<text:s text:c="3"/>b <text:a xlink:href="http://a.b/">link</text:a>"#),
        text("a   b link")
    );
    let number = |format: &str| {
        parts(&format!(
            r#"<text:page-number style:num-format="{format}">1</text:page-number>"#
        ))
    };
    assert_eq!(number("i"), [Part::PageNumber(Some("i".to_owned()))]);
    assert_eq!(number(""), [Part::PageNumber(None)]);
    let boxed = |anchor: &str| {
        parts(&format!(
            r#"a<draw:frame text:anchor-type="{anchor}"><draw:text-box><text:p>box</text:p></draw:text-box></draw:frame>b"#
        ))
    };
    assert_eq!(boxed("as-char"), text("aboxb"));
    assert_eq!(boxed("paragraph"), text("ab"));
}

#[test]
fn a_headers_line_takes_its_stroke_from_its_graphic_style() {
    let style = r##"<style:style style:name="G" style:family="graphic"><style:graphic-properties svg:stroke-width="1mm" svg:stroke-color="#ff0000"/><style:text-properties/></style:style>"##;
    let header = r#"<style:header><text:p><draw:line draw:style-name="G" svg:x1="1cm" svg:y1="2cm" svg:x2="3cm" svg:y2="2cm"/></text:p></style:header>"#;
    let doc = read(&page(style, "", header), "<text:p/>");
    let line = &doc.header.unwrap().paragraphs[0].lines[0];
    assert_eq!((line.width, line.color.as_str()), (1.0, "#ff0000"));
    assert_eq!((line.from, line.to), ((10.0, 20.0), (30.0, 20.0)));
}

#[test]
fn a_headers_height_is_its_room_only_when_it_is_one() {
    let height = |value: &str| {
        let layout = format!(
            r#"<style:header-style><style:header-footer-properties svg:height="{value}"/></style:header-style>"#
        );
        let master = "<style:header><text:p/></style:header>";
        read(&page("", &layout, master), "<text:p/>")
            .header
            .unwrap()
            .height
    };
    assert_eq!(height("2cm"), Some(20.0));
    assert_eq!(height("0cm"), None);
}

#[test]
fn a_footnote_rule_is_as_the_page_states_it() {
    let rule = |attributes: &str| {
        let automatic = format!(
            r#"<office:automatic-styles><style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm"><style:footnote-sep {attributes}/></style:page-layout-properties></style:page-layout></office:automatic-styles>
            <office:master-styles><style:master-page style:name="Standard" style:page-layout-name="pm1"/></office:master-styles>"#
        );
        read(&automatic, "<text:p/>").note_look.rule
    };
    let stated = rule(
        r##"style:width="1mm" style:distance-before-sep="2mm" style:distance-after-sep="3mm" style:rel-width="40%" style:adjustment="right" style:color="#00ff00" style:line-style="solid""##,
    );
    assert_eq!((stated.width, stated.before, stated.after), (1.0, 2.0, 3.0));
    assert!((stated.share - 0.4).abs() < 1e-9);
    assert_eq!(
        (stated.align.as_str(), stated.color.as_str()),
        ("right", "#00ff00")
    );
    assert!(stated.drawn);
    assert!(!rule(r#"style:line-style="none""#).drawn);
}

#[test]
fn a_paragraph_styles_tab_leaders_and_window_colour_are_read() {
    let stop = |attributes: &str| format!(r#"<style:tab-stop style:position="1cm" {attributes}/>"#);
    let stops = [
        r#"style:leader-style="dotted" style:leader-text="x""#,
        r#"style:leader-style="dotted" style:leader-text=" ""#,
        r#"style:leader-style="dash""#,
        r#"style:leader-style="long-dash""#,
        r#"style:leader-style="solid""#,
        r#"style:leader-style="none""#,
        "",
    ]
    .map(stop)
    .concat();
    let doc = read(
        &format!(
            r#"<office:styles><style:style style:name="P" style:family="paragraph"><style:paragraph-properties><style:tab-stops>{stops}</style:tab-stops></style:paragraph-properties><style:text-properties style:use-window-font-color="true"/></style:style>
            <style:style style:name="Q" style:family="paragraph"><style:text-properties style:use-window-font-color="false"/></style:style></office:styles>"#
        ),
        "<text:p/>",
    );
    let props = &doc.paragraph_styles["P"].props;
    let leaders: Vec<_> = props
        .tab_stops
        .as_ref()
        .unwrap()
        .iter()
        .map(|stop| stop.leader.as_deref())
        .collect();
    assert_eq!(
        leaders,
        [
            Some("x"),
            Some("."),
            Some("-"),
            Some("-"),
            Some("_"),
            None,
            None
        ]
    );
    assert_eq!(props.color.as_deref(), Some("#000000"));
    assert_eq!(doc.paragraph_styles["Q"].props.color, None);
}

/// Every wrapper a table's rows and columns may stand in is read through.
#[test]
fn a_tables_groups_are_read_through_and_unnamed_tables_told_apart() {
    let row = |text: &str| {
        format!(
            "<table:table-row><table:table-cell><text:p>{text}</text:p></table:table-cell></table:table-row>"
        )
    };
    let body = format!(
        r#"<table:table><table:table-columns><table:table-column table:style-name="C"/></table:table-columns>{}</table:table>
        <table:table><table:table-column-group><table:table-column table:style-name="C"/></table:table-column-group><table:table-row-group>{}</table:table-row-group><table:table-rows>{}</table:table-rows></table:table>"#,
        row("a"),
        row("b"),
        row("c"),
    );
    let style = r#"<office:automatic-styles><style:style style:name="C" style:family="table-column"><style:table-column-properties style:column-width="3cm"/></style:style></office:automatic-styles>"#;
    let doc = read(style, &body);
    let cells: Vec<_> = doc
        .blocks
        .iter()
        .map(|block| {
            let cell = block.cell.as_ref().unwrap();
            (block.text(), cell.table.as_str(), cell.row)
        })
        .collect();
    let at = |text: &str, table, row| (text.to_owned(), table, row);
    assert_eq!(
        cells,
        [
            at("a", "Table1", 0),
            at("b", "Table2", 0),
            at("c", "Table2", 1)
        ]
    );
    for table in ["Table1", "Table2"] {
        assert_eq!(doc.table_looks[table].columns, [Some(30.0)], "{table}");
    }
}

#[test]
fn a_repeated_cell_is_styled_in_every_place() {
    let style = r##"<office:automatic-styles><style:style style:name="S" style:family="table-cell"><style:table-cell-properties fo:background-color="#ff0000"/></style:style></office:automatic-styles>"##;
    let body = r#"<table:table table:name="T"><table:table-column table:number-columns-repeated="3"/><table:table-row table:number-rows-repeated="2"><table:table-cell/><table:table-cell table:style-name="S" table:number-columns-repeated="2"><text:p>x</text:p></table:table-cell></table:table-row></table:table>"#;
    let doc = read(style, body);
    let look = &doc.table_looks["T"];
    let red = |row, column| {
        look.cell(row, column)
            .is_some_and(|c| c.background.is_some())
    };
    assert!(!red(0, 0) && red(0, 1) && red(0, 2));
    let places: Vec<_> = doc
        .blocks
        .iter()
        .map(|b| b.cell.as_ref().map(|c| (c.row, c.column)).unwrap())
        .collect();
    assert_eq!(places, [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2)]);
}

#[test]
fn a_list_nested_past_the_deepest_level_stays_at_it() {
    let deep = 70;
    let body = format!(
        "{}<text:p>deep</text:p>{}<text:p>after</text:p>",
        "<text:list><text:list-item>".repeat(deep),
        "</text:list-item></text:list>".repeat(deep)
    );
    let doc = read("", &body);
    let kinds: Vec<_> = doc.blocks.iter().map(|b| b.kind.clone()).collect();
    let [BlockKind::ListItem { depth, .. }, BlockKind::Paragraph] = &kinds[..] else {
        panic!("{kinds:?}");
    };
    assert_eq!(*depth, 64);
}

/// Each index's own entries say how it is made, and only a table of contents says so.
#[test]
fn a_table_of_contents_beside_another_index_describes_its_own_entries() {
    let body = r#"<text:illustration-index text:name="F"><text:index-body><text:p>figure</text:p></text:index-body></text:illustration-index><text:table-of-content text:name="C"><text:table-of-content-source text:outline-level="0"><text:index-title-template text:style-name="Top">In here</text:index-title-template><text:table-of-content-entry-template text:outline-level="2" text:style-name="Two"/><text:table-of-content-entry-template text:outline-level="1" text:style-name="One"/></text:table-of-content-source><text:index-body><text:index-title><text:p>In here</text:p></text:index-title><text:p>entry</text:p></text:index-body></text:table-of-content><text:vendor-index><text:index-body><text:p>no</text:p></text:index-body></text:vendor-index>"#;
    let doc = read("", body);
    let read: Vec<_> = doc
        .blocks
        .iter()
        .map(|block| {
            let contents = block.generated.as_ref().map(|g| g.contents.as_ref());
            (block.text(), contents.map(|c| c.is_some()))
        })
        .collect();
    let entry = |text: &str, contents| (text.to_owned(), Some(contents));
    assert_eq!(
        read,
        [
            entry("figure", false),
            entry("In here", true),
            entry("entry", true)
        ]
    );
    let contents = doc.blocks[1].generated.as_ref().unwrap().contents.as_ref();
    let contents = contents.unwrap();
    assert_eq!(contents.levels, 10, "none stated is every one");
    assert_eq!(contents.title, "In here");
    assert_eq!(contents.title_style.as_deref(), Some("Top"));
    assert_eq!(
        contents.styles,
        [Some("One".to_owned()), Some("Two".to_owned())]
    );
}

#[test]
fn a_frame_in_a_frame_is_one_picture_with_the_first_words_said_of_it() {
    let body = format!(
        r#"<text:p>a<draw:frame svg:width="2cm"><svg:title></svg:title><svg:title>first</svg:title><svg:title>second</svg:title><draw:frame><draw:image><office:binary-data>{PNG}</office:binary-data></draw:image></draw:frame></draw:frame>b</text:p>"#
    );
    let doc = read("", &body);
    let runs = &doc.blocks[0].runs;
    let [
        Run::Text { .. },
        Run::Image { mime, title, .. },
        Run::Text { .. },
    ] = &runs[..]
    else {
        panic!("{runs:?}");
    };
    assert_eq!(mime, "image/png");
    assert_eq!(title.as_deref(), Some("first"));
}

/// Bold typed into a file that has a named bold style is formatting, not that style.
#[test]
fn formatting_never_borrows_a_named_style() {
    let styles = r#"<office:styles><style:style style:name="Loud" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style></office:styles><office:automatic-styles></office:automatic-styles>"#;
    let app = App::new();
    app.open_bytes("x.fodt", &flat(styles, "<text:p>word</text:p>"))
        .unwrap();
    let caret = |offset| grind_text::Caret { block: 0, offset };
    let mut bold = grind_text::CharStyle::default();
    bold.set_bold(true);
    app.set_char_style(caret(0), caret(4), &bold).unwrap();
    let xml = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(!xml.contains(r#"text:style-name="Loud""#), "{xml}");
}

/// A package's `styles.xml` and `content.xml` each generate their own automatic styles: the
/// body's names never reach into the other part, while a named style reaches everywhere.
#[test]
fn a_styles_parts_automatic_styles_stay_in_it() {
    let families = |name: &str| {
        format!(
            r##"<style:style style:name="{name}Cell" style:family="table-cell"><style:table-cell-properties fo:background-color="#ff0000"/></style:style>
            <style:style style:name="{name}Column" style:family="table-column"><style:table-column-properties style:column-width="3cm"/></style:style>
            <style:style style:name="{name}Row" style:family="table-row"><style:table-row-properties style:min-row-height="2cm"/></style:style>
            <style:style style:name="{name}Text" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style>
            <text:list-style style:name="{name}List"><text:list-level-style-number text:level="1" style:num-format="A"/></text:list-style>"##
        )
    };
    let table = |name: &str| {
        format!(
            r#"<table:table table:name="{name}"><table:table-column table:style-name="{name}Column"/><table:table-row table:style-name="{name}Row"><table:table-cell table:style-name="{name}Cell"><text:p>c</text:p></table:table-cell></table:table-row></table:table>
            <text:p><text:span text:style-name="{name}Text">t</text:span></text:p>
            <text:list text:style-name="{name}List"><text:list-item><text:p>i</text:p></text:list-item></text:list>"#
        )
    };
    let parts = [
        ("mimetype", MIME.to_owned()),
        (
            "styles.xml",
            format!(
                "<office:document-styles {NS}><office:styles>{}</office:styles><office:automatic-styles>{}</office:automatic-styles></office:document-styles>",
                families("Named"),
                families("Auto")
            ),
        ),
        (
            "content.xml",
            format!(
                "<office:document-content {NS}><office:body><office:text>{}{}</office:text></office:body></office:document-content>",
                table("Named"),
                table("Auto")
            ),
        ),
    ];
    let mut zip = zip::ZipWriter::new(std::io::Cursor::new(Vec::new()));
    let stored =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    for (name, bytes) in &parts {
        zip.start_file(*name, stored).unwrap();
        std::io::Write::write_all(&mut zip, bytes.as_bytes()).unwrap();
    }
    let doc = read_bytes("x.odt", &zip.finish().unwrap().into_inner()).unwrap();
    let named = &doc.table_looks["Named"];
    assert_eq!(named.columns, [Some(30.0)]);
    assert_eq!(named.row_heights.get(&0), Some(&20.0));
    assert!(named.cell(0, 0).is_some());
    let auto = &doc.table_looks["Auto"];
    assert_eq!(auto.columns, [None]);
    assert!(auto.row_heights.is_empty() && auto.cell(0, 0).is_none());
    assert!(doc.list_styles.contains_key("NamedList"));
    assert!(!doc.list_styles.contains_key("AutoList"));
    let run = |at: usize| match &doc.blocks[at].runs[0] {
        Run::Text { style, props, .. } => (style.as_deref(), props.is_plain()),
        other => panic!("{other:?}"),
    };
    assert_eq!(run(1), (Some("NamedText"), true));
    assert!(run(4).1, "no formatting from the other part");
}

/// `doc/odt-format.md` §5c fact 97, in a body, a header and a caption.
#[test]
fn white_space_between_words_is_one_space() {
    let body = |content: &str| {
        let content = content.replace("<s/>", "<text:s/>");
        read("", &format!("<text:p>{content}</text:p>")).blocks[0].text()
    };
    for (content, shown) in [
        ("a  b", "a b"),
        (
            "  wrapped over\n    two lines\t of the file ",
            "wrapped over two lines of the file ",
        ),
        ("a <text:span> b</text:span>", "a b"),
        (r#"a <text:a xlink:href="x"> b</text:a>"#, "a b"),
        (r#"a <text:bookmark text:name="k"/> b"#, "a b"),
        (r#"a <text:change text:change-id="k"/> b"#, "a b"),
        ("a <s/> b", "a   b"),
        ("<s/> b", "  b"),
        ("a <text:tab/> b", "a \t b"),
        ("a <text:line-break/> b", "a \n b"),
        ("a <text:page-number>1</text:page-number> b", "a 1 b"),
        ("a <text:author-name>x  y</text:author-name> b", "a x  y b"),
        (
            "a <office:annotation><text:p>n </text:p></office:annotation> b",
            "a  b",
        ),
        (
            "a <text:ruby><text:ruby-base> <text:span>x</text:span> </text:ruby-base><text:ruby-text>y</text:ruby-text></text:ruby> b",
            "a x b",
        ),
        ("a\u{a0} \u{a0}b", "a\u{a0} \u{a0}b"),
    ] {
        assert_eq!(body(content), shown, "{content}");
    }
    let note = r#"a <text:note text:note-class="footnote"><text:note-citation>1</text:note-citation><text:note-body><text:p>
        one  note </text:p></text:note-body></text:note> b"#;
    let doc = read("", &format!("<text:p>{note}</text:p>"));
    let grind_text::Run::Note(held) = &doc.blocks[0].runs[1] else {
        panic!("{:?}", doc.blocks[0].runs);
    };
    assert_eq!(held.paragraphs[0].text(1, 1), "one note ");
    assert_eq!(doc.blocks[0].runs.len(), 3);
    std::assert_matches!(&doc.blocks[0].runs[2], grind_text::Run::Text { text, .. } if text == " b");

    let header = "<style:header><text:p>\n  the  <text:span> head</text:span> <text:tab/> x</text:p></style:header>";
    let doc = read(&page("", "", header), "<text:p/>");
    assert_eq!(
        doc.header.unwrap().paragraphs[0].text(1, 1),
        "the head \t x"
    );

    let boxed = r"<draw:frame><draw:text-box><text:p>
        A  <text:span> cat</text:span> </text:p></draw:text-box></draw:frame>";
    let png = "<draw:image><office:binary-data>iVBORw0KGgo=</office:binary-data></draw:image>";
    let boxed = boxed.replace(
        "<text:p>",
        &format!("<text:p><draw:frame>{png}</draw:frame>"),
    );
    assert_eq!(body(&boxed).trim_start_matches('\u{fffc}'), "A cat ");
}
