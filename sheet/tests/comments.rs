// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Comments on cells (`doc/ods-format.md` §3.9): read however a file spells them, and saved into
//! it with nothing else changed.

use grind_sheet::{App, CellValue, Comment, Error, Form, Pos, RecalcMode, SortKey, SortOrder};

/// A flat document whose first sheet's rows are `rows`.
fn document(rows: &str) -> String {
    format!(
        r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:dc="http://purl.org/dc/elements/1.1/" xmlns:meta="urn:oasis:names:tc:opendocument:xmlns:meta:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:automatic-styles><style:style style:name="T1" style:family="text"><style:text-properties fo:font-weight="bold"/></style:style><style:style style:name="ce1" style:family="table-cell"><style:table-cell-properties fo:background-color="#ffff00"/></style:style></office:automatic-styles>
 <office:body><office:spreadsheet><table:table table:name="One">
{rows}
 </table:table></office:spreadsheet></office:body>
</office:document>
"##
    )
}

fn row(cells: &str) -> String {
    format!("<table:table-row>{cells}</table:table-row>")
}

fn open(text: &str) -> App {
    let app = App::new();
    app.open_bytes("book.fods", text.as_bytes()).unwrap();
    app
}

fn saved(app: &App) -> String {
    String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
}

fn says(text: &str) -> Comment {
    Comment {
        text: text.to_owned(),
        ..Comment::default()
    }
}

fn at(app: &App, row: u32, col: u32) -> Option<Comment> {
    let view = app.get_viewport(0, row..row + 1, col..col + 1).unwrap();
    view.comment(row, col).cloned()
}

fn value(app: &App, row: u32, col: u32) -> CellValue {
    let view = app.get_viewport(0, row..row + 1, col..col + 1).unwrap();
    view.get(row, col).unwrap().clone()
}

/// A comment with a box, formatted text and an attribute of each kind, on a styled hyperlink.
const RICH: &str = r#"<table:table-cell table:style-name="ce1" office:value-type="string"><office:annotation office:display="true" svg:width="5cm"><dc:creator>Ana</dc:creator><dc:date>2026-03-04T05:06:07</dc:date><meta:date-string>today</meta:date-string><meta:creator-initials>A</meta:creator-initials><text:p>check <text:span text:style-name="T1">this</text:span></text:p></office:annotation><text:p>see <text:span text:style-name="T1">here</text:span></text:p></table:table-cell>"#;

#[test]
fn a_comment_is_read_however_it_is_spelled() {
    let note = |inside: &str| format!("<office:annotation>{inside}</office:annotation>");
    let cell = |inside: &str| format!("<table:table-cell>{inside}</table:table-cell>");
    let cells = [
        RICH.to_owned(),
        // After the text, with a list and an empty paragraph, and a date without its time.
        format!(
            r#"<table:table-cell office:value-type="string"><text:p>a</text:p>{}<text:p>b</text:p></table:table-cell>"#,
            note(
                "<text:p>one</text:p><text:p/><text:list><text:list-item><text:p>two</text:p></text:list-item><text:list-item><text:p>three</text:p></text:list-item></text:list><dc:creator>Ben</dc:creator><dc:date>2026-03-04</dc:date>"
            )
        ),
        // Of two, the second.
        cell(&(note("<text:p>first</text:p>") + &note("<text:p>second</text:p>"))),
        // Nothing said is no comment, and no date is made up.
        cell(&note("<dc:creator>Ana</dc:creator><text:p/>")),
        cell(&note(
            "<dc:date>soon</dc:date><text:p> x<text:s text:c=\"2\"/></text:p>",
        )),
        format!(
            r#"<table:table-cell table:number-columns-repeated="2">{}</table:table-cell>"#,
            note("<text:p>both</text:p>")
        ),
        cell("<text:p>none</text:p>"),
    ];
    let app = open(&document(&row(&cells.concat())));
    let rich = Comment {
        text: "check this".to_owned(),
        author: Some("Ana".to_owned()),
        date: Some("2026-03-04T05:06:07".to_owned()),
        shown: true,
    };
    let list = Comment {
        author: Some("Ben".to_owned()),
        date: Some("2026-03-04T00:00:00".to_owned()),
        ..says("one\n\ntwo\nthree")
    };
    let want = [
        Some(rich),
        Some(list),
        Some(says("second")),
        None,
        Some(says(" x  ")),
        Some(says("both")),
        Some(says("both")),
        None,
    ];
    let got: Vec<_> = (0..8).map(|col| at(&app, 0, col)).collect();
    assert_eq!(got, want);
    assert_eq!(value(&app, 0, 0), CellValue::Text("see here".into()));
    assert_eq!(value(&app, 0, 1), CellValue::Text("a\nb".into()));
}

