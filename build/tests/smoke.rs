// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a script can build, asserted against the document that came out — one feature per test, so
//! a failure names the part of the host API that broke. `cli/tests/cli.rs` runs the real budget
//! script end to end.

use grind_build::{Artifact, build};
use grind_sheet::{App, CellValue, Pos};

/// The spreadsheet a script built, or the message it failed with.
fn spreadsheet(source: &str) -> App {
    match build(source, "<test>").unwrap_or_else(|e| panic!("{e}")) {
        Artifact::Spreadsheet(app) => *app,
        Artifact::Text(_) | Artifact::Series(_) => panic!("that script built a text document"),
    }
}

fn at(app: &App, address: &str) -> CellValue {
    let reference = grind_sheet::a1::parse(address).expect("an address");
    let (sheet, pos, _) = grind_sheet::a1::resolve(app, &reference).expect("a place");
    value_at(app, sheet, pos).expect("a cell")
}

fn error(source: &str) -> String {
    build(source, "model.rhai")
        .err()
        .expect("that script fails")
        .to_string()
}

#[test]
fn a_bare_sheet_is_a_one_sheet_document() {
    let app = spreadsheet(r#"sheet("Budget")"#);
    assert_eq!(app.sheet_count(), 1);
    assert_eq!(app.sheet_name(0).unwrap(), "Budget");
}

/// The table in `sheet.rs`'s module comment, executed. A script has types, so nothing is
/// re-derived from a spelling: `"2091"` is text without anybody asking for it to be.
#[test]
fn a_value_is_what_the_script_typed() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push(["Housing", 1800, 1825.5, true, "2091", (), "'=literal"]);
        s
        "#,
    );
    assert_eq!(at(&app, "A1"), CellValue::Text("Housing".into()));
    assert_eq!(at(&app, "B1"), CellValue::Number(1800.0));
    assert_eq!(at(&app, "C1"), CellValue::Number(1825.5));
    assert_eq!(at(&app, "D1"), CellValue::Bool(true));
    assert_eq!(at(&app, "E1"), CellValue::Text("2091".into()));
    assert_eq!(at(&app, "F1"), CellValue::Empty);
    assert_eq!(at(&app, "G1"), CellValue::Text("=literal".into()));
}

/// A formula is stored verbatim in ODF syntax and evaluated as it lands, which is what
/// `App::set_formula` does for every other caller — a generated document is not a document
/// with no cached values in it.
#[test]
fn a_formula_is_stored_and_answered() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push([1]);
        s.push([2]);
        s.push(["=SUM([.A1:.A2])", formula("A1*10")]);
        s
        "#,
    );
    assert_eq!(
        app.formula(0, Pos::new(2, 0)).unwrap().as_deref(),
        Some("=SUM([.A1:.A2])")
    );
    assert_eq!(at(&app, "A3"), CellValue::Number(3.0));
    // `formula(…)` is the display spelling, converted by the core's own converter — the one
    // behind `grind sheet fmt --from-display` — so what lands in the file is ODF syntax.
    assert_eq!(
        app.formula(0, Pos::new(2, 1)).unwrap().as_deref(),
        Some("=[.A1]*10")
    );
}

/// `sum_above()` is the one thing the script cannot say for itself, because the answer
/// depends on where the row landed.
#[test]
fn sum_above_reaches_the_contiguous_numbers_over_it() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push(["Region", "Sales"]);      // a header: text, so not part of the run
        s.push(["North", 400]);
        s.push(["South", 380]);
        s.push(["Total", sum_above()]);
        s
        "#,
    );
    assert_eq!(
        app.formula(0, Pos::new(3, 1)).unwrap().as_deref(),
        Some("=SUM([.B2:.B3])")
    );
    assert_eq!(at(&app, "B4"), CellValue::Number(780.0));
}

#[test]
fn sum_above_with_nothing_over_it_says_so() {
    let message = error(
        r#"
        let s = sheet("S");
        s.push([sum_above()]);
        s
        "#,
    );
    assert!(message.contains("no run of numbers above"), "{message}");
}

