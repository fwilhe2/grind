// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Two versions of a spreadsheet merged (`App::merge_changes`), over the spreadsheets vendored
//! here and over small ones: one side's change arrives, both sides' differing ones are asked
//! about, and what a merge cannot carry is a clash rather than gone.

use std::path::PathBuf;

use grind_sheet::model::{CellValue, Pos};
use grind_sheet::style::CellStyle;
use grind_sheet::{App, Clash, Form, Outcome, RecalcMode, Side};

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
