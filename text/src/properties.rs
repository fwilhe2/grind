// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! What holds of every document and every edit, tried on generated ones: undo and redo give back
//! each state, an address leads back to its place, a file holds the document it was written from,
//! and Markdown says the same when it is read and written again. A failure is shrunk to the few steps it needs; one worth keeping
//! becomes a test in `text/tests/saved_again.rs`.
//!
//! `PROPTEST_CASES=20000 cargo test -p grind-text --release properties` tries more of them.

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use proptest::prelude::*;
use proptest::test_runner::TestCaseError;

use crate::model::{Block, BlockKind, Document, Run};
use crate::style::{CharStyle, Origin};
use crate::table_look::Axis;
use crate::{App, Caret, Form, commonmark, loc};

/// Somewhere in the document, whatever is there: a block and an offset, each taken round the end.
type At = (u16, u16);

/// One thing a shell can do.
#[derive(Clone, Debug)]
enum Step {
    Type(At, &'static str),
    Erase(At, At),
    Split(At),
    Enter(At),
    Join(u16),
    Kind(u16, BlockKind),
    List(u16, u16, bool),
    Look(At, At, &'static str),
    Link(At, At, Option<&'static str>),
    Style(u16, Option<&'static str>),
    BreakPage(At),
    PageBreak(u16, bool),
    Insert(u16, BlockKind, &'static str),
    Delete(u16, u16),
    Move(u16, u16, u16),
    Table(u16),
    HeaderRows(u16, u32),
    ColumnWidth(u16, u32, u32),
    Merge(u16, u16),
    Unmerge(u16),
    InsertLines(Axis, u16, u16, bool),
    DeleteLines(Axis, u16, u16),
    Bookmark(&'static str, Option<u16>),
    Note(At, bool, &'static str),
    NoteText(At, &'static str),
    Replace(&'static str, &'static str),
    Markdown(u16, &'static str),
}

/// Text with what XML, white space and Markdown each make something of.
const TEXTS: &[&str] = &[
    "a",
    " ",
    "  two  spaces ",
    "Grüße, <b> & \"so on\"",
    "1. not a list",
    "# *stars* and `ticks` [x](y)",
    "\u{1f33b}e\u{301}",
];

const MARKDOWN: &[&str] = &[
    "# Title\n\nOne *two* **three**.\n",
    "- a\n- b\n  1. c\n  2. d\n",
    "| a | b |\n|---|---|\n| 1 | 2 |\n",
    "Text with a [link](https://example.org) and `code`.\n\n```\nlet x = 1;\n```\n",
];

fn at() -> impl Strategy<Value = At> {
    (0u16..12, 0u16..24)
}

fn block() -> impl Strategy<Value = u16> {
    0u16..12
}

fn text() -> impl Strategy<Value = &'static str> {
    prop::sample::select(TEXTS)
}

fn kind() -> impl Strategy<Value = BlockKind> {
    prop_oneof![
        2 => Just(BlockKind::Paragraph),
        2 => (1u32..4).prop_map(|level| BlockKind::Heading { level }),
        3 => (1u32..4, any::<bool>())
            .prop_map(|(depth, numbered)| BlockKind::ListItem { depth, numbered }),
    ]
}

fn step() -> impl Strategy<Value = Step> {
    let looks = prop::sample::select(vec!["bold", "italic", "plain", "large", "red"]);
    prop_oneof![
        6 => (at(), text()).prop_map(|(at, text)| Step::Type(at, text)),
        3 => (at(), at()).prop_map(|(a, b)| Step::Erase(a, b)),
        2 => at().prop_map(Step::Split),
        2 => at().prop_map(Step::Enter),
        2 => block().prop_map(Step::Join),
        3 => (block(), kind()).prop_map(|(at, kind)| Step::Kind(at, kind)),
        2 => (block(), 1u16..4, any::<bool>()).prop_map(|(at, n, on)| Step::List(at, n, on)),
        4 => (at(), at(), looks).prop_map(|(a, b, look)| Step::Look(a, b, look)),
        2 => (at(), at(), prop::option::of(Just("https://example.org/?a=1&b=2")))
            .prop_map(|(a, b, to)| Step::Link(a, b, to)),
        1 => (block(), prop::option::of(Just("Quotations")))
            .prop_map(|(at, name)| Step::Style(at, name)),
        1 => at().prop_map(Step::BreakPage),
        1 => (block(), any::<bool>()).prop_map(|(at, on)| Step::PageBreak(at, on)),
        2 => (block(), kind(), text()).prop_map(|(at, kind, text)| Step::Insert(at, kind, text)),
        2 => (block(), 1u16..4).prop_map(|(at, n)| Step::Delete(at, n)),
        2 => (block(), 1u16..4, block()).prop_map(|(from, n, to)| Step::Move(from, n, to)),
        1 => block().prop_map(Step::Table),
        1 => (block(), 0u32..3).prop_map(|(at, rows)| Step::HeaderRows(at, rows)),
        1 => (block(), 0u32..3, 0u32..1800)
            .prop_map(|(at, column, width)| Step::ColumnWidth(at, column, width)),
        2 => (block(), 0u16..5).prop_map(|(at, n)| Step::Merge(at, n)),
        1 => block().prop_map(Step::Unmerge),
        2 => (axis(), block(), 0u16..4, any::<bool>())
            .prop_map(|(axis, at, n, after)| Step::InsertLines(axis, at, n, after)),
        2 => (axis(), block(), 0u16..4).prop_map(|(axis, at, n)| Step::DeleteLines(axis, at, n)),
        1 => (prop::sample::select(vec!["here", "there & then"]), prop::option::of(block()))
            .prop_map(|(name, at)| Step::Bookmark(name, at)),
        1 => (at(), any::<bool>(), text()).prop_map(|(at, end, text)| Step::Note(at, end, text)),
        1 => (at(), text()).prop_map(|(at, text)| Step::NoteText(at, text)),
        1 => (text(), text()).prop_map(|(what, with)| Step::Replace(what, with)),
        1 => (block(), prop::sample::select(MARKDOWN))
            .prop_map(|(at, text)| Step::Markdown(at, text)),
    ]
}

fn axis() -> impl Strategy<Value = Axis> {
    prop::sample::select(vec![Axis::Rows, Axis::Columns])
}

fn steps() -> impl Strategy<Value = Vec<Step>> {
    prop::collection::vec(step(), 1..14)
}

/// Does one step, saying whether the core took it.
fn take(app: &App, step: &Step) -> bool {
    let count = app.block_count();
    let block = |n: u16| usize::from(n) % count.max(1);
    let run = |from: u16, n: u16| block(from)..(block(from) + usize::from(n)).min(count);
    let caret = |(b, offset): At| {
        let len = app.state.read().unwrap().doc.blocks[block(b)].len();
        Caret {
            block: block(b),
            offset: usize::from(offset) % (len + 1),
        }
    };
    let span = |a: At, b: At| {
        let (a, b) = (caret(a), caret(b));
        (a.min(b), a.max(b))
    };
    if count == 0 && !matches!(step, Step::Insert(..) | Step::Markdown(..)) {
        return false;
    }
    match step.clone() {
        Step::Type(at, text) => app.insert_text(caret(at), text).is_ok(),
        Step::Erase(a, b) => app.erase(span(a, b).0, span(a, b).1).is_ok(),
        Step::Split(at) => app.split_block(caret(at)).is_ok(),
        Step::Enter(at) => app.enter(caret(at)).is_ok(),
        Step::Join(at) => app.join_block(block(at)).is_ok(),
        Step::Kind(at, kind) => app.set_kind(block(at), kind).is_ok(),
        Step::List(at, n, numbered) => app.set_list(run(at, n), numbered).is_ok(),
        Step::Look(a, b, look) => {
            let (a, b) = span(a, b);
            let mut style = CharStyle::default();
            let set = Some(look.to_owned());
            match look {
                "bold" => style.font_weight = set,
                "italic" => style.font_style = set,
                "large" => style.font_size = Some("18pt".to_owned()),
                "red" => style.color = Some("#ff0000".to_owned()),
                _ => {}
            }
            app.set_char_style(a, b, &style).is_ok()
        }
        Step::Link(a, b, to) => app.set_link(span(a, b).0, span(a, b).1, to).is_ok(),
        Step::Style(at, name) => {
            let at = block(at);
            app.set_style(at..at + 1, name.map(str::to_owned)).is_ok()
        }
        Step::BreakPage(at) => app.break_page(caret(at)).is_ok(),
        Step::PageBreak(at, on) => app.set_page_break(block(at), on).is_ok(),
        Step::Insert(at, kind, text) => {
            let at = usize::from(at) % (count + 1);
            app.insert(at, kind, text).is_ok()
        }
        Step::Delete(at, n) => app.delete(run(at, n)).is_ok(),
        Step::Move(from, n, to) => {
            let to = usize::from(to) % (count + 1);
            app.move_blocks(run(from, n), to).is_ok()
        }
        Step::Table(at) => {
            let cells = [["a", "b"], ["1", ""]].map(|row| row.map(str::to_owned).to_vec());
            app.paste_table(caret((at, 0)), &cells).is_ok()
        }
        Step::HeaderRows(at, rows) => app.set_header_rows(block(at), rows).is_ok(),
        Step::ColumnWidth(at, column, width) => {
            // In tenths of a millimetre, which no rounding brings close to equal and not there.
            let width = f64::from(width) / 10.0;
            app.set_column_width(block(at), column, width).is_ok()
        }
        Step::Merge(at, n) => app
            .merge_cells(block(at), block(at) + usize::from(n))
            .is_ok(),
        Step::Unmerge(at) => app.unmerge_cells(block(at)).is_ok(),
        Step::InsertLines(axis, at, n, after) => {
            let (from, to) = (block(at), block(at) + usize::from(n));
            app.insert_table_lines(axis, from, to, after).is_ok()
        }
        Step::DeleteLines(axis, at, n) => {
            let (from, to) = (block(at), block(at) + usize::from(n));
            app.delete_table_lines(axis, from, to).is_ok()
        }
        Step::Bookmark(name, at) => app.set_bookmark(name, at.map(block)).is_ok(),
        Step::Note(at, endnote, text) => app.insert_note(caret(at), endnote, text).is_ok(),
        Step::NoteText(at, text) => app
            .note_near(caret(at))
            .is_some_and(|(mark, _)| app.set_note_text(mark, text).is_ok()),
        Step::Replace(what, with) => app.replace(what, with).is_ok(),
        Step::Markdown(at, text) => {
            let at = usize::from(at) % (count + 1);
            app.import_markdown(at, text, &commonmark::nowhere).is_ok()
        }
    }
}

/// What a block says, without who it is: a file has no block ids.
fn said(doc: &Document) -> Vec<String> {
    let block = |block: &Block| {
        let mut runs = block.runs.clone();
        for run in &mut runs {
            match run {
                Run::Text { props, .. } => props.origin = Origin::default(),
                Run::Note(note) => (note.xml, note.id) = (None, None),
                _ => {}
            }
        }
        crate::model::coalesce(&mut runs);
        let (kind, cell) = (&block.kind, &block.cell);
        // A break made here is written as an automatic style, and stays one when it is read.
        let broken = block.style.as_ref().and_then(|name| {
            let style = doc.paragraph_styles.get(name)?;
            let breaks = style.props.break_before.as_deref() == Some("page");
            (breaks && style.automatic).then(|| style.parent.clone())
        });
        let page = block.page_break || broken.is_some();
        let style = broken.unwrap_or_else(|| block.style.clone());
        // A file spells `Preformatted Text` as `Preformatted_20_Text`.
        let style = style.as_deref().map(crate::style::readable_name);
        let headed = cell.as_ref().is_some_and(|cell| {
            let look = doc.table_looks.get(&cell.table);
            look.is_some_and(|look| look.header_rows.contains(&cell.row))
        });
        // The writer holds the widths themselves to what it reads back.
        let equal = cell.as_ref().is_none_or(|cell| {
            let look = doc.table_looks.get(&cell.table);
            look.is_none_or(|look| crate::table_look::same_shares(&look.columns, &[]))
        });
        format!(
            "{kind:?} {style:?} {cell:?} equal {equal} heading {headed} page break {page} {runs:#?}"
        )
    };
    doc.blocks.iter().map(block).collect()
}

fn now(app: &App) -> Vec<String> {
    said(&app.state.read().unwrap().doc)
}

fn same(found: &[String], wanted: &[String], why: &str) -> Result<(), TestCaseError> {
    for n in 0..found.len().max(wanted.len()) {
        prop_assert_eq!(found.get(n), wanted.get(n), "{}: block {}", why, n);
    }
    Ok(())
}

fn entries(app: &App) -> usize {
    app.state.read().unwrap().undo.len()
}

/// A heading, a few paragraphs, a list and a table, with nothing to undo.
fn letter() -> App {
    let app = App::new();
    let text = "# Plan\n\nBuy *bread* and milk.\n\n- one\n- two\n\n| a | b |\n|---|---|\n| 1 | 2 |\n\nThe **end** of it.\n";
    app.import_markdown(0, text, &commonmark::nowhere).unwrap();
    let bytes = app.save_bytes(Form::Flat).unwrap();
    let app = App::new();
    app.open_bytes("letter.fodt", &bytes).unwrap();
    app
}

fn opened(bytes: &[u8]) -> App {
    let app = App::new();
    app.open_bytes("letter", bytes).unwrap();
    app
}

/// Runs that agree with their neighbours often, with empty ones and ones that are not text.
fn runs() -> impl Strategy<Value = Vec<Run>> {
    let run = (0u8..8, prop::sample::select(vec!["", "a", "é ", "bc"])).prop_map(|(n, text)| {
        let mut props = CharStyle::default();
        match n {
            0 => return Run::Tab,
            1 => props.font_weight = Some("bold".to_owned()),
            // Equal to a plain run but for the style it was read from, so the two stay apart.
            2 => props.origin = Origin::new("T1"),
            _ => {}
        }
        Run::Text {
            text: text.to_owned(),
            style: (n == 3).then(|| "Emphasis".to_owned()),
            props,
            href: (n == 4).then(|| "https://example.org".to_owned()),
        }
    });
    prop::collection::vec(run, 0..24)
}

/// What [`crate::model::coalesce`] does, one pair at a time.
fn joined(runs: &[Run]) -> Vec<Run> {
    let mut out: Vec<Run> = Vec::new();
    for run in runs {
        if matches!(run, Run::Text { text, .. } if text.is_empty()) {
            continue;
        }
        let bare = |run: &Run| match run.clone() {
            Run::Text {
                style, props, href, ..
            } => Some((style, props, href)),
            _ => None,
        };
        let alike = out
            .last()
            .is_some_and(|last| match (bare(last), bare(run)) {
                (Some(a), Some(b)) => a.0 == b.0 && a.1.same(&b.1) && a.2 == b.2,
                _ => false,
            });
        match (out.last_mut(), run) {
            (Some(Run::Text { text: into, .. }), Run::Text { text, .. }) if alike => {
                *into = format!("{into}{text}");
            }
            _ => out.push(run.clone()),
        }
    }
    out
}

proptest! {
    #![proptest_config(ProptestConfig { failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn neighbouring_runs_that_agree_are_joined_and_no_others(runs in runs()) {
        let mut found = runs.clone();
        crate::model::coalesce(&mut found);
        prop_assert_eq!(found, joined(&runs));
    }

    #[test]
    fn undo_and_redo_give_back_every_state_on_the_way(steps in steps()) {
        let app = letter();
        let mut states = vec![now(&app)];
        for step in &steps {
            let before = entries(&app);
            let done = take(&app, step);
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
        let app = letter();
        let told = Arc::new(Told::default());
        app.set_observer(told.clone());
        let all = |app: &App| {
            let bytes = app.save_bytes(Form::Flat).unwrap();
            (bytes, entries(app), told.0.load(Ordering::Relaxed))
        };
        let mut before = all(&app);
        for step in &steps {
            let done = take(&app, step);
            let after = all(&app);
            prop_assert!(done || after == before, "{:?} was refused and changed something", step);
            before = after;
        }
    }

    #[test]
    fn an_address_leads_back_to_its_place(steps in steps(), block in any::<usize>(), offset in any::<usize>()) {
        let place = loc::Loc { target: loc::Target::Block(block.min(usize::MAX - 1)), offset: Some(offset) };
        let spelled = loc::format_offset(block.min(usize::MAX - 1), offset);
        prop_assert_eq!(loc::parse(&spelled), Ok(place));

        let app = letter();
        for step in &steps {
            take(&app, step);
        }
        let doc = &app.state.read().unwrap().doc;
        for (index, block) in doc.blocks.iter().enumerate() {
            prop_assert_eq!(loc::resolve(doc, &loc::parse(&loc::format(index)).unwrap()), Ok(index));
            for offset in 0..=block.len() {
                let spelled = loc::parse(&loc::format_offset(index, offset)).unwrap();
                prop_assert_eq!(loc::resolve_caret(doc, &spelled), Ok(Caret { block: index, offset }));
            }
            if let Some(path) = loc::outline_path(doc, index) {
                let spelled = loc::parse(&loc::format_outline(&path)).unwrap();
                prop_assert_eq!(loc::resolve(doc, &spelled), Ok(index));
            }
        }
        for (name, id) in &doc.bookmarks {
            let found = loc::resolve(doc, &loc::parse(&format!("#{name}")).unwrap());
            prop_assert_eq!(found.map(|index| doc.blocks[index].id), Ok(*id));
        }
    }

    #[test]
    fn a_file_holds_the_document_it_was_written_from(steps in steps(), more in steps()) {
        let app = App::new();
        for step in &steps {
            take(&app, step);
        }
        for form in [Form::Flat, Form::Package] {
            let again = opened(&app.save_bytes(form).unwrap());
            same(&now(&again), &now(&app), "written")?;
            for step in &more {
                take(&again, step);
            }
            let bytes = again.save_bytes(form).unwrap();
            same(&now(&opened(&bytes)), &now(&again), "edited and written again")?;
        }
    }

    #[test]
    fn markdown_says_the_same_after_one_round(steps in steps()) {
        let app = letter();
        for step in &steps {
            take(&app, step);
        }
        let export = |app: &App| {
            let all = 0..app.block_count();
            app.export_markdown(all, &commonmark::Pictures::Inline).unwrap().markdown
        };
        // The first time drops what Markdown cannot say, such as a space a paragraph starts with.
        let read = |text: &str| {
            let app = App::new();
            app.open_markdown("letter.md", text.as_bytes(), &commonmark::nowhere).unwrap();
            app
        };
        let once = export(&read(&export(&app)));
        prop_assert_eq!(export(&read(&once)), once);
    }
    /// Merging what two people did to different parts is both having done it, whichever of the
    /// two is saved over.
    #[test]
    fn merging_edits_apart_is_making_them_all(
        mine in proptest::collection::vec(apart(), 0..5),
        theirs in proptest::collection::vec(apart(), 0..5),
    ) {
        let base = two_parts().save_bytes(Form::Flat).unwrap();
        let made = |parts: &[(&[Apart], &str)]| {
            let app = opened(&base);
            for (edits, part) in parts {
                for edit in *edits {
                    edit.make(&app, part);
                }
            }
            app
        };
        let (a, b) = (made(&[(&mine, "a")]), made(&[(&theirs, "b")]));
        let both = made(&[(&mine, "a"), (&theirs, "b")]);
        let files = [&a, &b].map(|app| app.save_bytes(Form::Flat).unwrap());
        for (from, onto) in [(0, 1), (1, 0)] {
            let app = opened(&files[onto]);
            let before = now(&app);
            let outcome = app
                .merge_changes(&opened(&base), &opened(&files[from]), &|_| None)
                .unwrap();
            prop_assert!(outcome.settled, "{:?}", outcome.clashes);
            same(&now(&app), &now(&both), "merged")?;
            let bytes = app.save_bytes(Form::Flat).unwrap();
            same(&now(&opened(&bytes)), &now(&both), "merged and saved")?;
            if outcome.changed {
                prop_assert!(app.undo());
                same(&now(&app), &before, "the merge undone")?;
            }
        }
    }

    /// Whatever two people did: a merge asks or is made, and what it made can be saved.
    #[test]
    fn a_merge_of_any_edits_asks_or_agrees(
        mine in steps(),
        theirs in steps(),
        side in proptest::sample::select(&[None, Some(crate::Side::Mine), Some(crate::Side::Theirs)][..]),
    ) {
        let base = letter().save_bytes(Form::Flat).unwrap();
        let [mine, theirs] = [&mine, &theirs].map(|steps| {
            let app = opened(&base);
            for step in steps {
                take(&app, step);
            }
            app.save_bytes(Form::Flat).unwrap()
        });
        let app = opened(&theirs);
        let outcome = app
            .merge_changes(&opened(&base), &opened(&mine), &|_| side)
            .unwrap();
        prop_assert_eq!(outcome.settled, side.is_some() || outcome.clashes.is_empty());
        let saved = opened(&app.save_bytes(Form::Flat).unwrap());
        same(&now(&saved), &now(&app), "merged and saved")?;
    }
}

/// Found by [`a_merge_of_any_edits_asks_or_agrees`]: the last paragraph was saved without its link.
#[test]
fn a_merge_that_moves_and_changes_a_paragraph_saves_the_change() {
    let base = letter().save_bytes(Form::Flat).unwrap();
    let made = |steps: &[Step]| {
        let app = opened(&base);
        for step in steps {
            assert!(take(&app, step));
        }
        opened(&app.save_bytes(Form::Flat).unwrap())
    };
    let mine = made(&[
        Step::Markdown(8, "Text\n\n```\nlet x = 1;\n```\n"),
        Step::Move(9, 3, 0),
        Step::Link((6, 1), (0, 0), Some("https://example.org/?a=1&b=2")),
    ]);
    let app = made(&[Step::BreakPage((0, 0))]);
    let before = now(&app);
    app.merge_changes(&opened(&base), &mine, &|_| Some(crate::Side::Theirs))
        .unwrap();
    let saved = opened(&app.save_bytes(Form::Flat).unwrap());
    same(&now(&saved), &now(&app), "merged and saved").unwrap();
    assert!(app.undo());
    same(&now(&app), &before, "the merge undone").unwrap();
}

/// Two parts of four paragraphs, with a heading between them neither edits.
fn two_parts() -> App {
    let app = App::new();
    for (at, text) in [
        "a0 one", "a1 two", "a2 six", "a3 ten", "between", "b0 red", "b1 blue", "b2 tan",
        "b3 grey", "end",
    ]
    .iter()
    .enumerate()
    {
        app.insert(at, BlockKind::Paragraph, text).unwrap();
    }
    opened(&app.save_bytes(Form::Flat).unwrap())
}

/// An edit of one of the parts, by its paragraph.
#[derive(Clone, Debug)]
enum Apart {
    Type(u16, u16),
    Kind(u16, BlockKind),
    Bold(u16),
    Add(u16, u16),
    Delete(u16),
    PageBreak(u16),
}

fn apart() -> impl Strategy<Value = Apart> {
    let n = || 0u16..4;
    prop_oneof![
        (n(), 0u16..900).prop_map(|(at, word)| Apart::Type(at, word)),
        (n(), kind()).prop_map(|(at, kind)| Apart::Kind(at, kind)),
        n().prop_map(Apart::Bold),
        (n(), 0u16..900).prop_map(|(at, word)| Apart::Add(at, word)),
        n().prop_map(Apart::Delete),
        n().prop_map(Apart::PageBreak),
    ]
}

impl Apart {
    /// Made to the paragraph of `part` whose text starts with its name, if it is still there.
    fn make(&self, app: &App, part: &str) {
        let (Apart::Type(n, _)
        | Apart::Kind(n, _)
        | Apart::Bold(n)
        | Apart::Add(n, _)
        | Apart::Delete(n)
        | Apart::PageBreak(n)) = self;
        let name = format!("{part}{n} ");
        let found = {
            let doc = &app.state.read().unwrap().doc;
            (doc.blocks.iter()).position(|block| block.text().starts_with(&name))
        };
        let Some(at) = found else {
            return;
        };
        let caret = |offset| Caret { block: at, offset };
        let done = match self {
            Apart::Type(_, word) => app.insert_text(caret(name.len()), &format!("{part}{word} ")),
            Apart::Kind(_, kind) => app.set_kind(at, kind.clone()),
            Apart::Bold(_) => {
                let bold = CharStyle {
                    font_weight: Some("bold".to_owned()),
                    ..CharStyle::default()
                };
                app.set_char_style(caret(0), caret(2), &bold).map(|_| ())
            }
            Apart::Add(_, word) => {
                app.insert(at + 1, BlockKind::Paragraph, &format!("{part} new {word}"))
            }
            Apart::Delete(_) => app.delete(at..at + 1).map(|_| ()),
            Apart::PageBreak(_) => app.set_page_break(at, true),
        };
        done.unwrap();
    }
}
