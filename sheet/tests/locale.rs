// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The document's own locale — `App::set_locale`, and everything it decides: how an unmarked
//! number is shown, how a typed one is read, and that the two agree (`doc/ods-format.md` §5.2,
//! "The document's own language").

use grind_sheet::locale::Locale;
use grind_sheet::numfmt::{self, Kind};
use grind_sheet::{App, CellValue, Form, Pos, RecalcMode};
use std::assert_matches;

fn german() -> Option<Locale> {
    Locale::parse("de-DE")
}

fn shown(app: &App, pos: Pos) -> String {
    app.get_viewport(0, pos.row..pos.row + 1, pos.col..pos.col + 1)
        .unwrap()
        .text(pos.row, pos.col)
        .unwrap_or_default()
        .to_owned()
}

fn value(app: &App, pos: Pos) -> CellValue {
    app.get_viewport(0, pos.row..pos.row + 1, pos.col..pos.col + 1)
        .unwrap()
        .get(pos.row, pos.col)
        .cloned()
        .unwrap_or(CellValue::Empty)
}

fn enter(app: &App, pos: Pos, text: &str) {
    app.enter(0, pos, text, RecalcMode::No).unwrap();
}

/// A number with no format, and one whose format names no locale, are spelled the document's
/// way; a format that names its own keeps it.
#[test]
fn a_document_locale_spells_every_unmarked_number() {
    let app = App::new();
    let (a1, a2, a3) = (Pos::new(0, 0), Pos::new(1, 0), Pos::new(2, 0));
    for pos in [a1, a2, a3] {
        app.set_cell(0, pos, 1234.5).unwrap();
    }
    let unmarked = numfmt::preset(Kind::Number, 2, true, numfmt::DEFAULT_CURRENCY);
    app.set_format(0, a2, a2, Some(unmarked.clone())).unwrap();
    app.set_format(0, a3, a3, Some(unmarked.in_locale(Locale::parse("en-US"))))
        .unwrap();
    assert_eq!(
        (shown(&app, a1), shown(&app, a2), shown(&app, a3)),
        ("1234.5".into(), "1,234.50".into(), "1,234.50".into())
    );

    app.set_locale(german()).unwrap();
    assert_eq!(app.locale(), german());
    assert_eq!(
        (shown(&app, a1), shown(&app, a2), shown(&app, a3)),
        ("1234,5".into(), "1.234,50".into(), "1,234.50".into()),
        "the plain number and the unmarked format speak German; the marked one keeps its own"
    );
    assert_eq!(app.display_number(-0.25), "-0,25");

    // One step back, and every number is spelled as it was.
    assert!(app.undo());
    assert_eq!(app.locale(), None);
    assert_eq!(shown(&app, a1), "1234.5");
}

/// Typing in a German document reads German first, and the other spelling where German cannot
/// be meant (`sheet/src/reading.rs`).
#[test]
fn a_typed_number_is_read_the_documents_way() {
    let app = App::new();
    app.set_locale(german()).unwrap();
    let at = Pos::new(0, 0);
    for (typed, want) in [
        ("1,5", CellValue::Number(1.5)),
        ("1.234,5", CellValue::Number(1234.5)),
        ("-0,25", CellValue::Number(-0.25)),
        ("1e3", CellValue::Number(1000.0)),
        ("007", CellValue::Number(7.0)),
        // `.` groups thousands here, and `1.5` is not a group of three — so it can only be
        // the other spelling's one and a half.
        ("1.5", CellValue::Number(1.5)),
        ("1,234.5", CellValue::Number(1234.5)),
        // One separator and three digits: the document's way, a thousand.
        ("1.234", CellValue::Number(1234.0)),
        ("1,2,3", CellValue::Text("1,2,3".into())),
        ("17.10.2026", CellValue::Number(46312.0)),
        ("17.10.26", CellValue::Text("17.10.26".into())),
        ("'1.5", CellValue::Text("1.5".into())),
    ] {
        enter(&app, at, typed);
        assert_eq!(value(&app, at), want, "{typed:?}");
    }
    // A document with no locale spells numbers the ISO way, and reads the comma the same way.
    let plain = App::new();
    enter(&plain, at, "1,5");
    assert_eq!(value(&plain, at), CellValue::Number(1.5));
    enter(&plain, at, "1.5");
    assert_eq!(value(&plain, at), CellValue::Number(1.5));
}

