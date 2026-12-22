// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A document edited, saved and opened holds what it held, and Markdown read and written again
//! says the same: one test for each fault `text/src/properties.rs` found by trying thousands of
//! such documents.

use grind_text::commonmark::{Pictures, nowhere};
use grind_text::model::{BlockKind, Document};
use grind_text::{App, Caret, Form, caret};

fn at(block: usize, offset: usize) -> Caret {
    Caret { block, offset }
}

const fn item(depth: u32, numbered: bool) -> BlockKind {
    BlockKind::ListItem { depth, numbered }
}

/// Each block as its text, after the cell it is in where it is in one: `b2 text`.
fn said(doc: &Document) -> Vec<String> {
    let block = |block: &grind_text::model::Block| match &block.cell {
        Some(cell) => {
            let column = char::from(b'a' + u8::try_from(cell.column).unwrap());
            format!("{column}{} {}", cell.row + 1, block.text())
        }
        None => block.text(),
    };
    doc.blocks.iter().map(block).collect()
}

fn saved(app: &App) -> Document {
    let bytes = app.save_bytes(Form::Flat).unwrap();
    grind_text::read_bytes("letter.fodt", &bytes).unwrap()
}

/// A paragraph, a table of two by two, and a paragraph, opened from a file.
fn table() -> App {
    let app = App::new();
    app.set_text(0, "before").unwrap();
    app.insert(1, BlockKind::Paragraph, "after").unwrap();
    let cells = [["one", "two"], ["three", "four"]].map(|row| row.map(str::to_owned).to_vec());
    app.insert_table_with(1, &cells, None).unwrap();
    let back = App::new();
    let bytes = app.save_bytes(Form::Flat).unwrap();
    back.open_bytes("letter.fodt", &bytes).unwrap();
    back
}

#[track_caller]
fn holds(app: &App, wanted: &[&str]) {
    assert_eq!(said(&saved(app)), wanted);
}

#[test]
fn backspace_at_the_front_of_a_cell_does_nothing() {
    let app = table();
    let front = at(2, 0);
    assert_eq!(caret::erase_to(&app, front, at(1, 3)).unwrap(), front);
    assert!(!app.can_undo());
    holds(
        &app,
        &["before", "a1 one", "b1 two", "a2 three", "b2 four", "after"],
    );
}

#[test]
fn erasing_across_cells_empties_them_and_keeps_the_table() {
    let app = table();
    app.erase(at(1, 1), at(3, 2)).unwrap();
    holds(
        &app,
        &["before", "a1 o", "b1 ", "a2 ree", "b2 four", "after"],
    );
    assert!(app.undo());
    app.erase(at(0, 3), at(2, 1)).unwrap();
    holds(
        &app,
        &["bef", "a1 ", "b1 wo", "a2 three", "b2 four", "after"],
    );
}

#[test]
fn erasing_over_a_whole_table_takes_it() {
    let app = table();
    app.erase(at(0, 3), at(5, 2)).unwrap();
    holds(&app, &["befter"]);
}

#[test]
fn a_cell_keeps_a_block_when_its_last_is_deleted() {
    let app = table();
    app.delete(2..4).unwrap();
    holds(
        &app,
        &["before", "a1 one", "b1 ", "a2 ", "b2 four", "after"],
    );
    app.delete(1..5).unwrap();
    holds(&app, &["before", "after"]);
}

#[test]
fn what_is_put_into_a_table_joins_the_cell_before_it() {
    let app = table();
    app.insert(2, BlockKind::Paragraph, "more").unwrap();
    app.import_markdown(3, "- x\n", &nowhere).unwrap();
    app.move_blocks(0..1, 4).unwrap();
    holds(
        &app,
        &[
            "a1 one",
            "a1 more",
            "a1 x",
            "a1 before",
            "b1 two",
            "a2 three",
            "b2 four",
            "after",
        ],
    );
    // Within its cell a block moves as anywhere.
    app.move_blocks(1..2, 0).unwrap();
    assert_eq!(said(&saved(&app))[..2], ["a1 more", "a1 one"]);
}

