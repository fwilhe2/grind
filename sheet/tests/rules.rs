// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Conditional formatting's one rule type (`doc/conditional-format.md`), against
//! `samples/conditional-rules.fods` — LibreOffice's own save of two rules on one cell and one
//! rule over two differently styled cell styles (`doc/ods-format.md` §3.6) — and through `App`.

use std::path::PathBuf;

use grind_sheet::rule::Rule;
use grind_sheet::style::CellStyle;
use grind_sheet::{App, CellValue, Form, Pos};

fn sample() -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/samples/conditional-rules.fods"),
    )
    .unwrap()
}

fn open(bytes: &[u8]) -> App {
    let app = App::new();
    app.open_bytes("rules.fods", bytes).unwrap();
    app
}

fn fill(colour: &str) -> CellStyle {
    CellStyle {
        background: Some(colour.into()),
        ..CellStyle::default()
    }
}

fn background(app: &App, row: u32, col: u32) -> Option<String> {
    let view = app.get_viewport(0, row..row + 1, col..col + 1).unwrap();
    view.style(row, col).and_then(|s| s.background.clone())
}

#[test]
fn libreoffices_rules_are_read_in_their_order_and_merged_over_their_cells() {
    let app = open(&sample());
    let rules = app.rules(0).unwrap();
    assert_eq!(
        rules,
        [
            Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.A1]>0", fill("#ff0000")),
            Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.A1]>1", fill("#00ff00")),
            // Two cell styles (bold, italic), one rule: LibreOffice reads it back as one, as grind
            // does.
            Rule::over(Pos::new(1, 1), Pos::new(2, 2), "[.$A2]>0", fill("#00ff00")),
        ]
    );
}

#[test]
fn the_viewport_draws_the_first_rule_that_holds_over_the_cells_own_style() {
    let app = open(&sample());
    // A1 = 5: both rules hold, the first is drawn.
    assert_eq!(background(&app, 0, 0).as_deref(), Some("#ff0000"));
    // A2 = 1: row 2's cells are green, and keep their own bold and italic under it.
    assert_eq!(background(&app, 1, 1).as_deref(), Some("#00ff00"));
    let view = app.get_viewport(0, 1..2, 1..3).unwrap();
    assert_eq!(
        view.style(1, 1).unwrap().font_weight.as_deref(),
        Some("bold")
    );
    assert_eq!(
        view.style(1, 2).unwrap().font_style.as_deref(),
        Some("italic")
    );
    // A3 = 0: nothing holds on row 3.
    assert_eq!(background(&app, 2, 1), None);
    // And it follows the value.
    app.set_cell(0, Pos::new(2, 0), CellValue::Number(3.0))
        .unwrap();
    assert_eq!(background(&app, 2, 1).as_deref(), Some("#00ff00"));
}

#[test]
fn an_untouched_save_is_the_files_own_bytes() {
    let bytes = sample();
    let app = open(&bytes);
    app.set_cell(0, Pos::new(2, 0), CellValue::Number(3.0))
        .unwrap();
    app.set_cell(0, Pos::new(2, 0), CellValue::Number(0.0))
        .unwrap();
    let saved = app.save_bytes(Form::Flat).unwrap();
    let back = open(&saved);
    assert_eq!(back.rules(0).unwrap(), app.rules(0).unwrap());
}

