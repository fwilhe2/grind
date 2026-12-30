// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a cell accepts (`doc/ods-format.md` §3.11): read, asked of what is typed, followed by what
//! is done to the sheet, and saved into a file with nothing else changed.

use grind_sheet::validation::{Accepts, Listing, Message, Severity, Validation};
use grind_sheet::{App, CellValue, Error, Form, Pos, RecalcMode};

/// A flat document: `rules` ahead of a sheet whose rows are `rows`.
fn document(rules: &str, rows: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet">
 <office:body><office:spreadsheet>
  <table:calculation-settings table:null-year="1930"/>{rules}
  <table:table table:name="One">
   <table:table-column table:number-columns-repeated="3"/>
{rows}
  </table:table>
 </office:spreadsheet></office:body>
</office:document>
"#
    )
}

/// `table:content-validations` with one rule, `v`, whose error is shown.
fn one(condition: &str) -> String {
    let condition = condition.replace('"', "&quot;").replace('<', "&lt;");
    format!(
        r#"
  <table:content-validations>
   <table:content-validation table:name="v" table:condition="of:{condition}" table:base-cell-address="One.A1">
    <table:error-message table:display="true"/>
   </table:content-validation>
  </table:content-validations>"#
    )
}

const TWO_ROWS: &str = r#"   <table:table-row table:number-rows-repeated="2"><table:table-cell table:content-validation-name="v"/><table:table-cell table:number-columns-repeated="2"/></table:table-row>"#;

fn open(text: &str) -> App {
    let app = App::new();
    app.open_bytes("book.fods", text.as_bytes()).unwrap();
    app
}

fn saved(app: &App) -> String {
    String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
}

fn at(address: &str) -> Pos {
    let cell = grind_sheet::a1::parse(address).unwrap().start;
    Pos::new(cell.row.unwrap().index, cell.col.unwrap().index)
}

fn enter(app: &App, address: &str, text: &str) -> Result<Option<String>, String> {
    match app.enter(0, at(address), text, RecalcMode::Document) {
        Ok(outcome) => Ok(outcome.note(None)),
        Err(Error::NotAccepted(why)) => Err(why),
        Err(other) => panic!("{other}"),
    }
}

fn set(app: &App, address: &str, text: &str) {
    enter(app, address, text).unwrap();
}

/// Whether `text` goes into A1 of a new sheet with `condition` on A1:A9; column C holds
/// `x`, `Y`, 1, the text `2`, TRUE and a blank.
fn takes(condition: &str, text: &str) -> bool {
    let app = App::new();
    for (row, held) in ["x", "Y", "1", "'2", "TRUE"].iter().enumerate() {
        set(&app, &format!("C{}", row + 1), held);
    }
    app.set_name("choices", "[$Sheet1.$C$1:.$C$2]").unwrap();
    let accepts = Accepts::from_odf(condition);
    assert!(!matches!(accepts, Accepts::Unread(_)), "{condition}");
    assert_eq!(Accepts::from_odf(&accepts.to_odf()), accepts, "{condition}");
    let rule = Validation::over(at("A1"), at("A9"), accepts);
    app.set_validation(0, rule).unwrap();
    enter(&app, "A1", text).is_ok()
}

