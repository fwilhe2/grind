// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! Two versions of a text document merged (`App::merge_changes`), over the documents vendored
//! here and over small ones: one side's change arrives, both sides' differing ones are asked
//! about, and what a merge cannot carry is a clash rather than gone.

use std::path::{Path, PathBuf};

use grind_text::{App, BlockKind, Caret, CharStyle, Clash, Form, Outcome, Side, commonmark};

/// The documents of `tests/data`, the guide, and the generated ones of `examples/`, flat and not.
fn documents() -> Vec<PathBuf> {
    let here = Path::new(env!("CARGO_MANIFEST_DIR"));
    let mut files: Vec<PathBuf> = ["tests/data", "../examples", "../doc"]
        .iter()
        .flat_map(|dir| std::fs::read_dir(here.join(dir)).unwrap())
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.extension()
                .is_some_and(|ext| ext == "fodt" || ext == "odt")
        })
        .collect();
    files.sort();
    assert!(files.len() >= 6, "{files:?}");
    files
}

fn open(bytes: &[u8]) -> App {
    let app = App::new();
    app.open_bytes("letter", bytes).unwrap();
    app
}

fn form(bytes: &[u8]) -> Form {
    if bytes.starts_with(b"PK") {
        Form::Package
    } else {
        Form::Flat
    }
}

fn edited(bytes: &[u8], edit: impl Fn(&App)) -> Vec<u8> {
    let app = open(bytes);
    edit(&app);
    app.save_bytes(form(bytes)).unwrap()
}

fn merge(base: &[u8], mine: &[u8], theirs: &[u8], prefer: Option<Side>) -> (Outcome, Vec<u8>) {
    let app = open(theirs);
    let settle = |_: &Clash| prefer;
    let outcome = app
        .merge_changes(&open(base), &open(mine), &settle)
        .unwrap();
    (outcome, app.save_bytes(form(theirs)).unwrap())
}

fn texts(bytes: &[u8]) -> Vec<String> {
    let app = open(bytes);
    let view = app.get_viewport(0..app.block_count());
    view.iter().map(|block| block.text.clone()).collect()
}

fn small() -> Vec<u8> {
    let app = App::new();
    let text = "# Plan\n\nBuy *bread* and milk.\n\n- one\n- two\n\nThe **end** of it.\n\n\
                | a | b |\n|---|---|\n| 1 | 2 |\n\nAfter the table.\n";
    app.import_markdown(0, text, &commonmark::nowhere).unwrap();
    let last = app.block_count() - 1;
    if texts(&app.save_bytes(Form::Flat).unwrap())[last].is_empty() {
        app.delete(last..last + 1).unwrap();
    }
    app.save_bytes(Form::Flat).unwrap()
}

fn at(app: &App, text: &str) -> usize {
    let view = app.get_viewport(0..app.block_count());
    let found = view.iter().position(|block| block.text == text);
    found.unwrap_or_else(|| panic!("no block says {text}"))
}

/// Puts `with` at the end of the block that says `text`.
fn append(app: &App, text: &str, with: &str) {
    let block = at(app, text);
    let offset = text.chars().count();
    app.insert_text(Caret { block, offset }, with).unwrap();
}

#[test]
fn without_changes_of_mine_theirs_stays_byte_for_byte() {
    for path in documents() {
        let base = std::fs::read(&path).unwrap();
        let name = path.display();
        let theirs = edited(&base, |app| {
            app.insert(0, BlockKind::Paragraph, "theirs").unwrap_or(());
        });
        for theirs in [&base, &theirs] {
            let as_it_was = open(theirs).save_bytes(form(theirs)).unwrap();
            let (outcome, merged) = merge(&base, &base, theirs, None);
            assert!(outcome.settled && !outcome.changed, "{name}: {outcome:?}");
            assert!(merged == as_it_was, "{name}");
        }
        let (outcome, _) = merge(&base, &theirs, &theirs, None);
        assert!(outcome.settled && !outcome.changed, "{name}: {outcome:?}");
    }
}