#[test]
fn rules_written_by_this_build_read_back_as_they_were() {
    let app = App::new();
    for (row, value) in [5.0, 1.0, 0.0].into_iter().enumerate() {
        app.set_cell(0, Pos::new(row as u32, 0), CellValue::Number(value))
            .unwrap();
        app.set_cell(0, Pos::new(row as u32, 3), CellValue::Text("x".into()))
            .unwrap();
    }
    let rules = vec![
        Rule {
            ranges: vec![
                (Pos::new(0, 1), Pos::new(1, 2)),
                (Pos::new(2, 3), Pos::new(2, 3)),
            ],
            base: Pos::new(0, 1),
            condition: "[.$A1]>0".into(),
            style: CellStyle {
                color: Some("#ffffff".into()),
                ..fill("#32ad6d")
            },
        },
        Rule::over(Pos::new(0, 0), Pos::new(2, 0), "[.A1]=0", fill("#ff0000")),
    ];
    app.set_rules(0, rules.clone()).unwrap();
    for form in [Form::Flat, Form::Package] {
        let saved = app.save_bytes(form).unwrap();
        let back = App::new();
        back.open_bytes("back.ods", &saved).unwrap();
        // The file states the order only where two rules meet on a cell — a map's place in its
        // style — so two that never do come back in the order their first cell is met.
        let mut back_rules = back.rules(0).unwrap();
        back_rules.reverse();
        assert_eq!(back_rules, rules, "{form:?}");
        // The blank cells a rule covers are drawn too.
        assert_eq!(background(&back, 0, 2).as_deref(), Some("#32ad6d"));
        assert_eq!(background(&back, 2, 0).as_deref(), Some("#ff0000"));
    }
    // One undo step takes them all away.
    assert!(app.undo());
    assert!(
        app.rules(0).unwrap().is_empty(),
        "{:?}",
        app.rules(0).unwrap()
    );
}

#[test]
fn a_changed_rule_replaces_libreoffices_own_copy_and_keeps_everything_else() {
    let bytes = sample();
    let app = open(&bytes);
    let mut rules = app.rules(0).unwrap();
    rules[2].style = fill("#0000ff");
    rules.remove(0);
    app.set_rules(0, rules.clone()).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let back = open(saved.as_bytes());
    assert_eq!(back.rules(0).unwrap(), rules);
    assert!(!saved.contains("calcext:conditional-format"), "{saved}");
    // The cells keep their own bold and italic.
    let view = back.get_viewport(0, 1..2, 1..3).unwrap();
    assert_eq!(
        view.style(1, 1).unwrap().font_weight.as_deref(),
        Some("bold")
    );
    assert_eq!(
        view.style(1, 1).unwrap().background.as_deref(),
        Some("#0000ff")
    );
}

#[test]
fn two_rules_on_one_cell_keep_their_order_through_a_save() {
    let app = App::new();
    app.set_cell(0, Pos::new(0, 0), CellValue::Number(5.0))
        .unwrap();
    let rules = vec![
        Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.A1]>1", fill("#00ff00")),
        Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.A1]>0", fill("#ff0000")),
    ];
    app.set_rules(0, rules.clone()).unwrap();
    let back = open(&app.save_bytes(Form::Flat).unwrap());
    assert_eq!(back.rules(0).unwrap(), rules);
    assert_eq!(background(&back, 0, 0).as_deref(), Some("#00ff00"));
}

#[test]
fn a_condition_that_is_not_a_formula_is_refused() {
    let app = App::new();
    let bad = Rule::over(Pos::new(0, 0), Pos::new(0, 0), "[.A1]>(", fill("#ff0000"));
    assert!(app.set_rules(0, vec![bad]).is_err());
    assert!(
        app.rules(0).unwrap().is_empty(),
        "{:?}",
        app.rules(0).unwrap()
    );
}

#[test]
fn the_reference_index_knows_what_a_rule_reads_on_every_cell_it_covers() {
    use grind_sheet::formula::eval::Address;
    let doc = grind_sheet::read_bytes("rules.fods", &sample()).unwrap();
    let index = grind_sheet::graph::RefIndex::build(&doc);
    // `[.$A2]>0` over B2:C3 reads A2 from row 2 and A3 from row 3 — and nothing reads A4.
    assert!(index.read_by_a_rule(Address::new(0, Pos::new(1, 0))));
    assert!(index.read_by_a_rule(Address::new(0, Pos::new(2, 0))));
    assert!(!index.read_by_a_rule(Address::new(0, Pos::new(3, 0))));
    assert!(index.is_referenced(Address::new(0, Pos::new(2, 0))));
    assert!(!index.is_referenced(Address::new(0, Pos::new(3, 0))));
    let trace = index.dependencies(Address::new(0, Pos::new(2, 0)), 1);
    assert_eq!(
        trace.rules,
        [grind_sheet::graph::Reader {
            sheet: 0,
            number: 2
        }]
    );
    assert_eq!(trace.charts, []);
}