/// The answers LibreOffice's *Mark Invalid Data* gives (`doc/ods-format.md` §3.11).
#[test]
fn a_rule_accepts_what_libreoffice_accepts() {
    const WHOLE: &str = "cell-content-is-whole-number() and cell-content()";
    const DECIMAL: &str = "cell-content-is-decimal-number() and cell-content()";
    const LENGTH: &str = "cell-content-text-length()";
    let whole = |rest: &str| format!("{WHOLE}{rest}");
    let decimal = |rest: &str| format!("{DECIMAL}{rest}");
    let between = |a: &str, b: &str| {
        format!("cell-content-is-whole-number() and cell-content-is-between({a},{b})")
    };
    let outside = "cell-content-is-decimal-number() and cell-content-is-not-between(1,5)";
    let list = r#"cell-content-is-in-list("red";"2";"a;b";"TRUE")"#;
    let cells = "cell-content-is-in-list([.$C$1:.$C$5])";
    for (condition, yes, no) in [
        (whole(">2"), "3 40 =1+2", "2 3.5 '3 TRUE =1/0"),
        (whole("!=3"), "2 4", "3 x"),
        (whole("<=3"), "3 -1", "4"),
        (whole(">[.B1]"), "1", "-1 0"),
        (whole(">1/0"), "1", "-1"),
        (whole(r#">"3""#), "", "1 4 9"),
        (whole(">[.$C$1]"), "", "1 4 9"),
        (between("1", "5"), "1 5", "0 6"),
        (between("5", "1"), "1 3 5", "0 6"),
        (between("MAX(1;2)", "5"), "2", "1"),
        (outside.into(), "0 5.5", "1 3 5"),
        (decimal("=0.3"), "0.3 =0.1+0.2", "0.31 '0.3"),
        (
            "cell-content-is-date() and cell-content()>5".into(),
            "6 46023",
            "5 x",
        ),
        (
            "cell-content-is-time() and cell-content()>1".into(),
            "1.5",
            "TRUE x",
        ),
        (format!("{LENGTH}=2"), "ab 12 -1 \u{1F600}", "a 123 TRUE"),
        (
            format!("{LENGTH}-is-between(2,4)").replace("()-", "-"),
            "ab abcd TRUE",
            "a abcde",
        ),
        (list.into(), "red RED 2 a;b true", "'2 a 'TRUE blue"),
        (r#"cell-content-is-in-list("red";"")"#.into(), "red", "x '"),
        (cells.into(), "x X y 1 '2 TRUE", "2 '1 z"),
        ("cell-content-is-in-list([.$C$1])".into(), "x", "y"),
        ("cell-content-is-in-list(choices)".into(), "x y", "1"),
        ("cell-content-is-in-list(nothing)".into(), "", "x 0"),
        (r#"cell-content-is-in-list({"p";"q"})"#.into(), "p q", "r"),
        ("is-true-formula([.A1]>[.C3])".into(), "2 x", "1 0"),
        ("is-true-formula(\"TRUE\")".into(), "", "1 x"),
        ("is-true-formula(2)".into(), "1 x", ""),
        ("is-true-formula([.B1])".into(), "", "1 x"),
    ] {
        for text in yes.split(' ').filter(|t| !t.is_empty()) {
            assert!(takes(&condition, text), "{condition} takes {text}");
        }
        for text in no.split(' ').filter(|t| !t.is_empty()) {
            assert!(!takes(&condition, text), "{condition} refuses {text}");
        }
    }
}

#[test]
fn what_libreoffice_does_not_read_refuses_nothing() {
    for condition in [
        "cell-content()>5",
        "cell-content-is-date()",
        "cell-content-is-text()",
        "CELL-CONTENT-IS-WHOLE-NUMBER() and cell-content()>5",
        "cell-content-is-whole-number() and cell-content-is-between(1;5)",
        "cell-content-is-whole-number() and cell-content()<>3",
        "cell-content-is-in-list(1;2)",
    ] {
        let app = open(&document(&one(condition), TWO_ROWS));
        let rules = app.validations(0).unwrap();
        assert_eq!(rules[0].accepts, Accepts::Unread(condition.to_owned()));
        assert_eq!(enter(&app, "A1", "3"), Ok(None), "{condition}");
        assert!(saved(&app).contains("table:name=\"v\""));
    }
}

/// An entry is refused in the rule's words, or its own when it has none; only that entry, and the
/// sheet is as it was.
#[test]
fn an_entry_is_refused_in_the_rules_own_words() {
    let app = open(&document(
        &one("cell-content-is-whole-number() and cell-content-is-between(1,5)"),
        TWO_ROWS,
    ));
    assert_eq!(
        enter(&app, "A2", "7"),
        Err("A2 accepts a whole number from 1 to 5".to_owned())
    );
    assert!(!app.can_undo());
    assert_eq!(enter(&app, "A2", "4"), Ok(None));
    assert_eq!(enter(&app, "B2", "7"), Ok(None));
    // Emptying it is always possible, and a paste goes in as it is.
    assert_eq!(enter(&app, "A2", ""), Ok(None));
    let rows = [vec!["70".to_owned()]];
    app.enter_range(0, at("A1"), &rows, RecalcMode::No).unwrap();
    assert_eq!(app.input_text(0, at("A1")).unwrap(), "70");

    let said = |severity, shown, typed| {
        let mut rule = app.validation_at(0, at("A1")).unwrap().unwrap();
        rule.error = Some(Message {
            title: "Rating".to_owned(),
            text: "One to five, please".to_owned(),
            shown,
        });
        rule.severity = severity;
        app.set_validation(0, rule).unwrap();
        enter(&app, "A1", typed)
    };
    let words = "Rating: One to five, please".to_owned();
    assert_eq!(said(Severity::Stop, true, "9"), Err(words.clone()));
    assert_eq!(said(Severity::Warning, true, "9"), Ok(Some(words.clone())));
    assert_eq!(app.input_text(0, at("A1")).unwrap(), "9");
    assert_eq!(said(Severity::Information, true, "8"), Ok(Some(words)));
    assert_eq!(said(Severity::Stop, false, "7"), Ok(None));
}

#[test]
fn a_rule_says_what_it_accepts() {
    let says = |condition: &str| {
        Accepts::from_odf(condition).words(grind_sheet::formula::date::DEFAULT_NULL_DATE)
    };
    for (condition, words) in [
        (
            "cell-content-text-length()<=8",
            "text whose length is at most 8",
        ),
        (
            "cell-content-is-decimal-number() and cell-content()!=0",
            "a number other than 0",
        ),
        (r#"cell-content-is-in-list("a";"b")"#, "one of a, b"),
        (
            "cell-content-is-in-list([$Data.$A$1:.$A$3])",
            "one of the values of Data.A1:A3",
        ),
        (
            "is-true-formula([.B1]>[.C1])",
            "anything for which B1>C1 is true",
        ),
        (
            "cell-content-is-time() and cell-content()<0.5",
            "a time before 12:00:00",
        ),
        ("", "anything"),
    ] {
        assert_eq!(says(condition), words);
    }
}

/// Relative references are moved to each cell from the base.
#[test]
fn a_condition_is_written_from_its_base() {
    let app = App::new();
    set(&app, "B1", "1");
    set(&app, "B2", "10");
    let accepts = Accepts::from_odf("cell-content-is-decimal-number() and cell-content()<=[.B1]");
    app.set_validation(0, Validation::over(at("A1"), at("A2"), accepts))
        .unwrap();
    assert!(enter(&app, "A1", "5").is_err());
    assert_eq!(enter(&app, "A2", "5"), Ok(None));
}

/// No cell has two rules: a new one takes its cells from the others.
#[test]
fn a_new_rule_takes_its_cells_from_the_others() {
    let app = App::new();
    let list = |entry: &str| Accepts::OneOf(vec![entry.to_owned()]);
    let put = |from, to, entry| {
        app.set_validation(0, Validation::over(at(from), at(to), list(entry)))
            .unwrap();
    };
    put("A1", "D9", "a");
    put("B3", "C4", "b");
    let of = |address: &str| {
        let rule = app.validation_at(0, at(address)).unwrap()?;
        Some(rule.accepts)
    };
    for row in 1..=9 {
        for col in ["A", "B", "C", "D"] {
            let inner = (3..=4).contains(&row) && ["B", "C"].contains(&col);
            let entry = if inner { "b" } else { "a" };
            assert_eq!(of(&format!("{col}{row}")), Some(list(entry)), "{col}{row}");
        }
    }
    app.clear_validation(0, at("A1"), at("D3")).unwrap();
    assert_eq!(of("B3"), None);
    assert_eq!(of("B4"), Some(list("b")));
    assert_eq!(of("D4"), Some(list("a")));
    for _ in 0..3 {
        assert!(app.undo());
    }
    assert_eq!(app.validations(0).unwrap(), []);
    assert!(app.redo());
    assert_eq!(of("B3"), Some(list("a")));
}

#[test]
fn a_rule_that_means_nothing_is_refused() {
    let app = App::new();
    let bad = |accepts| {
        let rule = Validation::over(at("A1"), at("A1"), accepts);
        app.set_validation(0, rule).unwrap_err().to_string()
    };
    assert_eq!(bad(Accepts::OneOf(Vec::new())), "a list needs an entry");
    assert!(bad(Accepts::While("[.A1]>".into())).contains("is not a formula"));
}

/// Rows, columns, sheets and names take the rule with them.
#[test]
fn a_rule_follows_its_cells_and_what_it_names() {
    let app = App::new();
    app.add_sheet("Data").unwrap();
    let accepts = Accepts::from_odf("cell-content-is-in-list([$Data.$A$1:.$A$3])");
    app.set_validation(0, Validation::over(at("B2"), at("B5"), accepts))
        .unwrap();
    let only = || {
        let rules = app.validations(0).unwrap();
        assert_eq!(rules.len(), 1);
        rules[0].clone()
    };
    app.insert_rows(0, 3, 2).unwrap();
    app.insert_cols(0, 0, 1).unwrap();
    assert_eq!(only().ranges, [(at("C2"), at("C7"))]);
    app.insert_rows(1, 1, 1).unwrap();
    assert_eq!(only().accepts, Accepts::From("[$Data.$A$1:.$A$4]".into()));
    app.rename_sheet(1, "Lists").unwrap();
    assert_eq!(only().accepts, Accepts::From("[$Lists.$A$1:.$A$4]".into()));

    app.set_name("few", "[$Lists.$A$1:.$A$2]").unwrap();
    app.set_validation(
        0,
        Validation::over(at("C2"), at("C7"), Accepts::From("few".into())),
    )
    .unwrap();
    app.rename_name("few", "some").unwrap();
    assert_eq!(only().accepts, Accepts::From("some".into()));
    app.inline_name("some").unwrap();
    assert!(matches!(only().accepts, Accepts::From(f) if f.contains("$Lists")));

    app.delete_rows(0, 1, 6).unwrap();
    assert_eq!(app.validations(0).unwrap(), []);
}

/// What a save of `app` changes in `file`, as removed and added lines.
fn changed(file: &str, app: &App) -> (Vec<String>, Vec<String>) {
    let after = saved(app);
    let only = |a: &str, b: &str| {
        let b: Vec<&str> = b.lines().collect();
        let lines = a.lines().filter(|line| !b.contains(line));
        lines.map(|line| line.trim().to_owned()).collect()
    };
    let back = open(&after);
    assert_eq!(
        back.validations(0).unwrap().len(),
        app.validations(0).unwrap().len()
    );
    (only(file, &after), only(&after, file))
}

const ROWS: &str = r#"   <table:table-row><table:table-cell table:content-validation-name="v"/><table:table-cell office:value-type="string"><text:p>held</text:p></table:table-cell></table:table-row>
   <table:table-row table:number-rows-repeated="8"><table:table-cell table:number-columns-repeated="3"/></table:table-row>"#;

#[test]
fn a_save_writes_what_changed_and_nothing_else() {
    let file = document(&one(r#"cell-content-is-in-list("red")"#), ROWS);
    // Another cell's value leaves the rules to the file.
    let app = open(&file);
    set(&app, "C1", "1");
    let (_, new) = changed(&file, &app);
    assert_eq!(new.len(), 1, "{new:?}");
    assert!(new[0].contains(r#"<table:table-cell table:content-validation-name="v"/>"#));

    // The same rule on more cells is the same element.
    let app = open(&file);
    let mut rule = app.validation_at(0, at("A1")).unwrap().unwrap();
    rule.ranges = vec![(at("A1"), at("A1")), (at("B4"), at("B5"))];
    app.set_validation(0, rule).unwrap();
    let (gone, new) = changed(&file, &app);
    assert_eq!(gone.len(), 1);
    assert_eq!(
        new,
        [
            r#"<table:table-row table:number-rows-repeated="2"><table:table-cell table:number-columns-repeated="3"/></table:table-row>"#,
            r#"<table:table-row table:number-rows-repeated="2"><table:table-cell/><table:table-cell table:content-validation-name="v"/><table:table-cell/></table:table-row>"#,
            r#"<table:table-row table:number-rows-repeated="4"><table:table-cell table:number-columns-repeated="3"/></table:table-row>"#,
        ]
    );

    // Another rule, past the file's last row and column.
    let app = open(&file);
    let accepts = Accepts::from_odf("cell-content-text-length()<5");
    app.set_validation(0, Validation::over(at("E12"), at("F12"), accepts))
        .unwrap();
    let (gone, new) = changed(&file, &app);
    assert_eq!(gone, Vec::<String>::new());
    assert_eq!(
        new,
        [
            r#"<table:content-validation table:name="val1" table:condition="of:cell-content-text-length()&lt;5" table:base-cell-address="One.E12">"#,
            r#"<table:table-row table:number-rows-repeated="2"><table:table-cell/></table:table-row>"#,
            r#"<table:table-row><table:table-cell table:number-columns-repeated="4"/><table:table-cell table:number-columns-repeated="2" table:content-validation-name="val1"/></table:table-row>"#,
        ]
    );

    // The last rule takes the block with it.
    let app = open(&file);
    app.clear_validation(0, at("A1"), at("A1")).unwrap();
    let after = saved(&app);
    assert!(!after.contains("validation"), "{after}");
    assert!(after.contains("<text:p>held</text:p>"));
    // Undone, it is the file.
    app.undo();
    assert_eq!(saved(&app), file);
}

#[test]
fn a_block_goes_between_the_settings_and_the_sheets() {
    let file = document(
        "",
        ROWS.replace(r#" table:content-validation-name="v""#, "")
            .as_str(),
    );
    let app = open(&file);
    let mut rule = Validation::over(at("A1"), at("A1"), Accepts::OneOf(vec!["a \"b\"".into()]));
    rule.allow_empty = false;
    rule.listing = Listing::Hidden;
    rule.severity = Severity::Warning;
    rule.help = Some(Message {
        title: "T & U".into(),
        text: "one\ntwo  spaces".into(),
        shown: true,
    });
    app.set_validation(0, rule.clone()).unwrap();
    let after = saved(&app);
    let settings = after.find("<table:calculation-settings").unwrap();
    let block = after.find("<table:content-validations>").unwrap();
    assert!(settings < block && block < after.find("<table:table ").unwrap());
    assert_eq!(open(&after).validations(0).unwrap(), [rule.clone()]);

    // And from nothing, in both forms.
    let app = App::new();
    app.set_validation(0, rule.clone()).unwrap();
    for form in [Form::Flat, Form::Package, Form::Projection] {
        let back = App::new();
        back.open_bytes("b", &app.save_bytes(form).unwrap())
            .unwrap();
        assert_eq!(back.validations(0).unwrap(), [rule.clone()], "{form:?}");
    }
}

#[test]
fn a_renamed_sheet_is_renamed_in_the_base() {
    let file = document(&one("cell-content-text-length()<5"), ROWS);
    let app = open(&file);
    app.rename_sheet(0, "Two").unwrap();
    let after = saved(&app);
    assert!(after.contains(r#"table:base-cell-address="Two.A1""#));
    assert!(!after.contains("One."));
}

/// A rule that runs a macro is kept while it is the file's, and never dropped in silence.
#[test]
fn a_rules_macro_is_not_lost() {
    let rules = one("cell-content-text-length()<5").replace(
        r#"<table:error-message table:display="true"/>"#,
        r#"<table:error-macro table:execute="true"/><office:event-listeners/>"#,
    );
    let file = document(&rules, ROWS);
    let app = open(&file);
    set(&app, "C1", "1");
    assert!(saved(&app).contains("table:error-macro"));
    app.clear_validation(0, at("A1"), at("A1")).unwrap();
    let error = app.save_bytes(Form::Flat).unwrap_err().to_string();
    assert!(error.contains("macro"), "{error}");
}

/// A whole column is one range, however the file's cells are cut, and one that repeats rows is.
#[test]
fn a_whole_column_is_one_range() {
    let app = App::new();
    set(&app, "A3", "x");
    set(&app, "B5", "y");
    let end = Pos::new(grind_sheet::MAX_ROWS - 1, 0);
    let rule = Validation::over(at("A1"), end, Accepts::OneOf(vec!["x".into()]));
    app.set_validation(0, rule.clone()).unwrap();
    let back = open(&saved(&app));
    assert_eq!(back.validations(0).unwrap(), [rule]);
    assert_eq!(back.used_extent(0).unwrap().0, 5);
}

#[test]
fn a_list_reads_the_cells_it_offers() {
    use grind_sheet::formula::eval::Address;
    let app = App::new();
    set(&app, "D1", "=1+1");
    let accepts = Accepts::from_odf("cell-content-is-in-list([.$D$1:.$D$3])");
    app.set_validation(0, Validation::over(at("A1"), at("A9"), accepts))
        .unwrap();
    let doc = grind_sheet::read_bytes("b", &app.save_bytes(Form::Flat).unwrap()).unwrap();
    let index = grind_sheet::graph::RefIndex::build(&doc);
    assert!(index.is_referenced(Address::new(0, at("D3"))));
    assert!(!index.is_referenced(Address::new(0, at("D4"))));
    assert_eq!(app.input_text(0, at("D1")).unwrap(), "=1+1");
    assert_eq!(doc.sheets[0].get(at("D1")), CellValue::Number(2.0));
}

/// A rule with nothing relative in it says the same from any base, so moving its cells down leaves
/// its element as it is.
#[test]
fn a_rule_whose_cells_moved_keeps_its_element() {
    let file = document(&one("cell-content-text-length()<=3"), TWO_ROWS);
    let app = open(&file);
    app.insert_rows(0, 0, 1).unwrap();
    let text = saved(&app);
    assert!(
        text.contains(r#"<table:content-validation table:name="v""#),
        "{text}"
    );
    let rules = open(&text).validations(0).unwrap();
    assert_eq!(rules[0].ranges, [(at("A2"), at("A3"))]);
}

/// The cells a merge covers are written anew, and what they accept is written with them.
#[test]
fn cells_with_a_rule_can_be_merged() {
    let app = open(&document(&one("cell-content-text-length()<=3"), TWO_ROWS));
    app.merge(0, at("A1"), at("A2")).unwrap();
    let back = open(&saved(&app));
    assert_eq!(back.validations(0).unwrap(), app.validations(0).unwrap());
    assert_eq!(back.merges(0).unwrap().len(), 1);
}

#[test]
fn a_test_is_typed_as_it_is_said() {
    use grind_sheet::validation::Test;
    let odf = |text: &str| {
        let formula = |text: &str| match text {
            "[.B1]" | "1" | "5" | "-5" | "18" => Ok(text.to_owned()),
            _ => Err(format!("not {text}")),
        };
        let null_date = App::new().null_date();
        let test = Test::typed(text, null_date, None, formula)?;
        Ok::<_, String>(Accepts::Measured(grind_sheet::validation::Measure::Length, test).to_odf())
    };
    let length = "cell-content-text-length";
    for (typed, said) in [
        ("1..5", "-is-between(1,5)"),
        ("-5 .. [.B1]", "-is-between(-5,[.B1])"),
        ("not 1..5", "-is-not-between(1,5)"),
        (">=18", "()>=18"),
        ("> 18", "()>18"),
        ("<=[.B1]", "()<=[.B1]"),
        ("<>1", "()!=1"),
        ("!=1", "()!=1"),
        ("5", "()=5"),
        ("=5", "()=5"),
        (">2026-01-01", "()>46023"),
        ("12:00..18:00", "-is-between(0.5,0.75)"),
    ] {
        assert_eq!(odf(typed), Ok(format!("{length}{said}")), "{typed}");
    }
    for typed in ["", ">=", "1..", "..5", "not 5", ">x"] {
        assert!(odf(typed).is_err(), "{typed}");
    }
}

#[test]
fn a_list_is_taken_from_cells_or_a_name() {
    use grind_sheet::validation::{cells_of, list_from};
    let app = App::new();
    app.add_sheet("Data").unwrap();
    app.set_name("colours", "[$Data.$A$1:.$A$3]").unwrap();
    for (typed, formula) in [
        ("d1:d9", "[.$D$1:.$D$9]"),
        ("Data.A1:A3", "[$Data.$A$1:.$A$3]"),
        ("Data.A:A", "[$Data.$A:.$A]"),
        ("Colours", "Colours"),
    ] {
        assert_eq!(
            list_from(&app, typed).unwrap(),
            Accepts::From(formula.to_owned())
        );
    }
    assert!(list_from(&app, "nothing").is_err());
    let rows = grind_sheet::MAX_ROWS;
    assert_eq!(
        cells_of(&app, 0, "Data.B:C").unwrap(),
        (1, (Pos::new(0, 1), Pos::new(rows - 1, 2)))
    );
    assert_eq!(cells_of(&app, 0, "B2").unwrap(), (0, (at("B2"), at("B2"))));
}

/// What a list offers can each be entered, and is accepted.
#[test]
fn a_list_offers_what_it_accepts() {
    use grind_sheet::nav::Selection;
    use grind_sheet::validation::{choices, offered_at};
    let app = App::new();
    for (cell, text) in [
        ("D1", "red"),
        ("D2", "'7"),
        ("D3", "3.5"),
        ("D5", "red"),
        ("D6", "'=x"),
    ] {
        set(&app, cell, text);
    }
    let rule = |address: &str, accepts: Accepts, listing: Listing| {
        let rule = Validation {
            listing,
            ..Validation::over(at(address), at(address), accepts)
        };
        app.set_validation(0, rule).unwrap();
    };
    let from = || Accepts::From("[.$D$1:.$D$9]".to_owned());
    rule("A1", from(), Listing::Unsorted);
    rule("A2", from(), Listing::Sorted);
    rule("A3", from(), Listing::Hidden);
    let entries = ["b", "a", "b", "2026-01-02"].map(str::to_owned).to_vec();
    rule("A4", Accepts::OneOf(entries), Listing::Unsorted);
    let shown = |address: &str| -> Vec<(String, String)> {
        let offered = choices(&app, 0, at(address));
        offered.into_iter().map(|c| (c.shown, c.input)).collect()
    };
    let pairs = |all: &[(&str, &str)]| -> Vec<(String, String)> {
        all.iter()
            .map(|(a, b)| ((*a).to_owned(), (*b).to_owned()))
            .collect()
    };
    assert_eq!(
        shown("A1"),
        pairs(&[("red", "red"), ("7", "'7"), ("3.5", "3.5"), ("=x", "'=x")])
    );
    assert_eq!(shown("A2")[0].0, "3.5", "numbers before text");
    assert_eq!(
        shown("A4"),
        pairs(&[("b", "b"), ("a", "a"), ("2026-01-02", "2026-01-02")])
    );
    assert_eq!(shown("B1"), []);
    for address in ["A1", "A2", "A4"] {
        for (_, input) in shown(address) {
            assert_eq!(enter(&app, address, &input), Ok(None), "{input}");
        }
    }
    let offered = |address: &str| offered_at(&app, 0, Selection::at(at(address)));
    assert_eq!(offered("A1"), Some(at("A1")));
    assert_eq!((offered("A3"), offered("B1")), (None, None));

    // Dates are offered as dates.
    set(&app, "E1", "2026-03-04");
    rule(
        "A5",
        Accepts::From("[.$E$1:.$E$1]".to_owned()),
        Listing::Unsorted,
    );
    assert_eq!(shown("A5"), pairs(&[("2026-03-04", "2026-03-04")]));
}

/// A field one line high says a rule and reads it back.
#[test]
fn a_rule_is_said_in_a_line() {
    use grind_sheet::nav::Selection;
    use grind_sheet::validation::{accept, accepted_line};
    let app = App::new();
    app.set_name("colours", "[$Sheet1.$D$1:.$D$3]").unwrap();
    let cells = Selection {
        anchor: at("B5"),
        active: at("B2"),
    };
    assert_eq!(accept(&app, 0, cells, " ").unwrap(), "No rule here");
    for (typed, odf, line) in [
        (
            "red,green , blue",
            r#"cell-content-is-in-list("red";"green";"blue")"#,
            "red, green, blue",
        ),
        (
            "1,5; 2,5",
            r#"cell-content-is-in-list("1,5";"2,5")"#,
            "1,5; 2,5",
        ),
        (
            "date palm, fig",
            r#"cell-content-is-in-list("date palm";"fig")"#,
            "date palm, fig",
        ),
        (
            "=D1:D3",
            "cell-content-is-in-list([.$D$1:.$D$3])",
            "=$D$1:$D$3",
        ),
        ("=colours", "cell-content-is-in-list(colours)", "=colours"),
        (
            "1..5",
            "cell-content-is-decimal-number() and cell-content-is-between(1,5)",
            "1..5",
        ),
        (
            "whole >= 0",
            "cell-content-is-whole-number() and cell-content()>=0",
            "whole >=0",
        ),
        (
            "length <=20",
            "cell-content-text-length()<=20",
            "length <=20",
        ),
        (
            ">=2026-01-01",
            "cell-content-is-date() and cell-content()>=46023",
            "date >=2026-01-01",
        ),
        (
            "06:00..12:00",
            "cell-content-is-time() and cell-content-is-between(0.25,0.5)",
            "time 06:00:00..12:00:00",
        ),
        (
            "not 1..C2",
            "cell-content-is-decimal-number() and cell-content-is-not-between(1,[.C2])",
            "not 1..C2",
        ),
        ("=B2>C2", "is-true-formula([.B2]>[.C2])", "=B2>C2"),
    ] {
        accept(&app, 0, cells, typed).unwrap();
        let rules = app.validations(0).unwrap();
        assert_eq!(rules.len(), 1, "{typed}");
        assert_eq!(rules[0].ranges, [(at("B2"), at("B5"))]);
        assert_eq!(rules[0].accepts.to_odf(), odf, "{typed}");
        assert_eq!(accepted_line(&app, 0, cells), line);
        assert_eq!(
            accept(&app, 0, cells, line).unwrap(),
            "The rule stays as it was"
        );
    }
    // Written for the first cell, a condition reads on from there.
    let below = Selection::at(at("B3"));
    assert_eq!(accepted_line(&app, 0, below), "=B3>C3");
    assert!(accept(&app, 0, cells, "1..").is_err());
    assert!(accept(&app, 0, cells, "=SUM(").is_err());

    // Its messages stay when what it accepts changes.
    let said = |text: &str| Message {
        title: String::new(),
        text: text.to_owned(),
        shown: true,
    };
    let mut rule = app.validations(0).unwrap().remove(0);
    (rule.error, rule.help) = (Some(said("No")), Some(said("Pick\none")));
    app.set_validation(0, rule).unwrap();
    assert_eq!(
        grind_sheet::place::note(&app, 0, below).as_deref(),
        Some("Pick one")
    );
    accept(&app, 0, cells, "a, b").unwrap();
    assert_eq!(enter(&app, "B2", "c"), Err("No".to_owned()));
    accept(&app, 0, below, "").unwrap();
    assert_eq!(
        app.validations(0).unwrap()[0].ranges,
        [(at("B2"), at("B2")), (at("B4"), at("B5"))]
    );
}

/// Opening a cell and leaving it as it was is no new entry, whatever its rule says by now.
#[test]
fn what_a_cell_holds_can_be_typed_again() {
    use grind_sheet::{nav::Selection, validation::accept};
    let app = App::new();
    set(&app, "A1", "blue");
    accept(&app, 0, Selection::at(at("A1")), "red, green").unwrap();
    assert_eq!(enter(&app, "A1", "blue"), Ok(None));
    assert!(enter(&app, "A1", "black").is_err());
}
