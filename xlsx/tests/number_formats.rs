// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A workbook of number-format cases written by openpyxl (`data/number-formats.xlsx`): each row
//! has a value under a format in C, and in F and G the text it should show in an English and in
//! a German locale. Imported, column C is held to F with no locale stated and to G in `de-DE`.

use grind_sheet::App;

/// The cases that show otherwise, and why. Checked both ways: one that starts to match is taken
/// off this list.
const KNOWN: &[(&str, &str)] = &[
    // `#.##0,00` is an English-syntax code, as every .xlsx code is: a decimal point, then a
    // thousands comma among the decimals. The expected texts read it as a German code.
    ("TC-02", "en de"),
    // `0.00E+00`: a scientific format has no `Part` yet, so the value shows as a plain number.
    ("TC-16", "en de"),
    // The case asks for English in one cell; a document has one locale, and here it is German.
    ("TC-18", "de"),
];

fn shown(locale: Option<&str>) -> Vec<(String, String, String, String)> {
    let bytes = std::fs::read(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/data/number-formats.xlsx"
    ))
    .expect("the workbook");
    let (document, _) = grind_xlsx::import_bytes(&bytes).expect("it imports");
    let app = App::new();
    app.open_document(document).expect("it opens");
    app.set_locale(locale.and_then(grind_sheet::locale::Locale::parse))
        .expect("a locale");
    let view = app.get_viewport(0, 1..19, 0..7).expect("a viewport");
    let text = |row: u32, col: u32| view.text(row, col).unwrap_or_default().to_owned();
    (1..19)
        .map(|row| (text(row, 0), text(row, 2), text(row, 5), text(row, 6)))
        .collect()
}

fn misses(
    locale: Option<&str>,
    expected: impl Fn(&(String, String, String, String)) -> &String,
) -> Vec<String> {
    shown(locale)
        .iter()
        .filter(|case| case.1 != *expected(case))
        .map(|case| {
            format!(
                "{}: shows {:?}, expected {:?}",
                case.0,
                case.1,
                expected(case)
            )
        })
        .collect()
}

fn known(run: &str) -> Vec<&'static str> {
    KNOWN
        .iter()
        .filter(|(_, runs)| runs.split(' ').any(|r| r == run))
        .map(|(id, _)| *id)
        .collect()
}

#[test]
fn every_case_shows_its_english_text_with_no_locale_stated() {
    let misses = misses(None, |case| &case.2);
    let ids: Vec<&str> = misses.iter().filter_map(|m| m.split(':').next()).collect();
    assert_eq!(ids, known("en"), "{misses:#?}");
}

#[test]
fn every_case_shows_its_german_text_in_a_german_document() {
    let misses = misses(Some("de-DE"), |case| &case.3);
    let ids: Vec<&str> = misses.iter().filter_map(|m| m.split(':').next()).collect();
    assert_eq!(ids, known("de"), "{misses:#?}");
}

#[test]
fn the_text_cases_stay_text() {
    for (id, shown, en, _) in shown(Some("de-DE")) {
        if ["TC-07", "TC-08", "TC-09", "TC-10", "TC-11", "TC-12"].contains(&id.as_str()) {
            assert_eq!(shown, en, "{id}");
        }
    }
}