#[test]
fn renaming_a_sheet_or_a_name_carries_every_rule_that_uses_it() {
    let app = App::new();
    app.add_sheet("Ticks").unwrap();
    app.set_name("limit", "=5").unwrap();
    app.set_rules(
        0,
        vec![
            Rule::over(
                Pos::new(0, 0),
                Pos::new(3, 0),
                "[$Ticks.$A1]",
                fill("#00ff00"),
            ),
            Rule::over(
                Pos::new(0, 1),
                Pos::new(3, 1),
                "[.B1]>limit",
                fill("#ff0000"),
            ),
        ],
    )
    .unwrap();
    app.rename_sheet(1, "Done").unwrap();
    app.rename_name("limit", "cap").unwrap();
    let rules = app.rules(0).unwrap();
    assert_eq!(rules[0].condition, "[$Done.$A1]");
    assert_eq!(rules[1].condition, "[.B1]>cap");
    app.inline_name("cap").unwrap();
    assert_eq!(app.rules(0).unwrap()[1].condition, "[.B1]>5");
}

/// LibreOffice's own save of rules past the data: over `A1:A10` of three rows, a whole column, an
/// empty sheet, blanks far from everything, and a whole sheet (`doc/ods-format.md` §3.6).
fn past() -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("tests/data/samples/rules-past-the-data.fods"),
    )
    .unwrap()
}

const LAST: Pos = Pos {
    row: grind_sheet::MAX_ROWS - 1,
    col: grind_sheet::MAX_COLS - 1,
};

/// What the rules of two documents say on every cell where a range of either starts or ends, and
/// just outside: how a rule is cut into ranges is the file's business, the cells it covers are not.
fn assert_same_rules(was: &App, now: &App, context: &str) {
    for sheet in 0..was.sheet_count() {
        let (a, b) = (was.rules(sheet).unwrap(), now.rules(sheet).unwrap());
        let ranges = || a.iter().chain(&b).flat_map(|rule| &rule.ranges);
        let edges = |of: fn(Pos) -> u32, last: u32| -> std::collections::BTreeSet<u32> {
            ranges()
                .flat_map(|(start, end)| [of(*start), of(*end)])
                .flat_map(|at| [at.saturating_sub(1), at, (at + 1).min(last)])
                .collect()
        };
        let cols = edges(|pos| pos.col, LAST.col);
        for row in edges(|pos| pos.row, LAST.row) {
            for col in &cols {
                let at = Pos::new(row, *col);
                let on = |rules: &[Rule]| -> Vec<(Pos, String, CellStyle)> {
                    let here = rules.iter().filter(|rule| rule.covers(at));
                    here.map(|r| (r.base, r.condition.clone(), r.style.clone()))
                        .collect()
                };
                assert_eq!(on(&a), on(&b), "{context}: sheet {sheet}, {at:?}");
            }
        }
        assert_eq!(
            was.used_extent(sheet).unwrap(),
            now.used_extent(sheet).unwrap()
        );
    }
}

fn saved(app: &App) -> (App, Vec<u8>) {
    let bytes = app.save_bytes(Form::Flat).unwrap();
    (open(&bytes), bytes)
}

fn over(start: (u32, u32), end: (u32, u32), colour: &str) -> Rule {
    let start = Pos::new(start.0, start.1);
    let condition = format!("[.{}]>5", grind_sheet::a1::format(None, start));
    Rule::over(start, Pos::new(end.0, end.1), &condition, fill(colour))
}

