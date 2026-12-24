// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a file says of its printing (`doc/ods-format.md` §3.8): read, moved with the rows and
//! columns it names, and saved.

use std::process::Command;

use grind_sheet::{App, Form, Pos};
use grind_sheet::{Piece, Print, PrintScale as Scale, Printing, Said};

/// A sheet of twelve rows and four columns: rows 2–3 and column A repeat, rows 7 and 10 and
/// column C start a page.
const TABLE: &str = r#"<table:table table:name="Data" table:style-name="ta1" table:print-ranges="Data.A1:Data.D9 Data.B11:Data.B12"><table:table-header-columns><table:table-column table:style-name="co1"/></table:table-header-columns><table:table-column table:style-name="co1"/><table:table-column table:style-name="cob"/><table:table-column table:style-name="co1"/><table:table-row table:style-name="ro1"><table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell></table:table-row><table:table-header-rows><table:table-row table:style-name="ro1" table:number-rows-repeated="2"><table:table-cell office:value-type="string"><text:p>Head</text:p></table:table-cell></table:table-row></table:table-header-rows><table:table-row table:style-name="ro1" table:number-rows-repeated="3"><table:table-cell office:value-type="float" office:value="4"><text:p>4</text:p></table:table-cell></table:table-row><table:table-row table:style-name="rob"><table:table-cell office:value-type="float" office:value="7"><text:p>7</text:p></table:table-cell></table:table-row><table:table-row table:style-name="ro1" table:number-rows-repeated="2"><table:table-cell office:value-type="float" office:value="8"><text:p>8</text:p></table:table-cell></table:table-row><table:table-row table:style-name="rob"><table:table-cell office:value-type="float" office:value="10"><text:p>10</text:p></table:table-cell></table:table-row><table:table-row table:style-name="ro1" table:number-rows-repeated="2"><table:table-cell office:value-type="float" office:value="11"><text:p>11</text:p></table:table-cell></table:table-row></table:table>"#;

const PAGE: &str = r#"<style:page-layout style:name="pm1"><style:page-layout-properties fo:page-width="29.7cm" fo:page-height="21cm" fo:margin="1cm" fo:margin-left="1.5cm" style:num-format="i" style:print-page-order="ltr" style:scale-to-X="1" style:table-centering="horizontal" style:print="grid headers zero-values" style:first-page-number="3"/><style:header-style><style:header-footer-properties fo:min-height="0.75cm" fo:margin-left="0cm" fo:margin-right="0cm" fo:margin-bottom="0.25cm"/></style:header-style><style:footer-style><style:header-footer-properties svg:height="1cm" fo:margin-top="0.5cm"/></style:footer-style></style:page-layout>"#;

const MASTER: &str = r#"<style:master-page style:name="Wide" style:page-layout-name="pm1"><style:header><style:region-left><text:p>Budget <text:span text:style-name="MT1"><text:sheet-name>?</text:sheet-name></text:span></text:p></style:region-left><style:region-right><text:p><text:title>?</text:title></text:p><text:p>two</text:p></style:region-right></style:header><style:header-first><text:p>First</text:p></style:header-first><style:footer><text:p>Page <text:page-number>1</text:page-number> of <text:page-count>9</text:page-count></text:p></style:footer><style:footer-left style:display="false"><text:p>no</text:p></style:footer-left></style:master-page>"#;

fn file(table: &str) -> String {
    let namespaces: String = [
        ("office", "office:1.0"),
        ("style", "style:1.0"),
        ("text", "text:1.0"),
        ("table", "table:1.0"),
        ("fo", "xsl-fo-compatible:1.0"),
        ("svg", "svg-compatible:1.0"),
    ]
    .map(|(prefix, name)| {
        format!(" xmlns:{prefix}=\"urn:oasis:names:tc:opendocument:xmlns:{name}\"")
    })
    .concat();
    let tracks: String = [
        ("co1", "column", "column-width=\"2.5cm\""),
        (
            "cob",
            "column",
            "column-width=\"2.5cm\" fo:break-before=\"page\"",
        ),
        ("ro1", "row", "row-height=\"0.5cm\""),
        (
            "rob",
            "row",
            "row-height=\"0.5cm\" fo:break-before=\"page\"",
        ),
    ]
    .map(|(name, family, says)| {
        format!(
            "<style:style style:name=\"{name}\" style:family=\"table-{family}\">\
             <style:table-{family}-properties style:{says}/></style:style>"
        )
    })
    .concat();
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document{namespaces} \
         office:version=\"1.4\" \
         office:mimetype=\"application/vnd.oasis.opendocument.spreadsheet\">\
         <office:automatic-styles>{tracks}\
         <style:style style:name=\"ta1\" style:family=\"table\" style:master-page-name=\"Wide\">\
         <style:table-properties table:display=\"true\"/></style:style>\
         <style:style style:name=\"MT1\" style:family=\"text\">\
         <style:text-properties fo:font-weight=\"bold\"/></style:style>{PAGE}\
         </office:automatic-styles>\
         <office:master-styles>{MASTER}</office:master-styles>\
         <office:body><office:spreadsheet>{table}</office:spreadsheet></office:body>\
         </office:document>\n"
    )
}

