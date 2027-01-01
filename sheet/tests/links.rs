// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Links in cells' text (`doc/ods-format.md` §3.10): read, followed by what is done to the cell,
//! and saved into a file with nothing else changed.

use grind_sheet::{App, Error, Form, Hyperlink, Pos, RecalcMode, SortKey, SortOrder};

/// A flat document whose sheet's rows are `rows`; `xlink` declared as `x` when it has a link.
fn document(rows: &str) -> String {
    let xlink = if rows.contains("x:href") {
        r#" xmlns:x="http://www.w3.org/1999/xlink""#
    } else {
        ""
    };
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"{xlink} office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body><office:spreadsheet><table:table table:name="One">
{rows}
 </table:table></office:spreadsheet></office:body>
</office:document>
"#
    )
}

fn row(text: &str) -> String {
    format!(
        "<table:table-row><table:table-cell office:value-type=\"string\">{text}</table:table-cell></table:table-row>"
    )
}

fn a(href: &str, text: &str) -> String {
    format!(r#"<text:a x:type="simple" x:href="{href}">{text}</text:a>"#)
}

fn open(text: &str) -> App {
    let app = App::new();
    app.open_bytes("book.fods", text.as_bytes()).unwrap();
    app
}

fn saved(app: &App) -> String {
    String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
}

/// The links of A1, A2, … as `(row, characters, address)`.
fn links(app: &App) -> Vec<(u32, std::ops::Range<usize>, String)> {
    let all = app.links(0).unwrap().into_iter();
    all.flat_map(|(at, on)| {
        on.into_iter()
            .map(move |link| (at.row, link.chars, link.href))
    })
    .collect()
}

#[test]
fn links_are_read_on_the_characters_they_stand_on() {
    let app = open(&document(&[
        row(&format!("<text:p>é <text:s/>{} and {}</text:p><text:p>{}</text:p>", a("u:1", "one"), a("u:2", "two"), a("u:3", "three"))),
        // No address, no text, and a link in a link: the outer one alone.
        row(&format!("<text:p>{}{}{}</text:p>", a("", "x"), a("u:4", ""), a("u:5", &format!("b{}", a("u:6", "c"))))),
        // LibreOffice keeps none on a number.
        "<table:table-row><table:table-cell office:value-type=\"float\" office:value=\"4\"><text:p><text:a x:type=\"simple\" x:href=\"u:7\">4</text:a></text:p></table:table-cell></table:table-row>".to_owned(),
        // A comment's link is not the cell's.
        row(&format!("<office:annotation><text:p>{}</text:p></office:annotation><text:p>{}</text:p>", a("u:8", "no"), a("u:9", "yes"))),
    ].concat()));
    assert_eq!(
        links(&app),
        [
            (0, 3..6, "u:1".to_owned()),
            (0, 11..14, "u:2".to_owned()),
            (0, 15..20, "u:3".to_owned()),
            (1, 1..3, "u:5".to_owned()),
            (3, 0..3, "u:9".to_owned()),
        ]
    );
    let view = app.get_viewport(0, 1..2, 0..1).unwrap();
    assert_eq!(view.links(1, 0).len(), 1);
    assert_eq!(view.links(1, 1), []);
}

/// Typing over a link replaces it, as in LibreOffice, and undoing that brings it back.
#[test]
fn typing_over_a_link_takes_it_and_undo_brings_it_back() {
    let app = open(&document(&row(&format!(
        "<text:p>{}</text:p>",
        a("u:1", "one")
    ))));
    let before = links(&app);
    app.enter(0, Pos::new(0, 0), "one", RecalcMode::Document)
        .unwrap();
    assert_eq!(links(&app), before, "the same text keeps it");
    app.enter(0, Pos::new(0, 0), "other", RecalcMode::Document)
        .unwrap();
    assert_eq!(links(&app), []);
    assert!(!saved(&app).contains("u:1"));
    app.undo();
    assert_eq!(links(&app), before);
    assert!(saved(&app).contains("u:1"));
}

#[test]
fn a_link_goes_with_its_cell_when_rows_are_sorted_or_put_in() {
    let linked = |text: &str| {
        row(&format!(
            "<text:p>{}</text:p>",
            a(&format!("u:{text}"), text)
        ))
    };
    let app = open(&document(
        &[linked("c"), row("<text:p>b</text:p>"), linked("a")].concat(),
    ));
    let order = SortOrder {
        keys: vec![SortKey {
            col: 0,
            descending: false,
            list: None,
        }],
        ..SortOrder::default()
    };
    app.sort(0, Pos::new(0, 0), Pos::new(2, 0), &order).unwrap();
    let sorted = [(0, 0..1, "u:a".to_owned()), (2, 0..1, "u:c".to_owned())];
    assert_eq!(links(&app), sorted);
    assert_eq!(links(&open(&saved(&app))), sorted);
    app.insert_rows(0, 0, 1).unwrap();
    assert_eq!(
        links(&open(&saved(&app))),
        [(1, 0..1, "u:a".to_owned()), (3, 0..1, "u:c".to_owned())]
    );
}

#[test]
fn a_whole_text_is_linked_in_a_file_with_no_link_yet() {
    let plain = document(
        &[
            row("<text:p>a &amp; b</text:p>"),
            row("<text:p>stays</text:p>"),
        ]
        .concat(),
    );
    let app = open(&plain);
    let at = Pos::new(0, 0);
    app.set_link(0, at, Some(" https://e.org/a b?c=1&d "), None)
        .unwrap();
    app.set_link(0, Pos::new(5, 2), Some("#One.A1"), None)
        .unwrap();
    let now = saved(&app);
    assert!(now.contains("<text:p>stays</text:p>"), "{now}");
    assert_eq!(
        app.links(0).unwrap(),
        [
            (
                at,
                vec![Hyperlink {
                    chars: 0..5,
                    href: "https://e.org/a%20b?c=1&d".to_owned()
                }]
            ),
            (
                Pos::new(5, 2),
                vec![Hyperlink {
                    chars: 0..7,
                    href: "#One.A1".to_owned()
                }]
            ),
        ]
    );
    assert_eq!(app.links(0).unwrap(), open(&now).links(0).unwrap(), "{now}");
    app.set_link(0, at, None, None).unwrap();
    assert_eq!(app.links(0).unwrap().len(), 1);
    app.undo();
    app.undo();
    app.undo();
    assert_eq!(app.links(0).unwrap(), []);
}

/// LibreOffice loses a tab, a line break and a run of spaces that are in a link, so none is.
#[test]
fn a_link_stops_at_what_is_written_as_an_element() {
    let app = App::new();
    let at = Pos::new(0, 0);
    app.set_link(0, at, Some("u:1"), Some(" a b  c\td\n e"))
        .unwrap();
    let on: Vec<_> = links(&app).into_iter().map(|(_, chars, _)| chars).collect();
    assert_eq!(on, [1..4, 6..7, 8..9, 11..12]);
    let text = saved(&app);
    assert!(
        text.contains(">a b</text:a><text:s text:c=\"2\"/><text:a "),
        "{text}"
    );
    assert_eq!(links(&open(&text)), links(&app));
}

/// Only text can be a link, unless the cell is told what to say.
#[test]
fn a_number_or_a_formula_is_refused_and_keeps_its_value() {
    let app = App::new();
    let (number, formula) = (Pos::new(0, 0), Pos::new(1, 0));
    app.enter(0, number, "42", RecalcMode::Document).unwrap();
    app.enter(0, formula, "=[.A1]&\"x\"", RecalcMode::Document)
        .unwrap();
    for at in [number, formula] {
        assert!(app.set_link(0, at, Some("u:1"), None).is_err());
    }
    assert!(app.set_link(0, Pos::new(2, 0), Some("  "), None).is_err());
    assert!(app.formula(0, formula).unwrap().is_some());
    app.set_link(0, formula, Some("u:1"), Some("site")).unwrap();
    assert!(app.formula(0, formula).unwrap().is_none());
    assert_eq!(links(&app), [(1, 0..4, "u:1".to_owned())]);
}

/// A link put on text a file formats would lose the formatting, which is refused rather than done.
#[test]
fn a_link_over_formatted_text_is_refused_when_saved() {
    let app = open(&document(&row(
        "<text:p>one <text:span>two</text:span></text:p>",
    )));
    app.set_link(0, Pos::new(0, 0), Some("u:1"), None).unwrap();
    let lost = app.save_bytes(Form::Flat);
    assert!(
        matches!(&lost, Err(Error::Odf(grind_core::Error::WouldLose(_)))),
        "{lost:?}"
    );
}
