// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What holds for any sequence of edits, over generated ones: undo and redo give back every state
//! on the way, a refused edit changes nothing, rows put in and taken out again leave no trace, and
//! a file holds the document it was written from.
//!
//! `PROPTEST_CASES` sets how many sequences each property is tried on. A sequence that fails is
//! shrunk to a short one, which becomes a test of its own beside the code it found wrong.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;

use crate::chart::{self, ChartKind};
use crate::filter::{self, Filter};
use crate::formula::parse::Expr;
use crate::locale::Locale;
use crate::model::{Checkbox, Comment, Document, Link, Pos, Provenance, Sheet, Span};
use crate::sort::{SortKey, SortOrder};
use crate::style::CellStyle;
use crate::validation::{self, Accepts, Validation};
use crate::{App, BarEnd, DataBar, Form, RecalcMode, numfmt, rule};

mod arithmetic;

type Area = (Pos, Pos);

/// One thing a person can do to a sheet, by its place in the document.
#[derive(Clone, Debug)]
enum Step {
    Enter(Pos, &'static str),
    Import(Pos, &'static str),
    Clear(Area),
    Fill(Pos, Area),
    Style(Area, Option<Box<CellStyle>>),
    Percent(Area),
    Insert {
        cols: bool,
        at: u32,
        count: u32,
    },
    Delete {
        cols: bool,
        at: u32,
        count: u32,
    },
    Merge(Area),
    Unmerge(Area),
    Sort(Area, u32, bool),
    Width(u32, Option<&'static str>),
    Height(u32, Option<&'static str>),
    Hide {
        cols: bool,
        at: u32,
        hidden: bool,
    },
    Rule(Area),
    NoRule,
    Bar(Area, bool),
    NoBar,
    Chart(Area),
    NoChart,
    Checkbox(Pos, Option<Pos>),
    NoCheckbox,
    /// The cells accept what this condition says.
    Accept(Area, &'static str),
    AcceptAll(Area),
    Comment(Pos, &'static str, bool),
    NoComment,
    Linked(Pos, &'static str, Option<&'static str>),
    Unlinked,
    /// Over a range, keeping rows whose first column says one of these; or none.
    Filter(Option<(Area, &'static [&'static str])>),
    Locale(Option<&'static str>),
    Name(&'static str, &'static str),
    Unname(&'static str),
    Freeze(u32, u32),
    AddSheet,
    RenameSheet(&'static str),
    RemoveSheet,
    MoveSheet(usize),
    HideSheet(bool),
}

/// `doc/ods-format.md` §3.11, `[.B2]` and `[Two.A1]` for what moving and removing do to one.
const CONDITIONS: &[&str] = &[
    "",
    "cell-content-is-in-list(\"1\";\"text\")",
    "cell-content-is-in-list([Two.$A$1:.$A$3])",
    "cell-content-is-whole-number() and cell-content-is-between(1,[.B2])",
    "is-true-formula([.A1]<>\"apple\")",
];

/// Dates and a duration, which format their cells before anything is written.
const CSVS: &[&str] = &["2026-01-02,1\n2026-01-03,\n", "a;1:30\n;b\n"];

const INPUTS: &[&str] = &[
    "",
    "1",
    "2.5",
    "-3",
    "text",
    "Apple",
    "apple",
    "2026-01-02",
    "TRUE",
    "12%",
    "'12",
    "=[.A1]+1",
    "=[.$B$2]*[.C$3]",
    "=SUM([.A1:.C4])",
    "=SUM([.B:.B])",
    "=[Two.B2]&\"x\"",
    "=SUM([One.A1:Two.C3])",
    "=total*2",
    "=1/0",
    "=IF([.A2]>1;[.B1];\"no\")",
    "=COUNTIF([.A1:.A6];\">1\")",
    "=SUMIF([.A1:.A6];\">1\";[.B2])",
    "=INDIRECT(\"B\"&[.A1])",
    "=OFFSET([.A1];[.B1];1)",
    "=SUBTOTAL(9;[.A1:.A6])",
    "=SUM([.A1]:INDEX([.B1:.D6];2;2))",
    "=COUNTBLANK([.C:.C])",
    "=IFERROR([.B2]+[.A4];5)",
    "=ISERROR([.C3])",
    "=ISFORMULA([.A3])",
];

const NAMES: &[(&str, &str)] = &[("total", "SUM([$One.$A$1:.$A$3])"), ("Rate", "0.19")];

const LINKS: &[&str] = &[
    "https://example.org/?a=1&b=\"2\"",
    "#Data.B2",
    "mailto:a@example.org",
];
const COMMENTS: &[&str] = &["Check", "Two\n\nlines ", " <a> & \t\"b\""];

const KEPT: &[&[&str]] = &[&["1", "2"], &["text", ""]];

fn pos() -> impl Strategy<Value = Pos> {
    (0u32..7, 0u32..5).prop_map(|(row, col)| Pos::new(row, col))
}

fn area() -> impl Strategy<Value = Area> {
    (pos(), pos()).prop_map(|(a, b)| {
        let start = Pos::new(a.row.min(b.row), a.col.min(b.col));
        (start, Pos::new(a.row.max(b.row), a.col.max(b.col)))
    })
}

fn style() -> impl Strategy<Value = Option<CellStyle>> {
    let plain = CellStyle::default;
    prop::sample::select(vec![
        None,
        Some(CellStyle {
            font_weight: Some("bold".into()),
            ..plain()
        }),
        Some(CellStyle {
            background: Some("#ffcc00".into()),
            ..plain()
        }),
        Some(CellStyle {
            align: Some("center".into()),
            ..plain()
        }),
    ])
}

fn step() -> impl Strategy<Value = Step> {
    let line = || (any::<bool>(), 0u32..8, 1u32..4);
    prop_oneof![
        8 => (pos(), prop::sample::select(INPUTS)).prop_map(|(at, text)| Step::Enter(at, text)),
        1 => (pos(), prop::sample::select(CSVS)).prop_map(|(at, text)| Step::Import(at, text)),
        1 => area().prop_map(Step::Clear),
        1 => (pos(), area()).prop_map(|(from, to)| Step::Fill(from, to)),
        2 => (area(), style()).prop_map(|(at, style)| Step::Style(at, style.map(Box::new))),
        1 => area().prop_map(Step::Percent),
        3 => line().prop_map(|(cols, at, count)| Step::Insert { cols, at, count }),
        3 => line().prop_map(|(cols, at, count)| Step::Delete { cols, at, count }),
        2 => area().prop_map(Step::Merge),
        1 => area().prop_map(Step::Unmerge),
        2 => (area(), 0u32..5, any::<bool>()).prop_map(|(at, col, down)| Step::Sort(at, col, down)),
        1 => (0u32..5, prop::option::of(Just("3cm"))).prop_map(|(col, w)| Step::Width(col, w)),
        1 => (0u32..7, prop::option::of(Just("1cm"))).prop_map(|(row, h)| Step::Height(row, h)),
        1 => (any::<bool>(), 0u32..7, any::<bool>())
            .prop_map(|(cols, at, hidden)| Step::Hide { cols, at, hidden }),
        1 => area().prop_map(Step::Rule),
        1 => (area(), any::<bool>()).prop_map(|(at, plain)| Step::Bar(at, plain)),
        1 => Just(Step::NoBar),
        1 => area().prop_map(Step::Chart),
        1 => (pos(), prop::option::of(pos())).prop_map(|(at, link)| Step::Checkbox(at, link)),
        1 => prop::sample::select(NAMES)
            .prop_map(|(name, to)| Step::Name(name, to)),
        1 => prop::sample::select(vec!["total", "rate"]).prop_map(Step::Unname),
        1 => (0u32..3, 0u32..3).prop_map(|(rows, cols)| Step::Freeze(rows, cols)),
        1 => Just(Step::AddSheet),
        1 => prop::sample::select(vec!["Three", "It's 4", "Two"]).prop_map(Step::RenameSheet),
        1 => Just(Step::RemoveSheet),
        1 => (0usize..3).prop_map(Step::MoveSheet),
        1 => any::<bool>().prop_map(Step::HideSheet),
        1 => Just(Step::NoRule),
        1 => Just(Step::NoChart),
        1 => Just(Step::NoCheckbox),
        2 => (area(), prop::sample::select(CONDITIONS))
            .prop_map(|(at, condition)| Step::Accept(at, condition)),
        1 => area().prop_map(Step::AcceptAll),
        2 => (pos(), prop::sample::select(COMMENTS), any::<bool>())
            .prop_map(|(at, text, shown)| Step::Comment(at, text, shown)),
        1 => Just(Step::NoComment),
        2 => (pos(), prop::sample::select(LINKS), prop::option::of(prop::sample::select(COMMENTS)))
            .prop_map(|(at, href, text)| Step::Linked(at, href, text)),
        1 => Just(Step::Unlinked),
        2 => prop::option::of((area(), prop::sample::select(KEPT))).prop_map(Step::Filter),
        1 => prop::option::of(prop::sample::select(vec!["de-DE", "en-GB"])).prop_map(Step::Locale),
    ]
}

/// Edits, each on the first or the second sheet.
fn steps() -> impl Strategy<Value = Vec<(usize, Step)>> {
    prop::collection::vec((0usize..2, step()), 1..16)
}

/// Take one step, as a shell would. `false` when the core refused it.
fn take(app: &App, sheet: usize, step: &Step) -> bool {
    let recalc = RecalcMode::Document;
    match step.clone() {
        Step::Enter(at, text) => app.enter(sheet, at, text, recalc).is_ok(),
        Step::Import(at, text) => {
            let options = crate::csv::Import::sniffed(text);
            app.import_csv(sheet, at, text, &options, recalc).is_ok()
        }
        Step::Clear((start, end)) => app.clear_range(sheet, start, end).is_ok(),
        Step::Fill(from, (start, end)) => app.fill(sheet, from, start, end, recalc).is_ok(),
        Step::Style((start, end), style) => {
            let style = style.map(|style| *style);
            app.set_style(sheet, start, end, style).is_ok()
        }
        Step::Percent((start, end)) => {
            let format = numfmt::preset(numfmt::Kind::Percentage, 1, false, "");
            app.set_format(sheet, start, end, Some(format)).is_ok()
        }
        Step::Insert {
            cols: false,
            at,
            count,
        } => app.insert_rows(sheet, at, count).is_ok(),
        Step::Insert {
            cols: true,
            at,
            count,
        } => app.insert_cols(sheet, at, count).is_ok(),
        Step::Delete {
            cols: false,
            at,
            count,
        } => app.delete_rows(sheet, at, count).is_ok(),
        Step::Delete {
            cols: true,
            at,
            count,
        } => app.delete_cols(sheet, at, count).is_ok(),
        Step::Merge((start, end)) => app.merge(sheet, start, end).is_ok(),
        Step::Unmerge((start, end)) => app.unmerge(sheet, start, end).is_ok(),
        Step::Sort((start, end), col, descending) => {
            let order = SortOrder {
                keys: vec![SortKey {
                    col,
                    descending,
                    list: None,
                }],
                ..SortOrder::default()
            };
            app.sort(sheet, start, end, &order).is_ok()
        }
        Step::Width(col, width) => {
            (app.set_col_width(sheet, col..col + 1, width.map(str::to_owned))).is_ok()
        }
        Step::Height(row, height) => {
            (app.set_row_height(sheet, row..row + 1, height.map(str::to_owned))).is_ok()
        }
        Step::Hide {
            cols: true,
            at,
            hidden,
        } => app.set_col_hidden(sheet, at..at + 1, hidden).is_ok(),
        Step::Hide {
            cols: false,
            at,
            hidden,
        } => app.set_row_hidden(sheet, at..at + 1, hidden).is_ok(),
        Step::Rule((start, end)) => {
            let bold = CellStyle {
                font_weight: Some("bold".into()),
                ..CellStyle::default()
            };
            // Two rules that differ only in their cells are one to a file, with one place in the
            // order.
            let rule = rule::Rule::over(start, end, "[.$A1]>1", bold);
            let held = app.rules(sheet).unwrap_or_default();
            let alone = held.iter().all(|r| r.base != rule.base);
            alone && app.add_rule(sheet, rule).is_ok()
        }
        Step::Accept((start, end), condition) => {
            let accepts = Accepts::from_odf(condition);
            let rule = Validation::over(start, end, accepts);
            app.set_validation(sheet, rule).is_ok()
        }
        Step::AcceptAll((start, end)) => app.clear_validation(sheet, start, end).is_ok(),
        Step::Chart((start, end)) => {
            let Ok(guess) = app.suggest_chart(sheet, start, end, None) else {
                return false;
            };
            if guess.spec.series.is_empty() {
                return false;
            }
            let spec = chart::Spec {
                kind: ChartKind::Line,
                ..guess.spec
            };
            app.add_chart(sheet, &spec, "0cm", "0cm", "8cm", "6cm")
                .is_ok()
        }
        Step::Checkbox(at, link) => {
            let link = link.map(|pos| Link { sheet: None, pos });
            let checkbox = Checkbox {
                link,
                ..Checkbox::default()
            };
            app.set_checkbox(sheet, at, Some(checkbox)).is_ok()
        }
        Step::Comment(at, text, shown) => {
            let comment = Comment {
                text: text.to_owned(),
                author: shown.then(|| "A & B".to_owned()),
                date: (!shown).then(|| "2026-03-04T05:06:07".to_owned()),
                shown,
            };
            app.set_comment(sheet, at, Some(comment)).is_ok()
        }
        Step::NoComment => (app.comments(sheet).ok())
            .and_then(|all| all.first().map(|(at, _)| *at))
            .is_some_and(|at| app.set_comment(sheet, at, None).is_ok()),
        Step::Linked(at, href, text) => app.set_link(sheet, at, Some(href), text).is_ok(),
        Step::Unlinked => (app.links(sheet).ok())
            .and_then(|all| all.first().map(|(at, _)| *at))
            .is_some_and(|at| app.set_link(sheet, at, None, None).is_ok()),
        Step::Name(name, to) => app.set_name(name, to).is_ok(),
        Step::Unname(name) => app.clear_name(name),
        Step::Freeze(rows, cols) => app.set_frozen(sheet, rows, cols).is_ok(),
        Step::AddSheet => app.add_sheet(&app.fresh_sheet_name()).is_ok(),
        Step::RenameSheet(name) => app.rename_sheet(sheet, name).is_ok(),
        Step::RemoveSheet => app.remove_sheet(sheet).is_ok(),
        Step::MoveSheet(to) => app.move_sheet(sheet, to).is_ok(),
        Step::HideSheet(hidden) => app.set_sheet_hidden(sheet, hidden).is_ok(),
        Step::Bar((start, end), plain) => {
            let mut bar = DataBar::over(start, end, "#3366cc");
            if !plain {
                bar.negative = Some("#aa5500".into());
                bar.ends.1 = BarEnd::Formula("[One.$A$2]*2".into());
            }
            let mut bars = app.bars(sheet).unwrap_or_default();
            bars.push(bar);
            app.set_bars(sheet, bars).is_ok()
        }
        Step::NoBar => app.remove_bar(sheet, 0).is_ok(),
        Step::NoRule => app.remove_rule(sheet, 0).is_ok(),
        Step::NoChart => app.remove_chart(sheet, 0).is_ok(),
        Step::NoCheckbox => (app.checkboxes(sheet).ok())
            .and_then(|all| all.first().map(|(at, _)| *at))
            .is_some_and(|at| app.set_checkbox(sheet, at, None).is_ok()),
        Step::Filter(None) => app.set_filter(sheet, None).is_ok(),
        Step::Filter(Some(((start, end), keep))) => {
            let keep = keep.iter().map(|text| (*text).to_owned()).collect();
            let filter = Filter {
                keep: BTreeMap::from([(0, keep)]),
                ..Filter::new(filter::ANONYMOUS, start, end)
            };
            app.set_filter(sheet, Some(filter)).is_ok()
        }
        Step::Locale(locale) => app.set_locale(locale.and_then(Locale::parse)).is_ok(),
    }
}

/// Everything a document says, for telling two apart; where it came from is not part of it.
#[derive(Debug, PartialEq)]
struct Said {
    sheets: Vec<Sheet>,
    names: Vec<(String, String)>,
    locale: Option<Locale>,
}

fn said(doc: &Document) -> Said {
    Said {
        locale: doc.locale.clone(),
        sheets: (doc.sheets.iter().cloned())
            .map(|mut sheet| {
                sheet.origin = Provenance::default();
                sheet
            })
            .collect(),
        names: (doc.names.iter())
            .map(|(key, to)| {
                let spelled = doc.name_spellings.get(key).unwrap_or(key);
                (spelled.clone(), to.clone())
            })
            .collect(),
    }
}

/// What each cell gets from a sheet's rules: the conditions as they read there, in order.
type Ruled = BTreeMap<Pos, Vec<(Option<Expr>, CellStyle)>>;

/// The rules taken off, as what each cell gets from them: a file has them on its cells, so one
/// range may come back as two.
fn rules_by_cell(said: &mut Said) -> Vec<Ruled> {
    let take = |sheet: &mut Sheet| {
        let mut cells = Ruled::new();
        for rule in sheet.rules() {
            for (start, end) in &rule.ranges {
                for row in start.row..=end.row {
                    for col in start.col..=end.col {
                        let at = Pos::new(row, col);
                        let got = (rule.condition_at(at), rule.style.clone());
                        // The same rule again never draws.
                        let gets: &mut Vec<_> = cells.entry(at).or_default();
                        if !gets.contains(&got) {
                            gets.push(got);
                        }
                    }
                }
            }
        }
        sheet.set_rules(Vec::new());
        cells
    };
    said.sheets.iter_mut().map(take).collect()
}

/// Fails with the lines the two do not share, which for two whole documents is what can be read.
fn same(found: &Said, wanted: &Said, why: &str) -> Result<(), TestCaseError> {
    if found == wanted {
        return Ok(());
    }
    let (found, wanted) = (format!("{found:#?}"), format!("{wanted:#?}"));
    let only_in = |a: &str, b: &str| {
        let held: std::collections::HashSet<&str> = b.lines().collect();
        let lines: Vec<&str> = a.lines().filter(|line| !held.contains(line)).collect();
        lines.join("\n")
    };
    Err(TestCaseError::fail(format!(
        "{why}\nfound:\n{}\nwanted:\n{}",
        only_in(&found, &wanted),
        only_in(&wanted, &found)
    )))
}

fn now(app: &App) -> Said {
    said(&app.state.read().unwrap().doc)
}

fn entries(app: &App) -> usize {
    app.state.read().unwrap().undo.len()
}

/// Fails unless `bytes` read as `app`'s document.
fn holds(bytes: &[u8], app: &App, why: &str) -> Result<(), TestCaseError> {
    let (mut found, mut wanted) = (said(&crate::read_bytes("book", bytes).unwrap()), now(app));
    for (sheet, (got, meant)) in found.sheets.iter_mut().zip(&mut wanted.sheets).enumerate() {
        // A file has these on its cells too.
        let accept = |sheet: &mut Sheet| {
            let rules = sheet.validations().to_vec();
            sheet.set_validations(Vec::new());
            rules
        };
        let (got, meant) = (accept(got), accept(meant));
        let alike = validation::same(&got, &meant);
        prop_assert!(alike, "{why}: sheet {sheet}: {got:#?}\nnot {meant:#?}");
    }
    let (got, meant) = (rules_by_cell(&mut found), rules_by_cell(&mut wanted));
    for (sheet, (got, meant)) in got.iter().zip(&meant).enumerate() {
        for at in got.keys().chain(meant.keys()) {
            prop_assert_eq!(
                got.get(at),
                meant.get(at),
                "{}: sheet {}, {:?}",
                why,
                sheet,
                at
            );
        }
    }
    same(&found, &wanted, why)
}

/// Two sheets, `One` and `Two`, with a few figures on each and nothing to undo.
fn workbook() -> App {
    let app = App::new();
    app.rename_sheet(0, "One").unwrap();
    app.add_sheet("Two").unwrap();
    for (sheet, row, col, text) in [
        (0, 0, 0, "3"),
        (0, 1, 0, "1"),
        (0, 2, 0, "2"),
        (0, 1, 1, "=[.A1]*2"),
        (0, 4, 2, "=SUM([.A1:.A3])"),
        (1, 0, 0, "Name"),
        (1, 1, 1, "7"),
        (1, 2, 1, "=[One.A2]+[.B2]"),
    ] {
        app.enter(sheet, Pos::new(row, col), text, RecalcMode::Document)
            .unwrap();
    }
    // C5:C6 is one array formula, which refuses an edit of either cell alone.
    let mut doc = app.state.read().unwrap().doc.clone();
    doc.sheets[0].set_matrix(Pos::new(4, 2), Some(Span { rows: 2, cols: 1 }));
    app.open_document(doc).unwrap();
    app.recalc().unwrap();
    let doc = app.state.read().unwrap().doc.clone();
    app.open_document(doc).unwrap();
    app
}

/// An input the core refuses would test nothing.
#[test]
fn every_input_and_name_is_taken() {
    let app = workbook();
    for name in NAMES {
        assert!(take(&app, 0, &Step::Name(name.0, name.1)), "{name:?}");
    }
    for text in INPUTS {
        assert!(take(&app, 0, &Step::Enter(Pos::new(5, 4), text)), "{text}");
    }
}

/// Every formula cell and what it holds, a number by its bits.
fn calculated(app: &App) -> Vec<(usize, Pos, String, String)> {
    let state = app.state.read().unwrap();
    let sheets = state.doc.sheets.iter().enumerate();
    sheets
        .flat_map(|(index, sheet)| {
            sheet.formulas().map(move |(pos, formula)| {
                let holds = match sheet.get(pos) {
                    crate::CellValue::Number(n) => format!("{:x}", n.to_bits()),
                    other => format!("{other:?}"),
                };
                (index, pos, formula.to_owned(), holds)
            })
        })
        .collect()
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    /// Calculating what depends on an edit comes to what calculating everything does, to the last
    /// bit, wherever the edits in between came from.
    #[test]
    fn an_edit_leaves_what_a_whole_recalculation_would(
        steps in steps(),
        back in prop::collection::vec(0usize..3, 16),
    ) {
        let app = workbook();
        for ((sheet, step), back) in steps.iter().zip(back) {
            take(&app, *sheet, step);
            for _ in 0..back {
                app.undo();
            }
            // An edit nothing reads, so that whatever is due by now is calculated.
            let entered = app.enter(0, Pos::new(40, 40), "x", RecalcMode::Document).unwrap();
            // A value an edit without a recalculation spoiled stands, and is offered.
            if entered.recalc.is_none_or(|recalc| recalc.spoiled > 0) {
                app.recalc().unwrap();
            }
            let by_edits = calculated(&app);
            let mut doc = app.state.read().unwrap().doc.clone();
            doc.edits.settled = None;
            let whole = App::new();
            whole.open_document(doc).unwrap();
            whole.recalc().unwrap();
            prop_assert_eq!(by_edits, calculated(&whole), "after {:?}", step);
        }
    }

    #[test]
    fn undo_and_redo_give_back_every_state_on_the_way(steps in steps()) {
        let app = workbook();
        let mut states = vec![now(&app)];
        for (sheet, step) in &steps {
            let before = entries(&app);
            let done = take(&app, *sheet, step);
            let state = now(&app);
            if entries(&app) == before {
                same(&state, &states[states.len() - 1], &format!("{step:?} left no undo"))?;
            } else {
                prop_assert!(done, "{:?} was refused and changed something", step);
                states.push(state);
            }
        }
        for state in states.iter().rev().skip(1) {
            prop_assert!(app.undo());
            same(&now(&app), state, "undone")?;
        }
        prop_assert!(!app.can_undo());
        for state in &states[1..] {
            prop_assert!(app.redo());
            same(&now(&app), state, "redone")?;
        }
    }

    /// The saved bytes too, which show what a state compared by value does not, and nobody told.
    #[test]
    fn a_refused_edit_changes_nothing(steps in steps()) {
        #[derive(Default)]
        struct Told(AtomicUsize);
        impl crate::Observer for Told {
            fn changed(&self) {
                self.0.fetch_add(1, Ordering::Relaxed);
            }
        }
        let app = workbook();
        let told = Arc::new(Told::default());
        app.set_observer(told.clone());
        let all = |app: &App| {
            let bytes = app.save_bytes(Form::Flat).unwrap();
            (bytes, entries(app), told.0.load(Ordering::Relaxed))
        };
        let mut before = all(&app);
        for (sheet, step) in &steps {
            let done = take(&app, *sheet, step);
            let after = all(&app);
            prop_assert!(done || after == before, "{:?} was refused and changed something", step);
            before = after;
        }
    }

    #[test]
    fn lines_put_in_and_taken_out_leave_no_trace(
        steps in steps(),
        (sheet, cols, at, count) in (0usize..2, any::<bool>(), 0u32..9, 1u32..4),
    ) {
        let app = workbook();
        for (sheet, step) in &steps {
            take(&app, *sheet, step);
        }
        app.recalc().unwrap();
        let before = now(&app);
        if take(&app, sheet, &Step::Insert { cols, at, count }) {
            let taken_out = take(&app, sheet, &Step::Delete { cols, at, count });
            prop_assert!(taken_out);
            same(&now(&app), &before, "put in and taken out")?;
        }
    }

    /// Written, read, edited further and written into the file it was read from.
    #[test]
    fn a_file_holds_the_document_it_was_written_from(steps in steps(), more in steps()) {
        let app = workbook();
        for (sheet, step) in &steps {
            take(&app, *sheet, step);
        }
        for form in [Form::Flat, Form::Package] {
            let bytes = app.save_bytes(form).unwrap();
            holds(&bytes, &app, "written")?;
            let read = App::new();
            read.open_bytes("book", &bytes).unwrap();
            for (sheet, step) in &more {
                take(&read, *sheet, step);
            }
            holds(&read.save_bytes(form).unwrap(), &read, "edited and written again")?;
        }
    }
    /// Merging what two people did to different cells is both having done it, whichever of the
    /// two is saved over.
    #[test]
    fn merging_edits_apart_is_making_them_all(
        mine in proptest::collection::vec(apart(), 0..6),
        theirs in proptest::collection::vec(apart(), 0..6),
    ) {
        let base = workbook().save_bytes(Form::Flat).unwrap();
        let open = |bytes: &[u8]| {
            let app = App::new();
            app.open_bytes("book", bytes).unwrap();
            app
        };
        let made = |edits: &[(&[Apart], u32)]| {
            let app = open(&base);
            for (edits, col) in edits {
                for edit in *edits {
                    edit.make(&app, *col);
                }
            }
            app.recalc().unwrap();
            app
        };
        let (a, b) = (made(&[(&mine, 6)]), made(&[(&theirs, 9)]));
        let both = made(&[(&mine, 6), (&theirs, 9)]);
        let files = [&a, &b].map(|app| app.save_bytes(Form::Flat).unwrap());
        for (from, onto) in [(0, 1), (1, 0)] {
            let app = open(&files[onto]);
            let outcome = app
                .merge_changes(&open(&base), &open(&files[from]), &|_| None)
                .unwrap();
            prop_assert!(outcome.settled, "{:?}", outcome.clashes);
            holds(&app.save_bytes(Form::Flat).unwrap(), &both, "merged")?;
            if outcome.changed {
                prop_assert!(app.undo());
                holds(&files[onto], &app, "the merge undone")?;
            }
        }
    }
}

/// An edit of one of three columns, so two people's never meet.
#[derive(Clone, Debug)]
enum Apart {
    Value(u32, u32, u32),
    Formula(u32, u32),
    Look(u32, u32, Option<Box<CellStyle>>),
    Percent(u32, u32),
    Width(u32),
    Name(u32),
}

fn apart() -> impl Strategy<Value = Apart> {
    let (row, col) = (0u32..8, 0u32..3);
    prop_oneof![
        (row.clone(), col.clone(), 0u32..1000).prop_map(|(r, c, n)| Apart::Value(r, c, n)),
        (row.clone(), col.clone()).prop_map(|(r, c)| Apart::Formula(r, c)),
        (row.clone(), col.clone(), style()).prop_map(|(r, c, s)| Apart::Look(
            r,
            c,
            s.map(Box::new)
        )),
        (row, col.clone()).prop_map(|(r, c)| Apart::Percent(r, c)),
        col.clone().prop_map(Apart::Width),
        col.prop_map(Apart::Name),
    ]
}

impl Apart {
    /// Made in the three columns from `first`; a value is that person's own.
    fn make(&self, app: &App, first: u32) {
        let at = |row: u32, col: u32| Pos::new(row, first + col);
        match self {
            Apart::Value(row, col, n) => {
                app.set_cell(0, at(*row, *col), f64::from(first * 1000 + n))
                    .unwrap();
            }
            Apart::Formula(row, col) => app.set_formula(0, at(*row, *col), "of:=[.A1]*2").unwrap(),
            Apart::Look(row, col, style) => {
                let pos = at(*row, *col);
                app.set_style(0, pos, pos, style.as_deref().cloned())
                    .unwrap();
            }
            Apart::Percent(row, col) => {
                let pos = at(*row, *col);
                app.set_format(
                    0,
                    pos,
                    pos,
                    Some(numfmt::preset(numfmt::Kind::Percentage, 1, false, "")),
                )
                .unwrap();
            }
            Apart::Width(col) => {
                let col = first + col;
                app.set_col_width(0, col..col + 1, Some("4cm".into()))
                    .unwrap();
            }
            Apart::Name(n) => {
                app.set_name(&format!("own_{first}_{n}"), "[$One.$A$1]")
                    .unwrap();
            }
        }
    }
}
