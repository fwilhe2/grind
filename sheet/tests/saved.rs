// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What a save changes in somebody's file, tag by tag: for each edit, the tags that went (`-`) and
//! the ones that came (`+`), in `tests/data/saved/*.diff`. A line break in the file is `⏎`, so the
//! indentation is held too.
//!
//! A diff that is meant to change: read the one the failing test writes under `target/`, then copy
//! it over the old one.

use std::fmt::Write as _;
use std::io::Read as _;
use std::path::{Path, PathBuf};

use grind_sheet::chart::{Axis, Chart, Legend, Series, Spec};
use grind_sheet::filter::Filter;
use grind_sheet::locale::Locale;
use grind_sheet::model::{Checkbox, Link, NumberKind};
use grind_sheet::numfmt::{Kind, preset};
use grind_sheet::rule::Rule;
use grind_sheet::style::CellStyle;
use grind_sheet::{App, ChartKind, Document, Form, Pos, RecalcMode, Sheet, Span, write_bytes};

type Edit = (&'static str, fn(&App));

fn data(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/data")
        .join(name)
}

/// `xml` with a piece for each tag, and for each stretch of text between two.
fn pieces(xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while !rest.is_empty() {
        let blank = rest.len() - rest.trim_start().len();
        let end = if rest[blank..].starts_with('<') {
            rest[blank..].find('>').map(|at| blank + at + 1)
        } else {
            rest.find('<')
        };
        let (piece, after) = rest.split_at(end.unwrap_or(rest.len()));
        out.push(piece.replace('\n', "⏎"));
        rest = after;
    }
    out
}

/// The pieces of `before` that went and of `after` that came, with the last one they share ahead
/// of each change.
fn changes(before: &str, after: &str) -> String {
    let (a, b) = (pieces(before), pieces(after));
    let start = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = (a.len().min(b.len())) - start;
    let end = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take(tail)
        .take_while(|(x, y)| x == y)
        .count();
    let (a, b) = (&a[start..a.len() - end], &b[start..b.len() - end]);
    // The longest run of pieces the two middles share, by the usual table.
    let mut longest = vec![vec![0u32; b.len() + 1]; a.len() + 1];
    for i in (0..a.len()).rev() {
        for j in (0..b.len()).rev() {
            longest[i][j] = if a[i] == b[j] {
                longest[i + 1][j + 1] + 1
            } else {
                longest[i + 1][j].max(longest[i][j + 1])
            };
        }
    }
    let mut out = String::new();
    let mut shared = before_middle(before, start);
    let mut told = false;
    let (mut i, mut j) = (0, 0);
    while i < a.len() || j < b.len() {
        if i < a.len() && j < b.len() && a[i] == b[j] {
            shared = Some(a[i].clone());
            told = false;
            i += 1;
            j += 1;
            continue;
        }
        if !told && let Some(shared) = &shared {
            writeln!(out, "  {shared}").unwrap();
        }
        told = true;
        if j == b.len() || i < a.len() && longest[i + 1][j] >= longest[i][j + 1] {
            writeln!(out, "- {}", a[i]).unwrap();
            i += 1;
        } else {
            writeln!(out, "+ {}", b[j]).unwrap();
            j += 1;
        }
    }
    out
}

fn before_middle(xml: &str, start: usize) -> Option<String> {
    pieces(xml).into_iter().take(start).next_back()
}

/// Every part of a saved document that differs from the file's.
fn told(before: &[u8], after: &[u8]) -> String {
    if !before.starts_with(b"PK") {
        let text = |bytes: &[u8]| String::from_utf8(bytes.to_vec()).unwrap();
        return changes(&text(before), &text(after));
    }
    let parts = |bytes: &[u8]| -> Vec<(String, Vec<u8>)> {
        let mut archive = zip::ZipArchive::new(std::io::Cursor::new(bytes.to_vec())).unwrap();
        (0..archive.len())
            .map(|i| {
                let mut entry = archive.by_index(i).unwrap();
                let mut bytes = Vec::new();
                entry.read_to_end(&mut bytes).unwrap();
                (entry.name().unwrap().into_owned(), bytes)
            })
            .collect()
    };
    let (old, new) = (parts(before), parts(after));
    let mut out = String::new();
    for (name, bytes) in &new {
        let was = old.iter().find(|(own, _)| own == name);
        if was.is_some_and(|(_, was)| was == bytes) {
            continue;
        }
        let was = was.map_or(String::new(), |(_, was)| {
            String::from_utf8(was.clone()).unwrap()
        });
        let now = String::from_utf8(bytes.clone()).unwrap();
        write!(out, "@ {name}\n{}", changes(&was, &now)).unwrap();
    }
    for (name, _) in &old {
        if !new.iter().any(|(own, _)| own == name) {
            writeln!(out, "@ {name} is gone").unwrap();
        }
    }
    out
}

/// Hold every edit of the document at `source` to `tests/data/saved/<name>.diff`.
fn hold(name: &str, source: &str, edits: &[Edit]) {
    let bytes = std::fs::read(data(source)).unwrap();
    let diff: String = edits
        .iter()
        .map(|edit| edited(source, &bytes, edit))
        .collect();
    held(&format!("saved/{name}.diff"), &diff);
}

/// What one edit of the document in `bytes` changes, under its heading.
fn edited(source: &str, bytes: &[u8], (what, edit): &Edit) -> String {
    let app = App::new();
    app.open_bytes(source, bytes).unwrap();
    edit(&app);
    let changed = match app.save_bytes(app.source_form().unwrap()) {
        Ok(saved) => told(bytes, &saved),
        Err(error) => format!("! {error}\n"),
    };
    format!("== {what}\n{changed}")
}

fn held(name: &str, now: &str) {
    let expected = std::fs::read_to_string(data(name)).unwrap_or_default();
    let expected = expected.replace("\r\n", "\n");
    if now == expected {
        return;
    }
    let new = Path::new(env!("CARGO_TARGET_TMPDIR")).join(Path::new(name).file_name().unwrap());
    std::fs::write(&new, now).unwrap();
    let line = now
        .lines()
        .zip(expected.lines())
        .position(|(new, old)| new != old)
        .unwrap_or_else(|| now.lines().count().min(expected.lines().count()));
    let edit = now
        .lines()
        .take(line + 1)
        .filter(|line| line.starts_with("== "))
        .last();
    panic!(
        "{name} differs from line {}, under {:?}: now {:?}\nread {}, and if it is meant, copy it there",
        line + 1,
        edit.unwrap_or_default(),
        now.lines().nth(line).unwrap_or("(nothing)"),
        new.display(),
    );
}

fn at(row: u32, col: u32) -> Pos {
    Pos::new(row, col)
}

fn bold() -> CellStyle {
    CellStyle {
        font_weight: Some("bold".into()),
        ..CellStyle::default()
    }
}

fn red() -> CellStyle {
    CellStyle {
        color: Some("#ff0000".into()),
        ..CellStyle::default()
    }
}

fn checkbox(link: Option<Pos>, checked: bool) -> Checkbox {
    Checkbox {
        link: link.map(|pos| Link { sheet: None, pos }),
        checked,
        name: Some("New".into()),
        label: None,
    }
}

#[test]
fn an_edit_changes_the_tags_it_is_about() {
    hold(
        "ledger",
        "saved/ledger.fods",
        &[
            ("nothing", |_| {}),
            ("a number over a number", |a| {
                a.set_cell(0, at(1, 1), 4.0).unwrap();
            }),
            ("a text over a number", |a| {
                a.set_cell(0, at(1, 1), "four  <4>").unwrap();
            }),
            ("a value beside a note", |a| {
                a.set_cell(0, at(1, 0), "Coffee").unwrap();
            }),
            ("a value and a look beside a note", |a| {
                a.set_cell(0, at(1, 0), "Coffee").unwrap();
                a.set_style(0, at(1, 0), at(1, 0), Some(bold())).unwrap();
            }),
            ("nothing beside a note", |a| {
                a.clear_range(0, at(1, 0), at(1, 0)).unwrap();
            }),
            ("a value over a link", |a| {
                a.set_cell(0, at(2, 0), "none").unwrap();
            }),
            ("a formula", |a| {
                a.set_formula(0, at(2, 1), "=[.B2]+1").unwrap();
            }),
            ("a value over a formula", |a| {
                a.enter(0, at(1, 2), "1.5", RecalcMode::Document).unwrap();
            }),
            ("one of two repeated cells", |a| {
                a.set_cell(0, at(2, 3), 8.0).unwrap();
            }),
            ("the middle of a repeated blank", |a| {
                a.set_cell(0, at(3, 3), true).unwrap();
            }),
            ("the middle of repeated rows", |a| {
                a.set_cell(0, at(7, 2), 9.0).unwrap();
            }),
            ("the first and last of repeated rows", |a| {
                a.set_cell(0, at(5, 0), 1.0).unwrap();
                a.set_cell(0, at(9, 4), 2.0).unwrap();
            }),
            ("a cell past the row's end", |a| {
                a.set_cell(0, at(1, 7), 1.0).unwrap();
            }),
            ("a cell right past the row's end", |a| {
                a.set_cell(0, at(1, 5), 1.0).unwrap();
            }),
            ("a cell past the last row", |a| {
                a.set_cell(0, at(14, 1), 1.0).unwrap();
            }),
            ("cleared", |a| {
                a.clear_range(0, at(1, 0), at(2, 2)).unwrap();
            }),
            ("two sheets at once", |a| {
                a.set_cell(0, at(0, 0), "Thing").unwrap();
                a.set_cell(1, at(0, 0), "both").unwrap();
            }),
        ],
    );
}

#[test]
fn a_look_changes_the_styles_it_needs() {
    hold(
        "ledger-looks",
        "saved/ledger.fods",
        &[
            ("bold", |a| {
                a.set_style(0, at(1, 1), at(1, 1), Some(bold())).unwrap();
            }),
            ("bold over a heading", |a| {
                a.set_style(0, at(0, 0), at(0, 1), Some(bold())).unwrap();
            }),
            ("a plain heading", |a| {
                a.set_style(0, at(0, 1), at(0, 1), None).unwrap();
            }),
            ("bold in the middle of repeated rows", |a| {
                a.set_style(0, at(6, 1), at(7, 2), Some(bold())).unwrap();
            }),
            ("a currency", |a| {
                let euro = preset(Kind::Currency, 2, true, "€");
                a.set_format(0, at(1, 1), at(2, 1), Some(euro)).unwrap();
            }),
            ("a look past the row's end", |a| {
                a.set_style(0, at(1, 6), at(1, 7), Some(bold())).unwrap();
            }),
            ("a value and a look in one repeated cell", |a| {
                a.set_cell(0, at(3, 3), 1.0).unwrap();
                a.set_style(0, at(3, 3), at(3, 4), Some(bold())).unwrap();
            }),
            ("a look in the last two of a repeat", |a| {
                a.set_style(0, at(3, 3), at(3, 3), Some(bold())).unwrap();
                a.set_style(0, at(3, 4), at(3, 4), Some(CellStyle::default()))
                    .unwrap();
            }),
            ("a column's width", |a| {
                a.set_col_width(0, 1..2, Some("5cm".into())).unwrap();
            }),
            ("a width taken away", |a| {
                a.set_col_width(0, 0..1, None).unwrap();
            }),
            ("a width past the last column", |a| {
                a.set_col_width(0, 6..7, Some("1cm".into())).unwrap();
            }),
            ("a hidden column", |a| {
                a.set_col_hidden(0, 2..3, true).unwrap();
            }),
            ("a row's height", |a| {
                a.set_row_height(0, 1..2, Some("1cm".into())).unwrap();
            }),
            ("a height among repeated rows", |a| {
                a.set_row_height(0, 6..8, Some("1cm".into())).unwrap();
            }),
            ("a height taken away", |a| {
                a.set_row_height(0, 0..1, None).unwrap();
            }),
            ("a hidden row", |a| {
                a.set_row_hidden(0, 2..3, true).unwrap();
            }),
            ("one of two hidden rows shown", |a| {
                a.set_row_hidden(0, 11..12, false).unwrap();
            }),
            ("a merge", |a| {
                a.merge(0, at(1, 1), at(2, 2)).unwrap();
            }),
            ("a merge among repeated rows", |a| {
                a.merge(0, at(6, 1), at(7, 3)).unwrap();
            }),
            ("a merge past the row's end", |a| {
                a.merge(0, at(1, 4), at(1, 6)).unwrap();
            }),
            ("a merge all of it past the row's end", |a| {
                a.merge(0, at(1, 6), at(1, 7)).unwrap();
            }),
            ("a merge down one column", |a| {
                a.merge(0, at(5, 2), at(6, 2)).unwrap();
            }),
            ("a merge and a value beside it", |a| {
                a.merge(0, at(1, 1), at(1, 2)).unwrap();
                a.set_cell(0, at(1, 0), "Coffee").unwrap();
                a.set_style(0, at(1, 0), at(1, 0), Some(bold())).unwrap();
            }),
            ("a merge over a look", |a| {
                a.set_style(0, at(6, 1), at(6, 1), Some(bold())).unwrap();
                a.merge(0, at(6, 2), at(6, 3)).unwrap();
            }),
            ("a merge taken apart", |a| {
                a.unmerge(0, at(3, 0), at(3, 0)).unwrap();
            }),
            ("a value in a merge", |a| {
                a.set_cell(0, at(3, 0), "Joined").unwrap();
            }),
            ("frozen", |a| {
                a.set_frozen(0, 1, 1).unwrap();
            }),
            ("frozen, and bold", |a| {
                a.set_frozen(0, 1, 0).unwrap();
                a.set_style(0, at(1, 1), at(1, 1), Some(bold())).unwrap();
            }),
            ("another locale", |a| {
                a.set_locale(Locale::parse("de-DE")).unwrap();
            }),
            ("a language alone", |a| {
                a.set_locale(Locale::parse("eo")).unwrap();
            }),
            ("no locale", |a| {
                a.set_locale(None).unwrap();
            }),
        ],
    );
}

#[test]
fn a_structure_changes_the_elements_that_say_it() {
    hold(
        "ledger-structure",
        "saved/ledger.fods",
        &[
            ("renamed", |a| {
                a.rename_sheet(0, "Book & more").unwrap();
            }),
            ("added", |a| {
                a.add_sheet("Extra").unwrap();
            }),
            ("added, and bold", |a| {
                let sheet = a.add_sheet("Extra").unwrap();
                a.set_cell(sheet, at(0, 0), 1.0).unwrap();
                a.set_style(sheet, at(0, 0), at(0, 0), Some(bold()))
                    .unwrap();
            }),
            ("added, and hidden", |a| {
                let sheet = a.add_sheet("Extra").unwrap();
                a.set_sheet_hidden(sheet, true).unwrap();
            }),
            ("added first", |a| {
                let sheet = a.add_sheet("Extra").unwrap();
                a.set_cell(sheet, at(1, 1), 1.0).unwrap();
                a.move_sheet(sheet, 0).unwrap();
            }),
            ("removed", |a| {
                a.remove_sheet(1).unwrap();
            }),
            ("the first removed", |a| {
                a.clear_name("Costs");
                a.remove_sheet(0).unwrap();
            }),
            ("moved", |a| {
                a.move_sheet(1, 0).unwrap();
            }),
            ("hidden", |a| {
                a.set_sheet_hidden(1, true).unwrap();
            }),
            ("the first hidden", |a| {
                a.set_sheet_hidden(0, true).unwrap();
            }),
            ("a name", |a| {
                a.set_name("Vat", "[.B2]*0.19").unwrap();
            }),
            ("a name changed", |a| {
                a.set_name("Rate", "0.25").unwrap();
            }),
            ("the names taken away", |a| {
                a.clear_name("Costs");
                a.clear_name("Rate");
            }),
            ("a filter", |a| {
                let mut filter = Filter::new("Teas", at(0, 0), at(2, 2));
                filter.keep.insert(0, ["Tea".to_owned()].into());
                a.set_filter(0, Some(filter)).unwrap();
            }),
            ("a rule", |a| {
                let rule = Rule::over(at(1, 1), at(2, 1), "[.B2]>4", bold());
                a.add_rule(0, rule).unwrap();
            }),
            ("a checkbox", |a| {
                a.set_checkbox(0, at(3, 4), Some(checkbox(Some(at(3, 3)), false)))
                    .unwrap();
            }),
            ("a checkbox on a sheet without any", |a| {
                a.set_checkbox(1, at(0, 1), Some(checkbox(None, true)))
                    .unwrap();
            }),
            ("a checkbox renamed", |a| {
                a.set_checkbox(0, at(2, 4), Some(checkbox(None, false)))
                    .unwrap();
            }),
            ("a checkbox ticked", |a| {
                a.toggle_checkbox(0, at(1, 4)).unwrap();
                a.toggle_checkbox(0, at(2, 4)).unwrap();
            }),
            ("a checkbox taken away", |a| {
                a.set_checkbox(0, at(1, 4), None).unwrap();
            }),
            ("a chart", |a| {
                let mut spec = Spec::new(ChartKind::Bar);
                spec.series = vec![("Ledger.B2:.B3".into(), Some("Ledger.B1".into()))];
                a.add_chart(1, &spec, "1cm", "1cm", "8cm", "6cm").unwrap();
            }),
            ("a row inserted", |a| {
                a.insert_rows(0, 2, 1).unwrap();
            }),
            ("a row deleted", |a| {
                a.delete_rows(0, 2, 1).unwrap();
            }),
            ("a column inserted", |a| {
                a.insert_cols(0, 1, 1).unwrap();
            }),
        ],
    );
}

/// The file's own rows and columns are moved, not written again: a note, a validation, a picture
/// and the groups they are in go with them.
#[test]
fn moved_lines_keep_what_they_hold() {
    hold(
        "lines",
        "saved/lines.fods",
        &[
            ("a row above the group", |a| {
                a.insert_rows(0, 1, 1).unwrap();
            }),
            ("two rows inside it", |a| {
                a.insert_rows(0, 2, 2).unwrap();
            }),
            ("rows among the repeated", |a| {
                a.insert_rows(0, 9, 3).unwrap();
                a.set_cell(0, at(10, 0), 1.0).unwrap();
            }),
            ("a row on top", |a| {
                a.insert_rows(0, 0, 1).unwrap();
            }),
            ("the header deleted", |a| {
                a.delete_rows(0, 0, 1).unwrap();
            }),
            ("the inner group deleted", |a| {
                a.delete_rows(0, 1, 1).unwrap();
            }),
            ("the whole group deleted", |a| {
                a.delete_rows(0, 1, 2).unwrap();
            }),
            ("a row the picture reaches into deleted", |a| {
                a.delete_rows(0, 3, 1).unwrap();
            }),
            ("in and out", |a| {
                a.insert_rows(0, 1, 5).unwrap();
                a.delete_rows(0, 2, 3).unwrap();
            }),
            ("every row deleted", |a| {
                a.delete_rows(0, 0, 1_048_576).unwrap();
            }),
            ("a column in front", |a| {
                a.insert_cols(0, 0, 1).unwrap();
            }),
            ("the first column deleted", |a| {
                a.delete_cols(0, 0, 1).unwrap();
            }),
            ("every column deleted", |a| {
                a.delete_cols(0, 0, 16_384).unwrap();
            }),
            ("a value typed, then a row above it", |a| {
                a.set_cell(0, at(1, 0), 20.0).unwrap();
                a.insert_rows(0, 1, 1).unwrap();
            }),
            ("a row, then a value typed below it", |a| {
                a.insert_rows(0, 1, 1).unwrap();
                a.set_cell(0, at(2, 0), 20.0).unwrap();
            }),
            ("a width beside a group of columns", |a| {
                a.set_col_width(0, 1..2, Some("5cm".into())).unwrap();
            }),
            ("undone", |a| {
                a.insert_rows(0, 1, 5).unwrap();
                a.insert_cols(0, 1, 5).unwrap();
                assert!(a.undo() && a.undo());
            }),
        ],
    );
}

#[test]
fn an_edit_to_libreoffices_files_leaves_the_rest() {
    hold(
        "checkboxes",
        "samples/checkboxes.fods",
        &[
            ("a tick", |a| {
                a.toggle_checkbox(0, at(2, 1)).unwrap();
            }),
            ("a checkbox", |a| {
                a.set_checkbox(0, at(4, 1), Some(checkbox(Some(at(4, 4)), false)))
                    .unwrap();
            }),
            ("a checkbox taken away", |a| {
                a.set_checkbox(0, at(1, 1), None).unwrap();
            }),
        ],
    );
    hold(
        "hidden",
        "samples/hidden-rows-cols.fods",
        &[
            ("everything shown", |a| {
                a.set_row_hidden(0, 0..100, false).unwrap();
                a.set_col_hidden(0, 0..20, false).unwrap();
            }),
            ("one more row hidden", |a| {
                a.set_row_hidden(0, 1..2, true).unwrap();
            }),
        ],
    );
    hold(
        "rules",
        "samples/conditional-rules.fods",
        &[
            ("a rule taken away", |a| {
                a.remove_rule(0, 0).unwrap();
            }),
            ("a rule more", |a| {
                a.add_rule(0, Rule::over(at(1, 1), at(2, 1), "[.B2]>4", bold()))
                    .unwrap();
            }),
            ("no rules", |a| {
                a.set_rules(0, Vec::new()).unwrap();
            }),
        ],
    );
    hold(
        "filter",
        "kb/filter.fods",
        &[
            ("the filter taken away", |a| {
                a.set_filter(0, None).unwrap();
            }),
            ("another filter", |a| {
                let mut filter = a.filter(0).unwrap().unwrap();
                filter.keep.clear();
                a.set_filter(0, Some(filter)).unwrap();
            }),
            ("a value the filter reads", |a| {
                a.set_cell(0, at(1, 0), "changed").unwrap();
            }),
        ],
    );
    hold(
        "package",
        "samples/spreadsheet.ods",
        &[
            ("a number", |a| {
                a.set_cell(0, at(1, 1), 12.0).unwrap();
            }),
            ("bold", |a| {
                a.set_style(0, at(1, 1), at(1, 1), Some(bold())).unwrap();
            }),
            ("another locale", |a| {
                a.set_locale(Locale::parse("fr-FR")).unwrap();
            }),
            ("no locale", |a| {
                a.set_locale(None).unwrap();
            }),
            ("another locale and a look", |a| {
                a.set_locale(Locale::parse("fr-FR")).unwrap();
                a.set_style(0, at(1, 1), at(1, 1), Some(bold())).unwrap();
            }),
            ("frozen", |a| {
                a.set_frozen(0, 2, 0).unwrap();
            }),
            ("a chart", |a| {
                let mut spec = Spec::new(ChartKind::Line);
                spec.series = vec![(format!("{}.B2:.B4", a.sheet_name(0).unwrap()), None)];
                a.add_chart(0, &spec, "1cm", "1cm", "8cm", "6cm").unwrap();
            }),
            ("its chart dragged and made larger", |a| {
                a.reshape_chart(0, 0, "2cm", "2cm", "9cm", "7cm").unwrap();
            }),
            ("its chart made a line", |a| {
                let mut spec = Spec::new(ChartKind::Line);
                spec.series = vec![("Sheet1.B2:.B3".into(), Some("Sheet1.B1".into()))];
                a.edit_chart(0, 0, &spec).unwrap();
            }),
            ("its chart taken away", |a| {
                a.remove_chart(0, 0).unwrap();
            }),
        ],
    );
}

/// `xml` without what lies from `from` up to `to`.
fn without(xml: &str, from: &str, to: &str) -> String {
    let start = xml.find(from).unwrap();
    let end = start + xml[start..].find(to).unwrap();
    format!("{}{}", &xml[..start], &xml[end..])
}

/// Where a freeze goes in view settings that hold more or less of what LibreOffice writes.
#[test]
fn a_freeze_goes_where_the_view_settings_have_a_place_for_it() {
    let whole = std::fs::read_to_string(data("saved/views.fods")).unwrap();
    let freeze: fn(&App) = |a| {
        a.set_frozen(0, 2, 0).unwrap();
        a.set_frozen(3, 0, 4).unwrap();
    };
    let mut diff: String = [
        ("frozen, and one the settings do not list", freeze),
        ("a freeze changed", |a| a.set_frozen(1, 1, 0).unwrap()),
        ("a freeze taken away", |a| a.set_frozen(1, 0, 0).unwrap()),
        ("an entry on one line", |a| a.set_frozen(2, 0, 1).unwrap()),
        ("frozen and thawed", |a| {
            a.set_frozen(0, 2, 0).unwrap();
            a.set_frozen(0, 0, 0).unwrap();
        }),
        ("a frozen sheet renamed", |a| {
            a.rename_sheet(1, "Ice").unwrap();
        }),
        ("a frozen sheet renamed to one that went", |a| {
            a.remove_sheet(0).unwrap();
            a.rename_sheet(0, "Plain").unwrap();
        }),
    ]
    .iter()
    .map(|edit| edited("views.fods", whole.as_bytes(), edit))
    .collect();
    let no_sheets = without(
        &whole,
        "     <config:config-item-map-named",
        "     <config:config-item config:name=\"ActiveTable",
    );
    // Another set just before the view settings, its last entry as nameless as a view's.
    let another_entry_first = no_sheets.replacen(
        "  <config:config-item-set",
        "  <config:config-item-set config:name=\"other\"><config:config-item-map-indexed config:name=\"Other\"><config:config-item-map-entry></config:config-item-map-entry></config:config-item-map-indexed></config:config-item-set>\n  <config:config-item-set",
        1,
    );
    let no_views = without(
        &whole,
        "   <config:config-item-map-indexed",
        "  </config:config-item-set>",
    );
    let no_view_settings = without(
        &whole,
        "  <config:config-item-set config:name=\"ooo:view",
        "  <config:config-item-set config:name=\"ooo:conf",
    );
    let undeclared =
        no_view_settings.replacen(" xmlns:ooo=\"http://openoffice.org/2004/office\"", "", 1);
    let no_settings = without(&whole, " <office:settings>", " <office:body>");
    let no_meta = without(&no_settings, " <office:meta>", " <office:body>");
    // The other set first, with an entry per sheet of its own.
    let scripted = no_view_settings.replace(
        "   <config:config-item config:name=\"ShowGrid\"",
        "   <config:config-item-map-named config:name=\"ScriptConfiguration\"><config:config-item-map-entry config:name=\"Plain\"><config:config-item config:name=\"CodeName\" config:type=\"string\">Sheet1</config:config-item></config:config-item-map-entry></config:config-item-map-named>\n   <config:config-item config:name=\"ShowGrid\"",
    );
    let view_settings = &whole[whole.find("  <config:config-item-set").unwrap()
        ..whole
            .find("  <config:config-item-set config:name=\"ooo:conf")
            .unwrap()];
    let views_last = scripted.replace(
        " </office:settings>",
        &format!("{view_settings} </office:settings>"),
    );
    let elsewhere = whole
        .replace("<config:", "<c:")
        .replace("</config:", "</c:")
        .replace(" config:", " c:")
        .replace(" xmlns:config=", " xmlns:c=");
    for (what, xml) in [
        ("a view with no sheets", no_sheets),
        ("an entry of another set's first", another_entry_first),
        ("view settings with no view", no_views),
        ("settings with no view settings", no_view_settings),
        ("settings that do not declare ooo", undeclared),
        ("no settings", no_settings),
        ("no settings and no meta", no_meta),
        ("view settings after the others", views_last),
        ("settings under another prefix", elsewhere.clone()),
    ] {
        diff += &edited("views.fods", xml.as_bytes(), &(what, freeze));
    }
    diff += &edited(
        "views.fods",
        elsewhere.as_bytes(),
        &("another prefix, and only a value", |a| {
            a.set_cell(0, at(0, 0), 1.0).unwrap();
        }),
    );
    held("saved/views.diff", &diff);
}

#[test]
fn what_other_writers_spell_differently_is_carried() {
    hold(
        "edges",
        "saved/edges.fods",
        &[
            ("bold where the tag holds a >", |a| {
                a.set_style(0, at(0, 1), at(1, 1), Some(bold())).unwrap();
                a.set_style(0, at(2, 0), at(2, 0), Some(bold())).unwrap();
            }),
            ("a value where the tag holds a >", |a| {
                a.set_cell(0, at(2, 0), 1.0).unwrap();
                a.set_cell(0, at(0, 0), 7.0).unwrap();
                a.set_style(0, at(0, 0), at(0, 0), None).unwrap();
            }),
            ("a merge where the tag holds a >", |a| {
                a.merge(0, at(1, 1), at(1, 2)).unwrap();
                a.merge(0, at(0, 1), at(0, 2)).unwrap();
            }),
            ("one of many hidden rows shown", |a| {
                a.set_row_hidden(0, 10..11, false).unwrap();
            }),
            ("many hidden rows shown", |a| {
                a.set_row_hidden(0, 4..1004, false).unwrap();
            }),
            ("a rule more", |a| {
                a.add_rule(0, Rule::over(at(2, 1), at(2, 1), "[.B3]>2", bold()))
                    .unwrap();
            }),
            ("no rules", |a| {
                a.set_rules(0, Vec::new()).unwrap();
            }),
            ("a checkbox in forms written self-closed", |a| {
                a.set_checkbox(0, at(1, 1), Some(checkbox(None, false)))
                    .unwrap();
            }),
            ("a checkbox in empty forms", |a| {
                a.set_checkbox(1, at(1, 1), Some(checkbox(None, true)))
                    .unwrap();
            }),
            ("a value beside a chart in a cell", |a| {
                a.set_cell(1, at(0, 0), 3.0).unwrap();
            }),
            ("a value over a button, and a checkbox", |a| {
                a.set_cell(1, at(1, 0), 3.0).unwrap();
                a.set_checkbox(1, at(1, 0), Some(checkbox(None, true)))
                    .unwrap();
            }),
            ("a value under a chart", |a| {
                a.set_cell(1, at(0, 1), 3.0).unwrap();
            }),
            ("a value under a chart changed", |a| {
                a.set_cell(1, at(0, 1), 3.0).unwrap();
                a.reshape_chart(1, 0, "2cm", "2cm", "9cm", "7cm").unwrap();
            }),
            ("a chart in a cell changed", |a| {
                a.reshape_chart(1, 0, "2cm", "2cm", "9cm", "7cm").unwrap();
            }),
            ("a chart in a cell changed, and a value beside it", |a| {
                a.reshape_chart(1, 0, "2cm", "2cm", "9cm", "7cm").unwrap();
                a.set_cell(1, at(0, 0), 3.0).unwrap();
            }),
            ("a chart in a cell taken away", |a| {
                a.remove_chart(1, 0).unwrap();
            }),
            ("a chart more than the one in a cell", |a| {
                let mut spec = Spec::new(ChartKind::Bar);
                spec.series = vec![("Chart.A1:.A2".into(), None)];
                a.add_chart(1, &spec, "1cm", "9cm", "8cm", "6cm").unwrap();
            }),
            ("a row above a chart in a cell", |a| {
                a.insert_rows(1, 0, 1).unwrap();
            }),
            ("the names taken away before the filters", |a| {
                a.clear_name("Rate");
            }),
            ("a filter", |a| {
                a.set_filter(1, Some(Filter::new("Ones", at(0, 0), at(1, 0))))
                    .unwrap();
            }),
            ("many filtered rows shown", |a| {
                a.set_filter(2, None).unwrap();
            }),
            ("many filtered rows shown, and one kept", |a| {
                let mut filter = a.filter(2).unwrap().unwrap();
                filter.keep.insert(0, ["b".to_owned()].into());
                a.set_filter(2, Some(filter)).unwrap();
            }),
            ("a filter come and gone", |a| {
                a.set_filter(1, Some(Filter::new("Ones", at(0, 0), at(1, 0))))
                    .unwrap();
                a.set_filter(1, None).unwrap();
            }),
        ],
    );
    hold(
        "bare",
        "saved/views.fods",
        &[
            ("a name come and gone", |a| {
                a.set_name("Rate", "0.2").unwrap();
                a.clear_name("Rate");
            }),
            ("a filter come and gone", |a| {
                a.set_filter(0, Some(Filter::new("Ones", at(0, 0), at(1, 0))))
                    .unwrap();
                a.set_filter(0, None).unwrap();
            }),
            ("a checkbox come and gone", |a| {
                a.set_checkbox(0, at(0, 0), Some(checkbox(None, true)))
                    .unwrap();
                a.set_checkbox(0, at(0, 0), None).unwrap();
            }),
            ("a chart come and gone", |a| {
                let mut spec = Spec::new(ChartKind::Bar);
                spec.series = vec![("Plain.A1:.A1".into(), None)];
                a.add_chart(0, &spec, "1cm", "1cm", "8cm", "6cm").unwrap();
                a.remove_chart(0, 0).unwrap();
            }),
            ("a sheet with a chart", |a| {
                let drawn = a.add_sheet("Drawn").unwrap();
                let mut spec = Spec::new(ChartKind::Bar);
                spec.series = vec![("Plain.A1:.A1".into(), None)];
                a.add_chart(drawn, &spec, "1cm", "1cm", "8cm", "6cm")
                    .unwrap();
            }),
            ("a name and a filter", |a| {
                a.set_filter(0, Some(Filter::new("Ones", at(0, 0), at(1, 0))))
                    .unwrap();
                a.set_name("Rate", "0.2").unwrap();
            }),
        ],
    );
}

/// A document with no file behind it, with something of everything a spreadsheet holds.
/// Spellings and overlaps the files above do not have.
#[test]
fn an_edit_where_two_things_meet_changes_one_of_them() {
    hold(
        "odds",
        "saved/odds.fods",
        &[
            ("a quoted sheet renamed", |a| {
                a.rename_sheet(0, "It's new").unwrap();
            }),
            ("the only filter taken away", |a| {
                a.set_filter(0, None).unwrap();
            }),
            ("a name beside the sheet's own", |a| {
                a.set_name("Rate", "0.2").unwrap();
            }),
            ("two looks in a run", |a| {
                a.set_style(0, at(0, 2), at(0, 3), Some(bold())).unwrap();
                a.set_style(0, at(0, 4), at(0, 4), Some(red())).unwrap();
            }),
            ("a value and two looks in a run", |a| {
                a.set_style(0, at(0, 2), at(0, 3), Some(bold())).unwrap();
                a.set_style(0, at(0, 4), at(0, 4), Some(red())).unwrap();
                a.set_cell(0, at(0, 5), 1.5).unwrap();
            }),
            ("a value under a merge", |a| {
                a.set_cell(0, at(1, 3), 4.0).unwrap();
            }),
            ("a value under a merge that grows", |a| {
                a.set_cell(0, at(1, 3), 4.0).unwrap();
                a.unmerge(0, at(1, 2), at(1, 2)).unwrap();
                a.merge(0, at(1, 2), at(1, 5)).unwrap();
            }),
            ("a value below, beside a column with a rule", |a| {
                a.set_cell(0, at(3, 3), 1.0).unwrap();
            }),
            ("a rule on blanks, and a value beside them", |a| {
                a.add_rule(0, Rule::over(at(1, 1), at(4, 1), "[.B2]=0", bold()))
                    .unwrap();
                a.set_cell(0, at(1, 5), 1.0).unwrap();
            }),
        ],
    );
}

/// A chart moved, resized or pointed elsewhere keeps the rest of its XML; one changed in any other
/// way keeps its frame's; and what stands beside it keeps all of it.
#[test]
fn a_changed_chart_leaves_the_others_as_they_are() {
    let line: fn(&App) = |a| {
        let mut spec = Spec::new(ChartKind::Line);
        spec.series = vec![("Data.B2:.B4".into(), Some("Data.B1".into()))];
        a.edit_chart(0, 0, &spec).unwrap();
    };
    let edits: [Edit; 12] = [
        ("one dragged", |a| {
            a.reshape_chart(0, 0, "2cm", "1cm", "8cm", "6cm").unwrap();
        }),
        ("one made larger", |a| {
            a.reshape_chart(0, 1, "10cm", "1cm", "9cm", "7cm").unwrap();
        }),
        ("one made a line", line),
        // Like nothing in the file any more, and still drawn under the second.
        ("one made a line elsewhere", |a| {
            let mut spec = Spec::new(ChartKind::Line);
            spec.series = vec![("Data.B2:.B4".into(), Some("Data.B1".into()))];
            a.edit_chart(0, 0, &spec).unwrap();
            a.reshape_chart(0, 0, "2cm", "3cm", "4cm", "5cm").unwrap();
        }),
        ("one more", |a| {
            let mut spec = Spec::new(ChartKind::Bar);
            spec.series = vec![("Data.B2:.B4".into(), None)];
            a.add_chart(0, &spec, "1cm", "9cm", "8cm", "6cm").unwrap();
        }),
        ("the first taken away", |a| {
            a.remove_chart(0, 0).unwrap();
        }),
        ("the first taken away, and one more", |a| {
            a.remove_chart(0, 0).unwrap();
            let mut spec = Spec::new(ChartKind::Bar);
            spec.series = vec![("Data.B2:.B4".into(), None)];
            a.add_chart(0, &spec, "1cm", "9cm", "8cm", "6cm").unwrap();
        }),
        ("both taken away", |a| {
            a.remove_chart(0, 0).unwrap();
            a.remove_chart(0, 0).unwrap();
        }),
        ("the sheet renamed", |a| {
            a.rename_sheet(0, "Sales").unwrap();
        }),
        ("a row above", |a| {
            a.insert_rows(0, 0, 1).unwrap();
        }),
        ("one of two that shared a range", |a| {
            let mut spec = Spec::new(ChartKind::Line);
            spec.series = vec![("Data.B2:.B3".into(), None)];
            a.edit_chart(0, 1, &spec).unwrap();
        }),
        ("a value beside them", |a| {
            a.set_cell(0, at(1, 1), 4.0).unwrap();
        }),
    ];
    let whole = std::fs::read_to_string(data("saved/charts.fods")).unwrap();
    let mut diff: String = edits
        .iter()
        .map(|edit| edited("charts.fods", whole.as_bytes(), edit))
        .collect();
    let picture_first = whole.replacen(
        "<draw:object",
        "<draw:image xlink:href=\"Pictures/first.png\"/><draw:object",
        1,
    );
    diff += &edited(
        "charts.fods",
        picture_first.as_bytes(),
        &("one made a line, its picture ahead of it", line),
    );
    held("saved/charts.diff", &diff);
}

/// A package whose chart sits in a cell, which only a change to a chart writes again.
#[test]
fn a_value_beside_a_chart_leaves_the_charts_part() {
    let app = App::new();
    app.open_file(&data("saved/edges.fods")).unwrap();
    let package = app.save_bytes(Form::Package).unwrap();
    let edits: [Edit; 2] = [
        ("a value", |a| {
            a.set_cell(1, at(0, 0), 3.0).unwrap();
        }),
        ("the chart", |a| {
            a.reshape_chart(1, 0, "2cm", "2cm", "9cm", "7cm").unwrap();
        }),
    ];
    let diff: String = edits
        .iter()
        .map(|edit| edited("edges.ods", &package, edit))
        .collect();
    held("saved/edges-package.diff", &diff);
}

fn new_document() -> Document {
    let mut doc = Document {
        sheets: vec![Sheet::new("All & sundry"), Sheet::new("Plain")],
        ..Document::default()
    };
    doc.locale = Locale::parse("en-GB");
    doc.default_font_size = Some("11pt".into());
    doc.name_spell("Rate");
    doc.names.insert("rate".into(), "0.2".into());
    doc.names
        .insert("costs".into(), "[$Plain.$A$1:.$A$3]".into());

    let sheet = &mut doc.sheets[0];
    for (row, name) in ["Kind", "a", "b", "a"].into_iter().enumerate() {
        sheet.set(at(row as u32, 0), name.into());
    }
    let mut filter = Filter::new("Kinds", at(0, 0), at(3, 0));
    filter.keep.insert(0, ["a".to_owned()].into());
    sheet.set_filter(Some(filter));
    sheet.set_row_hidden(1, true);
    sheet.set_row_hidden(9, true);
    sheet.set_row_height(1, Some("1cm".into()));
    sheet.set_col_width(1, Some("4cm".into()));
    sheet.set_col_hidden(6, true);

    // Dates and times that bring no format, and formats that bring a language.
    for (row, value, kind) in [
        (0, 46_000.0, NumberKind::Date),
        (1, 46_000.75, NumberKind::Date),
        (2, 0.75, NumberKind::Time),
    ] {
        sheet.set(at(row, 1), value.into());
        sheet.set_kind(at(row, 1), kind);
    }
    let mut spoken = preset(Kind::Number, 2, true, "");
    spoken.locale = Locale::parse("eo");
    sheet.set(at(3, 1), 1234.5.into());
    sheet.set_format(at(3, 1), spoken);
    let mut euro = preset(Kind::Currency, 2, true, "€");
    euro.locale = Locale::parse("de-DE");
    sheet.set(at(4, 1), (-1.0).into());
    sheet.set_format(at(4, 1), euro);

    // Merges, one with something under it, and a look beside each.
    sheet.set_merge(at(0, 2), Some(Span { cols: 2, rows: 1 }));
    sheet.set_merge(at(1, 2), Some(Span { cols: 1, rows: 2 }));
    sheet.set_merge(at(3, 2), Some(Span { cols: 4, rows: 2 }));
    sheet.set(at(3, 2), "merged".into());
    sheet.set(at(3, 4), "under".into());
    sheet.set_formula(at(4, 3), "of:=1+1".into());
    sheet.set_style(at(4, 4), bold());

    // An array formula, and one of its cells.
    sheet.set_formula(at(6, 0), "of:={1;2|3;4}".into());
    sheet.set_matrix(at(6, 0), Some(Span { cols: 2, rows: 2 }));
    for (cell, value) in [
        (at(6, 0), 1.0),
        (at(6, 1), 2.0),
        (at(7, 0), 3.0),
        (at(7, 1), 4.0),
    ] {
        sheet.set(cell, value.into());
    }
    sheet.set_checkbox(at(6, 3), Some(checkbox(None, true)));
    sheet.set_checkbox(at(7, 3), Some(checkbox(None, false)));
    sheet.set_checkbox(at(8, 3), Some(checkbox(Some(at(8, 4)), true)));
    sheet.set_rules(vec![
        Rule::over(at(0, 1), at(1, 1), "[.B1]>4", bold()),
        Rule::over(at(1, 1), at(2, 1), "[.B2]>5", bold()),
    ]);

    let series = |values: &str| Series {
        values: values.into(),
        label: None,
        color: None,
        point_colors: Vec::new(),
        name: None,
        kind: None,
    };
    let chart = |kind| Chart::new(kind, "1cm".into(), "1cm".into(), "8cm".into(), "6cm".into());
    let mut bars = chart(ChartKind::Bar);
    bars.title = Some("Bars & more".into());
    bars.legend = Some(Legend::Bottom);
    bars.categories = Some("Plain.A1:Plain.A3".into());
    bars.x_axis.label = Some("Name".into());
    bars.y_axis = Axis {
        gridlines: true,
        ..Axis::default()
    };
    let red = || Some("#ff0000".to_owned());
    bars.series = vec![
        Series {
            point_colors: vec![None, None, red(), red()],
            name: Some("Named & shown".into()),
            ..series("Plain.B1:Plain.C3")
        },
        Series {
            point_colors: vec![red()],
            name: Some("a \"quoted\" name".into()),
            ..series("Plain.B1:Plain.B3")
        },
        Series {
            label: Some("Plain.B1".into()),
            color: Some("#00ff00".into()),
            ..series("Plain.B2")
        },
    ];
    let mut stacked = chart(ChartKind::Line);
    stacked.stacked = true;
    stacked.reversed = true;
    stacked.series = vec![series("Plain.B1:Plain.B3")];
    let mut pie = chart(ChartKind::Pie);
    pie.series = vec![Series {
        point_colors: vec![None, red()],
        ..series("Plain.B1:Plain.B3")
    }];

    let plain = &mut doc.sheets[1];
    for row in 0..3 {
        plain.set(at(row, 0), format!("n{row}").as_str().into());
        plain.set(at(row, 1), f64::from(row).into());
        plain.set(at(row, 2), true.into());
    }
    for (i, chart) in [bars, stacked, pie].into_iter().enumerate() {
        plain.insert_chart(i, chart);
    }
    plain.set_hidden(true);
    doc
}

#[test]
fn a_new_document_is_written_whole() {
    let doc = new_document();
    let flat = String::from_utf8(write_bytes(&doc, Form::Flat).unwrap()).unwrap();
    held("saved/new.fods", &flat);

    let package = write_bytes(&doc, Form::Package).unwrap();
    let mut diff = format!("== written\n{}", told(&empty_package(), &package));
    let edits: [Edit; 7] = [
        ("bold", |a| {
            a.set_style(1, at(0, 0), at(0, 0), Some(bold())).unwrap();
        }),
        ("another locale", |a| {
            a.set_locale(Locale::parse("fr")).unwrap();
        }),
        ("no locale", |a| a.set_locale(None).unwrap()),
        ("frozen", |a| a.set_frozen(1, 1, 0).unwrap()),
        ("a chart moved", |a| {
            a.reshape_chart(1, 1, "2cm", "2cm", "9cm", "7cm").unwrap();
        }),
        ("a chart more", |a| {
            let mut spec = Spec::new(ChartKind::Bar);
            spec.series = vec![("Plain.B1:.B3".into(), None)];
            a.add_chart(0, &spec, "1cm", "1cm", "8cm", "6cm").unwrap();
        }),
        ("a rule more", |a| {
            let look = CellStyle {
                color: Some("#0000ff".into()),
                ..CellStyle::default()
            };
            a.add_rule(1, Rule::over(at(0, 1), at(0, 1), "[.B1]>9", look))
                .unwrap();
        }),
    ];
    for edit in &edits {
        diff += &edited("new.ods", &package, edit);
    }
    held("saved/new-package.diff", &diff);
}

fn empty_package() -> Vec<u8> {
    let mut bytes = Vec::new();
    zip::ZipWriter::new(std::io::Cursor::new(&mut bytes))
        .finish()
        .unwrap();
    bytes
}

/// The styles and settings a package gets when it had none.
#[test]
fn a_package_with_little_in_it_gets_what_an_edit_needs() {
    let package = write_bytes(&Document::default(), Form::Package).unwrap();
    let edits: [Edit; 4] = [
        ("bold", |a| {
            a.set_style(0, at(0, 0), at(0, 0), Some(bold())).unwrap();
        }),
        ("a locale", |a| {
            a.set_locale(Locale::parse("fr-FR")).unwrap();
        }),
        ("a rule", |a| {
            a.add_rule(0, Rule::over(at(0, 0), at(0, 0), "[.A1]>9", bold()))
                .unwrap();
        }),
        ("frozen, and a name", |a| {
            a.set_frozen(0, 1, 0).unwrap();
            a.set_name("Rate", "0.2").unwrap();
        }),
    ];
    let diff: String = edits
        .iter()
        .map(|edit| edited("little.ods", &package, edit))
        .collect();
    held("saved/little.diff", &diff);
}

/// The epoch, which only the text projection sets; a file's own is carried.
#[test]
fn an_epoch_is_written_where_the_schema_has_it() {
    let own = |year, days| {
        let mut doc = Document {
            null_year: year,
            null_date: days,
            ..Document::default()
        };
        doc.sheets[0].set(at(0, 0), 1.0.into());
        doc
    };
    let (usual, mac) = (Document::default(), -24_107);
    let mut out = String::new();
    for (what, doc) in [
        ("the usual", own(usual.null_year, usual.null_date)),
        ("another date", own(usual.null_year, mac)),
        ("another year", own(1919, usual.null_date)),
        ("both", own(1919, mac)),
    ] {
        let xml = String::from_utf8(write_bytes(&doc, Form::Flat).unwrap()).unwrap();
        let said = xml
            .lines()
            .find(|line| line.contains("calculation-settings"));
        writeln!(out, "== {what}\n{}", said.unwrap_or("nothing")).unwrap();
    }
    held("saved/epoch.txt", &out);
}

/// Everything under and beside the table hidden, as somebody does to show nothing but the table: a
/// run too long for the model to hold, and still hidden after a save that writes around it.
#[test]
fn a_long_hidden_run_stays_hidden() {
    let file = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:automatic-styles><style:style style:name="co9" style:family="table-column"><style:table-column-properties style:column-width="9cm"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-column table:number-columns-repeated="3"/><table:table-column table:style-name="co9" table:number-columns-repeated="16381" table:visibility="collapse"/><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="2"/></table:table-row><table:table-row table:number-rows-repeated="1048574" table:visibility="collapse"><table:table-cell/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let rows = r#"<table:table-row table:number-rows-repeated="1048574" table:visibility="collapse"><table:table-cell/></table:table-row>"#;
    let saved = |edit: &dyn Fn(&App)| {
        let app = App::new();
        app.open_bytes("t.fods", file.as_bytes()).unwrap();
        edit(&app);
        String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
    };
    let filtered = saved(&|app| {
        app.set_filter(0, Some(Filter::new("F", at(0, 0), at(1, 0))))
            .unwrap();
    });
    assert!(filtered.contains(rows), "{filtered}");
    let widened = saved(&|app| {
        app.set_col_width(0, 0..1, Some("5cm".to_owned())).unwrap();
        app.set_col_hidden(0, 5..6, true).unwrap();
    });
    let columns: Vec<_> = (widened.split_inclusive('>'))
        .map(str::trim)
        .filter(|tag| tag.starts_with("<table:table-column "))
        .collect();
    assert_eq!(
        columns,
        [
            r#"<table:table-column table:style-name="co10"/>"#,
            r#"<table:table-column table:number-columns-repeated="2"/>"#,
            r#"<table:table-column table:style-name="co9" table:visibility="collapse" table:number-columns-repeated="2"/>"#,
            r#"<table:table-column table:visibility="collapse"/>"#,
            r#"<table:table-column table:style-name="co9" table:visibility="collapse" table:number-columns-repeated="16378"/>"#,
        ]
    );
}

/// The longest hidden run the model does hold can be shown.
#[test]
fn a_hidden_run_the_model_holds_can_be_shown() {
    let file = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:body><office:spreadsheet><table:table table:name="S"><table:table-column table:number-columns-repeated="1024" table:visibility="collapse"/><table:table-row table:number-rows-repeated="1024" table:visibility="collapse"><table:table-cell/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("t.fods", file.as_bytes()).unwrap();
    app.set_row_hidden(0, 0..1024, false).unwrap();
    app.set_col_hidden(0, 0..1024, false).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(!saved.contains("table:visibility"), "{saved}");
}

/// A filter over whole columns hides a million blank rows, and one over content thousands of rows
/// with a look; taken away, they show again as they were.
#[test]
fn a_long_filtered_run_is_shown_again() {
    let shown = |rows: &str| {
        let file = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:automatic-styles><style:style style:name="ce1" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row>{rows}</table:table><table:database-ranges><table:database-range table:name="F" table:target-range-address="S.A1:S.A1048576"/></table:database-ranges></office:spreadsheet></office:body></office:document>"#
        );
        let app = App::new();
        app.open_bytes("t.fods", file.as_bytes()).unwrap();
        app.set_filter(0, None).unwrap();
        String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap()
    };
    let saved = shown(
        r#"<table:table-row table:number-rows-repeated="1048575" table:visibility="filter"><table:table-cell/></table:table-row>"#,
    );
    let blank = r#"<table:table-row table:number-rows-repeated="1048575"><table:table-cell/></table:table-row>"#;
    assert!(saved.contains(blank), "{saved}");

    let saved = shown(
        r#"<table:table-row table:number-rows-repeated="12000" table:visibility="filter"><table:table-cell table:style-name="ce1" office:value-type="float" office:value="2"/></table:table-row>"#,
    );
    assert!(!saved.contains("table:visibility"));
    let back = grind_sheet::read_bytes("t.fods", saved.as_bytes()).unwrap();
    let sheet = back.sheet(0).unwrap();
    for row in [1, 6000, 12_000] {
        assert_eq!(sheet.get(at(row, 0)), 2.0.into(), "{row}");
        assert_eq!(sheet.style(at(row, 0)), Some(&bold()), "{row}");
    }
    assert_eq!(sheet.used_rows(), 12_001);
}

