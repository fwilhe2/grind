// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! The public API, exercised only from outside — which is also how we find out whether it
//! is usable from outside.

use std::assert_matches;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use grind_sheet::{App, CellValue, Entered, Observer, Pos, Recalc, RecalcMode};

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

fn p(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

#[test]
fn a_new_app_has_one_empty_sheet() {
    let app = App::new();
    assert_eq!(app.sheet_count(), 1);
    assert_eq!(app.sheet_name(0).unwrap(), "Sheet1");
    assert_eq!(app.used_extent(0).unwrap(), (0, 0));
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Empty);
    assert!(!app.can_undo());
    assert!(!app.can_redo());
}

#[test]
fn a_bad_sheet_index_is_an_error_not_a_panic() {
    let app = App::new();
    assert!(value_at(&app, 9, p(0, 0)).is_err());
    assert!(app.set_cell(9, p(0, 0), 1.0).is_err());
    assert!(app.get_viewport(9, 0..1, 0..1).is_err());
    assert!(app.sheet_name(9).is_err());
    assert!(app.used_extent(9).is_err());
    // A failed edit must not leave anything on the undo stack.
    assert!(!app.can_undo());
}

#[test]
fn viewport_reads_past_the_end_are_empty_not_errors() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();

    let v = app.get_viewport(0, 100..103, 50..52).unwrap();
    assert_eq!(v.rows, 100..103);
    assert_eq!(v.row(100).unwrap(), &[CellValue::Empty, CellValue::Empty]);
    assert_eq!(v.get(101, 51), Some(&CellValue::Empty));
}

#[test]
fn viewport_addresses_are_absolute_and_bounded() {
    let app = App::new();
    app.set_cell(0, p(5, 2), "x").unwrap();

    let v = app.get_viewport(0, 4..7, 1..4).unwrap();
    assert_eq!(v.get(5, 2), Some(&CellValue::Text("x".into())));
    assert_eq!(v.get(4, 1), Some(&CellValue::Empty));
    // Outside the requested rectangle: None, not a wrapped read.
    assert_eq!(v.get(0, 0), None);
    assert_eq!(v.get(7, 2), None);
    assert_eq!(v.get(5, 4), None);
    assert!(v.row(9).is_none());

    let rows: Vec<_> = (4..7).map(|r| v.row(r).unwrap().len()).collect();
    assert_eq!(rows, vec![3, 3, 3]);
}

#[test]
fn an_inverted_range_yields_an_empty_viewport() {
    let app = App::new();
    // Built from variables: a literal `10..3` is a clippy error, but a shell computing a
    // scroll offset can easily produce one at runtime, which is the case under test.
    let (start, end) = (10u32, 3u32);
    let v = app.get_viewport(0, start..end, 0..2).unwrap();
    assert_eq!(v.rows, 10..10);
    assert!(v.row(10).is_none());
}

#[test]
fn undo_and_redo_walk_the_history_both_ways() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_cell(0, p(0, 0), 2.0).unwrap();

    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(2.0));
    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(1.0));
    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Empty);

    assert!(!app.undo(), "nothing left to undo");
    assert!(!app.can_undo());

    assert!(app.redo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(1.0));
    assert!(app.redo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(2.0));
    assert!(!app.redo(), "nothing left to redo");
}

#[test]
fn a_new_edit_discards_the_redo_branch() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.undo();
    assert!(app.can_redo());

    app.set_cell(0, p(0, 0), 9.0).unwrap();
    assert!(
        !app.can_redo(),
        "editing after undo must drop the redo branch"
    );
}

/// The exit criterion from doc/plan.md: undo/redo round-trips an arbitrary action
/// sequence. Deterministic, so a failure is reproducible.
/// An undo or a redo names the cells it changed, so a shell can light them up; any other edit
/// clears it, so a flash never outlives the step it belongs to.
#[test]
fn undo_and_redo_say_where_they_landed() {
    let app = App::new();
    app.set_cell(0, p(2, 1), 1.0).unwrap();
    assert_eq!(app.touched(), None, "an edit is not an undo");

    assert!(app.undo());
    let landed = app.touched().expect("an undo lands somewhere");
    assert_eq!(
        (landed.sheet, landed.start, landed.end),
        (0, p(2, 1), p(2, 1))
    );
    assert!(app.redo());
    assert_eq!(app.touched(), Some(landed));

    app.insert_rows(0, 4, 2).unwrap();
    assert_eq!(app.touched(), None);
    assert!(app.undo());
    let rows = app.touched().unwrap();
    assert!(rows.contains(0, 5, 300) && !rows.contains(0, 6, 0) && !rows.contains(1, 4, 0));
}

/// The history names its next step as a menu says it after *Undo* or *Redo*, read off the entry
/// itself: what was done, and where.
#[test]
fn undo_and_redo_name_their_next_step() {
    let app = App::new();
    assert_eq!(app.undo_name(), None);
    app.set_cell(0, p(3, 1), 1.0).unwrap();
    assert_eq!(app.undo_name().as_deref(), Some("Typing in B4"));

    let style = grind_sheet::style::CellStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    app.set_style(0, p(0, 0), p(2, 2), Some(style)).unwrap();
    assert_eq!(app.undo_name().as_deref(), Some("Formatting of A1:C3"));

    app.insert_rows(0, 3, 3).unwrap();
    assert_eq!(app.undo_name().as_deref(), Some("Insert rows 4–6"));
    assert!(app.undo());
    assert_eq!(app.redo_name().as_deref(), Some("Insert rows 4–6"));
    assert_eq!(app.undo_name().as_deref(), Some("Formatting of A1:C3"));

    app.merge(0, p(0, 0), p(0, 1)).unwrap();
    // Its undo entry knows only the anchor: the merge is named where it starts.
    assert_eq!(app.undo_name().as_deref(), Some("Merge A1"));
    assert_eq!(app.redo_name(), None, "a new edit ends the redo history");
}

/// A destructive edit offers its undo once, until the next change; a quiet one offers nothing.
#[test]
fn a_destructive_edit_offers_its_undo() {
    let app = App::new();
    let said = || app.undo_offer().map(|offer| offer.said);
    for row in 0..3 {
        app.set_cell(0, p(row, 0), f64::from(3 - row)).unwrap();
    }
    assert_eq!(said(), None, "typing is not regretted");

    app.delete_rows(0, 3, 3).unwrap();
    assert_eq!(said().as_deref(), Some("Deleted rows 4–6"));
    app.set_cell(0, p(9, 9), 1.0).unwrap();
    assert_eq!(said(), None, "the next change ends it");

    let order = grind_sheet::SortOrder {
        header: Some(false),
        ..Default::default()
    };
    app.sort(0, p(0, 0), p(2, 0), &order).unwrap();
    let first = app.undo_offer().unwrap();
    assert_eq!(first.said, "Sorted A1:A3");
    assert!(app.undo());
    assert_eq!(said(), None, "an undo offers nothing");
    app.sort(0, p(0, 0), p(2, 0), &order).unwrap();
    let second = app.undo_offer().unwrap();
    assert_eq!(second.said, first.said);
    assert_ne!(second, first, "the same words, another offer");
}

#[test]
fn undo_redo_round_trips_an_arbitrary_sequence() {
    const STEPS: usize = 300;
    let app = App::new();

    let mut seed = 0x9E37_79B9_7F4A_7C15u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };

    // Snapshot after every edit, so we can check every intermediate state on the way back
    // rather than only the endpoints.
    let snapshot = |app: &App| -> Vec<CellValue> {
        let v = app.get_viewport(0, 0..8, 0..4).unwrap();
        (0..8)
            .flat_map(|r| v.row(r).unwrap().to_vec())
            .collect::<Vec<_>>()
    };

    let mut history = vec![snapshot(&app)];
    for _ in 0..STEPS {
        let pos = p((next() % 8) as u32, (next() % 4) as u32);
        let value = match next() % 4 {
            0 => CellValue::Empty,
            1 => CellValue::Number((next() % 50) as f64),
            2 => CellValue::Text(format!("s{}", next() % 5)),
            _ => CellValue::Bool(next() % 2 == 0),
        };
        app.set_cell(0, pos, value).unwrap();
        history.push(snapshot(&app));
    }

    // Undo all the way to the start, checking each state matches what it was.
    for want in history.iter().rev().skip(1) {
        assert!(app.undo());
        assert_eq!(&snapshot(&app), want, "state diverged while undoing");
    }
    assert!(!app.can_undo());
    assert_eq!(app.used_extent(0).unwrap(), (0, 0), "back to empty");

    // Redo all the way forward, checking the same states reappear in order.
    for want in history.iter().skip(1) {
        assert!(app.redo());
        assert_eq!(&snapshot(&app), want, "state diverged while redoing");
    }
    assert!(!app.can_redo());
}

#[test]
fn a_formula_carries_its_cached_value_and_undoes_as_one() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_cell(0, p(1, 0), 2.0).unwrap();
    app.set_formula(0, p(2, 0), "=SUM([.A1:.A2])").unwrap();

    // The value is computed on the way in — a formula stored without one renders blank in
    // LibreOffice (doc/ods-format.md §4).
    assert_eq!(value_at(&app, 0, p(2, 0)).unwrap(), CellValue::Number(3.0));
    assert_eq!(
        app.formula(0, p(2, 0)).unwrap().as_deref(),
        Some("=SUM([.A1:.A2])")
    );
    assert_eq!(app.formula_count(0).unwrap(), 1);

    assert!(app.undo());
    assert_eq!(
        app.formula(0, p(2, 0)).unwrap(),
        None,
        "formula and value undo together"
    );
    assert_eq!(value_at(&app, 0, p(2, 0)).unwrap(), CellValue::Empty);

    assert!(app.redo());
    assert_eq!(value_at(&app, 0, p(2, 0)).unwrap(), CellValue::Number(3.0));
}

#[test]
fn clearing_a_formula_keeps_the_value_it_computed() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 4.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]*2").unwrap();
    app.clear_formula(0, p(1, 0)).unwrap();

    assert_eq!(app.formula(0, p(1, 0)).unwrap(), None);
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(8.0));

    assert!(app.undo());
    assert_eq!(
        app.formula(0, p(1, 0)).unwrap().as_deref(),
        Some("=[.A1]*2")
    );
}

#[test]
fn recalc_is_one_undo_step_and_a_no_op_when_nothing_changed() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]+10").unwrap();
    app.set_formula(0, p(2, 0), "=[.A2]+100").unwrap();
    assert_eq!(
        value_at(&app, 0, p(2, 0)).unwrap(),
        CellValue::Number(111.0)
    );

    // Change the input the two formulas depend on, without touching them.
    app.set_cell(0, p(0, 0), 2.0).unwrap();
    assert_eq!(
        value_at(&app, 0, p(1, 0)).unwrap(),
        CellValue::Number(11.0),
        "stale until a recalculation"
    );

    assert_eq!(app.recalc().unwrap().changed, 2, "both dependents changed");
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(12.0));
    assert_eq!(
        value_at(&app, 0, p(2, 0)).unwrap(),
        CellValue::Number(112.0)
    );

    assert_eq!(app.recalc().unwrap().changed, 0, "already current");

    // One step back undoes the whole recalculation, not its last cell.
    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(11.0));
    assert_eq!(
        value_at(&app, 0, p(2, 0)).unwrap(),
        CellValue::Number(111.0)
    );
}

/// This engine implements a subset of OpenFormula, so recalculating a document that uses
/// anything outside it turns a good cached value into `#NAME?`. That is honest, and it is
/// also data loss — `spoiled` is what lets a shell say so instead of writing the file back
/// quietly. Found against a real document: `table.fods` uses `SUBTOTAL`, which has since been
/// implemented — `BESSELJ` (Tier 4, `doc/function-coverage.md`) stands in for it here.
#[test]
fn recalc_counts_the_values_it_spoiled() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 5.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]*2").unwrap();

    // A cached value from elsewhere, for a function grind does not have.
    let doc = app.save_bytes(grind_sheet::Form::Flat).unwrap();
    let app = App::new();
    app.open_bytes("book.fods", &doc).unwrap();
    app.set_formula(0, p(2, 0), "=BESSELJ([.A2];1)").unwrap();
    app.set_cell(0, p(2, 0), 169.625).unwrap();

    let recalc = app.recalc().unwrap();
    assert_eq!(recalc.changed, 1);
    assert_eq!(recalc.spoiled, 1, "a real value became an error");
    assert_eq!(
        value_at(&app, 0, p(2, 0)).unwrap(),
        CellValue::Text("#NAME?".into())
    );

    // One step back, because the whole recalculation is one action.
    assert!(app.undo());
    assert_eq!(
        value_at(&app, 0, p(2, 0)).unwrap(),
        CellValue::Number(169.625)
    );
}

#[test]
fn recalculating_an_empty_cell_into_an_error_is_not_spoilage() {
    let app = App::new();
    app.set_formula(0, p(0, 0), "=NOSUCHFUNC()").unwrap();
    // The formula never had a good value to lose, so this must not raise the alarm.
    assert_eq!(app.recalc().unwrap().spoiled, 0);
}

#[test]
fn a_recalculated_error_is_stored_as_its_name() {
    let app = App::new();
    app.set_formula(0, p(0, 0), "=1/0").unwrap();
    // The only shape CellValue has for an error, and what LibreOffice writes into text:p
    // (doc/ods-format.md §6) — so it round-trips through our own reader.
    assert_eq!(
        value_at(&app, 0, p(0, 0)).unwrap(),
        CellValue::Text("#DIV/0!".into())
    );
}

/// The point of `--session`: an undo stack outliving the process that built it. An inverse
/// carries the value it restores, so it never has to consult the document it was recorded
/// against — which is what makes re-reading the file from disk safe.
#[test]
fn a_session_carries_history_between_apps() {
    let first = App::new();
    first.set_cell(0, p(0, 0), 1.0).unwrap();
    first.set_cell(0, p(0, 0), 2.0).unwrap();
    let bytes = first.save_bytes(grind_sheet::Form::Flat).unwrap();
    let session = serde_json::to_string(&first.session()).unwrap();

    let second = App::new();
    second.open_bytes("book.fods", &bytes).unwrap();
    assert!(!second.can_undo(), "opening a document drops history");
    second.restore_session(serde_json::from_str(&session).unwrap());

    assert!(second.can_undo());
    assert!(second.undo());
    assert_eq!(
        value_at(&second, 0, p(0, 0)).unwrap(),
        CellValue::Number(1.0)
    );
    assert!(second.undo());
    assert_eq!(value_at(&second, 0, p(0, 0)).unwrap(), CellValue::Empty);
    assert!(!second.undo());
}

#[test]
fn a_session_naming_a_missing_sheet_fails_to_undo_rather_than_panicking() {
    let app = App::new();
    let stale: grind_sheet::Session = serde_json::from_str(
        r#"{"undo":[{"SetCell":{"sheet":9,"pos":{"row":0,"col":0},"value":"Empty"}}]}"#,
    )
    .unwrap();
    app.restore_session(stale);
    assert!(app.can_undo());
    assert!(
        !app.undo(),
        "an action for a sheet that is gone simply does not apply"
    );
}

struct Counter(AtomicUsize);

