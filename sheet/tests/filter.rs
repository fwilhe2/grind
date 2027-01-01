// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The autofilter against the document that asked for it: `samples/table.fods`, saved by
//! LibreOffice with one column filtered.
//!
//! `grind_sheet::filter` derives the hidden rows from the conditions rather than trusting
//! the `table:visibility="filter"` attributes in the file — so the file's attributes are
//! the oracle here, and this is the test that says the derivation agrees with LibreOffice.

use std::fmt::Write as _;
use std::path::PathBuf;

use grind_sheet::{App, CellValue, Filter, Pos};

fn sample() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/samples/table.fods")
}

/// What the first field's list offers.
fn offered(app: &App) -> Vec<String> {
    let list = app.filter_list(0, 0).unwrap().unwrap();
    list.rows().map(|row| row.label.to_owned()).collect()
}

/// The rows LibreOffice marked `table:visibility="filter"`, by counting `table:table-row`
/// elements — read out of the XML rather than named as literals, so this cannot drift if
/// the sample is re-saved.
fn marked_hidden(xml: &str) -> Vec<u32> {
    xml.split("<table:table-row")
        .skip(1)
        .enumerate()
        .filter(|(_, row)| {
            row.split('>')
                .next()
                .is_some_and(|tag| tag.contains("filter"))
        })
        .map(|(i, _)| i as u32)
        .collect()
}

#[test]
fn filter_matches_libreoffice() {
    let xml = std::fs::read_to_string(sample()).expect("sample");
    let doc = grind_sheet::read_file(&sample()).expect("loads");
    let sheet = doc.sheet(0).expect("one sheet");
    let filter = sheet.filter().expect("the sample has an autofilter");

    assert_eq!(filter.name, "__Anonymous_Sheet_DB__0");
    assert!(filter.contains_header, "the default when unwritten");
    assert!(filter.keep[&2].contains("Desk"), "a kept value");
    assert!(!filter.keep[&2].contains("Chair"), "a filtered-out value");

    let hidden = sheet.hidden_rows(doc.null_date, doc.locale.as_ref());
    assert_eq!(
        hidden,
        marked_hidden(&xml),
        "derived vs. LibreOffice's marks"
    );
    assert!(!hidden.is_empty(), "the sample must actually hide rows");
}

/// Our own file says the same thing: the range, the values and the hidden rows all survive
/// being written and read back.
#[test]
fn a_filter_survives_our_own_round_trip() {
    let doc = grind_sheet::read_file(&sample()).expect("loads");
    let bytes = grind_sheet::write_bytes(&doc, grind_sheet::Form::Flat).expect("writes");
    let back = grind_sheet::read_bytes("out.fods", &bytes).expect("reads back");

    assert_eq!(
        back.sheet(0).expect("one sheet").filter(),
        doc.sheet(0).expect("one sheet").filter()
    );
    assert_eq!(
        back.sheet(0)
            .expect("one sheet")
            .hidden_rows(back.null_date, back.locale.as_ref()),
        doc.sheet(0)
            .expect("one sheet")
            .hidden_rows(doc.null_date, doc.locale.as_ref())
    );
    assert!(
        String::from_utf8_lossy(&bytes).contains("table:visibility=\"filter\""),
        "and the file says which rows they are"
    );
}

/// What a dropdown lists: every distinct value, the hidden ones included, numbers by value —
/// `2,250` after `220`, which ordering by display text got backwards — and text as a sort orders
/// it, accents with their letter (`doc/sort.md`).
#[test]
fn a_dropdown_offers_numbers_by_value_and_text_in_the_models_order() {
    let app = App::new();
    let cells = [
        CellValue::Text("Amount".into()),
        CellValue::Number(2250.0),
        CellValue::Number(220.0),
        CellValue::Text("b".into()),
        CellValue::Number(220.0),
        CellValue::Text("B".into()),
        CellValue::Empty,
        CellValue::Number(-3.5),
    ];
    for (row, value) in cells.iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 0), value.clone())
            .expect("sets");
    }
    let filter = Filter::new("f", Pos::new(0, 0), Pos::new(7, 0));
    app.set_filter(0, Some(filter)).expect("filters");
    assert_eq!(offered(&app), ["(empty)", "-3.5", "220", "2250", "B", "b"]);
    app.set_cell(0, Pos::new(8, 0), CellValue::Text("ä".into()))
        .expect("sets");
    let filter = Filter::new("f", Pos::new(0, 0), Pos::new(8, 0));
    app.set_filter(0, Some(filter)).expect("filters");
    assert_eq!(
        offered(&app),
        ["(empty)", "-3.5", "220", "2250", "ä", "B", "b"]
    );
}