#[test]
fn a_table_holds_no_table_and_is_moved_whole() {
    let app = table();
    let cells = [vec!["x".to_owned()]];
    assert!(app.insert_table_with(2, &cells, None).is_err());
    assert!(app.import_markdown(2, "| a |\n|---|\n", &nowhere).is_err());
    assert!(app.move_blocks(2..3, 0).is_err(), "a cell out of its table");
    assert!(app.move_blocks(1..2, 4).is_err(), "a cell into another");
    assert!(!app.can_undo());
    app.move_blocks(1..5, 0).unwrap();
    holds(
        &app,
        &["a1 one", "b1 two", "a2 three", "b2 four", "before", "after"],
    );
}

/// The item keeps numbers of its own, where it was saved under the bullets around it.
#[test]
fn a_numbered_item_moved_out_of_a_nested_list_stays_numbered() {
    let app = App::new();
    app.import_markdown(0, "- a\n- b\n  1. c\n  2. d\n", &nowhere)
        .unwrap();
    let bytes = app.save_bytes(Form::Flat).unwrap();
    app.open_bytes("letter.fodt", &bytes).unwrap();
    app.set_kind(2, item(1, true)).unwrap();
    let kinds: Vec<BlockKind> = saved(&app).blocks.into_iter().map(|b| b.kind).collect();
    let wanted = [item(1, false), item(1, false), item(1, true), item(2, true)];
    assert_eq!(kinds[..4], wanted);
}

fn markdown(app: &App) -> String {
    app.export_markdown(0..app.block_count(), &Pictures::Inline)
        .unwrap()
        .markdown
}

fn read(text: &str) -> App {
    let app = App::new();
    app.open_markdown("letter.md", text.as_bytes(), &nowhere)
        .unwrap();
    app
}

#[test]
fn an_empty_item_is_an_item() {
    for text in ["- \n  - a\n", "- a\n-\n- b\n", "-\n\nafter\n", "1.\n2. b\n"] {
        let app = read(text);
        assert_eq!(app.save_markdown(&Pictures::Inline).unwrap().markdown, text);
        assert!(!markdown(&app).contains('\\'), "{text:?}");
    }
    let app = read("- \n  - a\n");
    let kind = |n: usize| app.get_viewport(n..n + 1).get(n).unwrap().kind.clone();
    assert_eq!((kind(0), kind(1)), (item(1, false), item(2, false)));
    let app = read("-\n\nafter\n");
    let kind = |n: usize| app.get_viewport(n..n + 1).get(n).unwrap().kind.clone();
    assert_eq!((kind(0), kind(1)), (item(1, false), BlockKind::Paragraph));
}

/// Right under an item's text its marker would underline that text into a heading.
#[test]
fn an_empty_item_below_another_stands_apart() {
    let app = App::new();
    app.set_kind(0, item(1, false)).unwrap();
    app.set_text(0, "a").unwrap();
    app.insert(1, item(2, false), " ").unwrap();
    assert_eq!(markdown(&app), "- a\n\n  -\n");
    assert_eq!(markdown(&read("- a\n\n  -\n")), "- a\n\n  -\n");
}

#[test]
fn text_an_item_starts_with_is_not_markup() {
    let app = App::new();
    app.set_kind(0, item(1, false)).unwrap();
    app.set_text(0, "1. not a list").unwrap();
    assert_eq!(markdown(&app), "- 1\\. not a list\n");
}

/// Two spaces would put the paragraph in the list above it, and four make it code.
#[test]
fn a_paragraph_loses_the_spaces_it_starts_with() {
    let app = App::new();
    app.set_kind(0, item(1, false)).unwrap();
    app.set_text(0, "a").unwrap();
    app.insert(1, BlockKind::Paragraph, "  beside").unwrap();
    assert_eq!(markdown(&app), "- a\n\nbeside\n");
}
