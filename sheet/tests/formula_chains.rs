// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A chain of formulas, each reading the next, comes to its values however long it is and however
//! small the stack: every chain here is evaluated on a thread with a fraction of the 8 MB a
//! window's main thread has, from the end whose value is known last.

use grind_sheet::formula::eval::{Address, Engine};
use grind_sheet::formula::value::{FormulaError, Value};
use grind_sheet::{CellValue, Document, Pos, Sheet, Span};

/// Many times what overflows 2 MB by recursion alone.
const LONG: u32 = 10_000;

fn on_a_small_stack(work: impl FnOnce() + Send + 'static) {
    std::thread::Builder::new()
        .stack_size(2 << 20)
        .spawn(work)
        .expect("spawns")
        .join()
        .expect("did not crash");
}

/// `LONG` cells down column A, `formula` given the 1-based row each reads, and a 1 at the end.
fn chain(formula: impl Fn(u32) -> String) -> Document {
    chain_of(LONG, formula)
}

fn chain_of(long: u32, formula: impl Fn(u32) -> String) -> Document {
    let mut sheet = Sheet::new("Sheet1");
    for row in 0..long {
        sheet.set_formula(Pos::new(row, 0), formula(row + 2));
    }
    sheet.set(Pos::new(long, 0), CellValue::Number(1.0));
    Document {
        sheets: vec![sheet],
        ..Default::default()
    }
}

fn first(doc: &Document) -> Value {
    Engine::new(doc).value(Address::new(0, Pos::new(0, 0)))
}

#[test]
fn a_long_chain_comes_to_its_values() {
    on_a_small_stack(|| {
        let long = 100_000;
        let doc = chain_of(long, |next| format!("=[.A{next}]+1"));
        let mut engine = Engine::new(&doc);
        for row in [0, 1, long / 2, long - 1] {
            let value = engine.value(Address::new(0, Pos::new(row, 0)));
            assert_eq!(value, Value::Number(f64::from(long - row + 1)), "{row}");
        }
    });
}

#[test]
fn every_way_of_reading_a_cell_can_be_chained() {
    on_a_small_stack(|| {
        let counted = Value::Number(f64::from(LONG + 1));
        for (what, doc) in [
            ("range", chain(|n| format!("=SUM([.A{n}:.A{n}])+1"))),
            (
                "nested",
                chain(|n| format!("=ABS(ABS(IF(TRUE();[.A{n}];0)))+1")),
            ),
            ("caught", chain(|n| format!("=IFERROR([.A{n}];-1)+1"))),
            (
                "array",
                chain(|n| format!("=SUMPRODUCT([.A{n}]*{{1;0}})+1")),
            ),
            ("INDIRECT", chain(|n| format!("=INDIRECT(\"A{n}\")+1"))),
            ("OFFSET", chain(|n| format!("=OFFSET([.A{}];1;0)+1", n - 1))),
            (
                "INDEX",
                chain(|n| format!("=SUM(INDEX([.A{n}:.A{n}];1;1))+1")),
            ),
        ] {
            assert_eq!(first(&doc), counted, "{what}");
        }
    });
}

#[test]
fn a_chain_across_sheets_through_a_name_comes_to_its_values() {
    on_a_small_stack(|| {
        // Each row reads the other sheet's by a name, and that one reads the next row here.
        let mut doc = chain(|n| format!("=across_{n}"));
        let mut other = Sheet::new("Other");
        for row in 0..LONG {
            let (here, next) = (row + 1, row + 2);
            other.set_formula(Pos::new(row, 0), format!("=[$Sheet1.A{next}]+1"));
            doc.names
                .insert(format!("across_{next}"), format!("[$Other.A{here}]"));
        }
        doc.sheets.push(other);
        assert_eq!(first(&doc), Value::Number(f64::from(LONG + 1)));
    });
}

#[test]
fn a_chain_of_array_formulas_comes_to_its_values() {
    on_a_small_stack(|| {
        let mut sheet = Sheet::new("Sheet1");
        for row in 0..LONG {
            let next = row + 2;
            let at = Pos::new(row, 0);
            sheet.set_formula(at, format!("=[.A{next}:.B{next}]+1"));
            sheet.set_matrix(at, Some(Span { rows: 1, cols: 2 }));
        }
        let doc = Document {
            sheets: vec![sheet],
            ..Default::default()
        };
        assert_eq!(first(&doc), Value::Number(f64::from(LONG)));
    });
}