/// A filter by **colour** (`loext:data-type`, `doc/ods-format.md` §6) is not a filter on the
/// colour's spelling as a value. Read as one, it hid every data row of LibreOffice's own
/// `autofilter-colors.ods` — rows the file leaves visible — since no cell displays `#e8f2a1`.
#[test]
fn a_filter_by_colour_hides_nothing_it_cannot_judge() {
    let fods = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 xmlns:loext="urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0"
 office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
<office:body><office:spreadsheet>
<table:table table:name="S"><table:table-column/>
<table:table-row><table:table-cell office:value-type="string"><text:p>Head</text:p></table:table-cell></table:table-row>
<table:table-row><table:table-cell office:value-type="float" office:value="1"><text:p>1</text:p></table:table-cell></table:table-row>
<table:table-row><table:table-cell office:value-type="float" office:value="2"><text:p>2</text:p></table:table-cell></table:table-row>
</table:table>
<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0"
 table:target-range-address="S.A1:S.A3" table:display-filter-buttons="true">
<table:filter><table:filter-and>
<table:filter-condition loext:data-type="background-color" table:value="#e8f2a1" table:operator="=" table:field-number="0"/>
</table:filter-and></table:filter></table:database-range></table:database-ranges>
</office:spreadsheet></office:body></office:document>"##;
    let doc = grind_sheet::read_bytes("colours.fods", fods.as_bytes()).expect("loads");
    let sheet = doc.sheet(0).expect("one sheet");
    assert!(
        sheet.filter().is_some(),
        "the range and its buttons are kept"
    );
    assert_eq!(
        sheet.hidden_rows(doc.null_date, doc.locale.as_ref()),
        Vec::<u32>::new()
    );
}