/// A style and a format are the projection's own vocabulary, and the row-level shorthand is
/// `doc/dsl.md` §4.2's `row(cells).bold()`.
#[test]
fn a_row_carries_its_own_styling() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push(row(["Region", "Sales"]).bold());
        s.push(row(["North", 400]).format(format("currency").symbol("€").decimals(2)));
        s.style("A1:B1", style().background("silver").align("center"));
        s
        "#,
    );
    // The row said bold and the range said silver-and-centred, and the header cell has all
    // three: in a script, styling *layers* — `Layered`, and the argument is with it.
    let head = app.style_at(0, Pos::new(0, 0)).unwrap().expect("a style");
    assert_eq!(head.font_weight.as_deref(), Some("bold"));
    assert_eq!(head.background.as_deref(), Some("#dddddd"));
    assert_eq!(head.align.as_deref(), Some("center"));

    let money = app.format_at(0, Pos::new(1, 1)).unwrap().expect("a format");
    assert_eq!(money.kind, grind_sheet::numfmt::Kind::Currency);
    assert_eq!(money.render(&CellValue::Number(400.0), 0), "400.00\u{a0}€");
}

/// A colour is the one palette `style::PALETTE` holds, resolved in the core — the same
/// attribute `--background silver` and a GUI's silver swatch write.
#[test]
fn a_colour_outside_the_vocabulary_is_an_error_where_it_was_written() {
    let message = error(
        r#"
        let s = sheet("S");
        s.push([1]);
        s.style("A1", style().background("puce"));
        s
        "#,
    );
    assert!(message.contains("puce"), "{message}");
    assert!(message.starts_with("model.rhai:4:"), "{message}");
}

/// A `"=…"` string is checked as `grind sheet set` checks one, at the line that wrote it: a
/// formula that would be stored and read `#NAME?` or `#VALUE!` fails the build instead.
#[test]
fn a_formula_string_set_would_refuse_fails_where_it_was_written() {
    for (formula, says) in [
        ("=SUM(B1:B2)", "write [.B1:.B2]"),
        ("=SUM([.A1],1)", "unexpected character ','"),
        ("=SUM([.A1:A2])", "the second end of a range"),
        ("=MAXIFS([.A1:.A2];[.A1:.A2];1)", "COM.MICROSOFT.MAXIFS"),
    ] {
        let message = error(&format!(
            "let s = sheet(\"S\");\ns.push([1, 2]);\ns.push([\"{}\"]);\ns",
            formula.replace('"', "\\\"")
        ));
        assert!(message.starts_with("model.rhai:3:"), "{message}");
        assert!(message.contains(says), "{formula}: {message}");
    }
    // `'` keeps such a string as the text it is.
    let app = spreadsheet(r#"let s = sheet("S"); s.push(["'=SUM(B1:B2)"]); s"#);
    assert_eq!(at(&app, "A1"), CellValue::Text("=SUM(B1:B2)".into()));
}

/// A function that does not exist names the nearest one, and one called with the wrong types
/// says how it is called — both from the vocabulary `grind definitions` prints.
#[test]
fn a_function_not_found_says_what_was_meant() {
    let message = error("let s = sheet(\"S\");\ns.pushh([1]);\ns");
    assert!(message.starts_with("model.rhai:2:"), "{message}");
    assert!(message.contains("did you mean `push`?"), "{message}");
    assert!(message.contains("`grind definitions`"), "{message}");
    // A swap of two letters is near enough.
    assert!(error("let r = rwo([1]);\nsheet(\"S\")").contains("`row`"));
    let message = error("let s = sheet(\"S\");\ns.push(1);\ns");
    assert!(
        message.contains("push(sheet: Sheet, cells: array)"),
        "{message}"
    );
    // Nothing near is no guess.
    assert!(!error("zzzzzzzz();\nsheet(\"S\")").contains("did you mean"));
}

/// Widths and heights are ODF lengths, and a whole-column range means the column the script
/// actually filled — which is why the decorations are applied after the cells.
#[test]
fn a_whole_column_means_the_one_the_script_filled() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push(["Housing", 1800]);
        s.push(["Groceries", 500]);
        s.width("A:A", "4cm");
        s.style("B:B", style().italic());
        s
        "#,
    );
    assert_eq!(app.col_widths(0).unwrap(), vec![(0, "4cm".to_owned())]);
    let rows = spreadsheet(r#"let s = sheet("S"); s.push([1]); s.height("2:3", "1cm"); s"#);
    assert_eq!(
        rows.row_heights(0).unwrap(),
        vec![(1, "1cm".to_owned()), (2, "1cm".to_owned())]
    );
    assert!(app.style_at(0, Pos::new(1, 1)).unwrap().is_some());
    // Two rows were filled, so two rows are styled — not a million.
    assert!(app.style_at(0, Pos::new(2, 1)).unwrap().is_none());
}