impl Observer for Counter {
    fn changed(&self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn every_change_notifies_the_observer() {
    let app = App::new();
    let counter = Arc::new(Counter(AtomicUsize::new(0)));
    app.set_observer(counter.clone());

    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.undo();
    app.redo();

    assert_eq!(counter.0.load(Ordering::SeqCst), 3);
}

#[test]
fn a_failed_or_empty_operation_notifies_nobody() {
    let app = App::new();
    let counter = Arc::new(Counter(AtomicUsize::new(0)));
    app.set_observer(counter.clone());

    assert!(app.set_cell(9, p(0, 0), 1.0).is_err(), "no sheet 9");
    assert!(app.enter(9, p(0, 0), "1", RecalcMode::Document).is_err());
    assert!(app.remove_sheet(0).is_err(), "the last sheet stays");
    assert!(!app.undo(), "nothing to undo");
    assert!(!app.redo(), "nothing to redo");
    assert!(!app.clear_name("nothing_by_this_name"));
    assert_eq!(counter.0.load(Ordering::SeqCst), 0);

    app.set_cell(0, p(0, 0), 1.0).unwrap();
    assert_eq!(counter.0.load(Ordering::SeqCst), 1);
}

#[test]
fn a_viewport_past_the_limit_is_refused_before_anything_is_read() {
    use grind_sheet::{Error, MAX_ROWS, MAX_VIEWPORT_CELLS};
    let app = App::new();
    let refused = |rows: std::ops::Range<u32>, cols: std::ops::Range<u32>| match app
        .get_viewport(0, rows, cols)
    {
        Err(Error::TooLarge { asked, limit }) => (asked, limit),
        other => panic!("expected TooLarge, got {other:?}"),
    };
    // Every span a `u32` can hold, multiplied without overflowing on any target.
    assert_eq!(
        refused(0..u32::MAX, 0..u32::MAX),
        (
            u64::from(u32::MAX) * u64::from(u32::MAX),
            MAX_VIEWPORT_CELLS
        )
    );
    assert_eq!(
        refused(0..MAX_ROWS + 1, 0..1),
        (MAX_VIEWPORT_CELLS + 1, MAX_VIEWPORT_CELLS)
    );
    assert_eq!(refused(0..1024, 0..1025).0, 1024 * 1025);
    // Checked before the sheet, so a size the caller got wrong is the error it hears.
    assert_matches!(
        app.get_viewport(9, 0..u32::MAX, 0..2),
        Err(Error::TooLarge { .. })
    );
    let message = app
        .get_viewport(0, 0..u32::MAX, 0..2)
        .unwrap_err()
        .to_string();
    assert!(
        message.contains(&MAX_VIEWPORT_CELLS.to_string()),
        "{message}"
    );

    // Wide but within the limit, and an inverted range, read normally.
    let row = app.get_viewport(0, 0..1, 0..16_384).unwrap();
    assert_eq!(row.cols, 0..16_384);
    #[expect(
        clippy::reversed_empty_ranges,
        reason = "an inverted range is what is tested"
    )]
    let inverted = app.get_viewport(0, 5..2, 3..1).unwrap();
    assert!(inverted.rows.is_empty() && inverted.cols.is_empty());
}

/// An observer reads the app from inside the notification — exactly what a shell does when
/// it repaints. If the write lock were still held while notifying, this would hang forever
/// instead of failing, so it is the one test worth having before there is any UI at all.
struct Reader {
    app: Mutex<Option<Arc<App>>>,
    saw: Mutex<Vec<CellValue>>,
}

impl Observer for Reader {
    fn changed(&self) {
        let app = self.app.lock().unwrap().clone().expect("app wired up");
        // Each read takes the state lock.
        let value = value_at(&app, 0, p(0, 0)).unwrap();
        let _ = app.get_viewport(0, 0..4, 0..4).unwrap();
        let _ = app.can_undo();
        self.saw.lock().unwrap().push(value);
    }
}

#[test]
fn an_observer_may_read_the_app_without_deadlocking() {
    let app = Arc::new(App::new());
    let reader = Arc::new(Reader {
        app: Mutex::new(None),
        saw: Mutex::new(Vec::new()),
    });
    *reader.app.lock().unwrap() = Some(app.clone());
    app.set_observer(reader.clone());

    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_cell(0, p(0, 0), 2.0).unwrap();
    app.undo();

    let saw = reader.saw.lock().unwrap().clone();
    assert_eq!(
        saw,
        vec![
            CellValue::Number(1.0),
            CellValue::Number(2.0),
            CellValue::Number(1.0)
        ],
        "the observer must see the state as it is *after* each change"
    );
}

#[test]
fn the_app_is_shareable_across_threads() {
    let app = Arc::new(App::new());
    let mut handles = Vec::new();
    for t in 0..4u32 {
        let app = app.clone();
        handles.push(std::thread::spawn(move || {
            for row in 0..50u32 {
                app.set_cell(0, p(row, t), f64::from(row)).unwrap();
                let _ = app.get_viewport(0, 0..50, 0..4).unwrap();
            }
        }));
    }
    for h in handles {
        h.join().unwrap();
    }

    assert_eq!(app.used_extent(0).unwrap(), (50, 4));
    for t in 0..4u32 {
        assert_eq!(
            value_at(&app, 0, p(49, t)).unwrap(),
            CellValue::Number(49.0)
        );
    }
}

// --- sheets ---

#[test]
fn a_sheet_can_be_added_renamed_and_removed() {
    let app = App::new();
    assert_eq!(app.add_sheet("Data").unwrap(), 1);
    assert_eq!(app.sheet_count(), 2);
    assert_eq!(app.sheet_name(1).unwrap(), "Data");

    app.rename_sheet(1, "Q3 Actuals").unwrap();
    assert_eq!(app.sheet_name(1).unwrap(), "Q3 Actuals");
    // Renaming a sheet to what it is already called is not a duplicate.
    app.rename_sheet(1, "Q3 Actuals").unwrap();

    app.remove_sheet(1).unwrap();
    assert_eq!(app.sheet_count(), 1);
}

/// A moved sheet takes its cells with it, a formula naming it follows, and one undo puts it back.
#[test]
fn a_sheet_moves_and_one_undo_puts_it_back() {
    let app = App::new();
    app.add_sheet("Data").unwrap();
    app.add_sheet("Notes").unwrap();
    app.set_cell(1, p(0, 0), 7.0).unwrap();
    app.set_formula(0, p(0, 0), "=[Data.A1]*2").unwrap();
    app.move_sheet(1, 0).unwrap();
    let names: Vec<String> = (0..3).map(|i| app.sheet_name(i).unwrap()).collect();
    assert_eq!(names, ["Data", "Sheet1", "Notes"]);
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(7.0));
    assert_eq!(value_at(&app, 1, p(0, 0)).unwrap(), CellValue::Number(14.0));
    assert_eq!(app.undo_name().as_deref(), Some("Move Sheet"));
    assert!(app.undo());
    assert_eq!(app.sheet_name(1).unwrap(), "Data");
    app.move_sheet(0, 2).unwrap();
    assert_eq!(app.sheet_name(2).unwrap(), "Sheet1");
    assert!(app.move_sheet(0, 3).is_err(), "past the last sheet");
}

/// Renaming a sheet carries every reference that named it: a formula on another sheet, a named
/// expression, and a chart's ranges.
#[test]
fn renaming_a_sheet_carries_every_reference_that_named_it() {
    let app = App::new();
    app.add_sheet("Data").unwrap();
    app.set_cell(1, p(0, 0), 10.0).unwrap();
    app.set_cell(1, p(1, 0), 20.0).unwrap();
    // A formula on the first sheet reading the second, and one on the second reading itself
    // without naming it — the second must not change.
    app.set_formula(0, p(0, 0), "=SUM([Data.A1:.A2])").unwrap();
    app.set_formula(1, p(2, 0), "=[.A1]+1").unwrap();
    app.set_name("total", "SUM([$Data.$A$1:.$A$2])").unwrap();
    app.add_chart(
        0,
        &spec(
            grind_sheet::ChartKind::Bar,
            None,
            &[("Data.A1:Data.A2", None)],
            grind_sheet::chart::Axis::default(),
            grind_sheet::chart::Axis::default(),
        ),
        "2cm",
        "2cm",
        "8cm",
        "6cm",
    )
    .unwrap();

    let before = value_at(&app, 0, p(0, 0)).unwrap();
    let rewritten = app.rename_sheet(1, "Figures").unwrap();
    assert!(
        rewritten >= 3,
        "formula, name and chart, at least: {rewritten}"
    );

    assert_eq!(
        app.formula(0, p(0, 0)).unwrap().as_deref(),
        Some("=SUM([Figures.A1:.A2])")
    );
    assert_eq!(
        app.formula(1, p(2, 0)).unwrap().as_deref(),
        Some("=[.A1]+1"),
        "a reference that named no sheet is not given one"
    );
    assert_eq!(
        app.names()
            .into_iter()
            .find(|(name, _)| name == "total")
            .map(|(_, e)| e),
        Some("SUM([$Figures.$A$1:.$A$2])".to_owned())
    );
    let chart = app.charts(0).unwrap().remove(0);
    assert_eq!(chart.series[0].values, "Figures.A1:Figures.A2");

    // The value is untouched: what the reference is *called* changed, not what it reads. So
    // nothing went stale, which is the whole point of the refactoring.
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), before);
    assert_eq!(app.stale().changed, 0, "nothing disagrees with its formula");

    // **One undo step**, however many references it touched (`doc/plan.md` rule 2).
    assert!(app.undo());
    assert_eq!(app.sheet_name(1).unwrap(), "Data");
    assert_eq!(
        app.formula(0, p(0, 0)).unwrap().as_deref(),
        Some("=SUM([Data.A1:.A2])")
    );
    assert_eq!(
        app.charts(0).unwrap()[0].series[0].values,
        "Data.A1:Data.A2"
    );
    // One step forward again: redo brings the whole rename back, not its last cell.
    assert!(app.redo());
    assert_eq!(app.sheet_name(1).unwrap(), "Figures");
    assert_eq!(
        app.formula(0, p(0, 0)).unwrap().as_deref(),
        Some("=SUM([Figures.A1:.A2])")
    );
}

/// Typing is where a formula is checked: one that will not parse, or a cell address without its
/// brackets, is refused with what to write instead, and nothing is stored.
#[test]
fn entering_a_formula_that_cannot_mean_what_it_says_is_refused() {
    let app = App::new();
    app.add_sheet("Data").unwrap();
    let refused = |input: &str| {
        let message = app
            .enter(0, p(0, 0), input, RecalcMode::Document)
            .unwrap_err()
            .to_string();
        assert!(app.formula(0, p(0, 0)).unwrap().is_none(), "{input} stored");
        message
    };
    assert!(refused("=SUM(1,2)").contains("unexpected character ','"));
    assert!(refused("=SUM([.A1:A2])").contains("second end of a range"));
    assert!(refused("=S2*2").ends_with("write [.S2]"));
    assert!(refused("=SUM(A1:b3)").ends_with("write [.A1:.B3]"));
    assert!(refused("=Data.A1").ends_with("write [Data.A1]"));
    // Excel's sheet syntax, bare or as display form converts it (`!` is ODF's intersection).
    assert!(refused("=Data!A1").ends_with("writes [Data.A1]"));
    assert!(refused("=SUM(Data![.A1:.B2])").ends_with("writes [Data.A1:.B2]"));
    assert!(refused("=maxifs([.A1:.A2];[.A1:.A2];1)").ends_with("writes it COM.MICROSOFT.MAXIFS"));
    // Excel's CEILING is not ODF's, which is a function of its own.
    app.enter(0, p(0, 0), "=CEILING(1.5)", RecalcMode::Document)
        .unwrap();
    let message = app
        .enter_range(
            0,
            p(0, 0),
            &[vec!["1".into(), "=A1".into()]],
            RecalcMode::Document,
        )
        .unwrap_err()
        .to_string();
    assert!(message.starts_with("B1: "), "{message}");

    // A name that is not cell-shaped is a name, defined or not.
    app.enter(0, p(0, 0), "=Total*2", RecalcMode::Document)
        .unwrap();
}

/// A formula that will not parse is left exactly as it was — rewriting text nobody understood is
/// how a refactoring corrupts a document; `grind sheet lint` finds the leftovers.
#[test]
fn a_rename_leaves_a_formula_it_cannot_read_alone() {
    let app = App::new();
    app.add_sheet("Data").unwrap();
    app.set_formula(0, p(0, 0), "=[Data.A1]").unwrap();
    // `set_formula` stores what a reader found; only typing refuses a formula that will not parse.
    app.set_formula(0, p(1, 0), "=SUM([Data.A1]").unwrap();

    assert_eq!(
        app.rename_sheet(1, "Figures").unwrap(),
        1,
        "one reference rewritten, and the unreadable formula is not one of them"
    );
    assert_eq!(
        app.formula(0, p(0, 0)).unwrap().as_deref(),
        Some("=[Figures.A1]")
    );
    assert_eq!(
        app.formula(0, p(1, 0)).unwrap().as_deref(),
        Some("=SUM([Data.A1]"),
        "left exactly as it was"
    );
}

/// A sheet name is how a reference names one (§5.8), and that lookup is case-insensitive —
/// so two sheets differing only in case would make `[$data.$A$1]` mean either.
#[test]
fn a_sheet_name_must_be_unique_and_non_empty() {
    let app = App::new();
    assert!(app.add_sheet("sheet1").is_err());
    assert!(app.add_sheet("  ").is_err());
    assert!(app.add_sheet("").is_err());
    // A refused edit leaves nothing behind — not a sheet, and not an undo entry.
    assert_eq!(app.sheet_count(), 1);
    assert!(!app.can_undo());

    app.add_sheet("Data").unwrap();
    assert!(app.rename_sheet(1, "SHEET1").is_err());
}

/// A document with no sheet is a spreadsheet with nowhere to type.
#[test]
fn the_last_sheet_cannot_be_removed() {
    let app = App::new();
    assert!(app.remove_sheet(0).is_err());
    assert_eq!(app.sheet_count(), 1);
    assert!(!app.can_undo());
}

/// The one that makes deleting a sheet safe: the inverse carries the whole sheet, so undo
/// brings back the cells rather than an empty sheet with the right name.
#[test]
fn undoing_a_sheet_deletion_brings_the_cells_back() {
    let app = App::new();
    app.add_sheet("Data").unwrap();
    app.set_cell(1, p(4, 2), 42.0).unwrap();
    app.set_formula(1, p(5, 2), "=[.C5]*2").unwrap();

    app.remove_sheet(1).unwrap();
    assert_eq!(app.sheet_count(), 1);

    assert!(app.undo());
    assert_eq!(app.sheet_count(), 2);
    assert_eq!(app.sheet_name(1).unwrap(), "Data");
    assert_eq!(value_at(&app, 1, p(4, 2)).unwrap(), CellValue::Number(42.0));
    assert_eq!(
        app.formula(1, p(5, 2)).unwrap().as_deref(),
        Some("=[.C5]*2")
    );
    assert_eq!(value_at(&app, 1, p(5, 2)).unwrap(), CellValue::Number(84.0));
}

/// Removing a sheet shifts every later index, and the undo stack holds entries recorded in
/// the *old* numbering. It survives because the stack is strictly ordered: the older entry
/// is only applied once the removal above it has been undone and the numbering is back.
#[test]
fn undo_survives_the_index_shift_a_removal_causes() {
    let app = App::new();
    app.add_sheet("Middle").unwrap();
    app.add_sheet("Last").unwrap();
    app.set_cell(2, p(0, 0), 7.0).unwrap(); // Last.A1, recorded as sheet 2
    app.remove_sheet(1).unwrap(); // Last is now sheet 1

    assert!(app.undo()); // puts Middle back, so Last is sheet 2 again
    assert!(app.undo()); // clears Last.A1, addressed as sheet 2
    assert_eq!(app.sheet_count(), 3);
    assert_eq!(value_at(&app, 2, p(0, 0)).unwrap(), CellValue::Empty);
}