#[test]
fn a_rule_keeps_the_range_it_was_given_past_the_data() {
    let app = App::new();
    for row in 0..3 {
        app.set_cell(0, Pos::new(row, 0), CellValue::Number(9.0))
            .unwrap();
    }
    for rules in [
        vec![over((0, 0), (9, 0), "#ff0000")],
        vec![over((0, 1), (LAST.row, 1), "#ff0000")],
        vec![over((1, 0), (1, LAST.col), "#ff0000")],
        vec![over((0, 0), (LAST.row, LAST.col), "#ff0000")],
        vec![
            over((99, 3), (199, 4), "#ff0000"),
            over((150, 0), (LAST.row, 3), "#00ff00"),
            over((1, 2), (4, 6), "#0000ff"),
        ],
    ] {
        app.set_rules(0, rules.clone()).unwrap();
        let (back, bytes) = saved(&app);
        assert_same_rules(&app, &back, &format!("{rules:?}"));
        assert_eq!(back.used_extent(0).unwrap(), (3, 1));
        assert!(bytes.len() < 8000, "{} bytes for {rules:?}", bytes.len());
    }
}

#[test]
fn a_rule_over_an_empty_sheet_is_kept() {
    let app = App::new();
    app.set_rules(0, vec![over((1, 1), (4, 2), "#ff0000")])
        .unwrap();
    let (back, _) = saved(&app);
    assert_same_rules(&app, &back, "empty");
    assert_eq!(back.used_extent(0).unwrap(), (0, 0));
    assert_eq!(back.rules(0).unwrap(), app.rules(0).unwrap());
}

#[test]
fn a_rule_covers_what_is_typed_under_it_before_the_save() {
    let app = open(&past());
    app.set_rules(0, vec![over((0, 0), (19, 0), "#00ff00")])
        .unwrap();
    app.set_cell(0, Pos::new(14, 0), CellValue::Number(8.0))
        .unwrap();
    app.set_cell(0, Pos::new(1, 2), CellValue::Number(8.0))
        .unwrap();
    let (back, _) = saved(&app);
    assert_same_rules(&app, &back, "typed");
    assert_eq!(background(&back, 14, 0).as_deref(), Some("#00ff00"));
}

#[test]
fn libreoffices_rules_past_the_data_are_read_whole_and_changed_whole() {
    let app = open(&past());
    let ranges: Vec<_> = (0..5)
        .map(|sheet| app.rules(sheet).unwrap()[0].ranges.clone())
        .collect();
    let range = |a: (u32, u32), b: (u32, u32)| vec![(Pos::new(a.0, a.1), Pos::new(b.0, b.1))];
    assert_eq!(
        ranges,
        [
            range((0, 0), (9, 0)),
            range((0, 1), (LAST.row, 1)),
            range((1, 1), (4, 2)),
            range((99, 3), (199, 4)),
            vec![(Pos::new(0, 0), LAST)],
        ]
    );
    // Another colour over the same cells, then no rule at all: nothing of the old one is left.
    for sheet in 0..5 {
        let mut rules = app.rules(sheet).unwrap();
        rules[0].style = fill("#00ff00");
        app.set_rules(sheet, rules).unwrap();
    }
    let (green, bytes) = saved(&app);
    assert_same_rules(&app, &green, "another colour");
    assert!(bytes.len() < past().len() + 4000, "{}", bytes.len());
    for sheet in 0..5 {
        app.set_rules(sheet, Vec::new()).unwrap();
    }
    let (none, _) = saved(&app);
    for sheet in 0..5 {
        assert_eq!(none.rules(sheet).unwrap(), [], "sheet {sheet}");
    }
}

/// A cell only a rule touched keeps the rest of the style it had, whether or not grind reads it.
#[test]
fn a_rule_taken_off_blank_cells_leaves_the_rest_of_their_style() {
    let text = String::from_utf8(past()).unwrap();
    let plain = "<style:style style:name=\"ce2\" style:family=\"table-cell\" \
                 style:parent-style-name=\"Default\">";
    let locked = format!("{plain}<style:table-cell-properties style:cell-protect=\"none\"/>");
    assert!(text.contains(plain));
    let app = open(text.replace(plain, &locked).as_bytes());
    app.set_rules(1, vec![over((2, 1), (5, 1), "#00ff00")])
        .unwrap();
    let (back, bytes) = saved(&app);
    assert_same_rules(&app, &back, "locked");
    let bytes = String::from_utf8(bytes).unwrap();
    // The file's own, one with the new rule and one with none.
    assert_eq!(bytes.matches("style:cell-protect=\"none\"").count(), 3);
}