#[test]
fn both_sides_paragraphs_arrive_in_every_document() {
    for path in documents() {
        let base = std::fs::read(&path).unwrap();
        let mine = edited(&base, |app| {
            app.insert(0, BlockKind::Paragraph, "mine is first")
                .unwrap();
        });
        let theirs = edited(&base, |app| {
            let end = app.block_count();
            app.insert(end, BlockKind::Paragraph, "theirs is last")
                .unwrap();
        });
        for (a, b) in [(&mine, &theirs), (&theirs, &mine)] {
            let (outcome, merged) = merge(&base, a, b, None);
            assert_eq!(outcome.clashes, [], "{}", path.display());
            let texts = texts(&merged);
            assert_eq!(
                texts.first().unwrap(),
                "mine is first",
                "{}",
                path.display()
            );
            assert_eq!(
                texts.last().unwrap(),
                "theirs is last",
                "{}",
                path.display()
            );
        }
    }
}

type Edit = (&'static str, fn(&App));

const APART: &[Edit] = &[
    ("typed", |app| append(app, "Buy bread and milk.", " Now.")),
    ("bold", |app| {
        let block = at(app, "Buy bread and milk.");
        let bold = CharStyle {
            font_weight: Some("bold".into()),
            ..CharStyle::default()
        };
        app.set_char_style(
            Caret { block, offset: 0 },
            Caret { block, offset: 3 },
            &bold,
        )
        .unwrap();
    }),
    ("heading", |app| {
        app.set_kind(at(app, "one"), BlockKind::Heading { level: 2 })
            .unwrap();
    }),
    ("taken out", |app| {
        let gone = at(app, "two");
        app.delete(gone..gone + 1).unwrap();
    }),
    ("put in", |app| {
        app.insert(1, BlockKind::Paragraph, "New here.").unwrap();
    }),
    ("moved", |app| {
        let from = at(app, "Buy bread and milk.");
        app.move_blocks(from..from + 1, app.block_count()).unwrap();
    }),
    ("cell", |app| append(app, "1", "0")),
    ("page break", |app| {
        app.set_page_break(at(app, "Buy bread and milk."), true)
            .unwrap();
    }),
    ("table row", |app| {
        let cell = at(app, "1");
        app.insert_table_lines(grind_text::table_look::Axis::Rows, cell, cell, true)
            .unwrap();
    }),
];

#[test]
fn an_edit_and_one_elsewhere_are_both_made() {
    let base = small();
    let end = |app: &App| append(app, "The end of it.", " Really.");
    let theirs = edited(&base, end);
    for (what, edit) in APART {
        let mine = edited(&base, edit);
        let both = edited(&mine, end);
        for (a, b) in [(&mine, &theirs), (&theirs, &mine)] {
            let (outcome, merged) = merge(&base, a, b, None);
            assert_eq!(outcome.clashes, [], "{what}");
            let left = open(&merged).diff(&open(&both));
            assert!(left.is_empty(), "{what}: {left:?}");
        }
    }
}

#[test]
fn one_block_changed_twice_is_asked_about() {
    let base = small();
    let mine = edited(&base, |app| {
        append(app, "Buy bread and milk.", " Today.");
        append(app, "one", " and a half");
    });
    let theirs = edited(&base, |app| {
        append(app, "Buy bread and milk.", " Tomorrow.");
    });
    let (outcome, merged) = merge(&base, &mine, &theirs, None);
    assert!(!outcome.settled && !outcome.changed);
    assert_eq!(merged, theirs, "nothing changes while a clash is open");
    let [clash] = &outcome.clashes[..] else {
        panic!("{:?}", outcome.clashes)
    };
    assert_eq!((&*clash.at, &*clash.what), ("p2", "text"));
    assert_eq!(clash.mine, ["Buy bread and milk. Today."]);
    assert_eq!(clash.theirs, ["Buy bread and milk. Tomorrow."]);
    for (side, wanted) in [
        (Side::Mine, &clash.mine[0]),
        (Side::Theirs, &clash.theirs[0]),
    ] {
        let (outcome, merged) = merge(&base, &mine, &theirs, Some(side));
        assert!(outcome.settled && outcome.changed);
        let texts = texts(&merged);
        assert_eq!(&texts[1], wanted);
        assert_eq!(texts[2], "one and a half", "the rest is merged either way");
    }
}

#[test]
fn a_block_changed_here_and_taken_out_there_is_asked_about() {
    let base = small();
    let gone = edited(&base, |app| {
        let gone = at(app, "The end of it.");
        app.delete(gone..gone + 1).unwrap();
    });
    let changed = edited(&base, |app| append(app, "The end of it.", " Not yet."));
    for (mine, theirs, keeps) in [
        (&gone, &changed, Side::Theirs),
        (&changed, &gone, Side::Mine),
    ] {
        assert_eq!(merge(&base, mine, theirs, None).0.clashes.len(), 1);
        for side in [Side::Mine, Side::Theirs] {
            let (_, merged) = merge(&base, mine, theirs, Some(side));
            let kept = texts(&merged).contains(&"The end of it. Not yet.".to_owned());
            assert_eq!(kept, side == keeps);
        }
    }
}

#[test]
fn what_both_add_in_one_place_is_all_kept() {
    let base = small();
    let add = |text: &'static str| {
        edited(&base, |app| {
            let end = app.block_count();
            app.insert(end, BlockKind::Paragraph, text).unwrap();
        })
    };
    let (mine, theirs) = (add("From me."), add("From them."));
    let (outcome, one) = merge(&base, &mine, &theirs, None);
    assert_eq!(outcome.clashes, []);
    let (_, other) = merge(&base, &theirs, &mine, None);
    assert_eq!(texts(&one), texts(&other));
    let texts = texts(&one);
    assert!(texts.contains(&"From me.".to_owned()) && texts.contains(&"From them.".to_owned()));
}