/// A deleted sheet has to survive the session file too, or `--session` would undo a deletion
/// into an empty sheet. `Pos`-keyed maps are the trap: JSON has no key but a string.
#[test]
fn a_deleted_sheet_survives_a_session_round_trip() {
    let app = App::new();
    app.add_sheet("Data").unwrap();
    app.set_cell(1, p(0, 0), "kept").unwrap();
    app.remove_sheet(1).unwrap();

    let json = serde_json::to_string(&app.session()).unwrap();
    // A fresh app, as a stateless shell has: the document is re-read and only the stacks
    // come from the file.
    let restored = App::new();
    restored.restore_session(serde_json::from_str(&json).unwrap());

    assert!(restored.undo());
    assert_eq!(restored.sheet_count(), 2);
    assert_eq!(
        value_at(&restored, 1, p(0, 0)).unwrap(),
        CellValue::Text("kept".into())
    );
}

// --- the typing rule, and what a shell needs behind it (doc/sheet-shell.md C3–C6) ---

/// Every branch of `enter`'s interpretation, including the two that exist so that a string
/// can be typed at all.
#[test]
fn enter_reads_what_was_typed_the_way_every_spreadsheet_does() {
    let app = App::new();
    for (row, input, kind, value) in [
        (0, "12.5", Entered::Number, CellValue::Number(12.5)),
        (1, "TRUE", Entered::Bool, CellValue::Bool(true)),
        (2, "hello", Entered::Text, CellValue::Text("hello".into())),
        // The `'` rule: without it neither of these two cells could hold what it holds.
        (
            3,
            "'=SUM(A1)",
            Entered::Text,
            CellValue::Text("=SUM(A1)".into()),
        ),
        (4, "'123", Entered::Text, CellValue::Text("123".into())),
        (5, "", Entered::Cleared, CellValue::Empty),
    ] {
        let outcome = app.enter(0, p(row, 0), input, RecalcMode::No).unwrap();
        assert_eq!(outcome.kind, kind, "{input}");
        assert_eq!(outcome.cells, 1);
        assert_eq!(value_at(&app, 0, p(row, 0)).unwrap(), value, "{input}");
    }

    let outcome = app.enter(0, p(6, 0), "=[.A1]*2", RecalcMode::No).unwrap();
    assert_eq!(outcome.kind, Entered::Formula);
    assert_eq!(value_at(&app, 0, p(6, 0)).unwrap(), CellValue::Number(25.0));
    assert_eq!(
        app.formula(0, p(6, 0)).unwrap().as_deref(),
        Some("=[.A1]*2")
    );
}

/// Typing a value over a formula has to remove the formula. Two actions — set the value,
/// clear the formula — would leave a stale formula beside a fresh cached value, which is
/// exactly the disagreement `stale` exists to report.
#[test]
fn typing_over_a_formula_removes_it() {
    let app = App::new();
    app.enter(0, p(0, 0), "=1+1", RecalcMode::No).unwrap();
    app.enter(0, p(0, 0), "7", RecalcMode::No).unwrap();
    assert_eq!(app.formula(0, p(0, 0)).unwrap(), None);
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(7.0));

    // And one undo puts both back.
    assert!(app.undo());
    assert_eq!(app.formula(0, p(0, 0)).unwrap().as_deref(), Some("=1+1"));
}

/// The whole point of `RecalcMode::Document`: an edit and the ripple it causes are one
/// undo entry, so Ctrl+Z takes back what the user did rather than half of it.
#[test]
fn an_edit_and_its_ripple_undo_together() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]*10").unwrap();
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(10.0));

    let outcome = app.enter(0, p(0, 0), "5", RecalcMode::Document).unwrap();
    assert_eq!(
        outcome.recalc.unwrap(),
        Recalc {
            changed: 1,
            spoiled: 0
        }
    );
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(50.0));

    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(1.0));
    assert_eq!(
        value_at(&app, 0, p(1, 0)).unwrap(),
        CellValue::Number(10.0),
        "one undo, both cells"
    );
    // And it really was one entry: the next undo is the formula's own, not the ripple's.
    assert!(app.undo());
    assert_eq!(app.formula(0, p(1, 0)).unwrap(), None);
}

/// A shell that cannot stand still defers the ripple and does it off its UI thread: the edit
/// lands at once, the recalculation is owed, and paying it joins the edit's own undo entry.
#[test]
fn a_deferred_recalculation_is_owed_then_paid_into_the_same_undo_entry() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]*10").unwrap();
    app.defer_recalc(true);

    let outcome = app.enter(0, p(0, 0), "5", RecalcMode::Document).unwrap();
    assert_eq!(outcome.recalc, None, "nothing was recalculated");
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(10.0));
    assert!(app.take_recalc_owed());
    assert!(!app.take_recalc_owed(), "taking clears it");

    let seen = AtomicUsize::new(0);
    let done = app
        .recalc_in_place(true, false, |_, _| {
            seen.fetch_add(1, Ordering::SeqCst);
        })
        .unwrap();
    assert_eq!(
        done,
        Some(Recalc {
            changed: 1,
            spoiled: 0
        })
    );
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(50.0));

    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(1.0));
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(10.0));
    assert!(app.undo(), "the next undo is the formula's own");
    assert_eq!(app.formula(0, p(1, 0)).unwrap(), None);
}

/// The edit lands even when its recalculation cannot: refusing would make a document that
/// uses one unimplemented function read-only, which is worse than leaving it stale.
#[test]
fn an_edit_that_would_spoil_a_cell_still_commits_without_recalculating() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 5.0).unwrap();
    app.set_formula(0, p(1, 0), "=BESSELJ([.A1];1)").unwrap();
    app.set_cell(0, p(1, 0), 5.0).unwrap(); // a cached value from a better evaluator

    let outcome = app.enter(0, p(0, 0), "6", RecalcMode::Document).unwrap();
    let recalc = outcome.recalc.unwrap();
    assert_eq!(recalc.spoiled, 1);
    assert!(
        recalc.changed > 0,
        "and it says how much is now out of date"
    );
    assert_eq!(
        value_at(&app, 0, p(0, 0)).unwrap(),
        CellValue::Number(6.0),
        "the edit stands"
    );
    assert_eq!(
        value_at(&app, 0, p(1, 0)).unwrap(),
        CellValue::Number(5.0),
        "the cached value was not replaced with #NAME?"
    );
}

/// An error the edit itself brings is its answer, and everything else is calculated with it. Only
/// a value this build could not work out before the edit either holds a recalculation back.
#[test]
fn an_error_of_the_edits_own_making_is_calculated() {
    for deferred in [false, true] {
        let app = App::new();
        app.set_cell(0, p(0, 0), 2.0).unwrap();
        app.set_formula(0, p(0, 1), "=1/[.A1]").unwrap();
        app.set_formula(0, p(0, 2), "=[.A1]*3").unwrap();
        app.defer_recalc(deferred);
        let mut recalc = app
            .enter(0, p(0, 0), "0", RecalcMode::Document)
            .unwrap()
            .recalc;
        if deferred {
            recalc = app.recalc_in_place(true, false, |_, _| {}).unwrap();
        }
        let wanted = Recalc {
            changed: 2,
            spoiled: 0,
        };
        assert_eq!(recalc, Some(wanted));
        assert_eq!(
            value_at(&app, 0, p(0, 1)).unwrap(),
            CellValue::from("#DIV/0!")
        );
        assert_eq!(value_at(&app, 0, p(0, 2)).unwrap(), CellValue::Number(0.0));
        assert!(app.undo());
        assert_eq!(value_at(&app, 0, p(0, 1)).unwrap(), CellValue::Number(0.5));
    }
}

/// Typed twice, a formula that reads itself is still a circle, not a value to keep.
#[test]
fn a_circle_typed_again_stays_an_error() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 3.0).unwrap();
    for _ in 0..2 {
        let outcome = app
            .enter(0, p(0, 0), "=[.A1]+1", RecalcMode::Document)
            .unwrap();
        assert_eq!(outcome.recalc.map(|r| r.spoiled), Some(0));
        assert!(
            matches!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Text(e) if e.starts_with('#'))
        );
    }
}

/// A value from a program that knows more is known by its cell, wherever rows and columns put in
/// or taken out carry it.
#[test]
fn a_value_beyond_this_build_is_kept_when_its_cell_moves() {
    let app = App::new();
    app.set_cell(0, p(4, 4), 1.0).unwrap();
    app.set_formula(0, p(5, 5), "=BESSELJ([.E5];1)").unwrap();
    app.set_cell(0, p(5, 5), 0.44).unwrap();
    let at = |row, col| value_at(&app, 0, p(row, col)).unwrap();
    app.insert_rows(0, 0, 2).unwrap();
    assert_eq!(at(7, 5), CellValue::Number(0.44));
    app.insert_cols(0, 1, 1).unwrap();
    assert_eq!(at(7, 6), CellValue::Number(0.44));
    app.delete_rows(0, 1, 3).unwrap();
    assert_eq!(at(4, 6), CellValue::Number(0.44));
    app.delete_cols(0, 0, 2).unwrap();
    assert_eq!(at(4, 4), CellValue::Number(0.44));
}

#[test]
fn a_name_brought_back_is_spelled_as_it_was() {
    let app = App::new();
    let names = || {
        app.names()
            .into_iter()
            .map(|(name, _)| name)
            .collect::<Vec<_>>()
    };
    app.set_name("TaxRate", "0.19").unwrap();
    app.undo();
    app.redo();
    assert_eq!(names(), ["TaxRate"]);
    app.set_name("TAXRATE", "0.2").unwrap();
    app.undo();
    assert_eq!(names(), ["TaxRate"]);
    app.clear_name("taxrate");
    app.undo();
    assert_eq!(names(), ["TaxRate"]);
}

/// `preview` is called while someone is typing, from a worker thread. All three properties
/// are what makes that safe, and none of them is visible from the value it returns.
#[test]
fn preview_writes_nothing_notifies_nobody_and_records_no_history() {
    let app = Arc::new(App::new());
    app.set_cell(0, p(0, 0), 4.0).unwrap();
    let counter = Arc::new(Counter(AtomicUsize::new(0)));
    app.set_observer(counter.clone());

    assert_eq!(
        app.preview(0, p(9, 9), "=[.A1]*3").unwrap(),
        CellValue::Number(12.0)
    );
    assert_eq!(counter.0.load(Ordering::SeqCst), 0, "no observer tick");
    assert!(
        app.undo() && !app.can_undo(),
        "only the one edit is in the history"
    );
    assert_eq!(
        value_at(&app, 0, p(9, 9)).unwrap(),
        CellValue::Empty,
        "nothing stored"
    );

    // Only a read lock: a second reader can hold one at the same time.
    let held = app.get_viewport(0, 0..1, 0..1).unwrap();
    assert_eq!(
        app.preview(0, p(0, 1), "=1+1").unwrap(),
        CellValue::Number(2.0)
    );
    drop(held);
}

/// `trace` is `preview` taken apart, asked on every keystroke in the workbench — the same
/// three properties, and the same answer at the root.
#[test]
fn trace_writes_nothing_notifies_nobody_records_no_history_and_agrees_with_preview() {
    let app = Arc::new(App::new());
    app.set_cell(0, p(0, 0), 4.0).unwrap();
    let counter = Arc::new(Counter(AtomicUsize::new(0)));
    app.set_observer(counter.clone());

    let trace = app
        .trace(
            0,
            p(9, 9),
            "=A1*3",
            &grind_sheet::formula::trace::Overlay::default(),
        )
        .unwrap();
    assert_eq!(trace.root.children.len(), 2);
    assert_eq!(
        app.preview(0, p(9, 9), "=[.A1]*3").unwrap(),
        CellValue::Number(12.0)
    );
    assert_eq!(
        trace.value,
        grind_sheet::formula::value::Value::Number(12.0)
    );
    assert_eq!(counter.0.load(Ordering::SeqCst), 0, "no observer tick");
    assert!(
        app.undo() && !app.can_undo(),
        "only the one edit is in the history"
    );
    assert_eq!(
        value_at(&app, 0, p(9, 9)).unwrap(),
        CellValue::Empty,
        "nothing stored"
    );

    // Only a read lock.
    let held = app.get_viewport(0, 0..1, 0..1).unwrap();
    assert!(
        app.trace(
            0,
            p(0, 1),
            "=1+1",
            &grind_sheet::formula::trace::Overlay::default()
        )
        .is_ok()
    );
    drop(held);

    // A formula that will not parse is a formula error, and a sheet that is not there says so.
    assert_matches!(
        app.trace(
            0,
            p(0, 1),
            "=SUM(A1",
            &grind_sheet::formula::trace::Overlay::default()
        ),
        Err(grind_sheet::Error::Formula(_))
    );
    assert_matches!(
        app.trace(
            7,
            p(0, 1),
            "=1",
            &grind_sheet::formula::trace::Overlay::default()
        ),
        Err(grind_sheet::Error::NoSuchSheet(7))
    );
}

/// `overlay` reads each value through the typing rule for *that* cell, and the trace sees it
/// through every formula in between — while the document holds what it held.
#[test]
fn an_overlay_is_typed_like_input_and_reaches_through_formulas() {
    use grind_sheet::formula::value::Value;
    let app = App::new();
    app.set_cell(0, p(0, 0), 4.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]*2").unwrap();

    let overlay = app
        .overlay(&[(0, p(0, 0), "-1"), (0, p(2, 0), "'007"), (0, p(3, 0), "")])
        .unwrap();
    assert_eq!(overlay.get(0, p(0, 0)), Some(&Value::Number(-1.0)));
    assert_eq!(
        overlay.get(0, p(2, 0)),
        Some(&Value::Text("007".into())),
        "the ' rule"
    );
    assert_eq!(
        overlay.get(0, p(3, 0)),
        Some(&Value::Empty),
        "a blank is an override"
    );

    let t = app.trace(0, p(9, 9), "=A2+1", &overlay).unwrap();
    assert_eq!(t.value, Value::Number(-1.0), "A1 → A2 → here");
    assert_eq!(
        value_at(&app, 0, p(1, 0)).unwrap(),
        CellValue::Number(8.0),
        "the document is as it was"
    );
    assert!(app.overlay(&[(3, p(0, 0), "1")]).is_err());

    // The document's own locale decides what a typed number is, here as in a cell.
    app.set_locale(grind_sheet::locale::Locale::parse("de-DE"))
        .unwrap();
    let german = app.overlay(&[(0, p(0, 0), "1,5")]).unwrap();
    assert_eq!(german.get(0, p(0, 0)), Some(&Value::Number(1.5)));
}

#[test]
fn clearing_a_range_is_one_undo_step_and_takes_the_formulas_with_it() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_formula(0, p(1, 1), "=[.A1]+1").unwrap();
    app.set_cell(0, p(3, 3), "far away").unwrap();

    assert_eq!(
        app.clear_range(0, p(0, 0), p(2, 2)).unwrap(),
        2,
        "only the two"
    );
    assert_eq!(value_at(&app, 0, p(1, 1)).unwrap(), CellValue::Empty);
    assert_eq!(app.formula(0, p(1, 1)).unwrap(), None);
    assert_eq!(
        value_at(&app, 0, p(3, 3)).unwrap(),
        CellValue::Text("far away".into())
    );

    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(1.0));
    assert_eq!(
        app.formula(0, p(1, 1)).unwrap().as_deref(),
        Some("=[.A1]+1")
    );

    // A rectangle nobody could mean is refused by size rather than served slowly.
    assert!(app.clear_range(0, p(0, 0), p(1_000_000, 100)).is_err());
}

