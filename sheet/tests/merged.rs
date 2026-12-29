// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Two versions of a spreadsheet merged (`App::merge_changes`), over the spreadsheets vendored
//! here and over small ones: one side's change arrives, both sides' differing ones are asked
//! about, and what a merge cannot carry is a clash rather than gone.

use std::fmt::Write as _;
use std::path::PathBuf;

use grind_sheet::model::{CellValue, Pos};
use grind_sheet::rule::Rule;
use grind_sheet::style::CellStyle;
use grind_sheet::validation::{Accepts, Validation};
use grind_sheet::{App, Checkbox, Clash, Comment, Filter, Form, Outcome, RecalcMode, Side};

/// An edit, and what a failure calls it.
type Named = (&'static str, fn(&App));

fn documents() -> Vec<PathBuf> {
    let mut files: Vec<PathBuf> = ["kb", "samples", "functions"]
        .iter()
        .flat_map(|dir| {
            let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("tests/data")
                .join(dir);
            std::fs::read_dir(dir)
                .unwrap()
                .map(|entry| entry.unwrap().path())
        })
        .filter(|path| path.extension().is_some_and(|ext| ext == "fods"))
        .collect();
    files.sort();
    assert!(files.len() >= 20);
    files
}

fn open(bytes: &[u8]) -> App {
    let app = App::new();
    app.open_bytes("book", bytes).unwrap();
    app
}

fn edited(bytes: &[u8], edit: impl Fn(&App)) -> Vec<u8> {
    let app = open(bytes);
    edit(&app);
    app.save_bytes(Form::Flat).unwrap()
}

fn merge(base: &[u8], mine: &[u8], theirs: &[u8], prefer: Option<Side>) -> (Outcome, Vec<u8>) {
    let app = open(theirs);
    let settle = |_: &Clash| prefer;
    let outcome = app
        .merge_changes(&open(base), &open(mine), &settle)
        .unwrap();
    (outcome, app.save_bytes(Form::Flat).unwrap())
}

fn enter(app: &App, at: (u32, u32), text: &str) {
    app.enter(0, Pos::new(at.0, at.1), text, RecalcMode::Document)
        .unwrap();
}

fn value(bytes: &[u8], row: u32, col: u32) -> CellValue {
    let app = open(bytes);
    let view = app.get_viewport(0, row..row + 1, col..col + 1).unwrap();
    view.get(row, col).cloned().unwrap_or(CellValue::Empty)
}

fn small() -> Vec<u8> {
    let app = App::new();
    for (row, name, amount) in [(0, "Rent", "900"), (1, "Food", "310"), (2, "Fuel", "75")] {
        enter(&app, (row, 0), name);
        enter(&app, (row, 1), amount);
    }
    enter(&app, (3, 1), "=SUM([.B1:.B3])");
    app.save_bytes(Form::Flat).unwrap()
}

#[test]
fn without_changes_of_mine_theirs_stays_byte_for_byte() {
    for path in documents() {
        let base = std::fs::read(&path).unwrap();
        let theirs = edited(&base, |app| enter(app, (40, 30), "theirs"));
        for theirs in [&base, &theirs] {
            let (outcome, merged) = merge(&base, &base, theirs, None);
            assert!(
                outcome.settled && !outcome.changed,
                "{}: {outcome:?}",
                path.display()
            );
            assert_eq!(&merged, theirs, "{}", path.display());
        }
        let (outcome, merged) = merge(&base, &theirs, &theirs, None);
        assert!(
            outcome.settled && !outcome.changed,
            "{}: {outcome:?}",
            path.display()
        );
        assert_eq!(merged, theirs);
    }
}

#[test]
fn both_sides_changes_arrive_in_every_document() {
    for path in documents() {
        let base = std::fs::read(&path).unwrap();
        let mine = edited(&base, |app| {
            app.set_cell(0, Pos::new(41, 30), 41.0).unwrap();
        });
        let theirs = edited(&base, |app| {
            app.set_cell(0, Pos::new(42, 31), 42.0).unwrap();
        });
        for (a, b) in [(&mine, &theirs), (&theirs, &mine)] {
            let (outcome, merged) = merge(&base, a, b, None);
            assert_eq!(outcome.clashes, [], "{}", path.display());
            assert!(outcome.changed);
            assert_eq!(
                value(&merged, 41, 30),
                CellValue::Number(41.0),
                "{}",
                path.display()
            );
            assert_eq!(
                value(&merged, 42, 31),
                CellValue::Number(42.0),
                "{}",
                path.display()
            );
        }
    }
}

#[test]
fn a_total_is_recalculated_over_both_sides() {
    let base = small();
    let mine = edited(&base, |app| enter(app, (0, 1), "1000"));
    let theirs = edited(&base, |app| enter(app, (1, 1), "400"));
    let (outcome, merged) = merge(&base, &mine, &theirs, None);
    assert_eq!(outcome.clashes, []);
    assert_eq!(value(&merged, 3, 1), CellValue::Number(1475.0));
}

#[test]
fn one_cell_changed_twice_is_asked_about() {
    let base = small();
    let mine = edited(&base, |app| {
        enter(app, (0, 1), "1000");
        enter(app, (2, 1), "80");
    });
    let theirs = edited(&base, |app| enter(app, (0, 1), "950"));

    let (outcome, merged) = merge(&base, &mine, &theirs, None);
    assert!(!outcome.settled && !outcome.changed);
    assert_eq!(merged, theirs, "nothing changes while a clash is open");
    let [clash] = &outcome.clashes[..] else {
        panic!("{:?}", outcome.clashes)
    };
    assert_eq!((&*clash.at, &*clash.what), ("Sheet1.B1", "value"));
    assert_eq!((&*clash.mine[0], &*clash.theirs[0]), ("1000", "950"));

    for (side, rent, total) in [(Side::Mine, 1000.0, 1390.0), (Side::Theirs, 950.0, 1340.0)] {
        let (outcome, merged) = merge(&base, &mine, &theirs, Some(side));
        assert!(outcome.settled && outcome.changed);
        assert_eq!(value(&merged, 0, 1), CellValue::Number(rent));
        assert_eq!(value(&merged, 3, 1), CellValue::Number(total));
    }
}

#[test]
fn a_look_and_a_value_of_one_cell_merge() {
    let base = small();
    let mine = edited(&base, |app| {
        let bold = CellStyle {
            font_weight: Some("bold".into()),
            ..Default::default()
        };
        app.set_style(0, Pos::new(0, 1), Pos::new(0, 1), Some(bold))
            .unwrap();
    });
    let theirs = edited(&base, |app| enter(app, (0, 1), "950"));
    for (a, b) in [(&mine, &theirs), (&theirs, &mine)] {
        let (outcome, merged) = merge(&base, a, b, None);
        assert_eq!(outcome.clashes, []);
        assert_eq!(value(&merged, 0, 1), CellValue::Number(950.0));
        assert!(
            String::from_utf8(merged)
                .unwrap()
                .contains("fo:font-weight=\"bold\"")
        );
    }
}

#[test]
fn a_moved_row_or_a_new_sheet_is_one_clash_about_the_document() {
    let base = small();
    let theirs = edited(&base, |app| enter(app, (2, 1), "80"));
    let reshapes: [Named; 5] = [
        ("row in", |app| {
            app.insert_rows(0, 1, 1).unwrap();
        }),
        ("row out", |app| {
            app.delete_rows(0, 0, 1).unwrap();
        }),
        ("column in", |app| {
            app.insert_cols(0, 0, 1).unwrap();
        }),
        ("sheet in", |app| {
            app.add_sheet("More").unwrap();
        }),
        ("renamed", |app| {
            app.rename_sheet(0, "Costs").unwrap();
        }),
    ];
    for (what, reshape) in reshapes {
        let mine = edited(&base, reshape);
        for (a, b) in [(&mine, &theirs), (&theirs, &mine)] {
            let (outcome, _) = merge(&base, a, b, None);
            assert!(!outcome.settled, "{what}");
            assert_eq!(outcome.clashes.len(), 1, "{what}");
            assert_eq!(outcome.clashes[0].at, "document", "{what}");
        }
        let (_, merged) = merge(&base, &mine, &theirs, Some(Side::Theirs));
        assert_eq!(merged, theirs, "{what}");
        let (_, merged) = merge(&base, &mine, &theirs, Some(Side::Mine));
        assert_eq!(merged, mine, "{what}");
        // Alone it is no clash: there is nothing to lose by taking it.
        let (outcome, merged) = merge(&base, &mine, &base, None);
        assert!(outcome.clashes.is_empty() && outcome.changed, "{what}");
        assert_eq!(merged, mine, "{what}");
    }
}

#[test]
fn what_the_model_does_not_hold_is_a_clash_and_not_lost() {
    let base = small();
    let text = String::from_utf8(base.clone()).unwrap();
    let at = text
        .find("<text:p>Food</text:p>")
        .expect("the cell is there");
    let (before, after) = text.split_at(at);
    let mine = format!(
        "{before}<table:detective><table:operation table:name=\"trace-errors\" \
         table:index=\"0\"/></table:detective>{after}"
    )
    .into_bytes();
    let theirs = edited(&base, |app| enter(app, (0, 1), "950"));

    let (outcome, merged) = merge(&base, &mine, &theirs, None);
    assert!(!outcome.settled);
    assert_eq!(merged, theirs);
    let said = &outcome.clashes[0].mine;
    assert!(
        said.iter().any(|line| line.contains("table:detective")),
        "{said:?}"
    );

    let (outcome, merged) = merge(&base, &mine, &theirs, Some(Side::Mine));
    assert!(outcome.settled);
    assert!(
        String::from_utf8(merged.clone())
            .unwrap()
            .contains("trace-errors")
    );
    assert_eq!(
        value(&merged, 0, 1),
        CellValue::Number(950.0),
        "theirs is merged in"
    );

    // The other way round the note is in the file saved over, where it stays.
    let (outcome, merged) = merge(&base, &theirs, &mine, None);
    assert_eq!(outcome.clashes, []);
    assert!(
        String::from_utf8(merged.clone())
            .unwrap()
            .contains("trace-errors")
    );
    assert_eq!(value(&merged, 0, 1), CellValue::Number(950.0));
}

#[test]
fn merged_cells_are_merged_whole() {
    let base = small();
    let mine = edited(&base, |app| {
        app.merge(0, Pos::new(5, 0), Pos::new(6, 1)).unwrap();
    });
    let theirs = edited(&base, |app| enter(app, (6, 1), "9"));
    let (outcome, _) = merge(&base, &mine, &theirs, None);
    assert_eq!(outcome.clashes.len(), 1);
    assert_eq!(outcome.clashes[0].at, "Sheet1.A6:B7");
    let elsewhere = edited(&base, |app| enter(app, (0, 1), "9"));
    let (outcome, merged) = merge(&base, &mine, &elsewhere, None);
    assert_eq!(outcome.clashes, []);
    assert_eq!(
        open(&merged).merges(0).unwrap(),
        [(Pos::new(5, 0), Pos::new(6, 1))]
    );
}

#[test]
fn a_merge_is_one_undo_step() {
    let base = small();
    let mine = edited(&base, |app| enter(app, (0, 1), "1000"));
    let app = open(&base);
    enter(&app, (1, 1), "400");
    app.merge_changes(&open(&base), &open(&mine), &|_| None)
        .unwrap();
    let total = |app: &App| {
        app.get_viewport(0, 3..4, 1..2)
            .unwrap()
            .get(3, 1)
            .cloned()
            .unwrap()
    };
    assert_eq!(total(&app), CellValue::Number(1475.0));
    assert!(app.undo());
    assert_eq!(total(&app), CellValue::Number(1375.0));
}

#[test]
fn a_package_merges_as_its_flat_twin_does() {
    let base = small();
    let mine = edited(&base, |app| enter(app, (0, 1), "1000"));
    let theirs = open(&base);
    enter(&theirs, (1, 1), "400");
    let package = theirs.save_bytes(Form::Package).unwrap();
    let app = open(&package);
    let unchanged = app
        .merge_changes(&open(&base), &open(&base), &|_| None)
        .unwrap();
    assert!(!unchanged.changed);
    let outcome = app
        .merge_changes(&open(&base), &open(&mine), &|_| None)
        .unwrap();
    assert_eq!(outcome.clashes, []);
    assert_eq!(
        value(&app.save_bytes(Form::Package).unwrap(), 3, 1),
        CellValue::Number(1475.0)
    );
}

type Edit = (&'static str, fn(&App));

const ORDINARY: &[Edit] = &[
    ("bold", |a| {
        let bold = CellStyle {
            font_weight: Some("bold".into()),
            ..Default::default()
        };
        a.set_style(0, Pos::new(0, 0), Pos::new(1, 1), Some(bold))
            .unwrap();
    }),
    ("percent", |a| {
        let format =
            grind_sheet::numfmt::preset(grind_sheet::numfmt::Kind::Percentage, 1, false, "");
        a.set_format(0, Pos::new(1, 1), Pos::new(1, 1), Some(format))
            .unwrap();
    }),
    ("width", |a| {
        a.set_col_width(0, 0..1, Some("4.1cm".into())).unwrap();
    }),
    ("height", |a| {
        a.set_row_height(0, 0..1, Some("1.1cm".into())).unwrap();
    }),
    ("hide", |a| {
        a.set_row_hidden(0, 1..2, true).unwrap();
    }),
    ("freeze", |a| {
        a.set_frozen(0, 2, 1).unwrap();
    }),
    ("name", |a| {
        a.set_name("zz_new", "[.$A$1]").unwrap();
    }),
    ("clear", |a| {
        a.set_cell(0, Pos::new(1, 1), CellValue::Empty).unwrap();
    }),
];

/// None of these is mistaken for something a merge cannot carry, whatever program wrote the file.
#[test]
fn an_ordinary_edit_of_any_document_is_no_clash() {
    let mut wrong = Vec::new();
    for path in documents() {
        let base = std::fs::read(&path).unwrap();
        let name = path.file_name().unwrap().display().to_string();
        let far = |app: &App| app.set_cell(0, Pos::new(42, 31), 42.0).unwrap();
        let theirs = edited(&base, far);
        // Recalculating changes what some of these files say a formula comes to.
        for (what, edit) in ORDINARY {
            let mine = edited(&base, edit);
            let (outcome, merged) = merge(&base, &mine, &theirs, None);
            if !outcome.clashes.is_empty() {
                wrong.push(format!("{name}, {what}: {:?}", outcome.clashes));
                continue;
            }
            let both = edited(&mine, |app| {
                far(app);
                app.recalc().unwrap();
            });
            let left = open(&merged).diff(&open(&both));
            // Left as they were, and said so, where some result is not one to compute again.
            let recalculated = outcome.changed && outcome.stale.is_empty();
            // One rule may be spelled over other ranges to the same effect.
            let same = left.names.is_empty()
                && left.sheets.iter().all(|sheet| {
                    sheet.edited.is_empty()
                        && sheet.restyled.is_empty()
                        && sheet.also.iter().all(|what| *what == "conditional formats")
                        && (sheet.recomputed.is_empty() || !recalculated)
                });
            if !same {
                wrong.push(format!("{name}, {what}: {left:?}"));
            }
        }
    }
    assert!(wrong.is_empty(), "{}", wrong.join("\n"));
}

/// One thing about a sheet, as each side may set it.
struct Thing {
    /// Where and what a clash about it says it is.
    says: (&'static str, &'static str),
    one: fn(&App),
    other: fn(&App),
    none: fn(&App),
}

fn at(address: &str) -> Pos {
    let reference = grind_sheet::a1::parse(address).unwrap();
    grind_sheet::a1::resolve(&App::new(), &reference).unwrap().1
}

fn styled(app: &App, address: &str, style: CellStyle) {
    app.set_style(0, at(address), at(address), Some(style))
        .unwrap();
}

fn formatted(app: &App, decimals: u8) {
    use grind_sheet::numfmt::{Kind, preset};
    let format = preset(Kind::Percentage, decimals, false, "");
    app.set_format(0, at("B1"), at("B1"), Some(format)).unwrap();
}

fn commented(app: &App, text: &str) {
    let comment = Comment {
        text: text.to_owned(),
        author: None,
        date: None,
        shown: false,
    };
    app.set_comment(0, at("A2"), Some(comment)).unwrap();
}

fn ticked(app: &App, label: &str) {
    let checkbox = Checkbox {
        link: None,
        checked: true,
        name: None,
        label: Some(label.to_owned()),
    };
    app.set_checkbox(0, at("D1"), Some(checkbox)).unwrap();
}

fn ruled(app: &App, condition: &str) {
    let red = CellStyle {
        color: Some("#ff0000".into()),
        ..Default::default()
    };
    let rule = Rule::over(at("B1"), at("B3"), condition, red);
    app.set_rules(0, vec![rule]).unwrap();
}

fn barred(app: &App, color: &str) {
    let bar = grind_sheet::DataBar::over(at("B1"), at("B3"), color);
    app.set_bars(0, vec![bar]).unwrap();
}

fn accepting(app: &App, entries: [&str; 2]) {
    let accepts = Accepts::OneOf(entries.map(str::to_owned).to_vec());
    let rule = Validation::over(at("A1"), at("A3"), accepts);
    app.set_validation(0, rule).unwrap();
}

fn filtered(app: &App, end: &str) {
    let filter = Filter::new("list", at("A1"), at(end));
    app.set_filter(0, Some(filter)).unwrap();
}

fn charted(app: &App, x: &str, end: &str) {
    let shape = None;
    let spec = app.suggest_chart(0, at("A1"), at(end), shape).unwrap().spec;
    app.add_chart(0, &spec, x, "1cm", "8cm", "5cm").unwrap();
}

/// Everything a merge carries that is not what a cell holds (`doc/merge.md`).
const THINGS: &[Thing] = &[
    Thing {
        says: ("Sheet1.B1", "number format"),
        one: |a| formatted(a, 1),
        other: |a| formatted(a, 2),
        none: |a| {
            a.set_format(0, at("B1"), at("B1"), None).unwrap();
        },
    },
    Thing {
        says: ("Sheet1.B2", "look"),
        one: |a| {
            let mut borders: [Option<String>; 4] = Default::default();
            borders[3] = Some("0.5pt solid #000000".into());
            let style = CellStyle {
                font_weight: Some("bold".into()),
                borders,
                ..Default::default()
            };
            styled(a, "B2", style);
        },
        other: |a| {
            let style = CellStyle {
                background: Some("#ffff00".into()),
                ..Default::default()
            };
            styled(a, "B2", style);
        },
        none: |a| {
            a.set_style(0, at("B2"), at("B2"), None).unwrap();
        },
    },
    Thing {
        says: ("Sheet1.D1", "checkbox"),
        one: |a| ticked(a, "Paid"),
        other: |a| ticked(a, "Sent"),
        none: |a| a.set_checkbox(0, at("D1"), None).unwrap(),
    },
    Thing {
        says: ("Sheet1.A2", "comment"),
        one: |a| commented(a, "Too much"),
        other: |a| commented(a, "Too little"),
        none: |a| a.set_comment(0, at("A2"), None).unwrap(),
    },
    Thing {
        says: ("Sheet1.A3", "link"),
        one: |a| a.set_link(0, at("A3"), Some("#Sheet1.B1"), None).unwrap(),
        other: |a| a.set_link(0, at("A3"), Some("#Sheet1.B2"), None).unwrap(),
        none: |a| a.set_link(0, at("A3"), None, None).unwrap(),
    },
    Thing {
        says: ("column B on Sheet1", "width"),
        one: |a| {
            a.set_col_width(0, 1..2, Some("4cm".into())).unwrap();
        },
        other: |a| {
            a.set_col_width(0, 1..2, Some("5cm".into())).unwrap();
        },
        none: |a| {
            a.set_col_width(0, 1..2, None).unwrap();
        },
    },
    Thing {
        says: ("row 2 on Sheet1", "height"),
        one: |a| {
            a.set_row_height(0, 1..2, Some("1cm".into())).unwrap();
        },
        other: |a| {
            a.set_row_height(0, 1..2, Some("2cm".into())).unwrap();
        },
        none: |a| {
            a.set_row_height(0, 1..2, None).unwrap();
        },
    },
    Thing {
        says: ("Sheet1", "conditional formats"),
        one: |a| ruled(a, "[.B1]>100"),
        other: |a| ruled(a, "[.B1]>500"),
        none: |a| a.set_rules(0, Vec::new()).unwrap(),
    },
    Thing {
        says: ("Sheet1", "data bars"),
        one: |a| barred(a, "#3366cc"),
        other: |a| barred(a, "#118844"),
        none: |a| a.set_bars(0, Vec::new()).unwrap(),
    },
    Thing {
        says: ("Sheet1", "validation"),
        one: |a| accepting(a, ["Rent", "Food"]),
        other: |a| accepting(a, ["Rent", "Fuel"]),
        none: |a| a.clear_validation(0, at("A1"), at("A3")).unwrap(),
    },
    Thing {
        says: ("Sheet1", "filter"),
        one: |a| filtered(a, "B3"),
        other: |a| filtered(a, "B4"),
        none: |a| a.set_filter(0, None).unwrap(),
    },
    Thing {
        says: ("Sheet1", "frozen rows and columns"),
        one: |a| a.set_frozen(0, 1, 0).unwrap(),
        other: |a| a.set_frozen(0, 2, 1).unwrap(),
        none: |a| a.set_frozen(0, 0, 0).unwrap(),
    },
    Thing {
        says: ("Sheet1", "print range"),
        one: |a| {
            a.set_print_ranges(0, vec![(at("A1"), at("B3"))]).unwrap();
        },
        other: |a| {
            a.set_print_ranges(0, vec![(at("A1"), at("A4"))]).unwrap();
        },
        none: |a| {
            a.set_print_ranges(0, Vec::new()).unwrap();
        },
    },
    Thing {
        says: ("Sheet1", "repeated rows"),
        one: |a| {
            a.set_repeated_rows(0, Some((0, 0))).unwrap();
        },
        other: |a| {
            a.set_repeated_rows(0, Some((0, 1))).unwrap();
        },
        none: |a| {
            a.set_repeated_rows(0, None).unwrap();
        },
    },
    Thing {
        says: ("Sheet1", "repeated columns"),
        one: |a| {
            a.set_repeated_cols(0, Some((0, 0))).unwrap();
        },
        other: |a| {
            a.set_repeated_cols(0, Some((0, 1))).unwrap();
        },
        none: |a| {
            a.set_repeated_cols(0, None).unwrap();
        },
    },
    Thing {
        says: ("name total", "name"),
        one: |a| a.set_name("total", "[$Sheet1.$B$4]").unwrap(),
        other: |a| a.set_name("total", "[$Sheet1.$B$3]").unwrap(),
        none: |a| assert!(a.clear_name("total")),
    },
];

/// That `merged` is `expected`, by everything a comparison of two documents looks at.
fn same(merged: &[u8], expected: &[u8], what: &str) {
    let left = open(merged).diff(&open(expected));
    assert!(left.is_empty(), "{what}: {left:?}");
}

fn elsewhere(app: &App) {
    enter(app, (5, 0), "Phone");
}

/// Each thing, set by one side, by both alike, and by each its own way.
#[test]
fn whatever_one_side_sets_arrives_and_what_both_set_is_asked_about() {
    let base = small();
    for Thing {
        says, one, other, ..
    } in THINGS
    {
        let what = says.1;
        let (a, b) = (edited(&base, one), edited(&base, other));
        for (x, y) in [(&base, &a), (&base, &b), (&a, &b)] {
            assert!(!open(x).diff(&open(y)).is_empty(), "{what} is not compared");
        }
        let far = edited(&base, elsewhere);
        let both = edited(&a, elsewhere);
        for (mine, theirs) in [(&a, &far), (&far, &a)] {
            let (outcome, merged) = merge(&base, mine, theirs, None);
            assert_eq!(outcome.clashes, [], "{what}");
            same(&merged, &both, what);
        }

        let (outcome, merged) = merge(&base, &a, &a, None);
        assert!(outcome.settled && !outcome.changed, "{what}");
        assert_eq!(merged, a, "{what}");

        let (outcome, merged) = merge(&base, &a, &b, None);
        assert!(!outcome.settled, "{what}");
        assert_eq!(merged, b, "{what}");
        let [clash] = &outcome.clashes[..] else {
            panic!("{what}: {:?}", outcome.clashes)
        };
        assert_eq!((&*clash.at, &*clash.what), *says);
        assert!(!clash.mine.is_empty() && !clash.theirs.is_empty(), "{what}");
        assert_ne!(clash.mine, clash.theirs, "{what}: both read alike");
        for (side, chosen) in [(Side::Mine, &a), (Side::Theirs, &b)] {
            let (outcome, merged) = merge(&base, &a, &b, Some(side));
            assert!(outcome.settled, "{what}");
            same(&merged, chosen, what);
        }
    }
}

/// Each thing, taken away by one side while the other works elsewhere or changes it.
#[test]
fn whatever_one_side_takes_away_goes() {
    for Thing {
        says,
        one,
        other,
        none,
    } in THINGS
    {
        let what = says.1;
        let base = edited(&small(), one);
        let gone = edited(&base, none);
        assert!(!open(&base).diff(&open(&gone)).is_empty(), "{what} stays");
        let far = edited(&base, elsewhere);
        for (mine, theirs) in [(&gone, &far), (&far, &gone)] {
            let (outcome, merged) = merge(&base, mine, theirs, None);
            assert_eq!(outcome.clashes, [], "{what}");
            same(&merged, &edited(&gone, elsewhere), what);
        }
        let changed = edited(&base, other);
        for (mine, theirs) in [(&gone, &changed), (&changed, &gone)] {
            let (outcome, merged) = merge(&base, mine, theirs, None);
            if what == "height" {
                // Without one a row is as high as its content, and a height set by hand goes
                // before that.
                assert_eq!(outcome.clashes, []);
                same(&merged, &changed, what);
                continue;
            }
            assert_eq!(outcome.clashes.len(), 1, "{what}: {outcome:?}");
            let (_, merged) = merge(&base, mine, theirs, Some(Side::Mine));
            same(&merged, mine, what);
            let (_, merged) = merge(&base, mine, theirs, Some(Side::Theirs));
            same(&merged, theirs, what);
        }
    }
}

/// Yes or no has no third answer: both sides changing it agree.
#[test]
fn hiding_and_showing_merge() {
    let two = edited(&small(), |app| {
        app.add_sheet("More").unwrap();
    });
    let hidings: [Named; 3] = [
        ("column", |a| {
            a.set_col_hidden(0, 1..2, true).unwrap();
        }),
        ("row", |a| {
            a.set_row_hidden(0, 2..3, true).unwrap();
        }),
        ("sheet", |a| a.set_sheet_hidden(1, true).unwrap()),
    ];
    for (what, hide) in hidings {
        let hidden = edited(&two, hide);
        assert!(!open(&two).diff(&open(&hidden)).is_empty(), "{what}");
        for (base, changed) in [(&two, &hidden), (&hidden, &two)] {
            let far = edited(base, elsewhere);
            let both = edited(changed, elsewhere);
            for (mine, theirs) in [(changed, &far), (&far, changed)] {
                let (outcome, merged) = merge(base, mine, theirs, None);
                assert_eq!(outcome.clashes, [], "{what}");
                same(&merged, &both, what);
            }
        }
    }
}

/// Each side's page breaks stay, and one both took out is gone; what either set of the rest a
/// sheet prints arrives beside the other's.
#[test]
fn what_both_sides_changed_of_the_printing_is_all_kept() {
    let paged = |breaks: [&[u32]; 2]| {
        let style = |family: &str, properties: &str, name: &str, before: &str| {
            format!(
                r#"<style:style style:name="{name}" style:family="{family}"><style:{properties} fo:break-before="{before}"/></style:style>"#
            )
        };
        let named = |lines: &[u32], line: u32| {
            if lines.contains(&line) {
                "page"
            } else {
                "auto"
            }
        };
        let (mut cols, mut rows) = (String::new(), String::new());
        for c in 0..4 {
            let named = named(breaks[1], c);
            let _ = write!(
                cols,
                r#"<table:table-column table:style-name="c-{named}"/>"#
            );
        }
        for r in 0..5 {
            let named = named(breaks[0], r);
            let _ = write!(
                rows,
                r#"<table:table-row table:style-name="r-{named}"><table:table-cell office:value-type="float" office:value="{r}"/></table:table-row>"#
            );
        }
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:automatic-styles>{}{}{}{}</office:automatic-styles><office:body><office:spreadsheet><table:table table:name="Sheet1">{cols}{rows}</table:table></office:spreadsheet></office:body></office:document>"#,
            style("table-row", "table-row-properties", "r-page", "page"),
            style("table-row", "table-row-properties", "r-auto", "auto"),
            style("table-column", "table-column-properties", "c-page", "page"),
            style("table-column", "table-column-properties", "c-auto", "auto"),
        )
        .into_bytes()
    };
    let base = paged([&[1, 2], &[1]]);
    let mine = edited(&paged([&[2, 3], &[]]), |app| {
        app.set_print_ranges(0, vec![(at("A1"), at("B3"))]).unwrap();
    });
    let theirs = edited(&paged([&[2, 4], &[1, 2]]), |app| {
        app.set_repeated_rows(0, Some((0, 0))).unwrap();
    });
    for (a, b) in [(&mine, &theirs), (&theirs, &mine)] {
        let (outcome, merged) = merge(&base, a, b, None);
        assert_eq!(outcome.clashes, []);
        let print = open(&merged).printing(0).unwrap().print;
        assert_eq!(Vec::from_iter(print.row_breaks), [2, 3, 4]);
        assert_eq!(Vec::from_iter(print.col_breaks), [2]);
        assert_eq!(print.ranges, [(at("A1"), at("B3"))]);
        assert_eq!(print.repeat_rows, Some((0, 0)));
    }
}

#[test]
fn charts_are_known_again_and_merged() {
    let base = edited(&small(), |app| {
        charted(app, "1cm", "B2");
        charted(app, "12cm", "B3");
    });
    let places = |bytes: &[u8]| -> Vec<String> {
        let mut at: Vec<String> = (open(bytes).charts(0).unwrap().iter())
            .map(|chart| chart.x.clone())
            .collect();
        at.sort();
        at
    };
    let titled = |app: &App, index: usize, title: &str| {
        let end = at(["B2", "B3"][index]);
        let mut spec = app.suggest_chart(0, at("A1"), end, None).unwrap().spec;
        spec.title = Some(title.to_owned());
        app.edit_chart(0, index, &spec).unwrap();
    };
    let titles = |bytes: &[u8]| -> Vec<Option<String>> {
        let charts = open(bytes).charts(0).unwrap();
        charts.iter().map(|chart| chart.title.clone()).collect()
    };
    let first = edited(&base, |app| titled(app, 0, "Two"));
    let second = edited(&base, |app| titled(app, 1, "Three"));
    for (a, b) in [(&first, &second), (&second, &first)] {
        let (outcome, merged) = merge(&base, a, b, None);
        assert_eq!(outcome.clashes, []);
        assert_eq!(
            titles(&merged),
            [Some("Two".to_owned()), Some("Three".to_owned())]
        );
    }

    let again = edited(&base, |app| titled(app, 0, "Zwei"));
    let (outcome, _) = merge(&base, &first, &again, None);
    let [clash] = &outcome.clashes[..] else {
        panic!("{outcome:?}")
    };
    assert_eq!((&*clash.at, &*clash.what), ("chart 1 on Sheet1", "chart"));
    let (_, merged) = merge(&base, &first, &again, Some(Side::Mine));
    assert_eq!(titles(&merged), [Some("Two".to_owned()), None]);

    // The first is taken out here, and the second, now the first, is changed there.
    let gone = edited(&base, |app| app.remove_chart(0, 0).unwrap());
    for (a, b) in [(&gone, &second), (&second, &gone)] {
        let (outcome, merged) = merge(&base, a, b, None);
        assert_eq!(outcome.clashes, []);
        assert_eq!(titles(&merged), [Some("Three".to_owned())]);
        assert_eq!(places(&merged), ["12cm"]);
    }
    for (a, b) in [(&gone, &first), (&first, &gone)] {
        let (outcome, _) = merge(&base, a, b, None);
        assert_eq!(outcome.clashes.len(), 1);
        for side in [Side::Mine, Side::Theirs] {
            let (_, merged) = merge(&base, a, b, Some(side));
            let chosen = if side == Side::Mine { a } else { b };
            assert_eq!(places(&merged), places(chosen));
            let mut now = titles(&merged);
            let mut then = titles(chosen);
            now.sort();
            then.sort();
            assert_eq!(now, then);
        }
    }

    // Both put one in: both are kept, and one put in alike by both is one.
    let new = edited(&base, |app| charted(app, "20cm", "B3"));
    let newer = edited(&base, |app| charted(app, "25cm", "B2"));
    let (one_way, other_way) = (
        merge(&base, &new, &newer, None),
        merge(&base, &newer, &new, None),
    );
    for (outcome, merged) in [&one_way, &other_way] {
        assert_eq!(outcome.clashes, []);
        assert_eq!(places(merged), ["12cm", "1cm", "20cm", "25cm"]);
    }
    let order = |bytes: &[u8]| -> Vec<String> {
        let charts = open(bytes).charts(0).unwrap();
        charts.iter().map(|chart| chart.x.clone()).collect()
    };
    assert_eq!(order(&one_way.1), order(&other_way.1));
    let same_and_more = edited(&new, |app| charted(app, "25cm", "B2"));
    let (_, merged) = merge(&base, &same_and_more, &new, None);
    assert_eq!(places(&merged), ["12cm", "1cm", "20cm", "25cm"]);
}

#[test]
fn merged_ranges_that_overlap_are_one_question() {
    let base = small();
    let mine = edited(&base, |app| {
        app.merge(0, at("A6"), at("B7")).unwrap();
        enter(app, (5, 0), "wide");
    });
    let theirs = edited(&base, |app| {
        app.merge(0, at("B7"), at("C8")).unwrap();
        enter(app, (6, 1), "deep");
    });
    let (outcome, _) = merge(&base, &mine, &theirs, None);
    let [clash] = &outcome.clashes[..] else {
        panic!("{outcome:?}")
    };
    assert_eq!((&*clash.at, &*clash.what), ("Sheet1.A6:C8", "cells"));
    assert_eq!(clash.mine, ["merged A6:B7", "A6: \"wide\""]);
    assert_eq!(clash.theirs, ["merged B7:C8", "B7: \"deep\""]);
    for (side, chosen) in [(Side::Mine, &mine), (Side::Theirs, &theirs)] {
        let (_, merged) = merge(&base, &mine, &theirs, Some(side));
        same(&merged, chosen, "merged cells");
        assert_eq!(
            open(&merged).merges(0).unwrap(),
            open(chosen).merges(0).unwrap()
        );
    }

    // Merged in the base, taken apart by one side and filled in by it.
    let apart = edited(&mine, |app| {
        app.unmerge(0, at("A6"), at("B7")).unwrap();
        enter(app, (6, 1), "apart");
    });
    let far = edited(&mine, |app| enter(app, (0, 1), "9"));
    for (a, b) in [(&apart, &far), (&far, &apart)] {
        let (outcome, merged) = merge(&mine, a, b, None);
        assert_eq!(outcome.clashes, []);
        assert_eq!(open(&merged).merges(0).unwrap(), []);
        assert_eq!(value(&merged, 6, 1), CellValue::Text("apart".into()));
        assert_eq!(value(&merged, 0, 1), CellValue::Number(9.0));
    }
}