/// Conditions on a column's default style, and a long run of rows a filter hides.
const CONDITIONS_BY_COLUMN: &str = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:styles><style:style style:name="Loud" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style></office:styles><office:automatic-styles><style:style style:name="ce1" style:family="table-cell"><style:text-properties fo:font-style="italic"/><style:map style:condition="cell-content()&gt;5" style:apply-style-name="Loud" style:base-cell-address="S.B1"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-column/><table:table-column table:default-cell-style-name="ce1"/><table:table-row><table:table-cell office:value-type="float" office:value="1"/></table:table-row><table:table-row table:number-rows-repeated="12000" table:visibility="filter"><table:table-cell office:value-type="float" office:value="2"/></table:table-row><table:table-row><table:table-cell office:value-type="float" office:value="3"/></table:table-row></table:table><table:database-ranges><table:database-range table:name="F" table:target-range-address="S.A1:S.A12002"/></table:database-ranges></office:spreadsheet></office:body></office:document>"#;

/// A cell the column's conditions style on their own names no style, in a row beside one a save
/// writes whole as in any other.
#[test]
fn a_cell_under_its_columns_conditions_needs_no_style() {
    let app = App::new();
    app.open_bytes("t.fods", CONDITIONS_BY_COLUMN.as_bytes())
        .unwrap();
    app.set_filter(0, None).unwrap();
    app.set_cell(0, at(12_001, 1), 7.0).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let last = &saved[saved.rfind("<table:table-row").unwrap()..];
    let typed = r#"<table:table-cell office:value-type="float" office:value="7"/>"#;
    assert!(last.contains(typed), "{last}");
}