/// An entry read the other way, or read one way where it could have meant a thousand times
/// more, says so; one read the document's own way says nothing.
#[test]
fn an_unexpected_reading_comes_back_with_its_sentence() {
    let app = App::new();
    app.set_locale(german()).unwrap();
    let at = Pos::new(0, 0);
    let entered = |typed: &str| {
        app.enter(0, at, typed, grind_sheet::RecalcMode::Document)
            .unwrap()
    };
    assert_eq!(entered("1,5").reading, None);
    assert_eq!(entered("'1.5").reading, None);
    let other = entered("1.5");
    assert_eq!(other.readings, 1);
    assert_eq!(
        other.reading.unwrap().sentence(app.locale().as_ref()),
        "Read 1.5 as 1,5: this document writes decimals with a comma. Type '1.5 to keep it as \
         text."
    );
    assert!(entered("1.234").reading.is_some());
    // A paste counts every cell read that way, and keeps the first.
    let rows = vec![vec!["1.5".to_owned(), "2,5".to_owned(), "3.25".to_owned()]];
    let pasted = app
        .enter_range(0, at, &rows, grind_sheet::RecalcMode::Document)
        .unwrap();
    assert_eq!(pasted.readings, 2);
    assert_matches!(
        pasted.reading,
        Some(grind_sheet::Reading::Other { ref typed, .. }) if typed == "1.5"
    );
}

/// What the formula bar puts in front of somebody is what typing it back reads as the same
/// number — in every locale, including none.
#[test]
fn what_the_formula_bar_shows_types_back_as_the_same_number() {
    let at = Pos::new(0, 0);
    for locale in [
        None,
        Locale::parse("en-US"),
        german(),
        Locale::parse("fr-FR"),
    ] {
        let app = App::new();
        app.set_locale(locale.clone()).unwrap();
        for n in [
            0.0,
            1.5,
            -1234.5,
            0.1,
            1e20,
            1.25e-7,
            123_456_789.0,
            -0.000_5,
        ] {
            app.set_cell(0, at, n).unwrap();
            let text = app.input_text(0, at).unwrap();
            enter(&app, at, &text);
            assert_eq!(
                value(&app, at),
                CellValue::Number(n),
                "{locale:?}: {n} shown as {text:?}"
            );
        }
    }
}

/// A text that would read as a number in *this* document is quoted when it is put back in
/// front of somebody, so editing it and pressing Enter keeps it text.
#[test]
fn a_text_that_looks_like_a_german_number_is_quoted_for_editing() {
    let app = App::new();
    app.set_locale(german()).unwrap();
    let at = Pos::new(0, 0);
    app.set_cell(0, at, "1,5").unwrap();
    assert_eq!(app.input_text(0, at).unwrap(), "'1,5");
    app.set_cell(0, at, "1.5").unwrap();
    assert_eq!(
        app.input_text(0, at).unwrap(),
        "'1.5",
        "typed back it would be read as one and a half"
    );
    app.set_cell(0, at, "1.2.3").unwrap();
    assert_eq!(
        app.input_text(0, at).unwrap(),
        "1.2.3",
        "a number in neither spelling, so no quote"
    );
}

/// The locale survives a save in both forms, and a document without one writes nothing for it.
#[test]
fn a_document_locale_survives_a_save_and_none_is_written_as_nothing() {
    let app = App::new();
    app.set_cell(0, Pos::new(0, 0), 1234.5).unwrap();
    let flat = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(!flat.contains("office:styles"), "R3: no locale, no element");

    app.set_locale(german()).unwrap();
    for form in [Form::Flat, Form::Package] {
        let bytes = app.save_bytes(form).unwrap();
        let back = App::new();
        back.open_bytes("test", &bytes).unwrap();
        assert_eq!(back.locale(), german(), "{form:?}");
        assert_eq!(shown(&back, Pos::new(0, 0)), "1234,5", "{form:?}");
    }
    let flat = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(flat.contains(
        "<style:default-style style:family=\"table-cell\"><style:text-properties \
         fo:language=\"de\" fo:country=\"DE\"/></style:default-style>"
    ));
    // A language with no country is a locale too, and writes no empty country.
    app.set_locale(Locale::parse("de")).unwrap();
    let flat = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(flat.contains("fo:language=\"de\"/>"));
}

/// A CSV is read by its own separators, whatever the document's — an English file imported into
/// a German document is still numbers.
#[test]
fn a_csv_is_read_by_its_own_separators_whatever_the_documents_are() {
    let app = App::new();
    app.set_locale(german()).unwrap();
    let options = grind_sheet::csv::Import::sniffed("price\n1234.5\n");
    app.import_csv(
        0,
        Pos::new(0, 0),
        "price\n1234.5\n",
        &options,
        RecalcMode::No,
    )
    .unwrap();
    assert_eq!(value(&app, Pos::new(1, 0)), CellValue::Number(1234.5));
    assert_eq!(shown(&app, Pos::new(1, 0)), "1234,5");
}

