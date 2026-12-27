// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! After every edit of a scripted session, the pages set from the pages before (`typeset_after`,
//! which copies those it finds unchanged) equal the pages set from nothing, and those equal the
//! pages of the document saved and opened again. Over the vendored documents and a long one made
//! here, and over every `.odt` of a LibreOffice checkout when `GRIND_LO_CORPUS` names one.

use grind_print::text::{Options, typeset, typeset_after};
use grind_print::{Fonts, Typesetter};
use grind_text::{App, BlockKind, Caret};
use std::fmt::Write;

/// Set `app` again after each edit, both ways, and say where they differ.
/// Answers how many pages were copied rather than drawn.
fn equivalent(name: &str, app: &App, setter: &Typesetter) -> usize {
    equivalent_in(name, app, setter, &Options::default())
}

/// [`equivalent`], set with `options`.
fn equivalent_in(name: &str, app: &App, setter: &Typesetter, options: &Options) -> usize {
    let mut before = typeset(app, setter, options);
    let mut copied = 0;
    for (number, step) in steps().iter().enumerate() {
        if !(step.edit)(app) {
            continue;
        }
        let incremental = typeset_after(app, setter, options, Some(&before));
        let fresh = typeset(app, setter, options);
        assert_eq!(
            incremental.pages.len(),
            fresh.pages.len(),
            "{name}: page count after edit {number}"
        );
        for (page, (a, b)) in incremental.pages.iter().zip(&fresh.pages).enumerate() {
            assert!(a == b, "{name}: page {} after edit {number}", page + 1);
        }
        assert_eq!(
            incremental.outline, fresh.outline,
            "{name}: outline after edit {number}"
        );
        assert_eq!(
            incremental.structure, fresh.structure,
            "{name}: structure after edit {number}"
        );
        assert_eq!(
            incremental.keys, fresh.keys,
            "{name}: keys after edit {number}"
        );
        // A save that is refused has nothing to compare; that is the refusal working. Nor has a
        // column: what it shows is Markdown, and the save is ODF, which names its styles otherwise.
        if step.saved
            && options.column.is_none()
            && let Ok(bytes) = app.save_bytes(grind_text::Form::Package)
        {
            let again = App::new();
            again.open_bytes("again.odt", &bytes).unwrap();
            let reopened = typeset(&again, setter, options);
            assert_eq!(
                reopened.pages.len(),
                fresh.pages.len(),
                "{name}: page count once saved after edit {number}"
            );
            for (page, (a, b)) in reopened.pages.iter().zip(&fresh.pages).enumerate() {
                assert!(
                    a == b,
                    "{name}: page {} once saved after edit {number}",
                    page + 1
                );
            }
        }
        copied += incremental
            .keys
            .iter()
            .filter(|key| before.keys.contains(key))
            .count();
        before = incremental;
    }
    copied
}

/// One edit, answering whether it applied, and whether what it leaves is saved.
struct Step {
    edit: Box<dyn Fn(&App) -> bool>,
    saved: bool,
}

fn step(edit: impl Fn(&App) -> bool + 'static) -> Step {
    Step {
        edit: Box::new(edit),
        saved: true,
    }
}