/// A cell with a format or a look of its own, below the file's rows, takes nothing of its
/// column's.
#[test]
fn a_cell_with_its_own_look_takes_none_of_its_columns_conditions() {
    let app = App::new();
    app.open_bytes("t.fods", CONDITIONS_BY_COLUMN.as_bytes())
        .unwrap();
    let formatted = at(12_002, 1);
    app.set_cell(0, formatted, 7.0).unwrap();
    app.set_format(
        0,
        formatted,
        formatted,
        Some(preset(Kind::Percentage, 0, false, "")),
    )
    .unwrap();
    app.set_cell(0, at(12_003, 1), 7.0).unwrap();
    app.set_style(
        0,
        at(12_003, 1),
        at(12_003, 1),
        Some(CellStyle {
            background: Some("#ffee00".into()),
            ..CellStyle::default()
        }),
    )
    .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(saved.matches("<style:map").count(), 1, "{saved}");
    assert_eq!(saved.matches("italic").count(), 1, "{saved}");
}

/// A rule over blank cells beside the content restyles none of the content, a cell of the same row
/// typed in the same edit included.
#[test]
fn a_rule_beside_the_content_leaves_a_typed_cells_style() {
    let file = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:automatic-styles><style:style style:name="ce1" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="1"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("t.fods", file.as_bytes()).unwrap();
    app.add_rule(0, Rule::over(at(0, 3), at(0, 3), "[.D1]>2", bold()))
        .unwrap();
    app.set_cell(0, at(0, 0), 7.0).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let typed =
        r#"<table:table-cell table:style-name="ce1" office:value-type="float" office:value="7""#;
    assert!(saved.contains(typed), "{saved}");
}