#[test]
fn a_chain_of_names_comes_to_its_value() {
    on_a_small_stack(|| {
        let mut sheet = Sheet::new("Sheet1");
        sheet.set_formula(Pos::new(0, 0), "=name_0".into());
        let mut doc = Document {
            sheets: vec![sheet],
            ..Default::default()
        };
        for n in 0..LONG {
            let next = format!("name_{}+1", n + 1);
            doc.names.insert(format!("name_{n}"), next);
        }
        doc.names.insert(format!("name_{LONG}"), "1".into());
        assert_eq!(first(&doc), Value::Number(f64::from(LONG + 1)));
    });
}

#[test]
fn a_circle_is_an_error_however_long_it_is() {
    on_a_small_stack(|| {
        let mut doc = chain(|n| format!("=[.A{n}]+1"));
        doc.sheets[0].set_formula(Pos::new(LONG, 0), "=[.A1]".into());
        assert_eq!(first(&doc), Value::Error(FormulaError::Num));
        // A cell that says what to make of an error still does when it closes the circle.
        doc.sheets[0].set_formula(Pos::new(0, 0), "=IFERROR([.A2];5)".into());
        assert_eq!(first(&doc), Value::Number(5.0));
    });
}

#[test]
fn a_name_that_reads_itself_is_an_error() {
    on_a_small_stack(|| {
        let mut doc = chain(|_| "=x".into());
        doc.names.insert("x".into(), "X+1".into());
        assert_eq!(first(&doc), Value::Error(FormulaError::Num));
    });
}

/// The branch not taken is not read, so a chain that would be a circle through it is none.
#[test]
fn a_branch_not_taken_closes_no_circle() {
    on_a_small_stack(|| {
        let mut doc = chain(|n| format!("=IF(1>2;[.A1];[.A{n}]+1)"));
        assert_eq!(first(&doc), Value::Number(f64::from(LONG + 1)));
        doc.sheets[0].set_formula(Pos::new(LONG, 0), "=IF(TRUE();1;[.A1])".into());
        assert_eq!(first(&doc), Value::Number(f64::from(LONG + 1)));
    });
}

/// Each cell reads every one below it, so waiting for one must not mean starting over for all.
#[test]
fn a_wide_and_deep_document_takes_no_longer_for_waiting() {
    on_a_small_stack(|| {
        let mut sheet = Sheet::new("Sheet1");
        let rows = 1_500;
        for row in 0..rows {
            let below = row + 2;
            let end = rows + 1;
            sheet.set_formula(
                Pos::new(row, 0),
                format!("=SUM([.A{below}:.A{end}])*0+[.A{below}]+1"),
            );
        }
        let doc = Document {
            sheets: vec![sheet],
            ..Default::default()
        };
        assert_eq!(first(&doc), Value::Number(f64::from(rows)));
    });
}

/// A total over many chains, each deep enough to wait: each chain is settled where the total
/// reads it, rather than the total starting over once per chain, which here costs three times
/// as long and grows with the square of the rows.
#[test]
fn a_total_over_many_deep_chains_comes_to_its_value() {
    on_a_small_stack(|| {
        let (rows, depth) = (4_000, 40);
        let mut sheet = Sheet::new("Sheet1");
        sheet.set_formula(Pos::new(0, 0), format!("=SUM([.B2:.B{}])", rows + 1));
        for row in 1..=rows {
            for col in 1..depth {
                let next = grind_sheet::a1::format(None, Pos::new(row, col + 1));
                sheet.set_formula(Pos::new(row, col), format!("=[.{next}]+1"));
            }
            sheet.set(Pos::new(row, depth), CellValue::Number(1.0));
        }
        let doc = Document {
            sheets: vec![sheet],
            ..Default::default()
        };
        assert_eq!(first(&doc), Value::Number(f64::from(rows * depth)));
    });
}