/// A name is document-level in ODF and said on the sheet it names, so the definition comes
/// out sheet-qualified and absolute — `a1::as_definition`'s rule, not a second one.
#[test]
fn a_named_range_is_qualified_with_the_sheet_that_said_it() {
    let app = spreadsheet(
        r#"
        let s = sheet("Budget");
        s.push([1800]);
        s.push([500]);
        s.name("budgeted", "A1:A2");
        s.name("biggest", "=MAX(budgeted)");
        s
        "#,
    );
    let named = |wanted: &str| {
        app.names()
            .into_iter()
            .find(|(name, _)| name == wanted)
            .map(|(_, definition)| definition)
            .expect("that name is defined")
    };
    assert_eq!(named("budgeted"), "[$Budget.$A$1:.$A$2]");
    assert_eq!(named("biggest"), "MAX(budgeted)");
}

/// Several sheets, and the second one's ranges resolved against *it* — `a1::resolve_in`, the
/// reason an unqualified address in a script does not silently mean the first sheet.
#[test]
fn a_second_sheet_is_a_peer() {
    let app = spreadsheet(
        r#"
        let d = spreadsheet();
        let budget = sheet("Budget");
        budget.push([1800]);
        let journal = sheet("Journal");
        journal.push(["opening", 12]);
        journal.push(["closing", 30]);
        journal.style("A1:A2", style().italic());
        d.push(budget);
        d.push(journal);
        d
        "#,
    );
    assert_eq!(app.sheet_count(), 2);
    assert_eq!(app.sheet_name(1).unwrap(), "Journal");
    assert!(app.style_at(1, Pos::new(1, 0)).unwrap().is_some());
    assert!(app.style_at(0, Pos::new(0, 0)).unwrap().is_none());
}

/// The footgun a shared handle removes: a sheet pushed into a document and then written to
/// again is still the same sheet.
#[test]
fn a_sheet_pushed_into_a_document_is_not_a_copy_of_it() {
    let app = spreadsheet(
        r#"
        let d = spreadsheet();
        let s = sheet("S");
        d.push(s);
        s.push(["late", 1]);
        d
        "#,
    );
    assert_eq!(at(&app, "A1"), CellValue::Text("late".into()));
}

/// A script is ordinary code, and this is the whole reason for a generator: the loop is the
/// document's structure, said once.
#[test]
fn a_loop_writes_the_rows() {
    let app = spreadsheet(
        r#"
        fn header(cells) { row(cells).bold() }
        let s = sheet("Sales");
        let regions = ["North", "South", "East", "West"];
        s.push(header(["Region", "Q1"]));
        for r in regions { s.push([r, 100]); }
        s.push(row(["Total", sum_above()]).bold());
        s
        "#,
    );
    assert_eq!(at(&app, "A5"), CellValue::Text("West".into()));
    assert_eq!(at(&app, "B6"), CellValue::Number(400.0));
}

