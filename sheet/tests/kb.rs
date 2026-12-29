// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! R7's corpus — fourteen documents that are a *requirement*, so vendored and never skipped: a
//! requirement that skips is a preference. Two sets pulling in opposite directions:
//!
//! **`data/kb/`** — hand-written against the spec
//! (<https://github.com/fwilhe2/open-document-knowledge-base>, MIT), the sparse side: an
//! `office:version` of 1.3, a table with no `table:table-column`, formulas with no cached value, a
//! self-closed `<table:table-cell/>`.
//!
//! **`data/samples/`** — LibreOffice's output, normalised by `odslint-clean`
//! (<https://github.com/fwilhe2/office-in-git>), the dense side: three-sheet workbooks, 137
//! formulas in one table, charts, a pivot table, `calcext:` icon sets, named expressions, and
//! hundreds of elements and attributes the model does not hold. Six of eight upstream samples: the
//! other two add no element or attribute the six lack.
//!
//! Three normative checks:
//!
//! * every one **reads** (R5) and survives write → read with values, formulas and names intact;
//! * everything grind **writes** validates against the ODF 1.4 RELAX NG schema (R2);
//! * what it writes stays **small** (R3) — `a_written_document_carries_no_boilerplate`.
//!
//! A *regenerated* save loses what the model does not hold — a pivot table, say — which splicing
//! exists to avoid; `the_samples_measure_what_regenerating_still_loses` prints the size rather
//! than pretending. `jing` on `PATH` is the one thing that can skip.

use std::path::{Path, PathBuf};
use std::process::Command;

use grind_sheet::{Document, Form, Pos};

/// The old positional vocabulary, as the [`grind_sheet::ChartSpec`] `add_chart` and `edit_chart`
/// take now — so a test says what its chart is in one line.
fn spec(
    kind: grind_sheet::ChartKind,
    categories: Option<&str>,
    series: &[(&str, Option<&str>)],
    x_axis: grind_sheet::ChartAxis,
    y_axis: grind_sheet::ChartAxis,
) -> grind_sheet::ChartSpec {
    grind_sheet::ChartSpec {
        categories: categories.map(str::to_owned),
        series: series
            .iter()
            .map(|(values, label)| ((*values).to_owned(), label.map(str::to_owned)))
            .collect(),
        x_axis,
        y_axis,
        ..grind_sheet::ChartSpec::new(kind)
    }
}

/// The hand-written half of R7. Listed rather than globbed: the requirement is these eight,
/// so a file going missing must fail rather than quietly shrink the run.
const KB: [&str; 8] = [
    "filter.fods",
    "fizzbuzz.fods",
    "formula.fods",
    "minimal.fods",
    "minimal-libreoffice.fods",
    "minimal-libreoffice-cleanup.fods",
    "minimal-with-styles.fods",
    "named-range.fods",
];

/// The LibreOffice-authored half. Spaces in the names are upstream's and kept, so provenance
/// stays checkable against the sample repository.
const SAMPLES: [&str; 6] = [
    "Quarterly Sales Report.fods",
    "Sales Dashboard.fods",
    "conditional-formatting.fods",
    "custom-colors.fods",
    "spreadsheet.fods",
    "table.fods",
];

/// Every R7 document, as (directory, file name).
fn required() -> impl Iterator<Item = (&'static str, &'static str)> {
    KB.iter()
        .map(|n| ("kb", *n))
        .chain(SAMPLES.iter().map(|n| ("samples", *n)))
}

fn data(dir: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(dir)
        .join(name)
}

/// Everything about a document that a round trip must not change, as one comparable value.
///
/// Deliberately coarser than loop C's cell-by-cell `differences`: formats and styles are
/// loop C's job against LibreOffice, and what R7 is here to pin is that a document does not
/// lose its *contents* on the way through.
fn digest(doc: &Document) -> Vec<String> {
    let mut out = vec![format!("names {:?}", doc.names)];
    for sheet in &doc.sheets {
        out.push(format!("sheet {:?}", sheet.name));
        for row in 0..sheet.used_rows() {
            for col in 0..sheet.used_cols() {
                let pos = Pos::new(row, col);
                let (value, formula) = (sheet.get(pos), sheet.formula(pos));
                if !matches!(value, grind_sheet::CellValue::Empty) || formula.is_some() {
                    out.push(format!(
                        "r{row}c{col} {value:?} {formula:?} {:?}",
                        sheet.kind(pos)
                    ));
                }
            }
        }
    }
    out
}