#[test]
fn a_pasted_rectangle_lands_cell_by_cell_in_one_step() {
    let app = App::new();
    let rows = vec![
        vec!["1".to_owned(), "2".to_owned()],
        vec!["=[.B2]*2".to_owned()], // ragged, and a formula
    ];
    let outcome = app
        .enter_range(0, p(1, 1), &rows, RecalcMode::Document)
        .unwrap();
    assert_eq!(outcome.cells, 3);
    assert_eq!(outcome.kind, Entered::Number, "the anchor's kind");
    assert_eq!(value_at(&app, 0, p(1, 1)).unwrap(), CellValue::Number(1.0));
    assert_eq!(value_at(&app, 0, p(1, 2)).unwrap(), CellValue::Number(2.0));
    assert_eq!(value_at(&app, 0, p(2, 1)).unwrap(), CellValue::Number(2.0));

    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(1, 1)).unwrap(), CellValue::Empty);
    assert!(!app.can_undo());
}

/// A fill shifts a formula's relative references and leaves its absolute ones fixed —
/// "extend a calculation into the next cell", the same way Excel or Calc's Ctrl+D does.
#[test]
fn a_fill_shifts_relative_references_and_copies_plain_values() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_cell(0, p(0, 1), 10.0).unwrap();
    app.enter(0, p(1, 0), "=[.A1]+[.$B$1]", RecalcMode::No)
        .unwrap();
    app.set_cell(0, p(1, 2), 99.0).unwrap();

    // Fill A2 down through A3:A4, and sideways into C2 — one undo step.
    let outcome = app
        .fill(0, p(1, 0), p(2, 0), p(4, 0), RecalcMode::Document)
        .unwrap();
    assert_eq!(outcome.cells, 3);
    assert_eq!(outcome.kind, Entered::Formula);
    assert_eq!(
        app.formula(0, p(2, 0)).unwrap().as_deref(),
        Some("=[.A2]+[.$B$1]"),
        "the relative axis moved, the absolute one did not"
    );
    // A3 = A2 + $B$1, and A2 itself now holds the filled formula's own result (11).
    assert_eq!(value_at(&app, 0, p(2, 0)).unwrap(), CellValue::Number(21.0));

    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(2, 0)).unwrap(), CellValue::Empty);

    let plain = app
        .fill(0, p(1, 2), p(1, 3), p(1, 3), RecalcMode::No)
        .unwrap();
    assert_eq!(plain.kind, Entered::Number);
    assert_eq!(value_at(&app, 0, p(1, 3)).unwrap(), CellValue::Number(99.0));
}

/// A fill-handle drag: numbers with a step go on in both directions, a date that is a month-end
/// stays one with its format, a formula is repeated shifted, and the whole drag is one undo step.
#[test]
fn extending_a_selection_continues_its_series() {
    let app = App::new();
    app.enter(0, p(0, 0), "1", RecalcMode::No).unwrap();
    app.enter(0, p(1, 0), "2", RecalcMode::No).unwrap();
    let date = grind_sheet::numfmt::preset(grind_sheet::numfmt::Kind::Date, 0, false, "");
    app.set_format(0, p(0, 1), p(1, 1), Some(date)).unwrap();
    app.enter(0, p(0, 1), "2026-01-31", RecalcMode::No).unwrap();
    app.enter(0, p(1, 1), "2026-02-28", RecalcMode::No).unwrap();
    app.enter(0, p(0, 2), "=[.A1]*10", RecalcMode::No).unwrap();
    app.enter(0, p(1, 2), "note", RecalcMode::No).unwrap();

    let outcome = app
        .extend(0, p(0, 0), p(1, 2), p(4, 0), RecalcMode::Document)
        .unwrap();
    assert_eq!(outcome.cells, 9, "three rows of three columns");
    let shown = |row, col| app.value_text(0, p(row, col)).unwrap();
    assert_eq!([shown(2, 0), shown(3, 0), shown(4, 0)], ["3", "4", "5"]);
    assert_eq!(
        [shown(2, 1), shown(3, 1), shown(4, 1)],
        ["2026-03-31", "2026-04-30", "2026-05-31"]
    );
    assert_eq!(app.input_text(0, p(2, 2)).unwrap(), "=A3*10");
    assert_eq!(shown(2, 2), "30");
    assert_eq!(shown(3, 2), "note");

    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(2, 0)).unwrap(), CellValue::Empty);

    // Upwards from A3:A4 the series runs backwards; inside the selection nothing happens.
    app.enter(0, p(2, 3), "10", RecalcMode::No).unwrap();
    app.enter(0, p(3, 3), "20", RecalcMode::No).unwrap();
    app.extend(0, p(2, 3), p(3, 3), p(0, 3), RecalcMode::No)
        .unwrap();
    assert_eq!([shown(0, 3), shown(1, 3)], ["-10", "0"]);
    let none = app
        .extend(0, p(2, 3), p(3, 3), p(3, 3), RecalcMode::No)
        .unwrap();
    assert_eq!(none.cells, 0);
}

/// Paste Special's Multiply: one pasted number across a selection scales its numbers, wraps its
/// formulas and leaves text and empty cells alone, in one undo step; a pasted block tiles.
#[test]
fn a_paste_operation_combines_numbers_with_the_cells_under_them() {
    use grind_sheet::clip::Operation;
    let app = App::new();
    app.enter(0, p(0, 0), "100", RecalcMode::No).unwrap();
    app.enter(0, p(1, 0), "=[.A1]*2", RecalcMode::No).unwrap();
    app.enter(0, p(2, 0), "label", RecalcMode::No).unwrap();
    let one = vec![vec!["1.05".to_owned()]];
    let outcome = app
        .paste_operation(
            0,
            p(0, 0),
            p(3, 0),
            &one,
            Operation::Multiply,
            RecalcMode::Document,
        )
        .unwrap();
    assert_eq!(outcome.cells, 2);
    assert_eq!(app.value_text(0, p(0, 0)).unwrap(), "105");
    assert_eq!(app.input_text(0, p(1, 0)).unwrap(), "=(A1*2)*1.05");
    assert_eq!(app.value_text(0, p(1, 0)).unwrap(), "220.5");
    assert_eq!(app.value_text(0, p(2, 0)).unwrap(), "label");
    assert_eq!(value_at(&app, 0, p(3, 0)).unwrap(), CellValue::Empty);
    assert!(app.undo());
    assert_eq!(app.value_text(0, p(0, 0)).unwrap(), "100");

    app.enter(0, p(0, 1), "10", RecalcMode::No).unwrap();
    app.enter(0, p(1, 1), "10", RecalcMode::No).unwrap();
    let block = vec![vec!["5".to_owned()], vec!["-5".to_owned()]];
    app.paste_operation(
        0,
        p(0, 1),
        p(0, 1),
        &block,
        Operation::Subtract,
        RecalcMode::No,
    )
    .unwrap();
    assert_eq!(app.value_text(0, p(0, 1)).unwrap(), "5");
    assert_eq!(app.value_text(0, p(1, 1)).unwrap(), "15");
    let zero = vec![vec!["0".to_owned()]];
    app.paste_operation(
        0,
        p(0, 1),
        p(0, 1),
        &zero,
        Operation::Divide,
        RecalcMode::No,
    )
    .unwrap();
    assert_eq!(app.value_text(0, p(0, 1)).unwrap(), "#DIV/0!");
}

/// An ISO 8601 date or a clock time typed into a blank cell is a date or a time, as in every
/// spreadsheet: a number with a format that shows it back as typed. `'` still forces text.
#[test]
fn a_typed_iso_date_or_time_is_one() {
    let app = App::new();
    let outcome = app.enter(0, p(0, 0), "2026-01-31", RecalcMode::No).unwrap();
    assert_eq!(outcome.kind, Entered::Number);
    assert_eq!(app.value_text(0, p(0, 0)).unwrap(), "2026-01-31");
    assert_eq!(app.input_text(0, p(0, 0)).unwrap(), "2026-01-31");
    assert!(matches!(
        value_at(&app, 0, p(0, 0)).unwrap(),
        CellValue::Number(_)
    ));

    app.enter(0, p(1, 0), "12:30", RecalcMode::No).unwrap();
    assert_eq!(
        value_at(&app, 0, p(1, 0)).unwrap(),
        CellValue::Number(0.5 + 1.0 / 48.0)
    );

    app.enter(0, p(2, 0), "'2026-01-31", RecalcMode::No)
        .unwrap();
    assert_eq!(
        value_at(&app, 0, p(2, 0)).unwrap(),
        CellValue::Text("2026-01-31".into())
    );

    // One undo step takes the value and its format back together.
    assert!(app.undo());
    assert!(app.undo());
    assert!(app.undo());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Empty);
    app.enter(0, p(0, 0), "7", RecalcMode::No).unwrap();
    assert_eq!(
        app.value_text(0, p(0, 0)).unwrap(),
        "7",
        "no date format left behind"
    );
}

/// A length of time past a day, or below zero, is shown and edited as long as it is.
#[test]
fn a_length_of_time_keeps_its_days() {
    let app = App::new();
    let at = p(0, 0);
    app.enter(0, at, "37:30", RecalcMode::No).unwrap();
    assert_eq!(value_at(&app, 0, at).unwrap(), CellValue::Number(1.5625));
    assert_eq!(app.value_text(0, at).unwrap(), "37:30:00");
    // The same value under a clock, whose editor still says how long it is.
    app.set_format(
        0,
        at,
        at,
        Some(grind_sheet::numfmt::preset(
            grind_sheet::numfmt::Kind::Time,
            0,
            false,
            "",
        )),
    )
    .unwrap();
    assert_eq!(app.value_text(0, at).unwrap(), "13:30:00");
    for value in [1.5625, -0.0625, 0.5, 0.0] {
        app.set_cell(0, at, value).unwrap();
        let shown = app.input_text(0, at).unwrap();
        app.enter(0, at, &shown, RecalcMode::No).unwrap();
        assert_eq!(
            value_at(&app, 0, at).unwrap(),
            CellValue::Number(value),
            "{shown}"
        );
    }
    app.enter(0, p(1, 0), "-1:30", RecalcMode::No).unwrap();
    assert_eq!(app.value_text(0, p(1, 0)).unwrap(), "-1:30:00");
    app.enter(0, p(2, 0), "24:00", RecalcMode::No).unwrap();
    assert_eq!(app.value_text(0, p(2, 0)).unwrap(), "24:00:00");
}

/// A cell formatted as a fraction reads one; anywhere else `1/2` stays the text it was typed as.
#[test]
fn a_fraction_is_typed_where_fractions_are_shown() {
    let app = App::new();
    let at = p(0, 0);
    app.enter(0, at, "1/2", RecalcMode::No).unwrap();
    assert_eq!(
        value_at(&app, 0, at).unwrap(),
        CellValue::Text("1/2".into())
    );
    app.set_format(0, at, at, Some(grind_sheet::numfmt::fraction_preset()))
        .unwrap();
    for (typed, value) in [
        ("1/2", 0.5),
        ("3 1/2", 3.5),
        ("-3 1/2", -3.5),
        ("-1/4", -0.25),
        ("7/2", 3.5),
        ("0.75", 0.75),
        ("2", 2.0),
    ] {
        app.enter(0, at, typed, RecalcMode::No).unwrap();
        assert_eq!(
            value_at(&app, 0, at).unwrap(),
            CellValue::Number(value),
            "{typed}"
        );
    }
    for typed in ["1/0", "a/2", "1/2/3", "1 2", "/2", "1/", "'1/2"] {
        app.enter(0, at, typed, RecalcMode::No).unwrap();
        let kept = typed.trim_start_matches('\'').to_owned();
        assert_eq!(
            value_at(&app, 0, at).unwrap(),
            CellValue::Text(kept),
            "{typed}"
        );
    }
}

/// A typed percentage is its fraction, shown as typed: `50%` is 0.5 in a per-cent format.
#[test]
fn a_typed_percentage_is_its_fraction() {
    let app = App::new();
    let outcome = app.enter(0, p(0, 0), "50%", RecalcMode::No).unwrap();
    assert_eq!(outcome.kind, Entered::Number);
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(0.5));
    assert_eq!(app.value_text(0, p(0, 0)).unwrap(), "50%");
    app.enter(0, p(1, 0), "12.5 %", RecalcMode::No).unwrap();
    assert_eq!(
        value_at(&app, 0, p(1, 0)).unwrap(),
        CellValue::Number(0.125)
    );
    assert_eq!(
        app.value_text(0, p(1, 0)).unwrap(),
        "12.5%",
        "the decimals typed are kept"
    );
    assert_eq!(
        app.input_text(0, p(0, 0)).unwrap(),
        "50%",
        "an editor opens on what was typed, which enters back as the same cell"
    );
    app.enter(0, p(3, 0), "7%", RecalcMode::No).unwrap();
    assert_eq!(app.input_text(0, p(3, 0)).unwrap(), "7%");
    app.enter(0, p(2, 0), "'50%", RecalcMode::No).unwrap();
    assert_eq!(
        value_at(&app, 0, p(2, 0)).unwrap(),
        CellValue::Text("50%".into())
    );
}

#[test]
fn a_typed_duration_is_a_number_of_days() {
    let app = App::new();
    let outcome = app.enter(0, p(0, 0), "1 week", RecalcMode::No).unwrap();
    assert_eq!(outcome.kind, Entered::Number);
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(7.0));
    assert_eq!(app.value_text(0, p(0, 0)).unwrap(), "7 days");
    assert_eq!(
        app.input_text(0, p(0, 0)).unwrap(),
        "7",
        "entered back, the number keeps the cell's format"
    );
    app.enter(0, p(1, 0), "'1 week", RecalcMode::No).unwrap();
    assert_eq!(
        value_at(&app, 0, p(1, 0)).unwrap(),
        CellValue::Text("1 week".into())
    );
    for (row, text) in ["1:30", "1 month", "3 business days"].iter().enumerate() {
        let pos = p(2 + row as u32, 0);
        app.enter(0, pos, text, RecalcMode::No).unwrap();
        assert_eq!(
            matches!(value_at(&app, 0, pos).unwrap(), CellValue::Text(_)),
            *text != "1:30",
            "{text}: a clock time stays a time, a month stays text"
        );
    }
}

#[test]
fn a_pasted_column_of_durations_sums_to_days() {
    let app = App::new();
    let rows: Vec<Vec<String>> = ["Duration", "2 days", "90 min", "half day", "1w", "4h"]
        .iter()
        .map(|cell| vec![(*cell).to_owned()])
        .collect();
    app.enter_range(0, p(0, 0), &rows, RecalcMode::No).unwrap();
    app.enter(0, p(6, 0), "=SUM([.A2:.A6])", RecalcMode::No)
        .unwrap();
    let CellValue::Number(total) = value_at(&app, 0, p(6, 0)).unwrap() else {
        panic!("a sum");
    };
    assert!((total - (2.0 + 0.0625 + 0.5 + 7.0 + 1.0 / 6.0)).abs() < 1e-12);
    assert_eq!(app.value_text(0, p(2, 0)).unwrap(), "0.06 days");
    assert_eq!(
        app.lint(&grind_core::lint::Options::default()).diagnostics,
        []
    );
}

/// Only ISO 8601 reads as a date: gene symbols that Excel turns into days (`SEPT2`, `MARCH1`)
/// and day-month spellings stay the text that was typed.
#[test]
fn gene_symbols_and_day_month_text_are_not_dates() {
    let app = App::new();
    for (row, text) in ["SEPT2", "MARCH1", "DEC1", "1-Mar", "2-Sep", "Sep-2", "1/3"]
        .iter()
        .enumerate()
    {
        app.enter(0, p(row as u32, 0), text, RecalcMode::No)
            .unwrap();
        assert_eq!(
            value_at(&app, 0, p(row as u32, 0)).unwrap(),
            CellValue::Text((*text).to_owned()),
            "{text}"
        );
    }
}