/// The edits a person makes, at places spread through the document. An input method's
/// composition is never saved.
fn steps() -> Vec<Step> {
    let at = |block: usize, offset: usize| Caret { block, offset };
    let len = |app: &App, index: usize| grind_text::caret::block_len(app, index);
    vec![
        step(move |app: &App| {
            let middle = app.block_count() / 2;
            app.insert_text(at(middle, len(app, middle) / 2), "word ")
                .is_ok()
        }),
        step(move |app: &App| {
            app.insert_text(at(0, 0), "Opening words, enough to wrap a line further. ")
                .is_ok()
        }),
        step(move |app: &App| {
            let middle = app.block_count() / 2;
            app.split_block(at(middle, len(app, middle) / 3)).is_ok()
        }),
        step(move |app: &App| app.break_page(at(app.block_count() / 3, 0)).is_ok()),
        step(move |app: &App| app.join_block(app.block_count() / 2).is_ok()),
        step(move |app: &App| {
            let last = app.block_count().saturating_sub(2);
            app.set_kind(last, BlockKind::Heading { level: 2 }).is_ok()
        }),
        step(move |app: &App| {
            let end = app.block_count() - 1;
            let to = len(app, end).min(5);
            app.erase(at(end, 0), at(end, to)).is_ok()
        }),
        step(move |app: &App| {
            let middle = app.block_count() / 2;
            app.insert_text(at(middle, 0), "x").is_ok()
        }),
        // A letter typed or taken out, which mostly leaves a paragraph's lines as they were.
        step(move |app: &App| {
            let quarter = app.block_count() / 4;
            app.insert_text(at(quarter, len(app, quarter) / 2), "a")
                .is_ok()
        }),
        step(move |app: &App| {
            let quarter = app.block_count() / 4;
            len(app, quarter) > 0 && app.erase(at(quarter, 0), at(quarter, 1)).is_ok()
        }),
        step(move |app: &App| {
            let late = app.block_count() * 3 / 4;
            app.insert_text(at(late, len(app, late)), " z").is_ok()
        }),
        step(move |app: &App| {
            let item = (0..app.block_count()).find(|&index| {
                app.get_viewport(index..index + 1)
                    .get(index)
                    .is_some_and(|view| matches!(view.kind, BlockKind::ListItem { .. }))
            });
            item.is_some_and(|item| app.insert_text(at(item, 0), "b").is_ok())
        }),
        // Lines added to and taken from a paragraph in the middle.
        step(move |app: &App| {
            let middle = app.block_count() / 2 + 1;
            let words = "Words enough to wrap onto a line or two more than it had. ".repeat(4);
            app.insert_text(at(middle, len(app, middle) / 2), &words)
                .is_ok()
        }),
        step(move |app: &App| {
            let middle = app.block_count() / 2 + 1;
            let to = len(app, middle).min(240);
            to > 0 && app.erase(at(middle, 0), at(middle, to)).is_ok()
        }),
        // Edits at a note's mark, the first note past the middle of the document: a letter typed
        // in its text and words that make it longer, typing before it, splitting its paragraph
        // before it and erasing it.
        step(move |app: &App| {
            mark(app).is_some_and(|mark| {
                app.in_note(mark, |note| note.insert_text(at(0, 0), "x"))
                    .is_ok()
            })
        }),
        step(move |app: &App| {
            mark(app).is_some_and(|mark| {
                let words = "Words enough to take the note onto another line or two. ".repeat(3);
                app.in_note(mark, |note| note.insert_text(at(0, 0), &words))
                    .is_ok()
            })
        }),
        step(move |app: &App| {
            mark(app).is_some_and(|mark| app.insert_text(mark, "Before ").is_ok())
        }),
        step(move |app: &App| {
            mark(app).is_some_and(|mark| {
                mark.offset > 0 && app.split_block(at(mark.block, mark.offset - 1)).is_ok()
            })
        }),
        step(move |app: &App| {
            mark(app).is_some_and(|mark| {
                let end = Caret {
                    offset: mark.offset + 1,
                    ..mark
                };
                app.erase(mark, end).is_ok()
            })
        }),
        // An input method's composition, and the next change taking it out again.
        Step {
            saved: false,
            ..step(move |app: &App| {
                let middle = app.block_count() / 2;
                app.compose(at(middle, 0), "ka", None).is_ok()
            })
        },
        step(move |app: &App| {
            let middle = app.block_count() / 2;
            app.insert_text(at(middle, 0), "か").is_ok()
        }),
    ]
}

/// Where the first note past the middle of the document is cited, or the first at all.
fn mark(app: &App) -> Option<Caret> {
    let notes: Vec<Caret> = app.notes().into_iter().map(|(at, _)| at).collect();
    let middle = app.block_count() / 2;
    notes
        .iter()
        .find(|at| at.block >= middle)
        .or(notes.first())
        .copied()
}

fn setter() -> Typesetter {
    Typesetter::new(Fonts::bundled())
}

#[test]
fn copied_pages_equal_drawn_ones_in_a_long_document() {
    let app = App::new();
    let paragraph =
        "All work and no play makes a dull document, and a dull document makes no play. ";
    let mut at = 0;
    for section in 0..6 {
        app.insert(
            at,
            BlockKind::Heading { level: 1 },
            &format!("Part {section}"),
        )
        .unwrap();
        at += 1;
        for item in 0..4 {
            app.insert(at, BlockKind::bullet(1), &format!("Item {item}"))
                .unwrap();
            at += 1;
        }
        for _ in 0..5 {
            app.insert(at, BlockKind::Paragraph, &paragraph.repeat(6))
                .unwrap();
            at += 1;
        }
    }
    app.insert_table(at, 3, 2, None).unwrap();
    let copied = equivalent("long", &app, &setter());
    assert!(
        copied > 10,
        "only {copied} pages copied: the test proves nothing"
    );
}