/// Changing one part of a comment leaves the rest of it, and the cell around it, as the file has
/// them.
#[test]
fn a_changed_comment_changes_only_what_it_says() {
    let file = document(&row(RICH));
    let held = |app: &App| at(app, 0, 0).unwrap();
    let edit = |change: &dyn Fn(&mut Comment)| {
        let app = open(&file);
        let mut comment = held(&app);
        change(&mut comment);
        app.set_comment(0, Pos::new(0, 0), Some(comment.clone()))
            .unwrap();
        let text = saved(&app);
        assert_eq!(held(&open(&text)), comment);
        text
    };
    assert_eq!(
        edit(&|c| c.shown = false),
        file.replace(" office:display=\"true\"", "")
    );
    assert_eq!(
        edit(&|c| c.author = Some("B & C".into())),
        file.replace("<dc:creator>Ana<", "<dc:creator>B &amp; C<")
            .replace("<meta:creator-initials>A</meta:creator-initials>", "")
    );
    assert_eq!(
        edit(&|c| c.date = None),
        file.replace("<dc:date>2026-03-04T05:06:07</dc:date>", "")
            .replace("<meta:date-string>today</meta:date-string>", "")
    );
    assert_eq!(
        edit(&|c| c.text = "done\nand gone".into()),
        file.replace(
            r#"<text:p>check <text:span text:style-name="T1">this</text:span></text:p>"#,
            "<text:p>done</text:p><text:p>and gone</text:p>"
        )
    );

    let app = open(&file);
    app.set_comment(0, Pos::new(0, 0), None).unwrap();
    let start = file.find("<office:annotation").unwrap();
    let end = file.find("</office:annotation>").unwrap() + "</office:annotation>".len();
    assert_eq!(saved(&app), format!("{}{}", &file[..start], &file[end..]));
}

/// One put on a cell of the file, on one cell of a run, past the row's end and past the rows.
#[test]
fn a_new_comment_goes_into_the_files_own_cells() {
    let run = r#"<table:table-cell table:number-columns-repeated="3" office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell>"#;
    let file = document(&row(run));
    let app = open(&file);
    let cells = [(0, 1), (0, 5), (4, 2)].map(|(row, col)| Pos::new(row, col));
    for pos in cells {
        app.set_comment(0, pos, Some(says("new"))).unwrap();
    }
    let text = saved(&app);
    let one = r#"<table:table-cell office:value-type="float" office:value="2">"#;
    assert!(
        text.contains(&format!("{one}<text:p>2</text:p></table:table-cell>{one}<office:annotation><text:p>new</text:p></office:annotation><text:p>2</text:p></table:table-cell>{one}<text:p>2</text:p>")),
        "{text}"
    );
    let back = open(&text);
    let found: Vec<Pos> = back.comments(0).unwrap().iter().map(|(p, _)| *p).collect();
    assert_eq!(found, cells);
    assert_eq!(value(&back, 0, 2), CellValue::Number(2.0));

    // Typing beside and over them, and taking one away.
    back.enter(0, Pos::new(0, 1), "7", RecalcMode::No).unwrap();
    back.set_comment(0, Pos::new(0, 5), None).unwrap();
    let again = open(&saved(&back));
    assert_eq!(value(&again, 0, 1), CellValue::Number(7.0));
    assert_eq!(at(&again, 0, 1), Some(says("new")));
    assert_eq!(at(&again, 0, 5), None);
}