#[test]
fn value_text_is_a_formulas_result_not_its_source() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 2.0).unwrap();
    app.enter(0, p(0, 1), "=[.A1]*3", RecalcMode::No).unwrap();
    assert_eq!(app.value_text(0, p(0, 1)).unwrap(), "6");
    assert_eq!(app.input_text(0, p(0, 1)).unwrap(), "=A1*3");
}

/// What an editor shows and what pressing Enter means have to be inverses, or opening a
/// cell and closing it again quietly changes the document. Every kind of cell, in one loop.
#[test]
fn what_an_editor_shows_enters_back_as_the_same_cell() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 5.0).unwrap();
    let cells = [
        (1, "42"),
        (2, "hello"),
        (3, "TRUE"),
        (4, "'007"),      // text that would otherwise read as a number
        (5, "'=SUM(A1)"), // text that would otherwise read as a formula
        (6, "=[.A1]*2"),  // a formula, which comes back in display form
        (7, ""),
    ];
    for (row, input) in cells {
        app.enter(0, p(row, 0), input, RecalcMode::No).unwrap();
    }
    for (row, input) in cells {
        let before = value_at(&app, 0, p(row, 0)).unwrap();
        let shown = app.input_text(0, p(row, 0)).unwrap();
        // The one step a shell always takes: what an editor holds is display form, and
        // `enter` takes the canonical syntax the file stores.
        let typed = if shown.starts_with('=') {
            grind_sheet::formula::display::from_display(&shown).unwrap()
        } else {
            shown.clone()
        };
        app.enter(0, p(row, 0), &typed, RecalcMode::No).unwrap();
        assert_eq!(
            value_at(&app, 0, p(row, 0)).unwrap(),
            before,
            "{input} showed as {shown:?}"
        );
    }
    // A formula is shown the way a formula bar shows one, and stored the way ODF does.
    assert_eq!(app.input_text(0, p(6, 0)).unwrap(), "=A1*2");
    assert_eq!(
        app.formula(0, p(6, 0)).unwrap().as_deref(),
        Some("=[.A1]*2")
    );
}

/// A date-formatted cell edits as the date it displays, not the serial underneath — the
/// same "editor shows what enter takes" guarantee as the loop above, but for a cell whose
/// format says it holds a date rather than a plain number.
#[test]
fn a_date_formatted_cell_is_edited_as_a_date_not_a_serial() {
    let app = App::new();
    app.set_format(
        0,
        p(0, 0),
        p(0, 0),
        Some(grind_sheet::numfmt::preset(
            grind_sheet::numfmt::Kind::Date,
            0,
            false,
            "",
        )),
    )
    .unwrap();
    app.enter(0, p(0, 0), "2027-08-20", RecalcMode::No).unwrap();
    let shown = app.input_text(0, p(0, 0)).unwrap();
    assert_eq!(
        shown, "2027-08-20",
        "the editor should show the date, not its serial"
    );

    let before = value_at(&app, 0, p(0, 0)).unwrap();
    app.enter(0, p(0, 0), &shown, RecalcMode::No).unwrap();
    assert_eq!(
        value_at(&app, 0, p(0, 0)).unwrap(),
        before,
        "re-entering what was shown must round-trip"
    );
}

/// C7 and C8 together: what a toolbar does. A bold button is a read, a field, and a write —
/// and the grid learns about it from the viewport rather than by asking per cell.
#[test]
fn a_style_reads_back_and_rides_in_the_viewport() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.5).unwrap();
    assert_eq!(
        app.style_at(0, p(0, 0)).unwrap(),
        None,
        "a plain cell has no style"
    );
    assert_eq!(app.format_at(0, p(0, 0)).unwrap(), None);

    // Read, merge, write — the flow `set_style`'s docs promise and the one a bold toggle is.
    let mut style = app.style_at(0, p(0, 0)).unwrap().unwrap_or_default();
    style.font_weight = Some("bold".into());
    app.set_style(0, p(0, 0), p(0, 0), Some(style)).unwrap();
    style = app.style_at(0, p(0, 0)).unwrap().unwrap();
    assert_eq!(style.font_weight.as_deref(), Some("bold"));
    style.background = Some("#ffff00".into());
    app.set_style(0, p(0, 0), p(0, 0), Some(style)).unwrap();

    app.set_format(
        0,
        p(0, 0),
        p(0, 0),
        Some(grind_sheet::numfmt::preset(
            grind_sheet::numfmt::Kind::Percentage,
            1,
            false,
            "",
        )),
    )
    .unwrap();
    let format = app.format_at(0, p(0, 0)).unwrap().unwrap();
    assert_eq!(format.kind, grind_sheet::numfmt::Kind::Percentage);

    let v = app.get_viewport(0, 0..2, 0..2).unwrap();
    let seen = v
        .style(0, 0)
        .expect("the styled cell carries its style into the viewport");
    assert_eq!(seen.font_weight.as_deref(), Some("bold"));
    assert_eq!(seen.background.as_deref(), Some("#ffff00"));
    assert_eq!(v.style(1, 1), None, "an unstyled cell");
    assert_eq!(
        v.style(9, 9),
        None,
        "and one outside the viewport, which needs no distinction"
    );
    assert_eq!(
        v.text(0, 0),
        Some("150.0%"),
        "the format is still what decides the text"
    );

    // Clearing is the same call with `None`, and the viewport forgets it too.
    app.set_style(0, p(0, 0), p(0, 0), None).unwrap();
    assert_eq!(app.style_at(0, p(0, 0)).unwrap(), None);
    assert_eq!(app.get_viewport(0, 0..1, 0..1).unwrap().style(0, 0), None);
    assert!(app.style_at(9, p(0, 0)).is_err() && app.format_at(9, p(0, 0)).is_err());
}

/// A style on a cell with nothing in it survives a save **and the next read**, in both forms: the
/// reader keeps a blank's *own* style (`odf/read.rs`, where the bound and its measurement are),
/// and still drops a column default on a blank, where the cost would be.
#[test]
fn a_styled_empty_cell_survives_a_save_and_a_read() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    let boxed = grind_sheet::style::CellStyle {
        font_weight: Some("bold".into()),
        borders: std::array::from_fn(|_| Some("0.74pt solid #000000".into())),
        ..Default::default()
    };
    app.set_style(0, p(4, 0), p(5, 1), Some(boxed.clone()))
        .unwrap();
    for form in [grind_sheet::Form::Flat, grind_sheet::Form::Package] {
        let bytes = app.save_bytes(form).unwrap();
        let back = App::new();
        back.open_bytes("book", &bytes).unwrap();
        for (row, col) in [(4, 0), (4, 1), (5, 0), (5, 1)] {
            assert_eq!(
                back.style_at(0, p(row, col)).unwrap().as_ref(),
                Some(&boxed),
                "{form:?} r{row}c{col}"
            );
        }
        assert_eq!(back.style_at(0, p(3, 0)).unwrap(), None, "{form:?}");
    }
}

/// `doc/dsl.md` §6.5's Rename row, for a named expression: every formula and every other name
/// that uses it follows, in one undo step, and the cached values stay what they were.
#[test]
fn renaming_a_name_carries_every_use_with_it() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 0.2).unwrap();
    app.set_cell(0, p(1, 0), 100.0).unwrap();
    app.set_name("rate", "[.$A$1]").unwrap();
    app.set_name("taxed", "[.$A$2]*(1+rate)").unwrap();
    app.set_formula(0, p(0, 1), "=rate*[.A2]+RATE(1;-1;2)")
        .unwrap();
    app.set_formula(0, p(1, 1), "=taxed").unwrap();
    app.recalc().unwrap();
    let before = app
        .get_viewport(0, 0..2, 1..2)
        .unwrap()
        .text(1, 1)
        .map(str::to_owned);

    assert_eq!(app.rename_name("RATE", "vat").unwrap(), 2, "B1 and `taxed`");
    let names: std::collections::BTreeMap<_, _> = app.names().into_iter().collect();
    assert_eq!(names.get("vat").map(String::as_str), Some("[.$A$1]"));
    assert_eq!(
        names.get("taxed").map(String::as_str),
        Some("[.$A$2]*(1+vat)")
    );
    assert!(!names.contains_key("rate"));
    assert_eq!(
        app.formula(0, p(0, 1)).unwrap().as_deref(),
        Some("=vat*[.A2]+RATE(1;-1;2)"),
        "the function RATE is not the name rate"
    );
    app.recalc().unwrap();
    assert_eq!(
        app.get_viewport(0, 0..2, 1..2)
            .unwrap()
            .text(1, 1)
            .map(str::to_owned),
        before,
        "the answer is the same, because the name means the same"
    );

    // One undo, all of it.
    assert!(app.undo());
    let names: std::collections::BTreeMap<_, _> = app.names().into_iter().collect();
    assert!(names.contains_key("rate") && !names.contains_key("vat"));
    assert_eq!(
        names.get("taxed").map(String::as_str),
        Some("[.$A$2]*(1+rate)")
    );
    assert_eq!(
        app.formula(0, p(0, 1)).unwrap().as_deref(),
        Some("=rate*[.A2]+RATE(1;-1;2)")
    );

    // Refusals: no such name, a clash, and a spelling that is not a name.
    assert!(app.rename_name("nope", "x").is_err());
    assert!(
        app.rename_name("rate", "taxed").is_err(),
        "merging would lose a definition"
    );
    assert!(
        app.rename_name("rate", "B2").is_err(),
        "a cell address is not a name"
    );
    // Only the case: allowed, and every use respelled.
    app.rename_name("rate", "Rate").unwrap();
    assert_eq!(
        app.formula(0, p(0, 1)).unwrap().as_deref(),
        Some("=Rate*[.A2]+RATE(1;-1;2)")
    );
}

/// `doc/dsl.md` §6.5's Inline row, the inverse of extracting a name: the definition is written
/// into every formula and every other name that used it, the name is gone, the answers are the
/// same, and one undo brings all of it back.
#[test]
fn inlining_a_name_writes_it_into_every_use_and_deletes_it() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 0.2).unwrap();
    app.set_cell(0, p(1, 0), 100.0).unwrap();
    app.set_name("rate", "[.$A$1]+0.05").unwrap();
    app.set_name("taxed", "[.$A$2]*(1+rate)").unwrap();
    app.set_formula(0, p(0, 1), "=rate*[.A2]+RATE(1;-1;2)")
        .unwrap();
    app.set_formula(0, p(1, 1), "=taxed").unwrap();
    app.recalc().unwrap();
    let answers = |app: &App| {
        let view = app.get_viewport(0, 0..2, 1..2).unwrap();
        (
            view.text(0, 1).map(str::to_owned),
            view.text(1, 1).map(str::to_owned),
        )
    };
    let before = answers(&app);

    assert_eq!(app.inline_name("RATE").unwrap(), 2, "B1 and `taxed`");
    let names: std::collections::BTreeMap<_, _> = app.names().into_iter().collect();
    assert!(!names.contains_key("rate"));
    assert_eq!(
        names.get("taxed").map(String::as_str),
        Some("[.$A$2]*(1+([.$A$1]+0.05))"),
        "the user's own brackets are kept, and the printer adds none it does not need"
    );
    assert_eq!(
        app.formula(0, p(0, 1)).unwrap().as_deref(),
        Some("=([.$A$1]+0.05)*[.A2]+RATE(1;-1;2)"),
        "bracketed by precedence; the function RATE is not the name rate"
    );
    app.recalc().unwrap();
    assert_eq!(answers(&app), before, "the answers are the same");

    assert!(app.undo());
    let names: std::collections::BTreeMap<_, _> = app.names().into_iter().collect();
    assert_eq!(names.get("rate").map(String::as_str), Some("[.$A$1]+0.05"));
    assert_eq!(
        app.formula(0, p(0, 1)).unwrap().as_deref(),
        Some("=rate*[.A2]+RATE(1;-1;2)")
    );

    // Refusals, each leaving the document as it was.
    assert!(app.inline_name("nope").is_err());
    app.set_name("loop", "loop+1").unwrap();
    assert!(app.inline_name("loop").is_err(), "a name that uses itself");
    app.set_formula(0, p(2, 1), "=rate+").unwrap();
    assert!(
        app.inline_name("rate").is_err(),
        "a formula that does not parse and spells the name would be left as #NAME?"
    );
    assert!(app.names().iter().any(|(n, _)| n == "rate"));
    assert_eq!(
        app.formula(0, p(0, 1)).unwrap().as_deref(),
        Some("=rate*[.A2]+RATE(1;-1;2)")
    );
}

/// A new sheet is offered the first `SheetN` nobody has, compared as sheet names are — without
/// regard to case — rather than `Sheet{count + 1}`, which a document can already hold.
#[test]
fn a_fresh_sheet_name_is_the_first_free_one() {
    let app = App::new();
    assert_eq!(app.fresh_sheet_name(), "Sheet2");
    app.add_sheet("sheet3").unwrap();
    assert_eq!(app.fresh_sheet_name(), "Sheet2", "a gap is filled");
    app.add_sheet("Sheet2").unwrap();
    assert_eq!(
        app.fresh_sheet_name(),
        "Sheet4",
        "and sheet3 counts as Sheet3"
    );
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

/// A cached value written to ten significant digits — what a spreadsheet service exports — is
/// the value its formula computes, not a stale one; a cache that is really wrong still counts.
#[test]
fn a_cache_rounded_to_ten_digits_is_not_stale() {
    let cell = |value: &str| {
        format!(
            r#"<table:table-cell table:formula="of:=1/3" office:value-type="float" office:value="{value}"><text:p>{value}</text:p></table:table-cell>"#
        )
    };
    let xml = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4">
 <office:body><office:spreadsheet><table:table table:name="S">
  <table:table-row>{}{}</table:table-row>
 </table:table></office:spreadsheet></office:body></office:document>"#,
        cell("0.3333333333"),
        cell("0.5")
    );
    let app = App::new();
    app.open_bytes("cache.fods", xml.as_bytes()).unwrap();
    assert_eq!(app.stale().changed, 1, "only the 0.5 is wrong");
}

/// Clone Formatting carries a source's style and number format onto a target, repeated across a
/// larger one, from a single cell at the source's size, onto another sheet too — values untouched,
/// one undo step.
#[test]
fn clone_formatting_repeats_the_source_and_leaves_values_alone() {
    use grind_sheet::numfmt::{Kind, preset};
    let app = App::new();
    let bold = grind_sheet::style::CellStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    app.set_style(0, p(0, 0), p(0, 0), Some(bold.clone()))
        .unwrap();
    let money = preset(Kind::Currency, 2, true, "€");
    app.set_format(0, p(0, 1), p(0, 1), Some(money.clone()))
        .unwrap();
    app.enter(0, p(3, 0), "42", RecalcMode::No).unwrap();
    app.set_format(
        0,
        p(3, 0),
        p(3, 0),
        Some(preset(Kind::Percentage, 0, false, "")),
    )
    .unwrap();

    // A1:B1 → A3:D4: the 1×2 source four times.
    let changed = app
        .clone_formatting((0, p(0, 0), p(0, 1)), (0, p(2, 0), p(3, 3)))
        .unwrap();
    assert_eq!(changed, 8);
    for row in 2..=3 {
        for col in [0, 2] {
            assert_eq!(app.style_at(0, p(row, col)).unwrap().as_ref(), Some(&bold));
            assert_eq!(app.format_at(0, p(row, col)).unwrap(), None, "{row},{col}");
        }
        for col in [1, 3] {
            assert_eq!(app.style_at(0, p(row, col)).unwrap(), None);
            assert_eq!(
                app.format_at(0, p(row, col)).unwrap().as_ref(),
                Some(&money)
            );
        }
    }
    assert_eq!(app.input_text(0, p(3, 0)).unwrap(), "42");

    assert!(app.undo());
    assert_eq!(app.style_at(0, p(2, 0)).unwrap(), None);
    assert_eq!(
        app.format_at(0, p(3, 0)).unwrap().map(|f| f.kind),
        Some(Kind::Percentage)
    );

    // One cell picked: the source's size from there, on another sheet.
    let data = app.add_sheet("Data").unwrap();
    let changed = app
        .clone_formatting((0, p(0, 0), p(0, 1)), (data, p(5, 5), p(5, 5)))
        .unwrap();
    assert_eq!(changed, 2);
    assert_eq!(app.style_at(data, p(5, 5)).unwrap().as_ref(), Some(&bold));
    assert_eq!(app.format_at(data, p(5, 6)).unwrap().as_ref(), Some(&money));
    assert_eq!(app.format_at(data, p(5, 7)).unwrap(), None);
    // Again: nothing left to change, no undo step.
    let before = app.can_undo();
    assert_eq!(
        app.clone_formatting((0, p(0, 0), p(0, 1)), (data, p(5, 5), p(5, 5)))
            .unwrap(),
        0
    );
    assert_eq!(app.can_undo(), before);
}