/// Footnotes on many pages, so edits at a mark move notes from page to page.
#[test]
fn copied_pages_equal_drawn_ones_with_footnotes() {
    let paragraph = "A statement long enough to take a few lines of the page it is set on, \
                     and then some more words so that it does";
    let mut body = String::new();
    for n in 0..40 {
        let _ = write!(
            body,
            r#"<text:p>{paragraph}<text:note text:id="ftn{n}" text:note-class="footnote"><text:note-citation>{}</text:note-citation><text:note-body><text:p>Note {n}, which says where the statement comes from.</text:p></text:note-body></text:note> and ends.</text:p>"#,
            n + 1
        );
    }
    let doc = format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:mimetype="application/vnd.oasis.opendocument.text" office:version="1.4"><office:body><office:text>{body}</office:text></office:body></office:document>"#
    );
    let app = App::new();
    app.open_bytes("footnotes.fodt", doc.as_bytes()).unwrap();
    assert_eq!(app.notes().len(), 40);
    let copied = equivalent("footnotes", &app, &setter());
    assert!(
        copied > 5,
        "only {copied} pages copied: the test proves nothing"
    );
}

/// A Markdown document has no pages; its column is cut into bands, and those are copied too.
#[test]
fn copied_bands_equal_drawn_ones_in_a_column() {
    let setter = setter();
    for measure in [482.0, 200.0] {
        let app = App::new();
        let guide = concat!(env!("CARGO_MANIFEST_DIR"), "/../doc/user-guide.md");
        app.open_file(std::path::Path::new(guide)).unwrap();
        let options = Options {
            column: Some(measure),
            ..Options::default()
        };
        let copied = equivalent_in("column", &app, &setter, &options);
        assert!(
            copied > 100,
            "only {copied} bands copied: the test proves nothing"
        );
    }
}

/// A cell that goes on over the page's end, edited on the page after.
#[test]
fn copied_pages_equal_drawn_ones_in_a_cell_over_two_pages() {
    let paragraph = "A paragraph in a cell, with words enough to take a line. ";
    let app = App::new();
    app.insert_table(0, 1, 1, None).unwrap();
    app.insert_text(
        Caret {
            block: 0,
            offset: 0,
        },
        paragraph,
    )
    .unwrap();
    for block in 0..90 {
        let end = grind_text::caret::block_len(&app, block);
        app.split_block(Caret { block, offset: end }).unwrap();
        app.insert_text(
            Caret {
                block: block + 1,
                offset: 0,
            },
            paragraph,
        )
        .unwrap();
    }
    let copied = equivalent("cell", &app, &setter());
    assert!(
        copied > 5,
        "only {copied} pages copied: the test proves nothing"
    );
}

#[test]
fn copied_pages_equal_drawn_ones_in_the_vendored_documents() {
    let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../text/tests/data");
    let setter = setter();
    for entry in std::fs::read_dir(&dir).unwrap() {
        let path = entry.unwrap().path();
        let app = App::new();
        if app.open_file(&path).is_err() {
            continue;
        }
        equivalent(&path.display().to_string(), &app, &setter);
    }
}

#[test]
fn copied_pages_equal_drawn_ones_in_the_libreoffice_corpus() {
    let Some(root) = std::env::var_os("GRIND_LO_CORPUS") else {
        eprintln!("GRIND_LO_CORPUS not set: skipping the corpus");
        return;
    };
    let setter = setter();
    let (mut seen, mut copied) = (0, 0);
    let mut stack = vec![std::path::PathBuf::from(root)];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
            } else if path.extension().is_some_and(|ext| ext == "odt") {
                let app = App::new();
                if app.open_file(&path).is_ok() && app.block_count() > 0 {
                    copied += equivalent(&path.display().to_string(), &app, &setter);
                    seen += 1;
                }
            }
        }
    }
    eprintln!("{seen} documents, {copied} pages copied");
}