fn open(text: &str) -> App {
    let app = App::new();
    app.open_bytes("book.fods", text.as_bytes()).unwrap();
    app
}

fn opened() -> App {
    open(&file(TABLE))
}

/// The flat file `app` saves, held to the schema where `jing` is there, and to saying again what
/// `app` prints.
fn saved(app: &App) -> String {
    let bytes = app.save_bytes(Form::Flat).unwrap();
    let text = String::from_utf8(bytes).unwrap();
    assert_eq!(open(&text).printing(0).unwrap(), app.printing(0).unwrap());
    let path = std::env::temp_dir().join(format!(
        "grind-printing-{}-{:?}.fods",
        std::process::id(),
        std::thread::current().id()
    ));
    std::fs::write(&path, &text).unwrap();
    let schema = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../doc/OpenDocument-v1.4-schema.rng"
    );
    match Command::new("jing")
        .arg("-i")
        .arg(schema)
        .arg(&path)
        .output()
    {
        Ok(out) => assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stdout)
        ),
        Err(_) => eprintln!("skipping: no `jing` on PATH; schema validity unchecked"),
    }
    std::fs::remove_file(path).unwrap();
    text
}

fn print(app: &App) -> Print {
    app.printing(0).unwrap().print
}

fn at(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

#[test]
fn a_sheet_says_what_it_prints() {
    let print = print(&opened());
    assert_eq!(print.ranges, [(at(0, 0), at(8, 3)), (at(10, 1), at(11, 1))]);
    assert_eq!(print.repeat_rows, Some((1, 2)));
    assert_eq!(print.repeat_cols, Some((0, 0)));
    assert_eq!(Vec::from_iter(print.row_breaks), [6, 9]);
    assert_eq!(Vec::from_iter(print.col_breaks), [2]);
    assert!(!print.withheld);
}

#[test]
fn a_page_style_says_how() {
    let Printing { page, name, .. } = opened().printing(0).unwrap();
    assert_eq!(name, "Wide");
    let g = page.geometry;
    assert_eq!((g.width, g.height), (297.0, 210.0));
    assert_eq!((g.left, g.top), (15.0, 10.0));
    assert_eq!(page.scale, Scale::Across(Some(1), None));
    assert!(page.across_first && page.centred == (true, false));
    assert!(page.shows.grid && page.shows.headings && page.shows.zeros && !page.shows.charts);
    assert_eq!(
        (page.first_page, page.number_format.as_str()),
        (Some(3), "i")
    );

    let header = page.header.unwrap();
    assert_eq!(
        (header.height, header.fixed, header.spacing),
        (7.5, false, 2.5)
    );
    assert_eq!(header.left, 0.0);
    let [Piece { said, style }, sheet] = header.regions.left[0].as_slice() else {
        panic!("{:?}", header.regions.left);
    };
    assert_eq!(*said, Said::Text("Budget ".to_owned()));
    assert_eq!(style.font_weight, None);
    assert_eq!(sheet.said, Said::SheetName);
    assert_eq!(sheet.style.font_weight.as_deref(), Some("bold"));
    assert_eq!(header.regions.right.len(), 2);
    assert_eq!(header.regions.right[0][0].said, Said::Title);
    assert_eq!(
        header.first.unwrap().center[0][0].said,
        Said::Text("First".to_owned())
    );

    let footer = page.footer.unwrap();
    assert_eq!(
        (footer.height, footer.fixed, footer.left),
        (10.0, true, 20.0)
    );
    let said: Vec<&Said> = footer.regions.center[0].iter().map(|p| &p.said).collect();
    let text = |text: &str| Said::Text(text.to_owned());
    assert_eq!(
        said,
        [&text("Page "), &Said::Page, &text(" of "), &Said::Pages]
    );
    assert_eq!(footer.even, None);
}

#[test]
fn a_file_with_no_page_style_prints_on_the_built_in_one() {
    let plain = file(TABLE).replace("\"Wide\"", "\"Other\"");
    let plain = plain.replacen("style:master-page-name=\"Other\"", "", 1);
    let printing = open(&plain).printing(0).unwrap();
    assert_eq!(printing.name, "Default");
    let regions = printing.page.header.unwrap().regions;
    assert_eq!(regions.center[0][0].said, Said::SheetName);
    assert_eq!(printing.page.geometry.left, 20.0);
}

#[test]
fn an_edit_beside_it_changes_none_of_it() {
    let app = opened();
    app.set_cell(0, at(0, 1), 3.0).unwrap();
    app.set_cell(0, at(1, 1), 3.0).unwrap();
    app.set_row_height(0, 6..7, Some("2cm".to_owned())).unwrap();
    app.set_col_width(0, 2..3, Some("5cm".to_owned())).unwrap();
    app.set_cell(0, at(20, 0), 3.0).unwrap();
    saved(&app);
    assert_eq!(print(&app), print(&opened()));
}

#[test]
fn it_moves_with_rows_and_comes_back() {
    let app = opened();
    let was = print(&app);
    app.insert_rows(0, 1, 2).unwrap();
    let now = print(&app);
    assert_eq!(now.repeat_rows, Some((3, 4)));
    assert_eq!(Vec::from_iter(now.row_breaks.clone()), [8, 11]);
    assert_eq!(now.ranges, [(at(0, 0), at(10, 3)), (at(12, 1), at(13, 1))]);
    saved(&app);

    // Row 2 and the break at row 7, and the whole of the second range.
    app.delete_rows(0, 3, 1).unwrap();
    app.delete_rows(0, 7, 1).unwrap();
    app.delete_rows(0, 10, 2).unwrap();
    let now = print(&app);
    assert_eq!(now.repeat_rows, Some((3, 3)));
    assert_eq!(Vec::from_iter(now.row_breaks), [9]);
    assert_eq!(now.ranges, [(at(0, 0), at(8, 3))]);
    saved(&app);

    for _ in 0..4 {
        assert!(app.undo());
    }
    assert_eq!(print(&app), was);
    saved(&app);
}

#[test]
fn it_moves_with_columns_and_comes_back() {
    let app = opened();
    let was = print(&app);
    app.insert_cols(0, 0, 1).unwrap();
    let now = print(&app);
    assert_eq!(now.repeat_cols, Some((1, 1)));
    assert_eq!(Vec::from_iter(now.col_breaks), [3]);
    assert_eq!(now.ranges[1], (at(10, 2), at(11, 2)));
    saved(&app);
    app.delete_cols(0, 1, 1).unwrap();
    assert_eq!(print(&app).repeat_cols, None);
    let text = saved(&app);
    assert!(!text.contains("table-header-columns"), "{text}");
    app.undo();
    app.undo();
    assert_eq!(print(&app), was);
    saved(&app);
}

#[test]
fn what_prints_is_set_saved_and_undone() {
    let app = opened();
    let was = print(&app);
    let last = (grind_sheet::MAX_ROWS - 1, grind_sheet::MAX_COLS - 1);
    assert!(
        app.set_print_ranges(0, vec![(at(0, 1), at(last.0, 2))])
            .unwrap()
    );
    assert!(app.set_repeated_rows(0, Some((0, 0))).unwrap());
    assert!(
        !app.set_repeated_rows(0, Some((0, 0))).unwrap(),
        "no change"
    );
    assert!(app.set_repeated_cols(0, None).unwrap());
    let text = saved(&app);
    assert!(text.contains("table-header-rows"), "{text}");
    assert!(!text.contains("table-header-columns"), "{text}");
    let now = print(&app);
    assert_eq!(now.ranges, [(at(0, 1), at(last.0, 2))], "whole columns");
    assert_eq!((now.repeat_rows, now.repeat_cols), (Some((0, 0)), None));
    // What nobody set stays the file's.
    assert_eq!((&now.row_breaks, &now.page), (&was.row_breaks, &was.page));

    app.set_print_ranges(0, Vec::new()).unwrap();
    assert!(!saved(&app).contains("print-ranges"));
    for _ in 0..4 {
        assert!(app.undo());
    }
    assert_eq!(print(&app), was);
    saved(&app);
}

#[test]
fn a_sheet_that_was_not_to_print_does_once_asked() {
    let app =
        open(&file(TABLE).replacen("<table:table ", "<table:table table:print=\"false\" ", 1));
    assert!(print(&app).withheld);
    app.set_print_ranges(0, vec![(at(0, 0), at(1, 1))]).unwrap();
    assert!(!saved(&app).contains("table:print=\"false\""));
}

#[test]
fn a_window_sets_and_clears_it_from_the_selection() {
    use grind_sheet::nav::Selection;
    use grind_sheet::verbs::{toggle_print_range, toggle_print_repeat};
    let app = App::new();
    let last = (grind_sheet::MAX_ROWS - 1, grind_sheet::MAX_COLS - 1);
    let over = |anchor, active| Selection { anchor, active };
    let some = over(at(3, 2), at(0, 0));
    assert_eq!(
        toggle_print_range(&app, 0, some).unwrap(),
        "Only A1:C4 prints"
    );
    assert_eq!(print(&app).ranges, [(at(0, 0), at(3, 2))]);
    toggle_print_range(&app, 0, some).unwrap();
    assert!(print(&app).ranges.is_empty());

    toggle_print_repeat(&app, 0, over(at(0, 1), at(1, 1))).unwrap();
    assert_eq!(print(&app).repeat_rows, Some((0, 1)));
    toggle_print_repeat(&app, 0, some).unwrap();
    assert_eq!(print(&app), Print::default());
    toggle_print_repeat(&app, 0, over(at(0, 0), at(last.0, 1))).unwrap();
    assert_eq!(print(&app).repeat_cols, Some((0, 1)));
}
