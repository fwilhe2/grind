// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind test`, end to end below the CLI: a script builds, is recalculated, and its `test_`
//! functions are called with what it built.

use std::rc::Rc;

use grind_build::NoData;
use grind_build::test::run;

const MODEL: &str = r#"
let s = sheet("Sales");
s.push(row(["Region", "Units"]));
s.push(row(["North", 400]));
s.push(row(["South", 380]));
s.push(row(["Total", sum_above()]));
s;
"#;

fn outcomes(tests: &str) -> Vec<(String, Option<String>)> {
    let source = format!("{MODEL}\n{tests}");
    run(&source, "model.rhai", Rc::new(NoData))
        .expect("it builds")
        .outcomes
        .into_iter()
        .map(|o| (o.name, o.failure.map(|e| e.to_string())))
        .collect()
}

/// The recalculated answer is what a test sees: `sum_above()` wrote a formula, and the total is
/// the formula's.
#[test]
fn a_test_reads_the_recalculated_document() {
    let got = outcomes(
        r#"
fn test_the_total(d) {
    assert_eq(d.cell("B4").value, 780);
    assert_eq(d.cell("B4").formula, "=SUM([.B2:.B3])");
    assert_eq(d.cell("A1").value, "Region");
    assert_eq(d.cell("Sales.C9").value, ());
    assert(d.lint().is_empty());
}
"#,
    );
    assert_eq!(got, [("test_the_total".to_owned(), None)]);
}

const TESTS: &str = r#"
fn test_wrong(d) {
    let total = d.cell("B4").value;
    assert_eq(total, 781);
}

fn test_right(d) {
    assert_near(d.cell("B2").value, 400.004, 0.01);
}
"#;

/// A failure names the test, says what was expected, and points at the assertion's own line —
/// not at the runner's call, which is nowhere in the script. The other tests still run.
#[test]
fn a_failure_says_what_and_where() {
    let got = outcomes(TESTS);
    // In order of name, not of definition — Rhai's function table has no order of its own.
    let names: Vec<&str> = got.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["test_right", "test_wrong"]);
    assert_eq!(got[0].1, None);
    let failure = got[1].1.as_deref().expect("it fails");
    let source = format!("{MODEL}\n{TESTS}");
    let line = 1 + source
        .lines()
        .position(|l| l.contains("assert_eq(total, 781)"))
        .expect("the assertion is in the source");
    assert_eq!(
        failure,
        format!("model.rhai:{line}:5: expected 781, got 780"),
        "the assertion's own line, and the number as a person writes it"
    );
}

/// A file with no checks in it is a mistake, not a pass — a CI step running it must not go green.
#[test]
fn a_script_with_no_tests_is_an_error() {
    let error = run(MODEL, "model.rhai", Rc::new(NoData))
        .err()
        .expect("no tests is an error");
    assert!(error.message.contains("defines no tests"), "{error}");
}

#[test]
fn a_test_takes_the_document_and_nothing_else() {
    let got = outcomes("fn test_two(a, b) { }");
    assert!(
        got[0]
            .1
            .as_deref()
            .unwrap_or_default()
            .contains("takes one, the document"),
        "{got:?}"
    );
}

/// The text document's half: a block by any of its addresses.
#[test]
fn a_text_document_is_read_by_block() {
    let source = r#"
let d = text();
d.heading(1, "Report");
d.para("The first paragraph.");
d;

fn test_blocks(d) {
    assert_eq(d.block("p1"), "Report");
    assert_eq(d.block("§1"), "Report");
    assert_eq(d.block("p2"), "The first paragraph.");
}
"#;
    let tests = run(source, "report.rhai", Rc::new(NoData)).expect("it builds");
    assert!(
        tests.passed(),
        "{:?}",
        tests
            .outcomes
            .iter()
            .map(|o| &o.failure)
            .collect::<Vec<_>>()
    );
}

/// `grind build` never calls a test, so a model with tests in it builds exactly as it did.
#[test]
fn a_build_ignores_the_tests() {
    let source = format!("{MODEL}\nfn test_never_run(d) {{ assert(false); }}");
    assert!(grind_build::build(&source, "model.rhai").is_ok());
}

/// A run passes only when every test does.
#[test]
fn one_failure_fails_the_run() {
    let tests =
        run(&format!("{MODEL}\n{TESTS}"), "model.rhai", Rc::new(NoData)).expect("it builds");
    assert!(!tests.passed());
}

/// Values of one type compare by what they say, and a failure prints each as a script writes it.
#[test]
fn a_failure_prints_each_value_as_it_is_written() {
    let got = outcomes(
        r#"
fn test_a_text(d) { assert_eq("a", "b"); }
fn test_a_bool(d) { assert_eq(true, false); }
fn test_nothing(d) { assert_eq((), 1); }
fn test_a_number_and_its_text(d) { assert_eq(780, "780"); }
"#,
    );
    let said: Vec<String> = got
        .iter()
        .map(|(_, failure)| {
            let failure = failure.as_deref().expect("each fails");
            failure.split_once(": ").expect("a position").1.to_owned()
        })
        .collect();
    assert_eq!(
        said,
        [
            "expected false, got true",
            "expected \"780\", got 780",
            "expected \"b\", got \"a\"",
            "expected 1, got ()",
        ]
    );
}

/// A formula reading a cell the script filled after it is answered by the time a test looks.
#[test]
fn a_formula_above_what_it_reads_is_answered() {
    let source = r#"
let s = sheet("S");
s.push(["=[.A2]*2"]);
s.push([5]);
s;
fn test_it(d) { assert_eq(d.cell("A1").value, 10); }
"#;
    let tests = run(source, "model.rhai", Rc::new(NoData)).expect("it builds");
    assert!(
        tests.passed(),
        "{:?}",
        tests.outcomes[0].failure.as_ref().map(ToString::to_string)
    );
}

/// A series is read document by document, by the names it gave them, and linted as a whole.
#[test]
fn a_series_is_tested_by_name() {
    let source = r#"
let one = sheet("S");
one.push(["first"]);
let two = sheet("S");
two.push(["second"]);
#{ "one": one, "two": two };
fn test_series(d) {
    assert_eq(d.docs(), ["one", "two"]);
    assert_eq(d.doc("one").cell("A1").value, "first");
    assert_eq(d.doc("two").cell("A1").value, "second");
}
fn test_single(d) { assert_eq(d.doc("one").docs(), []); }
fn test_lint(d) { assert_eq(d.lint(), []); }
"#;
    let tests = run(source, "series.rhai", Rc::new(NoData)).expect("it builds");
    let failures: Vec<_> = tests
        .outcomes
        .iter()
        .map(|o| (o.name.as_str(), o.failure.as_ref().map(ToString::to_string)))
        .collect();
    assert_eq!(
        failures,
        [
            ("test_lint", None),
            ("test_series", None),
            ("test_single", None)
        ]
    );
}

/// Every finding `grind lint` has for the document is in a test's hands.
#[test]
fn a_test_sees_what_lint_finds() {
    let source = r#"
let d = text();
d.para("x");
d.style("Missing");
d;
fn test_lint(d) {
    assert_eq(d.lint().len(), 1);
    assert(d.lint()[0].contains("Missing"));
}
"#;
    let tests = run(source, "model.rhai", Rc::new(NoData)).expect("it builds");
    assert!(
        tests.passed(),
        "{:?}",
        tests.outcomes[0].failure.as_ref().map(ToString::to_string)
    );
}