/// A filter keeps rows by what they show, and in a German document they show German — which is
/// also how a German LibreOffice saves the values a filter keeps.
#[test]
fn a_filter_keeps_rows_by_their_german_spelling() {
    let app = App::new();
    app.set_locale(german()).unwrap();
    app.set_cell(0, Pos::new(0, 0), "Price").unwrap();
    app.set_cell(0, Pos::new(1, 0), 1.5).unwrap();
    app.set_cell(0, Pos::new(2, 0), 2.5).unwrap();
    let mut filter = grind_sheet::Filter::new("f", Pos::new(0, 0), Pos::new(2, 0));
    filter.keep.insert(0, ["1,5".to_owned()].into());
    app.set_filter(0, Some(filter)).unwrap();
    assert_eq!(app.hidden_rows(0).unwrap(), vec![2]);
}

/// A format picker's sample: what a cell would show under a format nobody has set yet, in the
/// document's own spelling — and nothing changes.
#[test]
fn a_cell_shown_as_a_format_it_does_not_have_writes_nothing() {
    let app = App::new();
    app.set_locale(german()).unwrap();
    let at = Pos::new(0, 0);
    app.set_cell(0, at, 1234.5).unwrap();
    let euro = numfmt::preset(Kind::Currency, 2, true, "€");
    assert_eq!(app.shown_as(0, at, Some(&euro)).unwrap(), "1.234,50\u{a0}€");
    assert_eq!(app.shown_as(0, at, None).unwrap(), "1234,5");
    assert_eq!(
        app.format_at(0, at).unwrap(),
        None,
        "the cell keeps no format"
    );
    // The locale and the value are the only steps: nothing the samples did is one.
    assert!(app.undo() && app.undo());
    assert!(!app.can_undo());
}

/// What `typed` becomes in A1 of a document in `locale`, shown, and what is said of it.
fn typed_in(locale: Option<&str>, typed: &str) -> (App, String, Option<String>) {
    let app = App::new();
    if let Some(tag) = locale {
        app.set_locale(Locale::parse(tag)).unwrap();
    }
    let at = Pos::new(0, 0);
    let outcome = app.enter(0, at, typed, RecalcMode::Document).unwrap();
    let shown = app.value_text(0, at).unwrap();
    let note = outcome.note(app.locale().as_ref());
    (app, shown, note)
}

#[test]
fn a_date_typed_the_local_way_shows_as_iso() {
    for (locale, typed, shown, said) in [
        (Some("de-DE"), "30.12.2026", "2026-12-30", false),
        (Some("en-US"), "12/30/2026", "2026-12-30", false),
        (Some("en-US"), "30/12/2026", "2026-12-30", false),
        (Some("en-US"), "1/5/2026", "2026-01-05", true),
        (Some("en-GB"), "1/5/2026", "2026-05-01", true),
        (Some("de-DE"), "1/5/2026", "2026-05-01", true),
        (None, "1/5/2026", "2026-01-05", true),
        (Some("de-DE"), "1.5.2026", "2026-05-01", false),
        (None, "2026/12/30", "2026-12-30", false),
        (
            Some("de-DE"),
            "30.12.2026 14:05",
            "2026-12-30 14:05:00",
            false,
        ),
        (Some("de-DE"), "31.02.2026", "31.02.2026", false),
        (Some("de-DE"), "2026-02-30", "2026-02-30", false),
        (Some("de-DE"), "31/1", "31/1", false),
        (Some("de-DE"), "1.2.3", "1.2.3", false),
        (Some("de-DE"), "'30.12.2026", "30.12.2026", false),
        (Some("de-DE"), "30.12.26", "30.12.26", true),
    ] {
        let (app, now, note) = typed_in(locale, typed);
        assert_eq!(now, shown, "{typed} in {locale:?}");
        assert_eq!(note.is_some(), said, "{typed} in {locale:?}: {note:?}");
        // Opened for editing and left again, the cell keeps what it holds.
        let at = Pos::new(0, 0);
        let (held, input) = (value(&app, at), app.input_text(0, at).unwrap());
        app.enter(0, at, &input, RecalcMode::Document).unwrap();
        assert_eq!(value(&app, at), held, "{typed}, edited as {input}");
    }
    let (app, _, note) = typed_in(Some("en-US"), "1/5/2026");
    assert_eq!(
        note.as_deref(),
        Some(
            "Read 1/5/2026 as 2026-01-05: in this document the month comes first. For the other day, type 2026-05-01."
        )
    );
    // The date and its format are one step.
    assert!(app.undo());
    assert_eq!(app.value_text(0, Pos::new(0, 0)).unwrap(), "");
    assert!(!app.undo() || app.undo_name().is_none());
}

