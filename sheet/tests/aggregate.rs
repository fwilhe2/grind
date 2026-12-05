// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `COM.MICROSOFT.AGGREGATE` against `samples/aggregate.fods`: column A's formulas written with
//! no cached value and recalculated by LibreOffice 26.8, over column B's data — 10, 20, `1/0`,
//! 40 hidden by hand, 50, a `SUBTOTAL`, an `AGGREGATE`, a text, 7, a 1 in a row the filter on
//! column C hides, 3, −2, 15, 15, and three formulas that call `SUBTOTAL`, `SUM` and
//! `AGGREGATE`. `doc/ods-format.md` §4.1 is the reading of it.

use std::path::PathBuf;

use grind_sheet::formula::eval::{Address, Engine};
use grind_sheet::formula::value::{FormulaError, Value};
use grind_sheet::model::{CellValue, Pos};

/// Where this build answers otherwise, on purpose: the formula as stored, and why.
const DIVERGES: &[(&str, &str)] = &[(
    "COM.MICROSOFT.AGGREGATE(14;4;[.B9:.B14];\"2\")",
    "the spec converts a text k to its number (§6.3.5), as this build's LARGE does",
)];

/// The oracle's numbered errors, as `doc/ods-format.md` §4.1 names each: a bad function or
/// option, a second array and a missing argument are `#VALUE!`; a `k` outside what a percentile
/// or quartile accepts is the domain error those functions answer on their own.
const NUMBERED: &[(&str, FormulaError)] = &[
    (
        "COM.MICROSOFT.AGGREGATE(0;4;[.B9:.B14])",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(20;4;[.B9:.B14])",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(9;8;[.B9:.B14])",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(9;-1;[.B9:.B14])",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(1/0;4;[.B9:.B14])",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(14;4;[.B9:.B14])",
        FormulaError::Value,
    ),
    ("COM.MICROSOFT.AGGREGATE(9)", FormulaError::Value),
    (
        "COM.MICROSOFT.AGGREGATE(14;0;[.B1:.B2];[.B5:.B7];1)",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(16;0;[.B1:.B2];[.B5:.B7];0.5)",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(14;4;[.B9:.B14];\"2\")",
        FormulaError::Value,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(16;4;[.B9:.B14];2)",
        FormulaError::Num,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(18;4;[.B9:.B14];1)",
        FormulaError::Num,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(18;4;[.B9:.B14];0)",
        FormulaError::Num,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(17;4;[.B9:.B14];5)",
        FormulaError::Num,
    ),
    (
        "COM.MICROSOFT.AGGREGATE(19;4;[.B9:.B14];4)",
        FormulaError::Num,
    ),
];

fn sample() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/samples/aggregate.fods")
}

/// What the oracle stored, as this build names it.
fn expected(stored: &CellValue, formula: &str) -> Value {
    match stored {
        CellValue::Number(n) => Value::Number(*n),
        CellValue::Text(s) if s.starts_with("Err:") => {
            NUMBERED.iter().find(|(f, _)| *f == formula).map_or_else(
                || panic!("{formula}: {s} is not in NUMBERED"),
                |(_, e)| Value::Error(*e),
            )
        }
        CellValue::Text(s) => {
            FormulaError::from_name(s).map_or_else(|| Value::Text(s.clone()), Value::Error)
        }
        other => panic!("an unexpected cached value {other:?}"),
    }
}

fn agrees(want: &Value, got: &Value) -> bool {
    match (want, got) {
        (Value::Number(x), Value::Number(y)) => (x - y).abs() <= 1e-12 * x.abs().max(1.0),
        _ => want == got,
    }
}

#[test]
fn every_aggregate_recalculates_to_the_oracles_value() {
    let doc = grind_sheet::read_file(&sample()).expect("loads");
    let sheet = &doc.sheets[0];
    let mut engine = Engine::new(&doc);
    let (mut failures, mut agreeing, mut diverging) = (Vec::new(), 0, Vec::new());
    for (pos, formula) in sheet.formulas().filter(|(pos, _)| pos.col == 0) {
        let bare = formula.trim_prefix("of:").trim_prefix('=').to_owned();
        let want = expected(&sheet.get(pos), &bare);
        let got = engine.value(Address::new(0, pos));
        let named = DIVERGES.iter().any(|(f, _)| *f == bare);
        match (agrees(&want, &got), named) {
            (true, false) => agreeing += 1,
            (false, true) => diverging.push(bare),
            (true, true) => failures.push(format!("{bare} agrees now — delete its entry")),
            (false, false) => {
                failures.push(format!(
                    "A{}: {bare} — oracle {want:?}, this build {got:?}",
                    pos.row + 1
                ));
            }
        }
    }
    for (formula, _) in DIVERGES {
        if !diverging.iter().any(|f| f == formula) {
            failures.push(format!(
                "DIVERGES names {formula}, which the sample does not hold"
            ));
        }
    }
    assert!(agreeing >= 80, "only {agreeing} formulas agree");
    assert!(failures.is_empty(), "{}", failures.join("\n"));
}

/// `SUBTOTAL` leaves out a cell that calls `AGGREGATE` anywhere in its formula, as it leaves out
/// one calling `SUBTOTAL`: B15 is `1+SUBTOTAL(…)`, B16 a `SUM`, B17 an `IF` around an
/// `AGGREGATE`.
#[test]
fn subtotal_skips_a_cell_that_aggregates() {
    let doc = grind_sheet::read_file(&sample()).expect("loads");
    let mut engine = Engine::new(&doc);
    assert_eq!(
        engine.eval("=SUBTOTAL(9;[.B15:.B17])", Address::new(0, Pos::new(30, 5))),
        Value::Number(30.0)
    );
}