/// `at` is the address arithmetic a script would otherwise do by hand — and the conversion
/// happens in `a1.rs`, which is the workspace's only one.
#[test]
fn an_address_comes_from_the_core() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        let first = s.push(["Housing", 1800]);
        s.set(s.at(first, 2), formula(s.at(first, 1) + "*2"));
        s
        "#,
    );
    assert_eq!(at(&app, "C1"), CellValue::Number(3600.0));
}

// ---------------------------------------------------------------------------
// The word processor
// ---------------------------------------------------------------------------

fn text(source: &str) -> grind_text::App {
    match build(source, "<test>").unwrap_or_else(|e| panic!("{e}")) {
        Artifact::Text(app) => *app,
        Artifact::Spreadsheet(_) | Artifact::Series(_) => {
            panic!("that script built a spreadsheet")
        }
    }
}

#[test]
fn a_text_document_is_blocks_in_the_order_they_were_said() {
    let app = text(
        r#"
        let d = text();
        d.heading(1, "Quarterly report");
        d.bookmark("intro");
        d.para("Revenue rose on the year.");
        d.item(1, "North");
        d
        "#,
    );
    assert_eq!(app.block_count(), 3);
    assert_eq!(app.input_text(0).unwrap(), "Quarterly report");
    assert_eq!(app.outline().len(), 1);
    assert_eq!(app.bookmarks(), vec![("intro".to_owned(), 0)]);
}