/// A two-column sheet — shop and amount — under one autofilter whose `table:filter` is
/// `body`, read back.
fn filtered(body: &str) -> Vec<u32> {
    let rows: String = [("Shop", None), ("Market Hall", Some(86.4)), ("Bakery", Some(12.75)),
        ("Green Grocer", Some(23.6)), ("Bakery", Some(9.3))]
        .iter()
        .fold(String::new(), |mut joined, (shop, amount)| {
            let amount = amount.map_or_else(
                || r#"<table:table-cell office:value-type="string"><text:p>Amount</text:p></table:table-cell>"#.to_owned(),
                |n| format!(r#"<table:table-cell office:value-type="float" office:value="{n}"><text:p>{n}</text:p></table:table-cell>"#),
            );
             let _ = write!(joined, r#"<table:table-row><table:table-cell office:value-type="string"><text:p>{shop}</text:p></table:table-cell>{amount}</table:table-row>"#); joined });
    let fods = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
 xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0"
 xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
 office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
<office:body><office:spreadsheet>
<table:table table:name="S"><table:table-column table:number-columns-repeated="2"/>{rows}</table:table>
<table:database-ranges><table:database-range table:name="__Anonymous_Sheet_DB__0"
 table:target-range-address="S.A1:S.B5" table:display-filter-buttons="true">
<table:filter>{body}</table:filter></table:database-range></table:database-ranges>
</office:spreadsheet></office:body></office:document>"#
    );
    let doc = grind_sheet::read_bytes("or.fods", fods.as_bytes()).expect("loads");
    let sheet = doc.sheet(0).expect("one sheet");
    sheet.hidden_rows(doc.null_date, doc.locale.as_ref())
}

/// LibreOffice 26.8 saves a one-column autofilter as an `or` of a single condition — measured
/// on its own save of `sheet/tests/data/functions/math.fods`. An `or` of one condition is that
/// condition, and the rows it hides must be the rows LibreOffice hid.
#[test]
fn an_or_of_one_condition_is_that_condition() {
    let hidden = filtered(
        r#"<table:filter-or>
<table:filter-condition table:value="Green Grocer" table:operator="=" table:field-number="0">
<table:filter-set-item table:value="Green Grocer"/><table:filter-set-item table:value="Market Hall"/>
</table:filter-condition></table:filter-or>"#,
    );
    assert_eq!(hidden, vec![2, 4], "the two bakery rows");
}

/// Several conditions on one column, joined by `or`, keep any of their values: a set, which is
/// exactly what the model holds.
#[test]
fn an_or_over_one_column_keeps_any_of_its_values() {
    let hidden = filtered(
        r#"<table:filter-or>
<table:filter-condition table:value="Market Hall" table:operator="=" table:field-number="0"/>
<table:filter-condition table:value="Bakery" table:operator="=" table:field-number="0"/>
</table:filter-or>"#,
    );
    assert_eq!(hidden, vec![3], "only the green grocer");
}

/// An `or` across two columns keeps a row either column admits — which no set per column can
/// say, so it is dropped whole rather than read as an `and`, which would hide rows the file
/// shows.
#[test]
fn an_or_across_columns_hides_nothing_it_cannot_judge() {
    let hidden = filtered(
        r#"<table:filter-or>
<table:filter-condition table:value="Market Hall" table:operator="=" table:field-number="0"/>
<table:filter-condition table:value="9.3" table:operator="=" table:field-number="1"/>
</table:filter-or>"#,
    );
    assert_eq!(hidden, Vec::<u32>::new());
}

/// The `or` LibreOffice saves is a filter this model holds, so changing it rewrites it — rather
/// than refusing the save as if the `or` were content the model never saw.
#[test]
fn a_filter_libreoffice_saved_as_an_or_can_be_changed() {
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/data/functions/math.fods");
    let app = grind_sheet::App::new();
    app.open_bytes("math.fods", &std::fs::read(&path).expect("reads"))
        .expect("opens");
    let receipts = 1;
    let mut filter = app.filter(receipts).expect("a sheet").expect("a filter");
    filter.keep.insert(1, ["Market Hall".to_owned()].into());
    app.set_filter(receipts, Some(filter)).expect("sets");
    let saved = app.save_bytes(grind_sheet::Form::Flat).expect("saves");
    let doc = grind_sheet::read_bytes("math.fods", &saved).expect("reads back");
    let sheet = doc.sheet(receipts).expect("Receipts");
    assert_eq!(
        sheet.hidden_rows(doc.null_date, doc.locale.as_ref()),
        vec![2, 4, 5, 7, 8],
        "only Market Hall's three receipts are left showing"
    );
}

/// A `.fods` with one sheet of a name and an amount, filtered by `conditions`.
fn conditioned(conditions: &str) -> Vec<u8> {
    let rows: String = [("Rent", 6000), ("Food", 200), ("Car", 1500)]
        .map(|(name, amount)| {
            format!(
                "<table:table-row><table:table-cell office:value-type=\"string\"><text:p>{name}\
                 </text:p></table:table-cell><table:table-cell office:value-type=\"float\" \
                 office:value=\"{amount}\"><text:p>{amount}</text:p></table:table-cell>\
                 </table:table-row>"
            )
        })
        .concat();
    let ns = "urn:oasis:names:tc:opendocument:xmlns";
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<office:document \
         xmlns:office=\"{ns}:office:1.0\" xmlns:table=\"{ns}:table:1.0\" \
         xmlns:text=\"{ns}:text:1.0\" \
         xmlns:loext=\"urn:org:documentfoundation:names:experimental:office:xmlns:loext:1.0\" \
         office:version=\"1.4\" \
         office:mimetype=\"application/vnd.oasis.opendocument.spreadsheet\"><office:body>\
         <office:spreadsheet><table:table table:name=\"S\"><table:table-column \
         table:number-columns-repeated=\"2\"/><table:table-row><table:table-cell \
         office:value-type=\"string\"><text:p>Who</text:p></table:table-cell><table:table-cell \
         office:value-type=\"string\"><text:p>Amount</text:p></table:table-cell>\
         </table:table-row>{rows}</table:table><table:database-ranges><table:database-range \
         table:name=\"f\" table:target-range-address=\"S.A1:S.B4\" \
         table:display-filter-buttons=\"true\"><table:filter>{conditions}</table:filter>\
         </table:database-range></table:database-ranges></office:spreadsheet></office:body>\
         </office:document>"
    )
    .into_bytes()
}

fn opened(conditions: &str) -> App {
    let app = App::new();
    app.open_bytes("f.fods", &conditioned(conditions))
        .expect("loads");
    app
}

const ABOVE: &str = r#"<table:filter-condition table:field-number="1" table:operator="&gt;" table:value="1000" table:data-type="number"/>"#;
const BELOW: &str = r#"<table:filter-condition table:field-number="1" table:operator="&lt;" table:value="5000" table:data-type="number"/>"#;
const UNEQUAL: &str = r#"<table:filter-condition table:field-number="1" table:operator="!=" table:value="200" table:data-type="number"/>"#;
const BEGINS: &str = r#"<table:filter-condition table:field-number="0" table:operator="begins-with" table:value="F"/>"#;

/// Comparisons as LibreOffice writes them (`doc/ods-format.md` §5.5), and what a save says again.
#[test]
fn a_comparison_is_read_applied_and_written() {
    let and = |of: &str| format!("<table:filter-and>{of}</table:filter-and>");
    let or = |of: &str| format!("<table:filter-or>{of}</table:filter-or>");
    let between = and(&[ABOVE, BELOW].concat());
    for (conditions, hidden, typed) in [
        (ABOVE, vec![2], "> 1000"),
        (between.as_str(), vec![1, 2], "> 1000 < 5000"),
        (or(UNEQUAL).as_str(), vec![2], "<> 200"),
        (
            &ABOVE.replace(" table:data-type=\"number\"", ""),
            vec![2],
            "> 1000",
        ),
        (&ABOVE.replace("&gt;", "="), vec![1, 2, 3], "= 1000"),
    ] {
        let app = opened(conditions);
        assert_eq!(app.hidden_rows(0).unwrap(), hidden, "{conditions}");
        assert_eq!(app.filter_list(0, 1).unwrap().unwrap().typed(), typed);
        assert!(app.filter(0).unwrap().unwrap().unread.is_empty());

        // Written anew once the filter changes, and read back as it is.
        let mut filter = app.filter(0).unwrap().unwrap();
        filter
            .keep
            .insert(0, ["Rent", "Food"].map(str::to_owned).into());
        app.set_filter(0, Some(filter.clone())).unwrap();
        for form in [grind_sheet::Form::Flat, grind_sheet::Form::Package] {
            let again = App::new();
            again
                .open_bytes("f.fods", &app.save_bytes(form).unwrap())
                .unwrap();
            assert_eq!(again.filter(0).unwrap().unwrap(), filter);
        }
    }
}

/// What is not read hides nothing, stays in the file through other edits, and is not dropped by a
/// change to the filter.
#[test]
fn a_condition_not_read_is_never_dropped_in_silence() {
    let both = |a: &str, b: &str| format!("<table:filter-or>{a}{b}</table:filter-or>");
    let nested = format!(
        "<table:filter-or><table:filter-and>{ABOVE}{BEGINS}</table:filter-and></table:filter-or>"
    );
    for (conditions, unread) in [
        (BEGINS.to_owned(), vec![0]),
        (ABOVE.replace("&gt;", "top values"), vec![1]),
        (both(ABOVE, BELOW), vec![1]),
        (both(ABOVE, BEGINS), vec![0, 1]),
        (nested, vec![0, 1]),
        (
            ABOVE.replace(
                "table:data-type=\"number\"",
                "loext:data-type=\"background-color\"",
            ),
            vec![1],
        ),
        (
            UNEQUAL.replace("\"200\" table:data-type=\"number\"", "\"x\""),
            vec![1],
        ),
    ] {
        let app = opened(&conditions);
        let filter = app.filter(0).unwrap().unwrap();
        assert_eq!(
            Vec::from_iter(filter.unread.clone()),
            unread,
            "{conditions}"
        );
        assert!(app.hidden_rows(0).unwrap().is_empty(), "{conditions}");
        assert!(filter.is_filtered(unread[0]));

        // An edit elsewhere keeps it, and so do rows inserted below it.
        app.set_cell(0, Pos::new(1, 0), CellValue::Text("Rents".into()))
            .unwrap();
        app.insert_rows(0, 9, 1).unwrap();
        let saved = app.save_bytes(grind_sheet::Form::Flat).unwrap();
        assert!(String::from_utf8(saved).unwrap().contains(&conditions));

        let refused = |result: grind_sheet::Result<()>| {
            let why = result.unwrap_err().to_string();
            let column = if unread[0] == 0 {
                "column A"
            } else {
                "column B"
            };
            assert!(why.contains(column), "{why}");
        };
        let mut other = filter.clone();
        other.keep.insert(0, ["Food".to_owned()].into());
        refused(app.set_filter(0, Some(other)));
        // The range moves, so the filter would be written again.
        app.insert_rows(0, 0, 1).unwrap();
        refused(app.save_bytes(grind_sheet::Form::Flat).map(drop));
        assert!(app.undo());

        // Said to go, it goes.
        let mut cleared = filter.clone();
        for field in unread {
            cleared.clear(field);
        }
        app.set_filter(0, Some(cleared)).unwrap();
        let saved = app.save_bytes(grind_sheet::Form::Flat).unwrap();
        assert!(
            !String::from_utf8(saved)
                .unwrap()
                .contains("filter-condition")
        );
    }
}

/// A comparison stays on the column it names, and goes with it.
#[test]
fn a_comparison_moves_with_its_column() {
    let app = opened(ABOVE);
    let on = |app: &App| {
        let filter = app.filter(0).unwrap().unwrap();
        filter.when.into_keys().collect::<Vec<_>>()
    };
    app.insert_cols(0, 1, 2).unwrap();
    assert_eq!(on(&app), [3]);
    app.delete_cols(0, 0, 1).unwrap();
    assert_eq!(on(&app), [2]);
    app.delete_cols(0, 2, 1).unwrap();
    assert_eq!(on(&app), []);
}

/// A column whose cells all take their values from one list offers them in that list's order, and
/// what the list does not have after them. Only values the column holds are offered.
#[test]
fn a_dropdown_has_the_order_of_the_columns_own_list() {
    use grind_sheet::validation::{Accepts, Listing, Validation, list_from};
    let app = App::new();
    let words = ["Rating", "good", "excellent", "Slow", "not rated", "good"];
    for (row, word) in words.iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 0), CellValue::from(*word))
            .unwrap();
    }
    for (row, word) in ["slow", "usable", "good", "excellent"].iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 3), CellValue::from(*word))
            .unwrap();
    }
    // Row 7 is empty.
    let filter = Filter::new("f", Pos::new(0, 0), Pos::new(6, 0));
    app.set_filter(0, Some(filter)).unwrap();
    let rule = |first: u32, last: u32, accepts: Accepts, listing| {
        let rule = Validation {
            listing,
            ..Validation::over(Pos::new(first, 0), Pos::new(last, 0), accepts)
        };
        app.clear_validation(0, Pos::new(0, 0), Pos::new(9, 0))
            .unwrap();
        app.set_validation(0, rule).unwrap();
        offered(&app)
    };
    let a_to_z = ["(empty)", "excellent", "good", "not rated", "Slow"];
    assert_eq!(offered(&app), a_to_z);
    let cells = || list_from(&app, "D1:D4").unwrap();
    let ranked = ["Slow", "good", "excellent", "(empty)", "not rated"];
    assert_eq!(rule(1, 6, cells(), Listing::Unsorted), ranked);
    assert_eq!(rule(0, 9, cells(), Listing::Hidden), ranked);
    let typed = Accepts::OneOf(["excellent", "not rated", "slow"].map(str::to_owned).into());
    assert_eq!(
        rule(1, 6, typed, Listing::Unsorted),
        ["excellent", "not rated", "Slow", "(empty)", "good"]
    );
    // One offered A to Z, one that leaves a cell out, one that differs from row to row.
    assert_eq!(rule(1, 6, cells(), Listing::Sorted), a_to_z);
    assert_eq!(rule(1, 5, cells(), Listing::Unsorted), a_to_z);
    let moving = Accepts::From("[.D1:.D4]".to_owned());
    assert_eq!(rule(1, 6, moving, Listing::Unsorted), a_to_z);
}

/// Numbers have their place in a list as words do.
#[test]
fn a_dropdown_has_numbers_in_the_order_of_a_list() {
    use grind_sheet::validation::{Accepts, Validation};
    let app = App::new();
    for (row, n) in [1.0, 2.0, 3.0, 4.0].into_iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32 + 1, 0), CellValue::Number(n))
            .unwrap();
    }
    let (start, end) = (Pos::new(1, 0), Pos::new(4, 0));
    app.set_filter(0, Some(Filter::new("f", Pos::new(0, 0), end)))
        .unwrap();
    let list = Accepts::OneOf(["3", "1", "2"].map(str::to_owned).into());
    app.set_validation(0, Validation::over(start, end, list))
        .unwrap();
    assert_eq!(offered(&app), ["3", "1", "2", "4"]);
}