/// The model holds no replies, so changing the text they answer is refused; taking the comment
/// away takes them too.
#[test]
fn a_thread_is_not_lost_without_a_word() {
    let thread = r#"<table:table-cell><office:annotation><loext:threaded-comment loext:id="1"/><text:p>ask</text:p></office:annotation></table:table-cell>"#;
    let file = document(&row(thread));
    let app = open(&file);
    app.set_comment(0, Pos::new(0, 0), Some(says("other")))
        .unwrap();
    let refused = app.save_bytes(Form::Flat).unwrap_err();
    assert!(
        matches!(refused, Error::Odf(grind_core::Error::WouldLose(_))),
        "{refused}"
    );
    app.set_comment(0, Pos::new(0, 0), None).unwrap();
    assert!(!saved(&app).contains("threaded"));
}

#[test]
fn comments_survive_our_own_round_trip_in_every_form() {
    let app = App::new();
    app.set_cell(0, Pos::new(0, 0), 1.0).unwrap();
    let full = Comment {
        text: "a  b\n\n\tc <&> ".to_owned(),
        author: Some("Ana \"A\" & co".to_owned()),
        date: Some("2026-03-04T05:06:07.5+02:00".to_owned()),
        shown: true,
    };
    app.set_comment(0, Pos::new(0, 0), Some(full)).unwrap();
    app.set_comment(0, Pos::new(9, 6), Some(says("far")))
        .unwrap();
    app.merge(0, Pos::new(2, 0), Pos::new(3, 1)).unwrap();
    app.set_comment(0, Pos::new(3, 1), Some(says("covered")))
        .unwrap();
    let want = app.comments(0).unwrap();
    for form in [Form::Flat, Form::Package] {
        let back = App::new();
        back.open_bytes("book", &app.save_bytes(form).unwrap())
            .unwrap();
        assert_eq!(back.comments(0).unwrap(), want, "{form:?}");
    }
    let back = App::new();
    back.open_bytes("book.grind", app.project().text().as_bytes())
        .unwrap();
    assert_eq!(back.comments(0).unwrap(), want);
}

/// A comment goes with its cell when rows move and when they are sorted, and comes back when a
/// deleted row does.
#[test]
fn a_comment_goes_where_its_cell_goes() {
    let app = App::new();
    for (row, n) in [3.0, 1.0, 2.0].into_iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 0), n).unwrap();
    }
    app.set_comment(0, Pos::new(0, 0), Some(says("three")))
        .unwrap();
    let order = SortOrder {
        keys: vec![SortKey {
            col: 0,
            descending: false,
            list: None,
        }],
        header: Some(false),
        ..SortOrder::default()
    };
    app.sort(0, Pos::new(0, 0), Pos::new(2, 0), &order).unwrap();
    let held = |app: &App| -> Vec<Pos> {
        let all = app.comments(0).unwrap();
        all.iter().map(|(pos, _)| *pos).collect()
    };
    assert_eq!(held(&app), [Pos::new(2, 0)]);
    app.insert_rows(0, 1, 2).unwrap();
    assert_eq!(held(&app), [Pos::new(4, 0)]);
    app.insert_cols(0, 0, 1).unwrap();
    assert_eq!(held(&app), [Pos::new(4, 1)]);
    app.delete_rows(0, 4, 1).unwrap();
    assert_eq!(held(&app), []);
    app.undo();
    assert_eq!(held(&app), [Pos::new(4, 1)]);
    assert_eq!(at(&open(&saved(&app)), 4, 1), Some(says("three")));
}

#[test]
fn a_comment_that_no_file_could_hold_is_refused_or_cleaned() {
    let app = App::new();
    let put = |comment| app.set_comment(0, Pos::new(0, 0), Some(comment));
    assert!(put(says("")).is_err());
    for date in [
        "2026-03-04",
        "2026-02-30T00:00:00",
        "2026-03-04T25:00:00",
        "soon",
    ] {
        let dated = Comment {
            date: Some(date.to_owned()),
            ..says("x")
        };
        assert!(put(dated).is_err(), "{date}");
    }
    put(says("a\r\nb\u{1}")).unwrap();
    assert_eq!(at(&app, 0, 0), Some(says("a\nb")));
}