/// The notation is `grind_text::markdown`'s, which is the point: four shells and a generator
/// read `**` one way, because there is one reader.
#[test]
fn the_inline_notation_is_the_one_the_suite_already_has() {
    let app = text(r#"text().para("Revenue rose **12%** on the year.")"#);
    assert_eq!(app.input_text(0).unwrap(), "Revenue rose 12% on the year.");
    let bold = app
        .get_viewport(0..1)
        .iter()
        .flat_map(|block| block.runs.iter())
        .any(|run| run.props.is_bold());
    assert!(bold, "the **12%** is bold");
}

// ---------------------------------------------------------------------------
// What a script must not do
// ---------------------------------------------------------------------------

/// The layer boundary, as an error message: a script returns a document, and anything else is
/// a script that forgot to.
#[test]
fn a_script_that_returns_something_else_is_told_so() {
    let message = error("1 + 1");
    assert!(
        message.contains("has to end with the document it built"),
        "{message}"
    );
}

/// §2's bound, from the outside: a script that does not terminate is a build error with a
/// line number.
#[test]
fn a_runaway_script_stops() {
    let message = error("let i = 0;\nwhile true { i += 1; }\ntext()");
    assert!(message.starts_with("model.rhai:2:"), "{message}");
    assert!(message.contains("operations"), "{message}");
}

/// A chart is `chart-add`'s vocabulary, placed after every sheet exists — so the first sheet may
/// chart the second, and an unqualified range means the sheet the chart is on.
#[test]
fn a_chart_reads_its_own_sheet_or_another() {
    let app = spreadsheet(
        r##"
        let summary = sheet("Summary");
        summary.push(["Month", "Sales"]);
        summary.push(["Jan", 10]);
        summary.push(["Feb", 12]);
        summary.chart(chart("line")
            .title("Sales")
            .categories("A2:A3")
            .series("B2:B3", "B1")
            .series("Data.A1:A2")
            .legend("bottom")
            .x_label("Month")
            .y_label("EUR")
            .gridlines()
            .colors(["navy", "#ff8800"])
            .position("1cm", "2cm")
            .size("12cm", "6cm")
            .y_min(-1).y_max(2.5).logarithmic());
        let data = sheet("Data");
        data.push([3]);
        data.push([4]);
        data.chart(chart("pie").series("A1:A2").colors(["teal"]));
        let book = spreadsheet();
        book.push(summary);
        book.push(data);
        book
        "##,
    );
    let charts = app.charts(0).unwrap();
    assert_eq!(charts.len(), 1);
    let line = &charts[0];
    assert_eq!(line.kind, grind_sheet::ChartKind::Line);
    assert_eq!(line.title.as_deref(), Some("Sales"));
    assert_eq!(line.categories.as_deref(), Some("Summary.A2:Summary.A3"));
    assert_eq!(line.series[0].values, "Summary.B2:Summary.B3");
    assert_eq!(
        line.series[0].label.as_deref(),
        Some("Summary.B1:Summary.B1")
    );
    assert_eq!(line.series[1].values, "Data.A1:Data.A2");
    assert_eq!(line.legend, Some(grind_sheet::ChartLegend::Bottom));
    assert_eq!(line.x_axis.label.as_deref(), Some("Month"));
    assert_eq!(line.y_axis.label.as_deref(), Some("EUR"));
    assert!(line.y_axis.gridlines);
    let scale = grind_sheet::ChartScale {
        min: Some(-1.0),
        max: Some(2.5),
        log: true,
    };
    assert_eq!(line.y_axis.scale, scale);
    assert_eq!(
        (
            line.x.as_str(),
            line.y.as_str(),
            line.width.as_str(),
            line.height.as_str()
        ),
        ("1cm", "2cm", "12cm", "6cm")
    );
    assert_eq!(line.series[0].color.as_deref(), Some("#001f3f"));
    assert_eq!(line.series[1].color.as_deref(), Some("#ff8800"));

    let pie = &app.charts(1).unwrap()[0];
    assert_eq!(pie.series[0].values, "Data.A1:Data.A2");
    assert_eq!(pie.series[0].point_colors, vec![Some("#39cccc".to_owned())]);
    // Unsaid, a pie gets a legend: it has slices to tell apart.
    assert_eq!(pie.legend, Some(grind_sheet::ChartLegend::End));
}

#[test]
fn a_chart_with_nothing_to_draw_says_so() {
    let message = error(r#"let s = sheet("S"); s.push([1]); s.chart(chart("bar")); s"#);
    assert!(message.contains("at least one .series"), "{message}");
    let message = error(r#"chart("donut")"#);
    assert!(message.contains("a pie or an area"), "{message}");
}

/// `check` compiles and never runs — what a language server may do with a script it merely has
/// open (`doc/init.md` §5). A script that would fail the moment it ran, or never finish, is
/// still one that *parses*, and only the parse is an editor's business.
#[test]
fn check_parses_and_never_runs() {
    use grind_build::check;
    // Each of these fails, or never returns, the moment it is run.
    for runs_badly in [
        "throw \"ran\";",
        "loop { }",
        "json(\"nowhere.json\")",
        "let s = sheet(\"A\"); s.push(1, 2, 3, 4); s",
    ] {
        assert_eq!(check(runs_badly, "<script>"), Ok(()), "{runs_badly}");
    }
    assert!(
        build(runs_badly_once(), "<script>").is_err(),
        "and it really does fail when run"
    );

    let error =
        check("let s = sheet(\"A\");\ns.push(row(1, 2)\n", "model.rhai").expect_err("unclosed");
    assert_eq!((error.line, error.column), (Some(3), Some(1)));
    assert_eq!(error.script, "model.rhai");
    assert!(
        !error.message.contains("(line"),
        "the position is said once: {}",
        error.message
    );
}

fn runs_badly_once() -> &'static str {
    "throw \"ran\";"
}

/// One cell's value, read as everything outside the core reads cells: a 1×1 viewport.
fn value_at(
    app: &grind_sheet::App,
    sheet: usize,
    pos: grind_sheet::Pos,
) -> grind_sheet::Result<grind_sheet::CellValue> {
    let view = app.get_viewport(sheet, pos.row..pos.row + 1, pos.col..pos.col + 1)?;
    Ok(view.get(pos.row, pos.col).cloned().unwrap_or_default())
}

/// A cell past the grid's last row or column is refused at the script's line, and an empty
/// row still advances; a `set` further down moves `push` below it.
#[test]
fn a_row_lands_on_the_grid_or_is_refused() {
    let wide = format!(
        "let s = sheet(\"S\");\nlet r = [];\nfor i in 0..{} {{ r.push(1); }}\ns.push(r);\ns",
        grind_sheet::MAX_COLS + 1
    );
    let message = error(&wide);
    assert!(
        message.contains("row 1 column 16385 is past the end of the sheet"),
        "{message}"
    );
    let message = error("let s = sheet(\"S\");\ns.set(\"A1048576\", 1);\ns.push([2]);\ns");
    assert!(
        message.contains("row 1048577 column 1 is past the end of the sheet"),
        "{message}"
    );

    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push(["first"]);
        s.push([]);
        s.set("B5", "set");
        s.push(["after"]);
        s
        "#,
    );
    assert_eq!(at(&app, "A1"), CellValue::Text("first".into()));
    assert_eq!(at(&app, "A2"), CellValue::Empty);
    assert_eq!(at(&app, "B5"), CellValue::Text("set".into()));
    assert_eq!(at(&app, "A6"), CellValue::Text("after".into()));
    assert_eq!(at(&app, "A5"), CellValue::Empty);
}

/// One script may decorate a million cells at a time, counted over the rectangle.
#[test]
fn a_decoration_is_bounded_by_the_cells_it_covers() {
    let app = spreadsheet(r#"let s = sheet("S"); s.push([1]); s.width("B2:E250001", "2cm"); s"#);
    assert_eq!(app.col_widths(0).unwrap().len(), 4);
    let message = error(r#"let s = sheet("S"); s.push([1]); s.width("B2:E250002", "2cm"); s"#);
    assert!(
        message.contains("B2:E250002: 1000004 cells is more than one script may decorate"),
        "{message}"
    );
}

/// Each styled cell gets its own style, however the cells next to it are styled.
#[test]
fn styles_land_on_the_cells_they_name_and_no_others() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push([1, 2, 3]);
        s.push([4, 5, 6]);
        s.style("A1", style().bold());
        s.style("C1", style().bold());
        s.style("B2", style().bold());
        s.style("C2", style().italic());
        s
        "#,
    );
    let style = |row, col| app.style_at(0, Pos::new(row, col)).unwrap();
    assert_eq!(style(0, 0).unwrap().font_weight.as_deref(), Some("bold"));
    assert_eq!(style(0, 1), None);
    assert_eq!(style(0, 2).unwrap().font_weight.as_deref(), Some("bold"));
    assert_eq!(style(1, 0), None);
    assert_eq!(style(1, 1).unwrap().font_weight.as_deref(), Some("bold"));
    let italic = style(1, 2).unwrap();
    assert_eq!(italic.font_style.as_deref(), Some("italic"));
    assert_eq!(italic.font_weight, None);

    // A diagonal is two cells, not a run along the first one's row.
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push([1, 2]);
        s.push([3, 4]);
        s.style("A1", style().bold());
        s.style("B2", style().bold());
        s
        "#,
    );
    assert_eq!(app.style_at(0, Pos::new(0, 1)).unwrap(), None);
    assert!(app.style_at(0, Pos::new(1, 1)).unwrap().is_some());
}

/// A currency with no symbol named is the euro, and a named one is kept.
#[test]
fn a_currency_is_the_euro_unless_another_is_named() {
    let app = spreadsheet(
        r#"
        let s = sheet("S");
        s.push(row([5]).format(format("currency")));
        s.push(row([5]).format(format("currency").symbol("$")));
        s
        "#,
    );
    let shown = |row| {
        let format = app
            .format_at(0, Pos::new(row, 0))
            .unwrap()
            .expect("a format");
        format.render(&CellValue::Number(5.0), 0)
    };
    assert!(shown(0).contains('€'), "{}", shown(0));
    assert!(shown(1).contains('$'), "{}", shown(1));
}

/// What the spreadsheet refuses is said in its own words.
#[test]
fn a_refusal_from_the_spreadsheet_says_why() {
    let message = error(
        r#"
        let d = spreadsheet();
        d.push(sheet("Same"));
        d.push(sheet("Same"));
        d
        "#,
    );
    assert!(message.contains("Same"), "{message}");
}