/// What a spreadsheet says about itself, as the file it was read from has it — what every
/// window's Document Properties shows.
#[test]
fn a_spreadsheet_reads_its_metadata() {
    let app = grind_sheet::App::new();
    assert_eq!(
        app.meta(),
        grind_core::odf::Meta::default(),
        "a new one says nothing"
    );
    let bytes = app.save_bytes(grind_sheet::Form::Flat).unwrap();
    let changes = grind_core::odf::MetaChanges {
        title: Some("Budget".into()),
        keywords: Some(vec!["money".into()]),
        ..Default::default()
    };
    let bytes = changes.apply(&bytes).unwrap();
    let app = grind_sheet::App::new();
    app.open_bytes("budget.fods", &bytes).unwrap();
    assert_eq!(
        app.meta().rows(),
        [
            ("Title", "Budget".to_owned()),
            ("Keywords", "money".to_owned())
        ]
    );
}

#[test]
fn a_spreadsheet_sets_its_properties_as_one_undo_step() {
    let app = grind_sheet::App::new();
    app.set_meta(&grind_core::odf::MetaChanges {
        title: Some("Budget".into()),
        keywords: Some(vec!["money".into()]),
        ..Default::default()
    })
    .unwrap();
    for form in [grind_sheet::Form::Flat, grind_sheet::Form::Package] {
        let saved = grind_core::odf::Meta::read(&app.save_bytes(form).unwrap()).unwrap();
        assert_eq!(saved.title.as_deref(), Some("Budget"), "{form:?}");
        assert_eq!(saved.keywords, ["money"], "{form:?}");
    }
    assert!(app.undo());
    assert_eq!(app.meta(), grind_core::odf::Meta::default());
}

#[test]
fn an_error_names_the_text_cell_that_caused_it() {
    let app = App::new();
    app.set_cell(0, p(3, 1), "n/a").unwrap();
    app.enter(0, p(0, 0), "=[.B4]*2", RecalcMode::Document)
        .unwrap();
    let (status, sheet, at) = grind_sheet::verbs::error_status(&app, 0, p(0, 0)).unwrap();
    assert_eq!(status, r#"B4 is text: "n/a""#);
    assert_eq!((sheet, at), (0, p(3, 1)));

    // A formula that does not fail, and a plain value, explain nothing.
    app.enter(0, p(0, 1), "=1+1", RecalcMode::Document).unwrap();
    assert!(grind_sheet::verbs::error_status(&app, 0, p(0, 1)).is_none());
    assert!(grind_sheet::verbs::error_status(&app, 0, p(3, 1)).is_none());

    // A cause on another sheet is named with its sheet.
    assert_eq!(app.add_sheet("Rates").unwrap(), 1);
    app.set_cell(1, p(0, 0), "tbd").unwrap();
    app.enter(0, p(1, 0), "=[$Rates.A1]+1", RecalcMode::Document)
        .unwrap();
    let (status, sheet, at) = grind_sheet::verbs::error_status(&app, 0, p(1, 0)).unwrap();
    assert_eq!(status, r#"Rates.A1 is text: "tbd""#);
    assert_eq!((sheet, at), (1, p(0, 0)));

    // A one-string status bar says it before the number spelling, for one cell only.
    let one = grind_sheet::nav::Selection::at(p(0, 0));
    assert_eq!(
        grind_sheet::place::status_and_numbers(&app, 0, one),
        format!(
            "B4 is text: \"n/a\"  \u{b7}  {}",
            grind_sheet::locale::badge(app.locale().as_ref())
        )
    );
    let two = grind_sheet::nav::Selection {
        anchor: p(0, 0),
        active: p(1, 0),
    };
    assert!(grind_sheet::place::error_cause(&app, 0, two).is_none());
}

#[test]
fn first_row_is_header_recognises_headings_and_skips_titles_and_lists() {
    let app = App::new();
    assert!(!app.first_row_is_header(0), "empty sheet");

    // Text over numbers: row 1 reads as headings and is offered until frozen.
    app.set_cell(0, p(0, 0), "Item").unwrap();
    app.set_cell(0, p(0, 1), "Amount").unwrap();
    app.set_cell(0, p(1, 0), "Rent").unwrap();
    app.set_cell(0, p(1, 1), 1200.0).unwrap();
    assert!(app.first_row_is_header(0));
    assert!(grind_sheet::verbs::should_offer_freeze_header(&app, 0));

    // Freezing column A alone keeps offering row 1, and accepting keeps column A frozen.
    app.set_frozen(0, 0, 1).unwrap();
    assert!(grind_sheet::verbs::should_offer_freeze_header(&app, 0));
    grind_sheet::verbs::freeze_first_row(&app, 0).unwrap();
    assert_eq!(app.frozen(0).unwrap(), (1, 1));
    assert!(!grind_sheet::verbs::should_offer_freeze_header(&app, 0));

    // A lone title in A1 over a wider row of headings in row 2 is not a heading row.
    let titled = App::new();
    titled.set_cell(0, p(0, 0), "Budget 2026").unwrap();
    titled.set_cell(0, p(1, 0), "Item").unwrap();
    titled.set_cell(0, p(1, 1), "Amount").unwrap();
    titled.set_cell(0, p(2, 0), "Rent").unwrap();
    titled.set_cell(0, p(2, 1), 1200.0).unwrap();
    assert!(!titled.first_row_is_header(0));

    // A title separated by a blank row from the table is not a heading row either.
    let gapped = App::new();
    gapped.set_cell(0, p(0, 0), "Title").unwrap();
    gapped.set_cell(0, p(0, 1), "2026").unwrap();
    gapped.set_cell(0, p(2, 0), "Item").unwrap();
    gapped.set_cell(0, p(2, 1), "Amount").unwrap();
    gapped.set_cell(0, p(3, 0), "Rent").unwrap();
    gapped.set_cell(0, p(3, 1), 1200.0).unwrap();
    assert!(!gapped.first_row_is_header(0));

    // A plain list of names has no heading row.
    let names = App::new();
    names.set_cell(0, p(0, 0), "Alice").unwrap();
    names.set_cell(0, p(1, 0), "Bob").unwrap();
    assert!(!names.first_row_is_header(0));
}

/// A document is written to a file, in the form its name says, and remembers the form it was
/// read in.
#[test]
fn a_document_is_written_where_it_is_told_and_knows_its_form() {
    use grind_sheet::Form;
    let dir = std::env::temp_dir().join(format!("grind-sheet-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("written.fods");
    let app = App::new();
    app.set_cell(0, p(0, 0), 7.0).unwrap();
    let doc = grind_sheet::read_bytes("x.fods", &app.save_bytes(Form::Flat).unwrap()).unwrap();
    grind_sheet::write_file(&doc, &path, Form::Package).unwrap();
    let back = App::new();
    back.open_bytes("written.fods", &std::fs::read(&path).unwrap())
        .unwrap();
    assert_eq!(value_at(&back, 0, p(0, 0)).unwrap(), CellValue::Number(7.0));
    assert_eq!(back.source_form(), Some(Form::Flat), "the name said flat");
    assert_eq!(App::new().source_form(), None);
    std::fs::remove_dir_all(&dir).ok();
}

#[test]
fn a_fill_to_the_side_shifts_columns_by_how_far_it_went() {
    let app = App::new();
    app.set_formula(0, p(0, 2), "=[.A1]").unwrap();
    app.fill(0, p(0, 2), p(0, 3), p(1, 4), RecalcMode::No)
        .unwrap();
    assert_eq!(app.formula(0, p(0, 3)).unwrap().unwrap(), "=[.B1]");
    assert_eq!(app.formula(0, p(1, 4)).unwrap().unwrap(), "=[.C2]");
}

#[test]
fn a_formula_is_checked_without_being_entered() {
    let app = App::new();
    assert!(app.check_formula("=SUM([.A1:.A3])").is_ok());
    assert!(app.check_formula("=SUM([.A1:.A3]").is_err());
}

/// Finding nothing is no edit, so it settles no debt of stale formulas either.
#[test]
fn replacing_nothing_recalculates_nothing() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]*10").unwrap();
    app.set_cell(0, p(0, 0), 2.0).unwrap();
    let search = grind_sheet::find::Search::new("absent");
    let done = app.replace(&search, "x", RecalcMode::Document).unwrap();
    assert_eq!((done.cells, done.recalc), (0, None));
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(10.0));
}

/// A replacement in more cells than one edit may touch is refused, and changes none of them.
#[test]
fn a_replacement_stops_at_the_limit() {
    let limit = grind_sheet::MAX_EDITED_CELLS as u32;
    let mut document = grind_sheet::Document::default();
    for row in 0..limit {
        document.sheets[0].set(p(row, 0), "a".into());
    }
    document.sheets[0].set(p(0, 1), "a".into());
    let app = App::new();
    app.open_document(document).unwrap();
    let search = grind_sheet::find::Search::new("a");
    assert!(app.replace(&search, "b", RecalcMode::No).is_err());
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::from("a"));
}

#[test]
fn the_last_sheet_shown_stays_and_a_hidden_one_may_go() {
    let app = App::new();
    app.add_sheet("Hidden").unwrap();
    app.set_sheet_hidden(1, true).unwrap();
    assert!(app.remove_sheet(0).is_err());
    app.remove_sheet(1).unwrap();
    assert_eq!(app.sheet_count(), 1);
}

#[test]
fn a_window_opens_on_the_first_sheet_shown() {
    let app = App::new();
    assert_eq!(app.first_shown_sheet(), 0);
    app.add_sheet("Second").unwrap();
    app.set_sheet_hidden(0, true).unwrap();
    assert_eq!(app.first_shown_sheet(), 1);
}

#[test]
fn freezing_a_whole_sheet_either_way_is_refused() {
    let app = App::new();
    assert!(app.set_frozen(0, grind_sheet::MAX_ROWS, 0).is_err());
    assert!(app.set_frozen(0, 0, grind_sheet::MAX_COLS).is_err());
    app.set_frozen(0, 1, 1).unwrap();
}

/// A selection may be as large as one edit, and no larger; an edit of nothing is no step to undo.
#[test]
fn a_selection_stops_at_the_limit_and_clearing_blanks_is_no_step() {
    let app = App::new();
    let rows = (grind_sheet::MAX_EDITED_CELLS / 2) as u32;
    assert_eq!(app.clear_range(0, p(0, 0), p(rows - 1, 1)).unwrap(), 0);
    assert!(app.clear_range(0, p(0, 0), p(rows, 1)).is_err());
    assert_eq!(app.undo_name(), None);
}

/// Turning deferral off forgets what was owed; turning it on again does not.
#[test]
fn what_is_owed_lasts_as_long_as_deferring_does() {
    let app = App::new();
    app.defer_recalc(true);
    app.enter(0, p(0, 0), "1", RecalcMode::Document).unwrap();
    app.defer_recalc(true);
    assert!(app.take_recalc_owed());
    app.enter(0, p(0, 0), "2", RecalcMode::Document).unwrap();
    app.defer_recalc(false);
    assert!(!app.take_recalc_owed());
}

/// Not merged, a recalculation in place is a step of its own; with nothing to change it is none;
/// and one that would spoil a value is written only when forced.
#[test]
fn a_recalculation_in_place_is_written_when_it_should_be() {
    let app = App::new();
    let in_place = |merge, force| {
        app.recalc_in_place(merge, force, |_, _| {})
            .unwrap()
            .unwrap()
    };
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]*10").unwrap();
    app.set_cell(0, p(0, 0), 2.0).unwrap();
    assert_eq!(in_place(false, false).changed, 1);
    assert_eq!(in_place(false, false).changed, 0);
    app.undo();
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(2.0));
    assert_eq!(value_at(&app, 0, p(1, 0)).unwrap(), CellValue::Number(10.0));

    app.set_formula(0, p(1, 0), "=NOSUCHFUNCTION()").unwrap();
    app.set_cell(0, p(1, 0), 5.0).unwrap();
    app.set_formula(0, p(2, 0), "=NOSUCHFUNCTION()").unwrap();
    let mut document = grind_sheet::Document::default();
    document.sheets[0].set(p(0, 0), 5.0.into());
    document.sheets[0].set_formula(p(0, 0), "=NOSUCHFUNCTION()".to_owned());
    let bytes = grind_sheet::write_bytes(&document, grind_sheet::Form::Flat).unwrap();
    app.open_bytes("spoiled.fods", &bytes).unwrap();
    assert_eq!(in_place(false, false).spoiled, 1);
    assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Number(5.0));
    in_place(false, true);
    assert_eq!(
        value_at(&app, 0, p(0, 0)).unwrap(),
        CellValue::from("#NAME?")
    );
}

/// The progress counts every cell a recalculation computes, an array formula's own among them.
#[test]
fn a_recalculation_says_how_far_it_is() {
    let mut document = grind_sheet::Document::default();
    let sheet = &mut document.sheets[0];
    for row in 0..5_000 {
        sheet.set_formula(p(row, 0), "=1".to_owned());
    }
    sheet.set_formula(p(0, 1), "=[.A1:.A3]".to_owned());
    sheet.set_matrix(p(0, 1), Some(grind_sheet::Span { cols: 1, rows: 3 }));
    let bytes = grind_sheet::write_bytes(&document, grind_sheet::Form::Flat).unwrap();
    let app = App::new();
    app.open_bytes("long.fods", &bytes).unwrap();
    let mut said = Vec::new();
    app.recalc_in_place(false, false, |done, total| said.push((done, total)))
        .unwrap();
    assert_eq!(said, [(2048, 5_003), (4096, 5_003)]);
}

/// Ten digits of a large number are as good as ten of a small one.
#[test]
fn a_large_cache_rounded_to_ten_digits_is_not_stale() {
    let mut document = grind_sheet::Document::default();
    let sheet = &mut document.sheets[0];
    sheet.set_formula(p(0, 0), "=1000000/3".to_owned());
    sheet.set(p(0, 0), 333_333.333_3.into());
    let bytes = grind_sheet::write_bytes(&document, grind_sheet::Form::Flat).unwrap();
    let app = App::new();
    app.open_bytes("cache.fods", &bytes).unwrap();
    assert_eq!(app.stale().changed, 0);
}