/// A document read from a file, with the bytes it came from deliberately forgotten.
///
/// R6's splicing writer (`odf::source`) returns a document's own file back when nothing has
/// been edited, which is the right answer and makes a write→read test tautological. Dropping
/// `source` is how a test asks for the *regenerating* writer, and it is the path every
/// document built in memory takes anyway.
fn regenerating(dir: &str, name: &str) -> Document {
    let mut doc =
        grind_sheet::read_file(&data(dir, name)).unwrap_or_else(|e| panic!("{name}: {e}"));
    doc.source = None;
    doc
}

#[test]
fn every_required_document_reads_and_round_trips() {
    for (dir, name) in required() {
        let path = data(dir, name);
        let doc = regenerating(dir, name);
        assert_eq!(
            digest(&grind_sheet::read_file(&path).unwrap()),
            digest(&doc),
            "{name}: forgetting the source changed the document"
        );

        // Both forms, because the requirement is about ODF and not about flat XML. A
        // package is the same content model in a zip (§7.3).
        for form in [Form::Flat, Form::Package] {
            let bytes = grind_sheet::write_bytes(&doc, form)
                .unwrap_or_else(|e| panic!("{name} as {form:?}: {e}"));
            let back = grind_sheet::read_bytes(name, &bytes)
                .unwrap_or_else(|e| panic!("{name} as {form:?}, reading back: {e}"));
            assert_eq!(
                digest(&doc),
                digest(&back),
                "{name} as {form:?}: contents changed on the way through"
            );
        }
    }
}

/// `fizzbuzz.fods` is eighteen formulas and not one cached value, which is legal and which
/// LibreOffice renders blank until it recalculates. Pinned separately because it is the one
/// file whose *point* is that reading it correctly produces an empty grid.
///
/// It is also the reason `ROW` exists here at all: the formula is
/// `IF(MOD(ROW();15)=0;"fizzbuzz";…)`, §2.3.2 E) admits `ROWS` and `COLUMNS` and not the
/// singulars, and this file recalculating to eighteen `#NAME?` was the evidence that moved
/// `ROW` and `COLUMN` in (`doc/small-group.md`, *Beyond the Small Group*). So the assertion
/// is fizzbuzz itself — a scope decision that does not produce the right answer was not
/// worth making.
#[test]
fn a_document_of_formulas_with_no_cached_values_recalculates() {
    let app = grind_sheet::App::new();
    app.open_file(&data("kb", "fizzbuzz.fods")).unwrap();
    assert_eq!(app.formula_count(0).unwrap(), 18);
    // **Eighteen rows, and not one value in them.** The used extent covers formulas too:
    // `odf::write` emits the rectangle the extent describes, so an extent counting only values
    // wrote this document with no rows at all — and `digest`, walking the same extent, compared
    // nothing with nothing. This assertion is the one that catches it.
    assert_eq!(
        app.used_extent(0).unwrap(),
        (18, 1),
        "a formula is content even with no cached value to show for it"
    );

    // The regenerating writer, which is the path that lost them. R6's splice hands a document
    // its own bytes back when nothing has changed, so a `.fods` to `.fods` conversion was never
    // going to show this — the form has to change for the writer to actually run.
    let package = grind_sheet::write_bytes(
        &regenerating("kb", "fizzbuzz.fods"),
        grind_sheet::Form::Package,
    )
    .expect("writes");
    let back = grind_sheet::read_bytes("fizzbuzz.ods", &package).expect("reads back");
    assert_eq!(
        back.sheet(0).map(|s| s.formulas().count()),
        Some(18),
        "eighteen formulas out, eighteen back"
    );

    app.recalc().unwrap();
    assert_eq!(app.used_extent(0).unwrap(), (18, 1));
    let played: Vec<String> = (0..18)
        .map(|row| match value_at(&app, 0, Pos::new(row, 0)).unwrap() {
            grind_sheet::CellValue::Text(t) => t,
            grind_sheet::CellValue::Number(n) => format!("{n}"),
            other => panic!("row {} is {other:?}", row + 1),
        })
        .collect();
    let want = [
        "1", "2", "fizz", "4", "buzz", "fizz", "7", "8", "fizz", "buzz", "11", "fizz", "13", "14",
        "fizzbuzz", "16", "17", "fizz",
    ];
    assert_eq!(played, want);
}