#[test]
fn what_the_model_does_not_hold_is_a_clash_and_not_lost() {
    let base = small();
    let text = String::from_utf8(base.clone()).unwrap();
    let spaced = |name: &str| {
        // A paragraph set to the right, which only its automatic style says.
        let style = format!(
            "<office:automatic-styles><style:style style:name=\"{name}\" style:family=\"paragraph\">\
             <style:paragraph-properties fo:text-align=\"end\"/></style:style>"
        );
        let text = if text.contains("<office:automatic-styles>") {
            text.replacen("<office:automatic-styles>", &style, 1)
        } else {
            text.replacen(
                "<office:body>",
                &format!("{style}</office:automatic-styles><office:body>"),
                1,
            )
        };
        let from = text
            .find("After the table.")
            .expect("the paragraph is there");
        let tag = text[..from].rfind("<text:p").expect("in a paragraph");
        let end = tag + text[tag..].find('>').expect("its tag ends");
        format!(
            "{}<text:p text:style-name=\"{name}\"{}",
            &text[..tag],
            &text[end..]
        )
        .into_bytes()
    };
    let mine = spaced("Aligned");
    let theirs = edited(&base, |app| append(app, "The end of it.", " Really."));
    let (outcome, merged) = merge(&base, &mine, &theirs, None);
    assert!(!outcome.settled);
    assert_eq!(merged, theirs);
    let said = outcome.clashes[0].mine.join("\n");
    assert!(
        said.contains("After the table.") || said.contains("fo:text-align"),
        "{said}"
    );

    let (outcome, merged) = merge(&base, &mine, &theirs, Some(Side::Mine));
    assert!(outcome.settled);
    assert!(
        String::from_utf8(merged.clone())
            .unwrap()
            .contains("fo:text-align=\"end\"")
    );
    assert!(
        texts(&merged).contains(&"The end of it. Really.".to_owned()),
        "theirs is merged in"
    );

    // The other way round it is in the file saved over, where it stays; and one both have,
    // under two names, is no change.
    for theirs_too in [&theirs, &spaced("Other")] {
        let (outcome, merged) = merge(&base, theirs_too, &mine, None);
        assert_eq!(outcome.clashes, []);
        assert!(
            String::from_utf8(merged)
                .unwrap()
                .contains("fo:text-align=\"end\"")
        );
    }
}

#[test]
fn a_merge_is_one_undo_step() {
    let base = small();
    let mine = edited(&base, |app| {
        append(app, "one", "!");
        append(app, "two", "!");
    });
    let app = open(&base);
    append(&app, "The end of it.", " Really.");
    let before = app.save_bytes(Form::Flat).unwrap();
    app.merge_changes(&open(&base), &open(&mine), &|_| None)
        .unwrap();
    assert_ne!(app.save_bytes(Form::Flat).unwrap(), before);
    assert!(app.undo());
    assert_eq!(texts(&app.save_bytes(Form::Flat).unwrap()), texts(&before));
}