/// A time with no format of its own is saved with one that shows it as it was: hours past a day
/// counted on, those within one on a clock.
#[test]
fn a_time_past_a_day_is_saved_as_a_duration() {
    let mut sheet = Sheet::new("S");
    for (row, days) in [0.25, 1.5, -0.25].into_iter().enumerate() {
        sheet.set(at(row as u32, 0), days.into());
        sheet.set_kind(at(row as u32, 0), NumberKind::Time);
    }
    let doc = Document {
        sheets: vec![sheet],
        ..Document::default()
    };
    let back = grind_sheet::read_bytes("t.fods", &write_bytes(&doc, Form::Flat).unwrap()).unwrap();
    let shown = |row| grind_sheet::render(back.sheet(0).unwrap(), at(row, 0), back.null_date);
    assert_eq!([0, 1, 2].map(shown), ["06:00:00", "36:00:00", "-06:00:00"]);
}

/// The first table of a file that had none goes where the schema wants it: after the settings, and
/// before the names.
#[test]
fn a_file_with_no_table_gets_one_before_its_names() {
    let file = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:body><office:spreadsheet><table:calculation-settings/><table:named-expressions><table:named-expression table:name="Two" table:expression="of:=2"/></table:named-expressions></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("t.fods", file.as_bytes()).unwrap();
    app.add_sheet("S").unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let places = [
        "<table:calculation-settings",
        "<table:table ",
        "<table:named-expressions",
    ]
    .map(|tag| saved.find(tag).expect(tag));
    assert!(places.is_sorted(), "{saved}");
}