#[test]
fn an_entry_kept_as_text_can_be_made_what_it_may_have_been() {
    let at = Pos::new(0, 0);
    for (typed, label, shown) in [
        ("30.12.26", "Make It a Date", "2026-12-30"),
        (
            "12345678901234567890",
            "Make It a Number",
            "1.23456789012346E+19",
        ),
    ] {
        let (app, now, _) = typed_in(Some("en-US"), typed);
        assert_eq!(now, typed);
        assert_eq!(app.entry_offer().unwrap().label, label);
        app.take_entry_offer(RecalcMode::Document).unwrap().unwrap();
        assert_eq!(app.value_text(0, at).unwrap(), shown);
        assert!(app.entry_offer().is_none(), "it stands until it is taken");
        assert!(app.undo());
        assert_eq!(app.value_text(0, at).unwrap(), typed);
    }
    let (app, ..) = typed_in(None, "30.12.26");
    enter(&app, Pos::new(1, 0), "next");
    assert!(app.entry_offer().is_none(), "or until the next change");
    assert!(app.take_entry_offer(RecalcMode::Document).is_none());
}

#[test]
fn a_whole_number_keeps_every_digit_it_is_typed_with() {
    for (typed, text) in [
        ("9007199254740991", false),
        ("1234567890123456", false),
        ("-1234567890123456", false),
        ("9007199254740992", false),
        ("9007199254740993", true),
        ("12345678901234567890", true),
        ("-12345678901234567890", true),
        ("12345678901234567168", false),
        ("1E20", false),
        ("3.14159265358979323846", false),
        ("12345678901234567.5", false),
    ] {
        let (app, shown, note) = typed_in(Some("en-US"), typed);
        let held = value(&app, Pos::new(0, 0));
        assert_eq!(
            matches!(held, CellValue::Text(_)),
            text,
            "{typed}: {held:?}"
        );
        assert_eq!(note.is_some(), text, "{typed}");
        if text || !typed.contains(['E', '.']) && typed.len() <= 16 {
            let whole = typed != "9007199254740992";
            assert!(!whole || shown == typed, "{typed} shows as {shown}");
        }
    }
    let (_, shown, note) = typed_in(Some("de-DE"), "12.345.678.901.234.567.890");
    assert_eq!(shown, "12.345.678.901.234.567.890");
    assert!(note.unwrap().contains("stays text"));

    let app = App::new();
    let options = grind_sheet::csv::Import::sniffed("id\n12345678901234567890\n42\n");
    let csv = "id\n12345678901234567890\n42\n";
    let outcome = (app.import_csv(0, Pos::new(0, 0), csv, &options, RecalcMode::Document)).unwrap();
    assert_eq!(outcome.readings, 1);
    assert_eq!(
        value(&app, Pos::new(1, 0)),
        CellValue::Text("12345678901234567890".into())
    );
    assert_eq!(value(&app, Pos::new(2, 0)), CellValue::Number(42.0));
}

#[test]
fn pasted_dates_follow_the_one_order_their_column_allows() {
    let paste = |fields: &[&str]| {
        let app = App::new();
        app.set_locale(Locale::parse("en-US")).unwrap();
        let rows: Vec<Vec<String>> = fields.iter().map(|f| vec![(*f).to_owned()]).collect();
        let outcome = (app.enter_range(0, Pos::new(0, 0), &rows, RecalcMode::Document)).unwrap();
        let shown: Vec<String> = (0..fields.len() as u32)
            .map(|row| app.value_text(0, Pos::new(row, 0)).unwrap())
            .collect();
        (shown, outcome.readings)
    };
    let both = |a: &str, b: &str| vec![a.to_owned(), b.to_owned()];
    assert_eq!(
        paste(&["1/5/2026", "13/5/2026"]),
        (both("2026-05-01", "2026-05-13"), 0)
    );
    assert_eq!(
        paste(&["1/5/2026", "2/6/2026"]),
        (both("2026-01-05", "2026-02-06"), 2)
    );
    let (shown, said) = paste(&["1/5/2026", "13/5/2026", "5/13/2026"]);
    assert_eq!(shown, ["1/5/2026", "13/5/2026", "5/13/2026"]);
    assert_eq!(said, 3);
}