/// Saved anonymously, a file names nobody; a projection is saved as it is either way.
#[test]
fn an_anonymous_save_names_nobody() {
    use grind_sheet::Form;
    let app = App::new();
    app.set_meta(&grind_core::odf::MetaChanges {
        author: Some("Ada".to_owned()),
        title: Some("Accounts".to_owned()),
        ..Default::default()
    })
    .unwrap();
    let names = |form| {
        let bytes = app.save_bytes(form).unwrap();
        String::from_utf8(bytes).unwrap().contains("Ada")
    };
    assert!(names(Form::Flat));
    let plain = app.save_bytes(Form::Projection).unwrap();
    app.set_anonymous(true);
    assert!(!names(Form::Flat));
    assert_eq!(app.save_bytes(Form::Projection).unwrap(), plain);
    app.set_anonymous(false);
    assert!(names(Form::Flat));
}

#[test]
fn a_document_read_from_a_projection_knows_where_its_cells_are_written() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0).unwrap();
    assert_eq!(app.source_anchors(), []);
    let text = app.project().text().to_owned();
    let read = App::new();
    read.open_bytes("a.grind", text.as_bytes()).unwrap();
    assert_ne!(read.source_anchors(), []);
}

/// The far corner of a sheet can be looked at, a whole column can, and a view without columns
/// holds nothing.
#[test]
fn a_viewport_is_as_large_as_what_it_covers() {
    let app = App::new();
    let (rows, cols) = (grind_sheet::MAX_ROWS, grind_sheet::MAX_COLS);
    let corner = app
        .get_viewport(0, rows - 100..rows, cols - 100..cols)
        .unwrap();
    assert!(corner.get(rows - 1, cols - 1).is_some());
    assert!(app.get_viewport(0, 0..rows, 0..1).is_ok());
    app.merge(0, p(0, 0), p(1, 1)).unwrap();
    let none = app.get_viewport(0, 0..4, 0..0).unwrap();
    assert_eq!(none.merges(), []);
}

/// Merges and checkboxes come with the view they are in, not with its neighbour's.
#[test]
fn a_viewport_brings_only_what_reaches_into_it() {
    let app = App::new();
    app.merge(0, p(4, 0), p(5, 0)).unwrap();
    app.merge(0, p(0, 4), p(0, 5)).unwrap();
    app.merge(0, p(3, 3), p(9, 9)).unwrap();
    for at in [p(1, 1), p(1, 7), p(7, 1)] {
        app.set_checkbox(0, at, Some(grind_sheet::Checkbox::default()))
            .unwrap();
    }
    let view = app.get_viewport(0, 0..4, 0..4).unwrap();
    let merges: Vec<Pos> = view.merges().iter().map(|m| m.anchor).collect();
    assert_eq!(merges, [p(3, 3)]);
    assert!(view.checkbox(1, 1).is_some());
    assert!(view.checkbox(1, 7).is_none());
    assert!(view.checkbox(7, 1).is_none());
}

/// A shell draws a cell that names no size in its own font, so a document set in 12 points hands
/// its sizes out against 12.
#[test]
fn sizes_are_handed_out_against_the_documents_own() {
    let sized = |points: &str| {
        let app = App::new();
        app.set_cell(0, p(0, 0), 1.0).unwrap();
        let style = grind_sheet::style::CellStyle {
            font_size: Some("24pt".to_owned()),
            ..Default::default()
        };
        app.set_style(0, p(0, 0), p(0, 0), Some(style)).unwrap();
        let text = String::from_utf8(app.save_bytes(grind_sheet::Form::Flat).unwrap()).unwrap();
        let default = format!(
            r#"<office:styles><style:default-style style:family="table-cell"><style:text-properties fo:font-size="{points}"/></style:default-style></office:styles><office:automatic-styles>"#
        );
        let text = text.replacen("<office:automatic-styles>", &default, 1);
        assert!(text.contains(&default), "{text}");
        let read = App::new();
        read.open_bytes("sized.fods", text.as_bytes()).unwrap();
        let view = read.get_viewport(0, 0..1, 0..1).unwrap();
        let size = view.style(0, 0).unwrap().font_size.clone().unwrap();
        (read.default_font_pt(), size)
    };
    assert_eq!(sized("10pt"), (10.0, "24pt".to_owned()));
    assert_eq!(sized("20pt"), (20.0, "12pt".to_owned()));
}

#[test]
fn a_document_is_compared_with_an_earlier_one() {
    let (before, after) = (App::new(), App::new());
    after.set_cell(0, p(0, 0), 1.0).unwrap();
    assert!(!after.diff(&before).is_empty());
    assert!(after.diff(&after).is_empty());
}

#[test]
fn every_calculated_cell_is_listed() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 3.0).unwrap();
    app.set_formula(0, p(1, 0), "=[.A1]/2").unwrap();
    app.add_sheet("Second").unwrap();
    app.set_formula(1, p(0, 1), "=SUM([Sheet1.A1:.A2])")
        .unwrap();
    let listed: Vec<String> = app
        .calculations()
        .iter()
        .map(|c| {
            format!(
                "{} {} {} {:?}",
                c.address(),
                c.formula,
                c.value,
                c.functions
            )
        })
        .collect();
    assert_eq!(
        listed,
        [
            "Sheet1.A2 =A1/2 1.5 []",
            "Second.B1 =SUM(Sheet1.A1:A2) 4.5 [\"SUM\"]"
        ]
    );
}

/// A number read the other way round is said once for the entry, with how many more there were.
#[test]
fn an_entry_says_what_it_read_another_way() {
    let app = App::new();
    let note = |values: &[&str]| {
        let rows: Vec<Vec<String>> = values.iter().map(|v| vec![(*v).to_owned()]).collect();
        app.enter_range(0, p(0, 0), &rows, RecalcMode::No)
            .unwrap()
            .note(None)
    };
    assert_eq!(note(&["1.5"]), None);
    let one = note(&["1,5"]).unwrap();
    assert!(one.starts_with("Read 1,5 as 1.5"), "{one}");
    let more = |n: &str| Some(format!("{one} ({n} read the same way.)"));
    assert_eq!(note(&["1,5", "2,5"]), more("One more cell was"));
    assert_eq!(note(&["1,5", "2,5", "3,5"]), more("2 more cells were"));
}

#[test]
fn a_logical_is_typed_either_way() {
    let app = App::new();
    for (typed, value) in [
        ("TRUE", true),
        ("true", true),
        ("FALSE", false),
        ("false", false),
    ] {
        app.enter(0, p(0, 0), typed, RecalcMode::No).unwrap();
        assert_eq!(value_at(&app, 0, p(0, 0)).unwrap(), CellValue::Bool(value));
    }
}

/// A linked checkbox shows the cell it is linked to, on whichever sheet that is.
#[test]
fn a_checkbox_shows_the_cell_it_is_linked_to() {
    let app = App::new();
    app.add_sheet("Other").unwrap();
    app.set_cell(0, p(5, 0), false).unwrap();
    app.set_cell(1, p(5, 0), true).unwrap();
    for (at, sheet) in [(p(0, 0), None), (p(0, 1), Some("Other".to_owned()))] {
        let link = Some(grind_sheet::Link {
            sheet,
            pos: p(5, 0),
        });
        let checkbox = grind_sheet::Checkbox {
            link,
            ..Default::default()
        };
        app.set_checkbox(0, at, Some(checkbox)).unwrap();
    }
    let view = app.get_viewport(0, 0..1, 0..2).unwrap();
    assert_eq!(view.checkbox(0, 0), Some(false));
    assert_eq!(view.checkbox(0, 1), Some(true));
}

#[test]
fn a_name_with_a_space_beside_it_is_refused() {
    let app = App::new();
    assert!(app.set_name(" rate", "0.19").is_err());
    assert!(app.set_name("rate ", "0.19").is_err());
    app.set_name("rate", "0.19").unwrap();
}

#[test]
fn a_document_with_new_properties_is_written_as_a_projection() {
    let app = App::new();
    let changes = grind_core::odf::MetaChanges {
        title: Some("Accounts".to_owned()),
        ..Default::default()
    };
    app.set_meta(&changes).unwrap();
    let text = app.save_bytes(grind_sheet::Form::Projection).unwrap();
    assert_eq!(String::from_utf8(text).unwrap(), app.project().text());
}

struct Dictionary;

impl grind_sheet::Lexicon for Dictionary {
    fn knows(&self, word: &str) -> bool {
        word != "speling"
    }
    fn suggest(&self, _: &str) -> Vec<String> {
        Vec::new()
    }
    fn language(&self) -> &'static str {
        "en-GB"
    }
}

/// A misspelt word is marked where the cell shows it, after what its number format puts in front.
#[test]
fn a_misspelt_word_is_marked_where_it_is_shown() {
    use grind_core::spell::Spelled;
    let app = App::new();
    app.set_cell(0, p(0, 0), "my speling").unwrap();
    let format = grind_sheet::numfmt::of_code("\"Nº: \"@").format.unwrap();
    app.set_format(0, p(0, 0), p(0, 0), Some(format)).unwrap();
    assert_eq!(Spelled::spelling_language(&app), None);
    Spelled::set_lexicon(&app, Some(Arc::new(Dictionary)));
    assert_eq!(Spelled::spelling_language(&app).as_deref(), Some("en-GB"));
    let view = app.get_viewport(0, 0..1, 0..1).unwrap();
    assert_eq!(view.text(0, 0).unwrap(), "Nº: my speling");
    let [range] = view.misspelt(0, 0) else {
        panic!("one word is misspelt");
    };
    assert_eq!(*range, 7..14);
}

/// Only a plain number in the General format may be shown shorter to fit its column.
#[test]
fn a_general_number_has_shorter_spellings() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 1.0 / 3.0).unwrap();
    app.set_cell(0, p(0, 1), "0.3333333333").unwrap();
    app.enter(0, p(0, 2), "33.3333%", RecalcMode::No).unwrap();
    let view = app.get_viewport(0, 0..1, 0..3).unwrap();
    let shorter = [0, 1, 2].map(|col| !view.narrower(0, col).is_empty());
    assert_eq!(shorter, [true, false, false]);
}

/// Completion offers what was typed in the column, not what a formula made or a number shows.
#[test]
fn completion_offers_typed_text() {
    let app = App::new();
    app.set_cell(0, p(0, 0), "Hardware").unwrap();
    app.set_cell(0, p(1, 0), 12.0).unwrap();
    app.set_formula(0, p(2, 0), "=\"Harbour\"").unwrap();
    app.set_cell(0, p(2, 0), "Harbour").unwrap();
    assert_eq!(
        app.text_completion(0, p(3, 0), "har").as_deref(),
        Some("Hardware")
    );
    assert_eq!(app.text_completion(0, p(3, 0), "1"), None);
    assert_eq!(app.text_completion(0, p(3, 1), "har"), None);
}

#[test]
fn removing_a_chart_that_is_not_there_is_an_error() {
    assert!(App::new().remove_chart(0, 0).is_err());
}

/// A source of several rows and columns away from the corner repeats in step, and as many cells
/// as one request may format are taken.
#[test]
fn clone_formatting_repeats_a_block_from_anywhere() {
    use grind_sheet::numfmt::{Kind, preset};
    let app = App::new();
    let format = |row: u32, col: u32| {
        preset(
            Kind::Number,
            u8::try_from(row * 2 + col).unwrap(),
            false,
            "",
        )
    };
    for (row, col) in [(0, 0), (0, 1), (1, 0), (1, 1)] {
        let at = p(4 + row, 3 + col);
        app.set_format(0, at, at, Some(format(row, col))).unwrap();
    }
    let sheet = app.add_sheet("Data").unwrap();
    let changed = app
        .clone_formatting((0, p(4, 3), p(5, 4)), (sheet, p(1, 2), p(3, 5)))
        .unwrap();
    assert_eq!(changed, 12);
    for row in 0..3 {
        for col in 0..4 {
            assert_eq!(
                app.format_at(sheet, p(1 + row, 2 + col)).unwrap(),
                Some(format(row % 2, col % 2)),
                "{row},{col}"
            );
        }
    }

    // 4096 by 256 is the limit exactly; one row more is refused, whatever its target.
    let one = (sheet, p(9, 9), p(9, 9));
    let most = app.clone_formatting((sheet, p(50, 50), p(4145, 305)), one);
    assert_eq!(most.unwrap(), 0);
    let error = app
        .clone_formatting((sheet, p(50, 50), p(4146, 305)), one)
        .unwrap_err();
    assert!(error.to_string().starts_with("1048832 is more"), "{error}");
}

/// 1024 rows or columns at once, and not one more.
#[test]
fn a_run_of_tracks_is_bounded() {
    let app = App::new();
    let size = || Some("2cm".to_owned());
    let plan = |widths: u32, rows: u32| grind_sheet::fit::Plan {
        widths: (0..widths).map(|col| (col, None)).collect(),
        rows: (0..rows).collect(),
    };
    for (run, may) in [(1024, true), (1025, false)] {
        assert_eq!(app.set_col_width(0, 0..run, size()).is_ok(), may);
        assert_eq!(app.set_row_height(0, 0..run, size()).is_ok(), may);
        assert_eq!(app.set_col_hidden(0, 0..run, true).is_ok(), may);
        assert_eq!(app.set_row_hidden(0, 0..run, true).is_ok(), may);
        assert_eq!(app.fit(0, plan(run, 0)).is_ok(), may);
        assert_eq!(app.fit(0, plan(0, run)).is_ok(), may);
    }
    for no_size in ["0cm", "-1cm", "wide"] {
        let refused = app.set_col_width(0, 0..1, Some(no_size.to_owned()));
        assert!(refused.is_err(), "{no_size}");
    }
}

/// A fit offers its undo when it changed something, and a row it gives its height back is no
/// longer a measured one.
#[test]
fn a_fit_offers_its_undo_and_forgets_the_rows_it_gave_back() {
    let xml = "<office:document xmlns:office='urn:oasis:names:tc:opendocument:xmlns:office:1.0' \
        xmlns:table='urn:oasis:names:tc:opendocument:xmlns:table:1.0' \
        xmlns:text='urn:oasis:names:tc:opendocument:xmlns:text:1.0' \
        xmlns:style='urn:oasis:names:tc:opendocument:xmlns:style:1.0' \
        xmlns:fo='urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0' \
        office:version='1.4' office:mimetype='application/vnd.oasis.opendocument.spreadsheet'>\
        <office:automatic-styles><style:style style:name='r' style:family='table-row'>\
        <style:table-row-properties style:row-height='9mm' style:use-optimal-row-height='true'/>\
        </style:style></office:automatic-styles>\
        <office:body><office:spreadsheet><table:table table:name='S'>\
        <table:table-row table:style-name='r' table:number-rows-repeated='2'><table:table-cell \
        office:value-type='string'><text:p>x</text:p></table:table-cell></table:table-row>\
        </table:table></office:spreadsheet></office:body></office:document>";
    let app = App::new();
    app.open_bytes("book.fods", xml.as_bytes()).unwrap();
    let measured = |app: &App| {
        app.measured_rows(0)
            .unwrap()
            .into_iter()
            .collect::<Vec<_>>()
    };
    assert_eq!(measured(&app), [0, 1]);
    let plan = || grind_sheet::fit::Plan {
        widths: Vec::new(),
        rows: vec![1],
    };
    app.show_fit(0, plan()).unwrap();
    assert_eq!(measured(&app), [0]);
    assert_eq!(app.fit(0, plan()).unwrap(), 1);
    assert_eq!(
        app.undo_offer().map(|offer| offer.said).as_deref(),
        Some("Fitted 1 row(s) and column(s) to their content")
    );
    app.set_cell(0, p(5, 5), 1.0).unwrap();
    assert_eq!(app.fit(0, plan()).unwrap(), 0);
    assert_eq!(app.undo_offer(), None, "nothing was fitted");
}