/// A file with its own prefix for one of the namespaces a style is spelled in has a restyled cell's
/// style written new: patched, it would say one property twice.
#[test]
fn a_style_under_other_prefixes_is_written_new() {
    for (style, fo) in [("style", "x"), ("y", "fo")] {
        let file = format!(
            r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:{style}="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:{fo}="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:automatic-styles><{style}:style {style}:name="ce1" {style}:family="table-cell"><{style}:text-properties {fo}:font-weight="normal"/></{style}:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="1"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#
        );
        let app = App::new();
        app.open_bytes("t.fods", file.as_bytes()).unwrap();
        app.set_style(0, at(0, 0), at(0, 0), Some(bold())).unwrap();
        let saved = app.save_bytes(Form::Flat).unwrap();
        let back = grind_sheet::read_bytes("t.fods", &saved).unwrap();
        assert_eq!(back.sheet(0).unwrap().style(at(0, 0)), Some(&bold()));
        let saved = String::from_utf8(saved).unwrap();
        let twice = format!(r#"{fo}:font-weight="normal" fo:"#);
        assert!(!saved.contains(&twice), "{saved}");
    }
}

/// Blank rows under a rule are one element where they are alike, those with a height of their own
/// one of their own.
#[test]
fn blank_rows_under_a_rule_part_where_their_heights_do() {
    let mut sheet = Sheet::new("S");
    sheet.set(at(0, 0), 1.0.into());
    sheet.set_rules(vec![Rule::over(at(0, 0), at(9, 2), "[.A1]>2", bold())]);
    for row in 4..7 {
        sheet.set_row_height(row, Some("2cm".to_owned()));
    }
    let doc = Document {
        sheets: vec![sheet],
        ..Document::default()
    };
    let saved = String::from_utf8(write_bytes(&doc, Form::Flat).unwrap()).unwrap();
    let rows: Vec<_> = (saved.split("<table:table-row").skip(1))
        .map(|row| &row[..row.find('>').unwrap()])
        .collect();
    let repeated = |n: u32| format!(r#" table:number-rows-repeated="{n}""#);
    let tall = format!(r#" table:style-name="ro0"{}"#, repeated(3));
    assert_eq!(rows, ["", &repeated(3), &tall, &repeated(3)], "{saved}");
    let columns = r#"<table:table-column table:number-columns-repeated="3"/>"#;
    assert!(saved.contains(columns), "{saved}");
    let back = grind_sheet::read_bytes("t.fods", saved.as_bytes()).unwrap();
    assert_eq!(
        back.sheet(0).unwrap().rules()[0].ranges,
        [(at(0, 0), at(9, 2))]
    );
}

/// A rule beside a run of alike rows and below it: each row of the content is written on its own,
/// the blank ones stay one element.
#[test]
fn a_rule_down_a_column_keeps_the_blank_rows_together() {
    let file = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:body><office:spreadsheet><table:table table:name="S"><table:table-row table:number-rows-repeated="3"><table:table-cell office:value-type="float" office:value="1"/></table:table-row><table:table-row table:number-rows-repeated="5"><table:table-cell/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("t.fods", file.as_bytes()).unwrap();
    app.add_rule(0, Rule::over(at(0, 2), at(7, 2), "[.C1]>2", bold()))
        .unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let rows: Vec<_> = (saved.split("<table:table-row").skip(1))
        .map(|row| &row[..row.find('>').unwrap()])
        .collect();
    let blank = r#" table:number-rows-repeated="5""#;
    assert_eq!(rows, ["", "", "", blank], "{saved}");
}

/// A cell whose rule goes keeps what else its style said, though grind reads none of it.
#[test]
fn a_cell_without_its_rule_keeps_its_protection() {
    let file = r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:styles><style:style style:name="Loud" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style></office:styles><office:automatic-styles><style:style style:name="ce1" style:family="table-cell"><style:table-cell-properties style:cell-protect="hidden-and-protected"/><style:map style:condition="cell-content()&gt;5" style:apply-style-name="Loud" style:base-cell-address="S.A1"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="1"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("t.fods", file.as_bytes()).unwrap();
    app.set_rules(0, Vec::new()).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    let cell = &saved[saved.find("<table:table-cell").unwrap()..];
    let name = cell.split('"').nth(1).unwrap();
    let style = &saved[saved.find(&format!(r#"style:name="{name}""#)).unwrap()..];
    let style = &style[..style.find("</style:style>").unwrap()];
    assert!(style.contains("hidden-and-protected"), "{saved}");
    assert!(!style.contains("<style:map"), "{saved}");
}

/// A condition grind does not read stays whole in a style whose others go.
#[test]
fn a_condition_grind_does_not_read_stays_as_it_was() {
    let unread = r#"<style:map style:condition="value-is-duplicate()" style:apply-style-name="Loud" style:base-cell-address="S.A1"/>"#;
    let file = format!(
        r#"<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:table="urn:oasis:names:tc:opendocument:xmlns:table:1.0" office:mimetype="application/vnd.oasis.opendocument.spreadsheet" office:version="1.4"><office:styles><style:style style:name="Loud" style:family="table-cell"><style:text-properties fo:font-weight="bold"/></style:style></office:styles><office:automatic-styles><style:style style:name="ce1" style:family="table-cell"><style:text-properties fo:font-style="italic"/>{unread}<style:map style:condition="cell-content()&gt;5" style:apply-style-name="Loud" style:base-cell-address="S.A1"/></style:style></office:automatic-styles><office:body><office:spreadsheet><table:table table:name="S"><table:table-row><table:table-cell table:style-name="ce1" office:value-type="float" office:value="1"/></table:table-row></table:table></office:spreadsheet></office:body></office:document>"#
    );
    let app = App::new();
    app.open_bytes("t.fods", file.as_bytes()).unwrap();
    app.set_rules(0, Vec::new()).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    // The file's own style, and the cell's new one.
    assert_eq!(saved.matches(unread).count(), 2, "{saved}");
    assert_eq!(saved.matches("<style:map").count(), 3, "{saved}");
}

/// A chart taken out of a cell is none of the sheet's shapes: one of those stays, though it is as
/// many as went.
#[test]
fn a_shape_outlives_the_chart_in_a_cell() {
    let rect = r#"<table:shapes><draw:rect svg:x="9cm" svg:y="9cm" svg:width="2cm" svg:height="1cm"/></table:shapes>"#;
    let table = r#"<table:table table:name="Chart">"#;
    let file = std::fs::read_to_string(data("saved/edges.fods")).unwrap();
    let file = file.replace(table, &format!("{table}{rect}"));
    let app = App::new();
    app.open_bytes("edges.fods", file.as_bytes()).unwrap();
    app.remove_chart(1, 0).unwrap();
    let saved = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert!(saved.contains(rect), "{saved}");
    assert!(!saved.contains("In a cell"), "{saved}");
}

/// A file saved as it was read is its own bytes, though no edit could be written into it.
#[test]
fn an_empty_spreadsheet_saved_untouched_is_the_file() {
    let empty = r#"<?xml version="1.0"?><office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.spreadsheet"><office:body><office:spreadsheet/></office:body></office:document>"#;
    let app = App::new();
    app.open_bytes("empty.fods", empty.as_bytes()).unwrap();
    let saved = app.save_bytes(Form::Flat).unwrap();
    assert_eq!(String::from_utf8(saved).unwrap(), empty);
}