#[test]
fn rules_and_edits_in_any_order_read_back_as_they_were() {
    std::thread::scope(|scope| {
        for seed in 1..=4 {
            scope.spawn(move || rules_and_edits(seed));
        }
    });
}

fn rules_and_edits(mut seed: u64) {
    let mut roll = move |n: u32| {
        seed = seed.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
        ((seed >> 33) as u32) % n
    };
    let far = |n: u32, last: u32| if n == 11 { last } else { n };
    for round in 0..40 {
        let app = if round % 3 == 0 {
            App::new()
        } else {
            open(&past())
        };
        let sheets = app.sheet_count() as u32;
        let mut said = Vec::new();
        for _ in 0..=roll(5) {
            let sheet = roll(sheets) as usize;
            let at = Pos::new(roll(12), roll(6));
            match roll(8) {
                0..=3 => {
                    let rules: Vec<Rule> = (0..roll(4))
                        .map(|i| {
                            let start = (roll(12).min(10), roll(12).min(10));
                            let end = (
                                far(start.0.max(roll(12)), LAST.row),
                                far(start.1.max(roll(12)), LAST.col),
                            );
                            over(start, end, ["#ff0000", "#00ff00", "#0000ff"][i as usize])
                        })
                        .collect();
                    said.push(format!("{sheet} {rules:?}"));
                    app.set_rules(sheet, rules).unwrap();
                }
                4 | 5 => {
                    said.push(format!("{sheet} {at:?} = 3"));
                    app.set_cell(sheet, at, CellValue::Number(3.0)).unwrap();
                }
                6 => {
                    said.push(format!("{sheet} {at:?} cleared"));
                    app.set_cell(sheet, at, CellValue::Empty).unwrap();
                }
                _ => {
                    said.push(format!("{sheet} row {} hidden", at.row));
                    app.set_row_hidden(sheet, at.row..at.row + 1, true).unwrap();
                }
            }
        }
        let (back, bytes) = saved(&app);
        assert_same_rules(&app, &back, &format!("round {round}: {said:#?}"));
        assert!(bytes.len() < 60_000, "round {round}: {} bytes", bytes.len());
        // And once more, out of the file it has just written.
        let (again, _) = saved(&back);
        assert_same_rules(&back, &again, &format!("round {round}, again"));
    }
}

/// A rule's relative references move across as well as down from the cell it is written from.
#[test]
fn a_condition_reads_the_cell_as_far_across_as_its_own() {
    let app = App::new();
    app.set_cell(0, Pos::new(4, 1), 9.0).unwrap();
    let rule = Rule {
        base: Pos::new(4, 2),
        ..Rule::over(Pos::new(4, 2), Pos::new(4, 5), "[.B5]>5", fill("#ff0000"))
    };
    app.set_rules(0, vec![rule]).unwrap();
    app.set_cell(0, Pos::new(4, 4), 9.0).unwrap();
    let view = app.get_viewport(0, 4..5, 0..8).unwrap();
    let filled: Vec<u32> = (0..8)
        .filter(|&col| view.style(4, col).is_some_and(|s| s.background.is_some()))
        .collect();
    assert_eq!(filled, [2, 5]);
}

/// LibreOffice's own save of a rule in one format with a data bar beside a kind only it has, of
/// two formats on the same cells, and of a sheet with neither (`doc/ods-format.md` §3.6).
fn beside_bars() -> Vec<u8> {
    std::fs::read(
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/data/samples/rules-beside-bars.fods"),
    )
    .unwrap()
}