#[test]
fn a_merge_may_reach_the_last_row_and_column_and_no_further() {
    let app = App::new();
    let last = p(grind_sheet::MAX_ROWS - 1, grind_sheet::MAX_COLS - 1);
    assert!(app.merge(0, p(last.row - 1, last.col - 1), last).unwrap());
    for past in [p(last.row + 1, 1), p(1, last.col + 1)] {
        assert!(app.merge(0, p(0, 0), past).is_err(), "{past:?}");
    }
}

#[test]
fn completion_prefers_the_closest_entry_above() {
    let app = App::new();
    for (row, text) in [(0, "Harbour"), (2, "Hardware"), (6, "Harvest"), (7, "Harp")] {
        app.set_cell(0, p(row, 0), text).unwrap();
    }
    let offered = |row: u32, prefix: &str| app.text_completion(0, p(row, 0), prefix);
    assert_eq!(offered(4, "har").as_deref(), Some("Hardware"));
    assert_eq!(offered(4, "harb").as_deref(), Some("Harbour"));
    assert_eq!(offered(4, "harp").as_deref(), None, "all of it is typed");
    assert_eq!(offered(4, "HARV").as_deref(), Some("Harvest"));
    assert_eq!(offered(0, "har").as_deref(), Some("Hardware"), "not itself");
    assert_eq!(offered(4, ""), None);
    assert_eq!(offered(4, "x"), None);
}

/// Headings are told from a title by what row 2 holds, and a filter's header row is one whatever
/// is in it.
#[test]
fn a_title_a_result_and_a_filter_are_told_from_headings() {
    let filled = |cells: &[(u32, u32, &str)]| {
        let app = App::new();
        for (row, col, text) in cells {
            app.enter(0, p(*row, *col), text, RecalcMode::Document)
                .unwrap();
        }
        app
    };
    let title = filled(&[
        (0, 1, "Budget"),
        (1, 0, "Item"),
        (1, 1, "Count"),
        (1, 2, "Price"),
        (2, 0, "Rent"),
        (2, 1, "1"),
        (2, 2, "900"),
    ]);
    assert!(!title.first_row_is_header(0));
    // One heading over one column of text, a result beside it: row 2 is data.
    let one = filled(&[
        (0, 0, "Name"),
        (1, 0, "Ada"),
        (1, 1, "=\"a\"&\"b\""),
        (2, 1, "4"),
    ]);
    assert!(one.first_row_is_header(0));
    // Two headings over a row of text, a number further down.
    let text = filled(&[
        (0, 0, "Name"),
        (0, 1, "Age"),
        (1, 0, "Ada"),
        (1, 1, "unknown"),
        (2, 0, "Alan"),
        (2, 1, "41"),
    ]);
    assert!(text.first_row_is_header(0));

    let filter = |row: u32, contains_header: bool| {
        let app = filled(&[(0, 0, "1"), (1, 0, "2"), (2, 0, "3")]);
        app.set_filter(
            0,
            Some(grind_sheet::Filter {
                start: p(row, 0),
                end: p(2, 0),
                contains_header,
                name: grind_sheet::filter::ANONYMOUS.to_owned(),
                buttons: true,
                keep: std::collections::BTreeMap::new(),
            }),
        )
        .unwrap();
        app.first_row_is_header(0)
    };
    assert!(filter(0, true));
    assert!(!filter(1, true), "the filter's header is further down");
    assert!(!filter(0, false), "the filter has no header");
}

/// Away from A1, a block repeated over a selection and a block pasted from one cell.
#[test]
fn a_paste_operation_lines_up_with_the_selections_first_cell() {
    use grind_sheet::clip::Operation;
    let app = App::new();
    for row in 0..8 {
        for col in 0..8 {
            app.set_cell(0, p(row, col), 0.0).unwrap();
        }
    }
    let block = [["1", "2"], ["3", "4"]].map(|row| row.map(str::to_owned).to_vec());
    let paste = |start, end, rows: &[Vec<String>]| {
        app.paste_operation(0, start, end, rows, Operation::Add, RecalcMode::No)
            .unwrap()
    };
    assert_eq!(paste(p(1, 1), p(3, 4), &block).cells, 12);
    let row = |row| {
        let shown: Vec<String> = (0..8)
            .map(|col| app.value_text(0, p(row, col)).unwrap())
            .collect();
        shown.join(" ")
    };
    assert_eq!(row(0), "0 0 0 0 0 0 0 0");
    assert_eq!(row(1), "0 1 2 1 2 0 0 0");
    assert_eq!(row(2), "0 3 4 3 4 0 0 0");
    assert_eq!(row(3), "0 1 2 1 2 0 0 0");
    assert_eq!(paste(p(5, 5), p(5, 5), &block).cells, 4);
    assert_eq!(
        (row(5), row(6)),
        ("0 0 0 0 0 1 2 0".into(), "0 0 0 0 0 3 4 0".into())
    );

    let nothing = paste(p(2, 2), p(2, 2), &[vec![]]);
    assert_eq!((nothing.kind, nothing.cells), (Entered::Cleared, 0));
    let words = paste(p(2, 2), p(2, 2), &[vec!["words".into()]]);
    assert_eq!((words.kind, words.cells), (Entered::Cleared, 0));
    let number = paste(p(2, 2), p(2, 2), &[vec!["1".into()]]);
    assert_eq!((number.kind, number.cells), (Entered::Number, 1));
}

#[test]
fn a_rename_counts_every_formula_and_name_it_rewrote() {
    let app = App::new();
    app.set_name("rate", "0.2").unwrap();
    app.set_name("taxed", "1+rate").unwrap();
    for row in 0..4 {
        app.set_formula(0, p(row, 0), "=rate").unwrap();
    }
    assert_eq!(app.rename_name("rate", "vat").unwrap(), 5);
    assert!(app.clear_name("VAT"));
    assert!(!app.clear_name("vat"));
}

/// A drag to the right from a cell away from A1: the formula's references move by how far it
/// went, and the format and style go with it.
#[test]
fn a_fill_handle_carries_format_and_style_to_each_cell() {
    let app = App::new();
    let bold = grind_sheet::style::CellStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    app.set_formula(0, p(2, 2), "=[.A1]").unwrap();
    app.set_style(0, p(2, 2), p(2, 2), Some(bold.clone()))
        .unwrap();
    let done = app
        .extend(0, p(2, 2), p(2, 2), p(2, 4), RecalcMode::No)
        .unwrap();
    assert_eq!((done.kind, done.cells), (Entered::Formula, 2));
    assert_eq!(app.formula(0, p(2, 3)).unwrap().unwrap(), "=[.B1]");
    assert_eq!(app.formula(0, p(2, 4)).unwrap().unwrap(), "=[.C1]");
    let seen = app.get_viewport(0, 0..4, 0..6).unwrap();
    assert_eq!(seen.style(2, 4), Some(&bold));
    assert_eq!(seen.style(2, 5), None);
    drop(seen);
    let done = app
        .extend(0, p(2, 2), p(2, 4), p(4, 3), RecalcMode::No)
        .unwrap();
    assert_eq!(done.cells, 6);
    assert_eq!(app.formula(0, p(4, 3)).unwrap().unwrap(), "=[.B3]");
}

#[test]
fn an_encrypted_document_is_told_from_any_other_failure() {
    use grind_sheet::Error;
    assert!(Error::Odf(grind_core::Error::Encrypted).is_encrypted());
    assert!(!Error::NoSuchSheet(3).is_encrypted());
}

/// A search over calculations finds a sheet, an address, a formula or a function, in any case.
#[test]
fn calculations_are_found_and_their_functions_counted() {
    let app = App::new();
    app.set_cell(0, p(0, 0), 4.0).unwrap();
    for (row, formula) in [
        (1, "=SUM([.A1];SQRT([.A1]))"),
        (2, "=SUM([.A1])"),
        (3, "=[.A1]"),
    ] {
        app.enter(0, p(row, 1), formula, RecalcMode::Document)
            .unwrap();
    }
    let all = app.calculations();
    let found = |needle: &str| -> Vec<u32> {
        let found = all.iter().filter(|calc| calc.matches(needle));
        found.map(|calc| calc.pos.row).collect()
    };
    assert_eq!(found(" "), [1, 2, 3]);
    assert_eq!(found("sheet1.b3"), [2], "the address");
    assert_eq!(found("(a1)"), [1, 2], "the formula");
    assert_eq!(found("sqrt"), [1]);
    assert_eq!(found("nowhere"), [0; 0]);
    let tally = grind_sheet::function_tally(&all);
    assert_eq!(tally, [("SUM".to_owned(), 2), ("SQRT".to_owned(), 1)]);
    // By the function it calls, where the formula as shown does not spell it.
    let named = grind_sheet::Calculation {
        formula: "=ROOT(A1)".to_owned(),
        ..all[0].clone()
    };
    assert!(named.matches("sqrt"));
}

/// The size a paste may have is its own, wherever on the sheet it goes.
#[test]
fn a_paste_far_down_the_sheet_is_no_larger_for_it() {
    let app = App::new();
    let rows = vec![vec!["1".to_owned(); 20]; 300];
    let done = app.enter_range(0, p(5000, 1000), &rows, RecalcMode::No);
    assert_eq!(done.unwrap().cells, 6000);
    assert_eq!(
        value_at(&app, 0, p(5299, 1019)).unwrap(),
        CellValue::Number(1.0)
    );
}

/// What an import reports is what its first field was read as.
#[test]
fn an_import_says_what_its_first_field_is() {
    let options = grind_sheet::csv::Import::default();
    let kind = |text: &str| {
        App::new()
            .import_csv(0, p(2, 2), text, &options, RecalcMode::No)
            .unwrap()
            .kind
    };
    assert_eq!(kind("5,name"), grind_sheet::Entered::Number);
    assert_eq!(kind("name,5\n6,7"), grind_sheet::Entered::Text);
}

/// Three by three cells over five by five: each takes its own offset's.
#[test]
fn a_smaller_rectangle_repeats_from_the_corner_it_is_put_at() {
    use grind_sheet::clip::Operation;
    let app = App::new();
    let bold = |row: u32, col: u32| (row * 3 + col) % 4 == 1;
    for (row, col) in (0..3).flat_map(|row| (0..3).map(move |col| (row, col))) {
        if bold(row, col) {
            let style = grind_sheet::style::CellStyle {
                font_weight: Some("bold".into()),
                ..Default::default()
            };
            app.set_style(0, p(row, col), p(row, col), Some(style))
                .unwrap();
        }
    }
    app.clone_formatting((0, p(0, 0), p(2, 2)), (0, p(10, 11), p(14, 15)))
        .unwrap();
    let factors: Vec<Vec<String>> = (0..3)
        .map(|row| (0..3).map(|col| (row * 3 + col + 1).to_string()).collect())
        .collect();
    for (row, col) in (0..5).flat_map(|row| (0..5).map(move |col| (row, col))) {
        app.set_cell(0, p(10 + row, 11 + col), 1.0).unwrap();
    }
    app.paste_operation(
        0,
        p(10, 11),
        p(14, 15),
        &factors,
        Operation::Multiply,
        RecalcMode::No,
    )
    .unwrap();
    for (row, col) in (0..5).flat_map(|row| (0..5).map(move |col| (row, col))) {
        let at = p(10 + row, 11 + col);
        let style = app.style_at(0, at).unwrap();
        assert_eq!(style.is_some(), bold(row % 3, col % 3), "{row} {col}");
        let factor = f64::from((row % 3) * 3 + col % 3 + 1);
        assert_eq!(value_at(&app, 0, at).unwrap(), CellValue::Number(factor));
    }
    // Rows of no fields change nothing.
    let nothing = app.paste_operation(
        0,
        p(10, 11),
        p(14, 15),
        &[vec![]],
        Operation::Multiply,
        RecalcMode::No,
    );
    assert_eq!(nothing.unwrap().cells, 0);
}

/// Whether an error is the edit's own is asked of the document as it was: its names, epoch and
/// language are the ones the value was worked out with.
#[test]
fn an_error_after_an_edit_is_not_blamed_on_the_formula() {
    let xml = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:styles><style:default-style style:family="table-cell"><style:text-properties fo:language="de" fo:country="DE"/></style:default-style></office:styles><office:body><office:spreadsheet><table:calculation-settings table:null-year="1990"><table:null-date table:date-value="1904-01-01"/></table:calculation-settings><table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="2"/><table:table-cell table:formula="of:=FORMULA/[.A1]" office:value-type="float" office:value="1"/></table:table-row></table:table><table:named-expressions><table:named-expression table:name="Rate" table:expression="5"/></table:named-expressions></office:spreadsheet></office:body></office:document>"#;
    for formula in [
        "Rate",
        "SQRT(NUMBERVALUE(&quot;1,5&quot;))",
        "SQRT(9-DATE(1904;1;1))",
        "SQRT(DATE(89;1;1)-DATE(2050;1;1))",
        // An error whatever the edit: the formula's.
        "SQRT(-1)",
    ] {
        let app = App::new();
        let xml = xml.replace("FORMULA", formula);
        app.open_bytes("own.fods", xml.as_bytes()).unwrap();
        let recalc = app.enter(0, p(0, 0), "0", RecalcMode::Document).unwrap();
        let recalc = recalc.recalc.unwrap();
        let beyond = usize::from(formula == "SQRT(-1)");
        assert_eq!(recalc.spoiled, beyond, "{formula}");
    }
}

/// Extracting never overwrites, not a formula either whose value is not there yet.
#[test]
fn a_constant_is_not_extracted_over_a_formula() {
    let app = App::new();
    let bytes = br#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:of="urn:oasis:names:tc:opendocument:xmlns:of:1.2" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell table:formula="of:=2*3"/><table:table-cell table:formula="of:=[.D4]"/><table:table-cell office:value-type="float" office:value="5"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    app.open_bytes("a.fods", bytes).unwrap();
    assert_eq!(value_at(&app, 0, p(0, 1)).unwrap(), CellValue::Empty);
    let extract = |to: Pos| app.extract_constant(0, p(0, 0), "3", None, to, "Three");
    extract(p(0, 1)).unwrap_err();
    extract(p(0, 2)).unwrap_err();
    extract(p(0, 3)).unwrap();
}

/// A file that ends in the middle opens with its beginning and says so, wherever the cut is, and
/// what is saved over it is whole again.
#[test]
fn a_file_cut_short_opens_says_so_and_saves_whole() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/kb/filter.fods");
    let bytes = std::fs::read(path).unwrap();
    let app = App::new();
    app.open_bytes("whole.fods", &bytes).unwrap();
    assert!(!app.is_cut_short());

    let body = bytes
        .windows(17)
        .position(|w| w == b"<table:table-cell")
        .unwrap();
    let end = bytes.trim_ascii_end().len();
    for cut in (body..end).step_by(end.div_ceil(200)).chain([end - 1]) {
        app.open_bytes("cut.fods", &bytes[..cut])
            .unwrap_or_else(|e| panic!("cut at {cut}: {e}"));
        assert!(app.is_cut_short(), "cut at {cut}");
        app.enter(0, p(0, 0), "typed", RecalcMode::No).unwrap();
        let saved = app.save_bytes(grind_sheet::Form::Flat).unwrap();
        app.open_bytes("saved.fods", &saved).unwrap();
        assert!(!app.is_cut_short(), "cut at {cut}");
        assert_eq!(
            value_at(&app, 0, p(0, 0)).unwrap(),
            CellValue::from("typed")
        );
    }
}