// --- schema validity ---------------------------------------------------------------------

/// `jing -i` rather than `xmllint --relaxng`: the ODF schema uses RELAX NG constructs
/// xmllint does not implement, and `-i` turns off the ID/IDREF checking that makes jing
/// reject the schema itself over `draw:control` (an ODF quirk, not ours).
fn jing(path: &Path) -> Option<Result<(), String>> {
    let schema = Path::new(env!("CARGO_MANIFEST_DIR")).join("../doc/OpenDocument-v1.4-schema.rng");
    let out = Command::new("jing")
        .arg("-i")
        .arg(schema)
        .arg(path)
        .output()
        .ok()?;
    Some(if out.status.success() {
        Ok(())
    } else {
        Err(String::from_utf8_lossy(&out.stdout).into_owned())
    })
}

/// `flat` without the one element a document with data bars has outside the schema (R4's second item,
/// `doc/plan.md`): everything else in it is held to the schema.
fn without_bars(flat: &str) -> String {
    let (open, close) = (
        "<calcext:conditional-formats>",
        "</calcext:conditional-formats>",
    );
    let mut out = String::new();
    let mut rest = flat;
    while let Some((before, after)) = rest.split_once(open) {
        out.push_str(before);
        rest = after.split_once(close).unwrap().1;
    }
    assert_ne!(rest, flat, "a document with data bars writes them");
    out + rest
}