/// The `calcext:conditional-formats` of each sheet, in order, `""` where there is none.
fn blocks(saved: &[u8]) -> Vec<String> {
    let text = std::str::from_utf8(saved).unwrap();
    text.split("<table:table ")
        .skip(1)
        .map(|table| {
            let at = table.find("<calcext:conditional-formats>");
            let end = table.find("</calcext:conditional-formats>");
            at.zip(end).map_or("", |(at, end)| &table[at..end]).into()
        })
        .collect()
}

#[test]
fn a_second_format_on_the_same_cells_is_read_and_stays() {
    let app = open(&beside_bars());
    let first = Rule::over(Pos::new(0, 0), Pos::new(4, 0), "[.A1]>3", fill("#ff0000"));
    let second = Rule::over(
        Pos::new(0, 0),
        Pos::new(4, 0),
        "AND([.A1]>=2;[.A1]<=5)",
        fill("#0000ff"),
    );
    assert_eq!(app.rules(1).unwrap(), [first.clone(), second.clone()]);
    assert_eq!(background(&app, 1, 0), None, "that is another sheet");
    let added = Rule::over(Pos::new(0, 2), Pos::new(1, 2), "[.C1]>0", fill("#00ff00"));
    app.add_rule(1, added.clone()).unwrap();
    let (back, bytes) = saved(&app);
    assert_eq!(back.rules(1).unwrap(), [first, second, added]);
    assert_eq!(blocks(&bytes)[0], blocks(&beside_bars())[0], "untouched");
}

#[test]
fn a_rule_is_in_libreoffices_spelling_where_the_file_has_one_on_any_sheet() {
    let app = open(&beside_bars());
    app.add_rule(2, over((0, 0), (4, 0), "#00ff00")).unwrap();
    app.add_sheet("My Sheet").unwrap();
    app.add_rule(3, over((0, 0), (4, 0), "#00ff00")).unwrap();
    let (back, bytes) = saved(&app);
    assert_same_rules(&app, &back, "beside bars");
    let blocks = blocks(&bytes);
    for (block, range) in [
        (&blocks[2], "Plain.A1:Plain.A5"),
        (
            &blocks[3],
            "&apos;My Sheet&apos;.A1:&apos;My Sheet&apos;.A5",
        ),
    ] {
        assert_eq!(block.matches("<calcext:condition ").count(), 1, "{block}");
        assert!(block.contains(range), "{block}");
        assert!(block.contains("\"formula-is([.A1]&gt;5)\""), "{block}");
    }
    // Without a rule again, without a block.
    app.set_rules(2, Vec::new()).unwrap();
    assert_eq!(self::blocks(&saved(&app).1)[2], "");
}

#[test]
fn a_changed_rule_leaves_the_bar_and_the_kinds_only_libreoffice_has() {
    let app = open(&beside_bars());
    app.set_rules(0, vec![over((0, 0), (4, 0), "#00ff00")])
        .unwrap();
    let (back, bytes) = saved(&app);
    assert_same_rules(&app, &back, "bars");
    let block = &blocks(&bytes)[0];
    assert_eq!(block.matches("<calcext:condition ").count(), 2, "{block}");
    assert!(block.contains("<calcext:data-bar "), "{block}");
    assert!(block.contains("top-elements(1)"), "{block}");
    assert!(!block.contains("formula-is([.A1]&gt;3)"), "{block}");
    app.set_rules(0, Vec::new()).unwrap();
    let block = &blocks(&saved(&app).1)[0];
    assert!(block.contains("<calcext:data-bar "), "{block}");
    assert!(!block.contains("formula-is("), "{block}");
}

#[test]
fn formats_follow_their_sheets_new_name() {
    let app = open(&beside_bars());
    app.set_rules(0, Vec::new()).unwrap();
    let (app, _) = saved(&app);
    // No rule is left on it, only what grind does not read.
    app.rename_sheet(0, "It's").unwrap();
    let block = &blocks(&saved(&app).1)[0];
    assert!(!block.contains("Bars."), "{block}");
    let named = "&apos;It&apos;&apos;s&apos;.A1:&apos;It&apos;&apos;s&apos;.A5";
    assert_eq!(block.matches(named).count(), 2, "{block}");
}