#[test]
fn everything_we_write_is_valid_odf() {
    let dir = std::env::temp_dir().join(format!("sheet-kb-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();

    let mut failures = Vec::new();
    for (from, name) in required() {
        let doc = regenerating(from, name);
        let path = dir.join(name);
        grind_sheet::write_file(&doc, &path, grind_sheet::Form::Flat).unwrap();
        if doc.sheets.iter().any(|sheet| !sheet.bars().is_empty()) {
            let written = std::fs::read_to_string(&path).unwrap();
            std::fs::write(&path, without_bars(&written)).unwrap();
        }

        match jing(&path) {
            None => {
                eprintln!("skipping: no `jing` on PATH; schema validity unchecked");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
            Some(Ok(())) => {}
            Some(Err(report)) => failures.push(format!("{name}:\n{report}")),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);

    assert!(
        failures.is_empty(),
        "documents we wrote are not valid ODF 1.4:\n{}",
        failures.join("\n")
    );
}

/// Charts, which no R7 document has: a bar with a series and a bar coloured by hand, a line,
/// and a pie — flat, and as a package whose charts are sub-documents of their
/// own (`doc/chart-format.md`), each of which must validate as the document it is.
#[test]
fn every_chart_we_write_is_valid_odf() {
    use grind_sheet::{App, ChartAxis, ChartKind, Pos};
    let app = App::new();
    for (row, (name, a, b)) in [("Jan", 10.0, 4.0), ("Feb", 20.0, 6.0)].iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 0), *name).unwrap();
        app.set_cell(0, Pos::new(row as u32, 1), *a).unwrap();
        app.set_cell(0, Pos::new(row as u32, 2), *b).unwrap();
    }
    let axis = ChartAxis {
        label: Some("Amount".into()),
        gridlines: true,
        scale: grind_sheet::ChartScale {
            min: Some(-1.5),
            max: Some(1e3),
            log: true,
        },
        ..ChartAxis::default()
    };
    for kind in [ChartKind::Bar, ChartKind::Line, ChartKind::Pie] {
        app.add_chart(
            0,
            &spec(
                kind,
                Some("A1:A2"),
                &[("B1:B2", Some("B1")), ("C1:C2", None)],
                axis.clone(),
                axis.clone(),
            ),
            "1cm",
            "1cm",
            "8cm",
            "6cm",
        )
        .unwrap();
    }
    let mut series = app.charts(0).unwrap()[0].series.clone();
    series[0].color = Some("#112233".into());
    series[1].point_colors = vec![None, Some("#445566".into())];
    app.set_chart_style(0, 0, axis.clone(), axis, series)
        .unwrap();

    let dir = std::env::temp_dir().join(format!("sheet-kb-charts-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut parts = vec![(
        "charts.fods".to_owned(),
        app.save_bytes(Form::Flat).unwrap(),
    )];
    let package = app.save_bytes(Form::Package).unwrap();
    for name in [
        "content.xml",
        "Object 1/content.xml",
        "Object 2/content.xml",
        "Object 3/content.xml",
    ] {
        let bytes = grind_sheet::odf::package::part(&package, name)
            .unwrap_or_else(|| panic!("the package has no {name}"));
        parts.push((name.replace('/', "-"), bytes));
    }
    let mut failures = Vec::new();
    for (name, bytes) in parts {
        let path = dir.join(&name);
        std::fs::write(&path, bytes).unwrap();
        match jing(&path) {
            None => {
                eprintln!("skipping: no `jing` on PATH; schema validity unchecked");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
            Some(Ok(())) => {}
            Some(Err(report)) => failures.push(format!("{name}:\n{report}")),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        failures.is_empty(),
        "charts we wrote are not valid ODF 1.4:\n{}",
        failures.join("\n")
    );
}

/// A document's own locale, which lives in `office:styles` — in the flat file, and in a package's
/// `styles.xml` (the part `office:styles` belongs in, since `content.xml`'s root does not allow
/// it). Each part must validate as the document it is.
#[test]
fn a_document_locale_is_valid_odf_in_both_forms() {
    use grind_sheet::{App, Pos, locale::Locale};
    let app = App::new();
    app.set_cell(0, Pos::new(0, 0), 1234.5).unwrap();
    app.set_locale(Locale::parse("de-DE")).unwrap();
    let dir = std::env::temp_dir().join(format!("sheet-kb-locale-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let package = app.save_bytes(Form::Package).unwrap();
    let mut parts = vec![(
        "locale.fods".to_owned(),
        app.save_bytes(Form::Flat).unwrap(),
    )];
    for name in ["content.xml", "styles.xml"] {
        let bytes = grind_sheet::odf::package::part(&package, name)
            .unwrap_or_else(|| panic!("the package has no {name}"));
        parts.push((name.to_owned(), bytes));
    }
    let manifest = String::from_utf8(
        grind_sheet::odf::package::part(&package, "META-INF/manifest.xml").unwrap(),
    )
    .unwrap();
    assert!(manifest.contains("manifest:full-path=\"styles.xml\""));
    let mut failures = Vec::new();
    for (name, bytes) in parts {
        let path = dir.join(&name);
        std::fs::write(&path, bytes).unwrap();
        match jing(&path) {
            None => {
                eprintln!("skipping: no `jing` on PATH; schema validity unchecked");
                let _ = std::fs::remove_dir_all(&dir);
                return;
            }
            Some(Ok(())) => {}
            Some(Err(report)) => failures.push(format!("{name}:\n{report}")),
        }
    }
    let _ = std::fs::remove_dir_all(&dir);
    assert!(
        failures.is_empty(),
        "not valid ODF 1.4:\n{}",
        failures.join("\n")
    );
}

// --- R3 and R6, which are the same measurement read two ways -----------------------------

/// R3: a document carries only the boilerplate it uses.
///
/// The number that makes this concrete is the *preamble* — everything before the first
/// `<table:table-cell`. LibreOffice's own `minimal-libreoffice.fods` spends 200-odd lines
/// on namespace declarations, `office:meta`, `office:settings` and a style catalogue before
/// the first cell; a document with no styles must spend almost none, and one with styles
/// must spend only what its styles need. A ceiling rather than an exact count, because the
/// point is the order of magnitude and an exact count would fail on every legitimate edit.
#[test]
fn a_written_document_carries_no_boilerplate() {
    for (dir, name, ceiling) in [
        // Twelve cells, no styles — but a date, a time, a currency and a percentage, so the
        // preamble is the four pooled number styles those need and nothing else. 13 today.
        ("kb", "minimal.fods", 20),
        // LibreOffice's own 482 lines, written back: three cells and no formats, so the
        // preamble is the root element, the document's German locale on one line of
        // `office:styles`, and the two elements above the first table. 8 today.
        ("kb", "minimal-libreoffice.fods", 12),
        // Styled, so the preamble is the pooled automatic styles and number formats —
        // proportional to the distinct formats used, never to the size of the file. 24 today
        // for both, though `table.fods` is three times the cells.
        ("kb", "minimal-with-styles.fods", 40),
        ("samples", "table.fods", 40),
    ] {
        let doc = regenerating(dir, name);
        let xml = String::from_utf8(grind_sheet::write_bytes(&doc, Form::Flat).unwrap()).unwrap();
        let preamble = xml
            .split_once("<table:table-cell")
            .unwrap_or_else(|| panic!("{name}: wrote no cells"))
            .0
            .lines()
            .count();
        assert!(
            preamble <= ceiling,
            "{name}: {preamble} lines before the first cell, ceiling is {ceiling}"
        );
    }
}

/// What the *regenerating* writer still drops, printed rather than asserted.
///
/// These six are LibreOffice's output: charts, a pivot table, conditional formatting,
/// `office:settings`, a font catalogue. Regenerating from the model loses all of it, and
/// that path is still what a document built in memory, or converted between forms, or edited
/// in a way splicing cannot express, takes. So the number stays on the record — R6 is
/// satisfied by *not going through here*, not by this shrinking.
///
/// It asserts only what must not regress: the output is smaller, never larger. A regenerated
/// document growing past LibreOffice's own would mean R3 broke.
#[test]
fn the_samples_measure_what_regenerating_still_loses() {
    eprintln!("what regenerating from the model drops (the path R6 avoids):");
    for name in SAMPLES {
        let before = std::fs::metadata(data("samples", name)).unwrap().len();
        let doc = regenerating("samples", name);
        let after = grind_sheet::write_bytes(&doc, Form::Flat).unwrap().len() as u64;
        eprintln!(
            "  {name:32} {before:>7} -> {after:>7} bytes  ({}% kept)",
            after * 100 / before
        );
        assert!(
            after < before,
            "{name}: regenerating grew the document, {before} -> {after}"
        );
    }
}

// --- R6: writing changes as little of the XML as it can ----------------------------------

/// Setting one number changes **one element**, in every R7 document that has a cell to set.
///
/// The requirement in its own words: editing one number must not produce the hundred-line
/// diff LibreOffice's own save does, and a flat file must stay easy to `git diff`. So the
/// assertion is a diff, counted in changed lines against the original file — and the ceiling
/// is low enough that regenerating (which changes every line of all fourteen) cannot pass by
/// accident.
///
/// The ceiling is on *lines*, not on elements, because that is what a reader of a diff sees
/// — but it is a **constant**, which is the property that matters: one element goes out
/// however large the document is. Removals get more headroom than additions because a file
/// is free to spell one cell across several lines (`Quarterly Sales Report` puts every
/// attribute on its own), while the replacement is always a single line. Regenerating
/// changes every line of all fourteen, so nothing here can pass by falling back.
#[test]
fn setting_one_number_changes_one_element() {
    for (dir, name) in required() {
        let before = std::fs::read_to_string(data(dir, name)).unwrap();
        let app = grind_sheet::App::new();
        app.open_file(&data(dir, name)).unwrap();

        // The first cell that holds a value. Not a fixed address: A1 is inside a repeated
        // *row* in `conditional-formatting.fods` and absent altogether from `fizzbuzz.fods`,
        // and both of those fall back by design. A cell with a value is one the file spelled.
        let at = first_value(&grind_sheet::read_file(&data(dir, name)).unwrap());
        app.set_cell(0, at, 42.0).unwrap();
        let after = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();

        let (removed, added) = changed_lines(&before, &after);
        assert!(
            removed <= 10 && added <= 2,
            "{name}: setting one cell changed {removed} lines and added {added}; \
             the document is {} lines",
            before.lines().count()
        );
        assert!(
            after.contains("office:value=\"42\""),
            "{name}: the new value is not in the output"
        );

        // And it still reads back as the document it now is.
        let back = grind_sheet::read_bytes(name, after.as_bytes()).unwrap();
        assert_eq!(
            back.sheet(0).unwrap().get(at),
            grind_sheet::CellValue::Number(42.0),
            "{name}: the spliced cell did not read back"
        );
    }
}

/// Writing into a `table:number-columns-repeated` run splits **that element** and no more.
///
/// The case R6 would otherwise be true only in name for: LibreOffice writes a row of empty
/// cells as one element, so if a repeated element could not be split, every "put a number in
/// an empty cell" — the ordinary edit — would regenerate the file. `custom-colors.fods` row
/// 3 is `<table:table-cell table:number-columns-repeated="5"/>` and nothing else, which
/// makes the before and after readable in one line each.
#[test]
fn a_value_written_into_a_repeated_run_splits_only_that_element() {
    let name = "custom-colors.fods";
    let before = std::fs::read_to_string(data("samples", name)).unwrap();
    assert!(
        before.contains("<table:table-cell table:number-columns-repeated=\"5\"/>"),
        "the fixture no longer has the run this test is about"
    );

    let app = grind_sheet::App::new();
    app.open_file(&data("samples", name)).unwrap();
    app.set_cell(0, Pos::new(2, 1), 99.0).unwrap(); // B3, the middle of a run of five
    let after = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();

    assert!(
        after.contains(
            "<table:table-cell/>\
             <table:table-cell office:value-type=\"float\" office:value=\"99\"/>\
             <table:table-cell table:number-columns-repeated=\"3\"/>"
        ),
        "the run did not split into before / cell / after"
    );
    let (removed, added) = changed_lines(&before, &after);
    assert_eq!((removed, added), (1, 1), "one line out, one line in");

    // The run re-forms when the value goes away again, so an edit and its undo leave the
    // document as it was rather than as five separate elements.
    app.undo();
    let undone = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(undone, before, "undo did not restore the file");
}

/// Saving a document nobody edited returns its bytes untouched — the limit case of R6, and
/// the one a `.fods` in version control cares about most: opening a file to look at it must
/// not show up as a commit.
#[test]
fn saving_an_unedited_document_changes_nothing_at_all() {
    for (dir, name) in required() {
        let before = std::fs::read(data(dir, name)).unwrap();
        let doc = grind_sheet::read_file(&data(dir, name)).unwrap();
        assert_eq!(
            grind_sheet::write_bytes(&doc, Form::Flat).unwrap(),
            before,
            "{name}: an untouched document did not come back byte for byte"
        );
    }
}

/// What a cell splice cannot express — a cell in a row the file does not spell, a number
/// format the file has no style for — is spliced **a row at a time** into the file's own table
/// instead: the rows nobody touched are their own bytes, LibreOffice's `calcext:` mirrors and
/// cached `text:p` included, and so is every part of the file outside the body. One edit is a
/// few lines of diff, never a rewrite.
#[test]
fn what_cannot_be_spliced_by_cell_is_spliced_by_row() {
    let path = data("kb", "minimal-libreoffice.fods");
    let before = std::fs::read_to_string(&path).unwrap();
    let doc = |edit: &dyn Fn(&grind_sheet::App)| {
        let app = grind_sheet::App::new();
        app.open_file(&path).unwrap();
        edit(&app);
        String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
    };
    let changed = |after: &str| {
        assert!(
            after.contains("office:settings") && after.contains("office:master-styles"),
            "a save dropped what the model does not own"
        );
        let old: std::collections::HashSet<&str> = before.lines().collect();
        let new: std::collections::HashSet<&str> = after.lines().collect();
        (old.difference(&new).count(), new.difference(&old).count())
    };
    let untouched_rows = before.matches("calcext:value-type").count();

    // A cell in a row the file does not spell at all: appended rows, nothing else moved.
    let after = doc(&|app| {
        app.set_cell(0, Pos::new(500, 0), 1.0).unwrap();
    });
    assert_eq!(after.matches("calcext:value-type").count(), untouched_rows);
    let (removed, added) = changed(&after);
    assert!(
        removed <= 1 && added <= 4,
        "{removed} out, {added} in:\n{after}"
    );

    // A number format, which needs a `style:style` the file does not contain: the one cell
    // and the one declaration.
    let after = doc(&|app| {
        app.set_format(
            0,
            Pos::new(0, 0),
            Pos::new(0, 0),
            Some(grind_sheet::numfmt::preset(
                grind_sheet::numfmt::Kind::Percentage,
                1,
                false,
                "",
            )),
        )
        .unwrap();
    });
    assert!(after.contains("number:percentage-style"));
    let (removed, added) = changed(&after);
    assert!(
        removed <= 3 && added <= 4,
        "{removed} out, {added} in:\n{after}"
    );

    // And the case that splices a single cell, for comparison.
    let after = doc(&|app| {
        app.set_cell(0, Pos::new(0, 0), 7.0).unwrap();
    });
    let (removed, added) = changed(&after);
    assert!(removed <= 3 && added <= 3, "{removed} out, {added} in");
}

/// The first cell of sheet 0 holding a value or a formula, in row-major order.
/// `fizzbuzz.fods` is why formulas count: it has eighteen and not one cached value.
fn first_value(doc: &Document) -> Pos {
    let sheet = doc.sheet(0).expect("a sheet");
    for row in 0..sheet.used_rows() {
        for col in 0..sheet.used_cols() {
            let pos = Pos::new(row, col);
            if !sheet.get(pos).is_empty() || sheet.formula(pos).is_some() {
                return pos;
            }
        }
    }
    // `used_rows` is the extent of *values*, so a document of formulas with no cached
    // values — `fizzbuzz.fods` — has none at all to walk.
    sheet.formulas().next().map(|(pos, _)| pos).expect("a cell")
}

/// Lines removed and added between two texts, by the shortest honest route: a line that
/// appears in both, the same number of times, did not change.
fn changed_lines(before: &str, after: &str) -> (usize, usize) {
    use std::collections::HashMap;
    let mut counts: HashMap<&str, i64> = HashMap::new();
    for line in before.lines() {
        *counts.entry(line).or_default() += 1;
    }
    for line in after.lines() {
        *counts.entry(line).or_default() -= 1;
    }
    (
        counts
            .values()
            .filter(|n| **n > 0)
            .map(|n| *n as usize)
            .sum(),
        counts
            .values()
            .filter(|n| **n < 0)
            .map(|n| -*n as usize)
            .sum(),
    )
}

/// `style::PALETTE` is held against a document, not against its own comment.
///
/// `custom-colors.fods` is the clrs.cc palette as LibreOffice wrote it, with each colour's
/// **name** in the cell it fills — so the table a shell offers by default can be checked
/// against a real `fo:background-color` rather than trusted. A colour that drifts here is a
/// document whose swatch labelled "navy" is not navy.
#[test]
fn the_default_palette_is_the_one_the_sample_document_uses() {
    let app = grind_sheet::App::new();
    app.open_file(&data("samples", "custom-colors.fods"))
        .unwrap();
    let (rows, cols) = app.used_extent(0).unwrap();

    let mut found = 0;
    for row in 0..rows {
        for col in 0..cols {
            let pos = Pos::new(row, col);
            let grind_sheet::CellValue::Text(label) = value_at(&app, 0, pos).unwrap() else {
                continue;
            };
            let Some(expected) = grind_sheet::style::palette(&label) else {
                continue; // the caption row, which names no colour
            };
            let background = app
                .style_at(0, pos)
                .unwrap()
                .and_then(|style| style.background);
            assert_eq!(
                background.as_deref(),
                Some(expected),
                "{label} at {pos:?} is not the palette's {expected}"
            );
            found += 1;
        }
    }
    assert_eq!(
        found,
        grind_sheet::style::PALETTE.len(),
        "the fixture stopped covering the whole palette"
    );
}

/// A cell's annotation stays whatever is typed there or beside it, a merge's covered half
/// included, though the model has none.
#[test]
fn an_annotation_is_kept() {
    let note = "<office:annotation><text:p>checked</text:p></office:annotation>";
    let annotated = format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet><table:table table:name="T"><table:table-column table:number-columns-repeated="3"/><table:table-row><table:table-cell office:value-type="float" office:value="1">{note}<text:p>1</text:p></table:table-cell><table:table-cell table:number-columns-spanned="2"/><table:covered-table-cell/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#
    );
    let saved_with = |col| {
        let app = grind_sheet::App::new();
        app.open_bytes("annotated.fods", annotated.as_bytes())
            .unwrap();
        app.set_cell(0, Pos::new(0, col), 42.0).unwrap();
        app.save_bytes(Form::Flat)
            .map(|saved| String::from_utf8(saved).unwrap())
    };
    for col in 0..3 {
        let saved = saved_with(col).unwrap();
        assert!(saved.contains(note) && saved.contains("office:value=\"42\""));
    }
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
