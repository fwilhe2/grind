// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! A Markdown file is a document of its own (`doc/markdown.md`): it opens as itself, saves as
//! Markdown, and a save changes only the bytes of what was edited.

mod common;

use std::path::Path;

use grind_text::commonmark::{Pictures, nowhere};
use grind_text::{App, BlockKind, Caret, CharStyle, Error, Form};

use common::{SAMPLE, markdown_files};

fn open(markdown: &str) -> App {
    let app = App::new();
    app.open_markdown("notes.md", markdown.as_bytes(), &nowhere)
        .unwrap();
    assert!(app.is_markdown());
    app
}

fn saved(app: &App) -> String {
    app.save_markdown(&Pictures::Inline).unwrap().markdown
}

#[test]
fn every_markdown_file_in_the_repository_saves_byte_for_byte() {
    let files = markdown_files();
    assert!(files.len() > 20, "found only {}", files.len());
    for path in files {
        let bytes = std::fs::read(&path).unwrap();
        let app = App::new();
        app.open_file(&path).unwrap();
        let written = app.save_markdown(&Pictures::Inline).unwrap();
        assert!(
            written.markdown.as_bytes() == bytes.as_slice(),
            "{} changed on a save with no edit",
            path.display()
        );
        assert!(written.pictures.is_empty(), "{}", path.display());
    }
}

/// Lines of `before` and `after` that differ, as the range of `before`'s lines replaced.
fn changed_lines(before: &str, after: &str) -> std::ops::Range<usize> {
    let a: Vec<&str> = before.lines().collect();
    let b: Vec<&str> = after.lines().collect();
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a
        .iter()
        .rev()
        .zip(b.iter().rev())
        .take_while(|(x, y)| x == y)
        .count()
        .min(a.len().min(b.len()) - head);
    head..a.len() - tail
}

#[test]
fn editing_one_block_changes_only_its_lines_in_every_file() {
    for path in markdown_files() {
        let before = std::fs::read_to_string(&path).unwrap();
        let app = App::new();
        app.open_file(&path).unwrap();
        let view = app.get_viewport(0..app.block_count());
        // The middle paragraph with words in it, typed at the end of. Not one holding a picture:
        // read back from bytes alone, it has no folder to find the picture in.
        let paragraphs: Vec<usize> = (0..view.len())
            .filter(|&i| {
                let b = view.get(i).unwrap();
                b.kind == grind_text::BlockKind::Paragraph
                    && b.style.is_none()
                    && b.cell.is_none()
                    && b.text.contains(' ')
                    && !b.text.contains('\u{fffc}')
            })
            .collect();
        let Some(&index) = paragraphs.get(paragraphs.len() / 2) else {
            continue;
        };
        let end = view.get(index).unwrap().text.chars().count();
        app.insert_text(
            Caret {
                block: index,
                offset: end,
            },
            " edited",
        )
        .unwrap();
        let after = saved(&app);
        assert!(after.contains("edited"), "{}", path.display());
        let lines = changed_lines(&before, &after);
        let replaced = before.lines().collect::<Vec<_>>()[lines.clone()].join("\n");
        let text = view.get(index).unwrap().text.clone();
        // Only the paragraph's lines change, the one at its end among them; a rewrapped paragraph
        // may change its others.
        let made = after.lines().collect::<Vec<_>>()
            [lines.start..after.lines().count() - (before.lines().count() - lines.end)]
            .join("\n");
        assert!(
            made.contains("edited") && lines.len() <= text.len() / 20 + 3,
            "{}: lines {lines:?} changed for an edit to one paragraph:\n{replaced}",
            path.display()
        );
        // And what was written reads back as the edit.
        let again = open(&after);
        let view = again.get_viewport(0..again.block_count());
        let want = format!("{text} edited");
        assert!(
            view.iter().any(|b| b.text == want),
            "{}: {want:?} does not read back",
            path.display()
        );
    }
}

#[test]
fn a_file_of_everything_saves_as_itself() {
    assert_eq!(saved(&open(SAMPLE)), SAMPLE);
}

/// Edit the block whose text starts with `start`, then save.
fn edit(source: &str, start: &str, typed: &str) -> String {
    let app = open(source);
    let view = app.get_viewport(0..app.block_count());
    let index = (0..view.len())
        .find(|&i| view.get(i).unwrap().text.starts_with(start))
        .unwrap_or_else(|| panic!("no block starts {start}"));
    let end = view.get(index).unwrap().text.chars().count();
    app.insert_text(
        Caret {
            block: index,
            offset: end,
        },
        typed,
    )
    .unwrap();
    saved(&app)
}

fn only_change(before: &str, after: &str, from: &str, to: &str) {
    assert_eq!(after, before.replacen(from, to, 1), "\n{after}");
}

#[test]
fn an_edit_keeps_the_files_own_spelling() {
    // Emphasis, a reference link and an autolink, and the raw HTML beside them.
    let after = edit(SAMPLE, "Some words", " More.");
    only_change(
        SAMPLE,
        &after,
        "<https://example.org>.\n<b>Raw</b> HTML stays.",
        // Wrapped at the file's own width, its longest wrapped line.
        "<https://example.org>. <b>Raw</b>\nHTML stays. More.",
    );
    // A bullet as the file spells it.
    only_change(SAMPLE, &edit(SAMPLE, "two", "!"), "* two\n", "* two!\n");
    // A number as the file wrote it.
    only_change(SAMPLE, &edit(SAMPLE, "four", "!"), "4. four", "4. four!");
    // A task's box.
    only_change(
        SAMPLE,
        &edit(SAMPLE, "[ ] a task", "!"),
        "a task",
        "a task!",
    );
    // A quote stays a quote.
    only_change(
        SAMPLE,
        &edit(SAMPLE, "quoted", "!"),
        "> quoted\n> words",
        "> quoted words!",
    );
    // A fence keeps its language; a table its alignment.
    only_change(
        SAMPLE,
        &edit(SAMPLE, "fn main", " // x"),
        "fn main() {}",
        "fn main() {} // x",
    );
    only_change(
        SAMPLE,
        &edit(SAMPLE, "1", "0"),
        "| left | right |\n|:-----|------:|\n| 1    | 2     |",
        "| left | right |\n|:-----|------:|\n| 10 | 2 |",
    );
    // Raw HTML is its text.
    only_change(
        SAMPLE,
        &edit(SAMPLE, "  <img", " "),
        "width=\"80\">\n",
        "width=\"80\"> \n",
    );
}

#[test]
fn a_new_paragraph_takes_its_place_with_blank_lines_and_the_files_wrapping() {
    let source = "# T\n\nFirst paragraph is wrapped at a narrow width\nso that it takes two lines.\n\nLast.\n";
    let app = open(source);
    app.split_block(Caret {
        block: 2,
        offset: 0,
    })
    .unwrap();
    app.insert_text(
        Caret {
            block: 2,
            offset: 0,
        },
        "A new paragraph long enough to need wrapping when it is written out.",
    )
    .unwrap();
    assert_eq!(
        saved(&app),
        "# T\n\nFirst paragraph is wrapped at a narrow width\nso that it takes two lines.\n\n\
         A new paragraph long enough to need wrapping\nwhen it is written out.\n\nLast.\n"
    );
}

#[test]
fn a_new_list_item_continues_the_list_as_spelled() {
    let source = "Steps:\n\n1. one\n2. two\n\nEnd.\n";
    let app = open(source);
    let at = app.enter(Caret {
        block: 2,
        offset: 3,
    });
    app.insert_text(at.unwrap(), "three").unwrap();
    assert_eq!(saved(&app), "Steps:\n\n1. one\n2. two\n3. three\n\nEnd.\n");
}

/// Switching a list rewrites its markers, and moves what is nested in it to where a marker of the
/// new width puts it.
#[test]
fn switching_a_list_respells_its_markers_and_keeps_the_nesting() {
    let source = "- one\n  - inner\n- two\n\nEnd.\n";
    let app = open(source);
    app.set_list(0..1, true).unwrap();
    assert_eq!(saved(&app), "1. one\n   - inner\n2. two\n\nEnd.\n");
    app.set_list(2..3, false).unwrap();
    assert_eq!(saved(&app), source);
}

/// An item indented further than its list keeps its marker and its place when it is edited.
#[test]
fn an_indented_item_keeps_its_marker() {
    let app = open("1. one\n\n   text\n\n  2. two\n");
    let at = Caret {
        block: 2,
        offset: 3,
    };
    app.insert_text(at, "!").unwrap();
    assert_eq!(saved(&app), "1. one\n\n   text\n\n  2. two!\n");
}

/// An ordered list comes into an ODF document as one, its start number with it, and goes out as
/// one again: numbered as shown, whatever the document's own labels look like.
#[test]
fn an_ordered_list_comes_in_numbered_and_goes_out_numbered() {
    let app = App::new();
    let markdown = "3. three\n4. four\n   - dot\n   1. inner\n\nText\n\n1. one\n";
    app.import_markdown(0, markdown, &nowhere).unwrap();
    let marks = |app: &App| -> Vec<String> {
        app.get_viewport(0..6)
            .iter()
            .map(|b| b.mark().unwrap_or("").to_owned())
            .collect()
    };
    let want = ["3.", "4.", "\u{25e6}", "1.", "", "1."];
    assert_eq!(marks(&app), want);
    let bytes = app.save_bytes(grind_text::Form::Flat).unwrap();
    let back = App::new();
    back.open_bytes("a.fodt", &bytes).unwrap();
    assert_eq!(marks(&back), want);
    let exported = back.export_markdown(0..6, &Pictures::Inline).unwrap();
    assert_eq!(exported.markdown, markdown);
}

#[test]
fn formatting_markdown_cannot_say_is_refused_not_dropped() {
    let app = open("Some words.\n");
    let all = (
        Caret {
            block: 0,
            offset: 0,
        },
        Caret {
            block: 0,
            offset: 4,
        },
    );
    let mut underline = CharStyle::default();
    underline.set_underlined(true);
    assert!(matches!(
        app.set_char_style(all.0, all.1, &underline),
        Err(Error::Unsayable { what, .. }) if what == "underline"
    ));
    let mut bold = CharStyle::default();
    bold.set_bold(true);
    app.set_char_style(all.0, all.1, &bold).unwrap();
    assert_eq!(saved(&app), "**Some** words.\n");
    assert!(app.break_page(all.0).is_err());
    assert!(app.set_style(0..1, Some("Title".to_owned())).is_err());
    // An ODF document takes all of it.
    let odf = App::new();
    odf.open_bytes("a.fodt", &odf.save_bytes(grind_text::Form::Flat).unwrap())
        .unwrap();
    assert!(!odf.is_markdown());
}

#[test]
fn typed_underscores_are_strong_in_a_markdown_document() {
    let app = open("x\n");
    let typed = app
        .type_markdown(
            Caret {
                block: 0,
                offset: 1,
            },
            " __bold__",
            None,
        )
        .unwrap();
    let _ = typed;
    assert_eq!(saved(&app), "x **bold**\n");
}

#[test]
fn a_markdown_file_saved_by_name_is_markdown_and_as_odf_is_odf() {
    let dir = std::env::temp_dir().join(format!("grind-markdown-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let md = dir.join("notes.md");
    std::fs::write(&md, SAMPLE).unwrap();
    let app = App::new();
    app.open_file(&md).unwrap();
    app.save_file(&md, grind_text::Form::Flat).unwrap();
    assert_eq!(std::fs::read_to_string(&md).unwrap(), SAMPLE);
    let odf = dir.join("notes.fodt");
    app.save_file(&odf, grind_text::Form::Flat).unwrap();
    let back = App::new();
    back.open_file(&odf).unwrap();
    assert!(!back.is_markdown());
    assert_eq!(back.block_count(), app.block_count());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// A new document is saved with no `styles.xml`; a file's own styles get `Preformatted Text` at
/// the end of the ones it has; and a file binding the style namespace to another prefix is
/// refused rather than given a prefix it does not declare.
#[test]
fn preformatted_text_goes_into_the_files_own_styles() {
    use grind_text::Form;
    let package = App::new().save_bytes(Form::Package).unwrap();
    assert!(grind_core::odf::package::part(&package, "styles.xml").is_none());

    let file = |style_prefix: &str| {
        format!(
            r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:{style_prefix}="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" office:version="1.3" office:mimetype="application/vnd.oasis.opendocument.text">
<office:styles><{style_prefix}:style {style_prefix}:name="Body" {style_prefix}:family="paragraph"/></office:styles>
<office:body><office:text><text:p>let x = 1;</text:p></office:text></office:body></office:document>"#
        )
    };
    let preformatted = |xml: &str| {
        let app = App::new();
        app.open_bytes("code.fodt", xml.as_bytes()).unwrap();
        app.set_style(0..1, Some("Preformatted_20_Text".to_owned()))
            .unwrap();
        app.save_bytes(Form::Flat)
            .map(|bytes| String::from_utf8(bytes).unwrap())
    };
    let saved = preformatted(&file("style")).unwrap();
    let declared = saved
        .find("style:name=\"Preformatted_20_Text\"")
        .expect("declared");
    let body = saved.find("style:name=\"Body\"").unwrap();
    let end = saved.find("</office:styles>").unwrap();
    assert!(body < declared && declared < end, "{saved}");

    let refused = preformatted(&file("s")).unwrap_err().to_string();
    assert!(refused.contains("other prefixes"), "{refused}");
}

/// A fenced block brought into an ODF document wears `Preformatted Text`, which LibreOffice does
/// not supply when the file leaves it undeclared (`doc/odt-format.md` §5c fact 95): saving
/// declares it once, in either form, and a second save does not declare it again.
#[test]
fn a_fenced_block_saved_as_odf_declares_its_style() {
    use grind_text::Form;
    let app = App::new();
    app.import_markdown(0, "Text\n\n```\nlet x = 1;\n```\n", &nowhere)
        .unwrap();
    let declared = |xml: &str| xml.matches("style:name=\"Preformatted_20_Text\"").count();
    let flat = String::from_utf8(app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(declared(&flat), 1, "{flat}");
    assert!(flat.contains("fo:font-family=\"monospace\""), "{flat}");
    let back = App::new();
    back.open_bytes("a.fodt", flat.as_bytes()).unwrap();
    assert_eq!(
        back.get_viewport(1..2)
            .iter()
            .next()
            .unwrap()
            .style
            .as_deref(),
        Some("Preformatted_20_Text")
    );
    back.insert_text(
        Caret {
            block: 0,
            offset: 0,
        },
        "More ",
    )
    .unwrap();
    let again = String::from_utf8(back.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(declared(&again), 1, "{again}");

    let package = app.save_bytes(Form::Package).unwrap();
    let styles = grind_core::odf::package::part(&package, "styles.xml").expect("styles.xml");
    assert_eq!(declared(&String::from_utf8(styles).unwrap()), 1);
}

/// A new item in a Markdown file takes its marker from the item before it at its depth when that
/// one is of its kind (`3)` after `2)`), and starts a list of its own otherwise.
#[test]
fn a_new_item_takes_its_siblings_marker_or_starts_its_own_list() {
    let app = open("1) one\n2) two\n");
    let at = app.enter(Caret {
        block: 1,
        offset: 3,
    });
    app.insert_text(at.unwrap(), "three").unwrap();
    assert_eq!(saved(&app), "1) one\n2) two\n3) three\n");
    let inserted = |source: &str, at: usize, kind: BlockKind| {
        let app = open(source);
        app.insert(at, kind, "new").unwrap();
        saved(&app)
    };
    assert_eq!(
        inserted("1. one\n2. two\n\nEnd.\n", 2, BlockKind::bullet(1)),
        "1. one\n2. two\n- new\n\nEnd.\n"
    );
    assert_eq!(
        inserted("- a\n  1. b\n", 2, BlockKind::number(2)),
        "- a\n  1. b\n  2. new\n"
    );
    assert_eq!(
        inserted("- a\n  1. b\n", 2, BlockKind::bullet(2)),
        "- a\n  1. b\n  - new\n"
    );
    assert_eq!(
        inserted("1. a\n   - b\n", 2, BlockKind::number(1)),
        "1. a\n   - b\n2. new\n"
    );
}

/// Exported, an item is numbered on from the item before it at its depth when that is of its
/// kind, starts at `1.` or a bullet otherwise, and a list that starts again is one again.
#[test]
fn an_exported_item_numbers_on_from_its_sibling() {
    let exported = |markdown: &str, edit: &dyn Fn(&App)| {
        let app = App::new();
        app.import_markdown(0, markdown, &nowhere).unwrap();
        edit(&app);
        app.export_markdown(0..app.block_count(), &Pictures::Inline)
            .unwrap()
            .markdown
    };
    let insert = |at: usize, kind: BlockKind| {
        move |app: &App| {
            app.insert(at, kind.clone(), "c").unwrap();
        }
    };
    assert_eq!(
        exported("* a\n* b\n", &|app| {
            app.set_list(0..1, true).unwrap();
        }),
        "1. a\n2. b\n"
    );
    assert_eq!(
        exported("3) a\n4) b\n", &insert(2, BlockKind::number(1))),
        "3. a\n4. b\n5. c\n"
    );
    assert_eq!(
        exported("1) a\n   1) b\n", &insert(2, BlockKind::number(2))),
        "1. a\n   1. b\n   2. c\n"
    );
    assert_eq!(
        exported("* a\n* b\n", &insert(2, BlockKind::number(1))),
        "- a\n- b\n1. c\n"
    );
    assert_eq!(exported("", &insert(0, BlockKind::number(1))), "1. c\n");

    let app = App::new();
    app.import_markdown(0, "1. a\n2. b\n\n1) c\n", &nowhere)
        .unwrap();
    let marks: Vec<Option<String>> = app
        .get_viewport(0..3)
        .iter()
        .map(|b| b.mark().map(str::to_owned))
        .collect();
    let some = |mark: &str| Some(mark.to_owned());
    assert_eq!(
        marks,
        [some("1."), some("2."), some("1.")],
        "a list that starts again"
    );
}

/// An item inserted into a saved list stands where the siblings it continues stand, and under a
/// numbered parent at its text; one exported keeps to its own kind of list.
#[test]
fn an_inserted_item_stands_where_its_list_stands() {
    let inserted = |source: &str, at: usize, kind: BlockKind| {
        let app = open(source);
        app.insert(at, kind, "new").unwrap();
        saved(&app)
    };
    assert_eq!(
        inserted("  - a\n  - b\n", 1, BlockKind::bullet(1)),
        "  - a\n  - new\n  - b\n"
    );
    // A numbered item among bullets starts a list of its own, at the margin.
    assert_eq!(
        inserted("  - a\n  - b\n", 1, BlockKind::number(1)),
        "  - a\n1. new\n  - b\n"
    );
    assert_eq!(
        inserted("- a\n    - b\n", 2, BlockKind::bullet(2)),
        "- a\n    - b\n    - new\n"
    );
    assert_eq!(
        inserted("1. a\n2. b\n", 1, BlockKind::bullet(2)),
        "1. a\n   - new\n2. b\n"
    );
    let app = open("- a\n- b\n");
    app.insert(0, BlockKind::number(1), "new").unwrap();
    let exported = app
        .export_markdown(0..app.block_count(), &Pictures::Inline)
        .unwrap()
        .markdown;
    assert_eq!(exported, "1. new\n- a\n- b\n");
}

/// Inside a block quote, an inserted item or paragraph stays in the quote, an item under its
/// parent's text.
#[test]
fn an_item_inserted_in_a_quote_stays_in_it() {
    let inserted = |source: &str, at: usize, kind: BlockKind| {
        let app = open(source);
        app.insert(at, kind, "new").unwrap();
        saved(&app)
    };
    assert_eq!(
        inserted("> - a\n", 1, BlockKind::bullet(2)),
        "> - a\n>   - new\n"
    );
    assert_eq!(
        inserted("> - a\n", 1, BlockKind::bullet(1)),
        "> - a\n> - new\n"
    );
    assert_eq!(
        inserted("> - a\n", 1, BlockKind::number(1)),
        "> - a\n> 1. new\n"
    );
    assert_eq!(
        inserted("> 1. a\n", 1, BlockKind::bullet(2)),
        "> 1. a\n>    - new\n"
    );
    assert_eq!(
        inserted("> - a\n> - b\n", 1, BlockKind::bullet(3)),
        "> - a\n>     - new\n> - b\n"
    );
    assert_eq!(
        inserted("> - a\n\nEnd.\n", 1, BlockKind::Paragraph),
        "> - a\n\n> new\n\nEnd.\n"
    );
}

/// Inline HTML is kept as its source, set in monospace so it reads as source.
#[test]
fn inline_html_is_a_monospace_run_of_its_source() {
    let doc = grind_text::open_bytes("x.md", b"a <kbd>x</kbd> b\n").unwrap();
    let source: Vec<_> = doc.blocks[0]
        .runs
        .iter()
        .filter_map(|run| match run {
            grind_text::Run::Text {
                text, style, props, ..
            } if style.as_deref() == Some(grind_text::markdown::SOURCE) => {
                Some((text.as_str(), props.font_family.as_deref()))
            }
            _ => None,
        })
        .collect();
    assert_eq!(
        source,
        [("<kbd>", Some("monospace")), ("</kbd>", Some("monospace"))]
    );
}

#[test]
fn a_paragraph_inserted_after_an_item_continues_or_leaves_its_list() {
    let inserted = |source: &str, at: usize| {
        let app = open(source);
        app.insert(at, BlockKind::Paragraph, "new").unwrap();
        saved(&app)
    };
    assert_eq!(inserted("- a\n\n  more\n", 2), "- a\n\n  more\n\n  new\n");
    assert_eq!(inserted("- a\n  - b\n", 2), "- a\n  - b\n\nnew\n");
    assert_eq!(
        inserted("> - a\n>\n>   more\n", 2),
        "> - a\n>\n>   more\n\n>   new\n"
    );
}

#[test]
fn an_item_inserted_deeper_than_any_list_above_is_indented_to_its_depth() {
    let app = open("Text\n");
    app.insert(1, BlockKind::bullet(2), "item").unwrap();
    assert_eq!(saved(&app), "Text\n\n  - item\n");
}

fn numbered(depth: u32) -> BlockKind {
    BlockKind::ListItem {
        depth,
        numbered: true,
    }
}

/// A paragraph inside an item leaves its list open; one beside the list ends it.
#[test]
fn an_item_numbers_on_past_a_paragraph_nested_in_its_list_and_not_past_one_beside_it() {
    let after = |source: &str| {
        let app = open(source);
        app.insert(app.block_count(), numbered(1), "new").unwrap();
        saved(&app)
    };
    let nested = after("1. a\n\n   more\n");
    assert!(nested.ends_with("2. new\n"), "{nested}");
    let beside = after("1. a\n\nmore\n");
    assert!(beside.ends_with("1. new\n"), "{beside}");
}

#[test]
fn items_deeper_than_any_list_above_number_on_from_each_other() {
    let app = open("text\n");
    app.insert(1, numbered(3), "one").unwrap();
    app.insert(2, numbered(3), "two").unwrap();
    let saved = saved(&app);
    assert!(saved.contains("1. one"), "{saved}");
    assert!(saved.contains("2. two"), "{saved}");
}

/// The blank lines around a file's text stay with the first and the last thing in it.
#[test]
fn the_ends_of_a_file_are_kept_until_what_stood_there_goes() {
    const SOURCE: &str = "\n\n# Title\nwords\n\nlast\n\n\n";
    let app = open(SOURCE);
    app.set_text(1, "other").unwrap();
    assert_eq!(
        saved(&app),
        "\n\n# Title\n\nother\n\nlast\n\n\n",
        "a blank line where the edit touched the heading"
    );
    let app = open(SOURCE);
    app.delete(2..3).unwrap();
    assert_eq!(saved(&app), "\n\n# Title\nwords\n");
}

#[test]
fn a_blank_file_stays_as_it_was_and_an_emptied_one_is_empty() {
    assert_eq!(saved(&open("\n\n")), "\n\n");
    let app = open("words\n");
    app.set_text(0, "").unwrap();
    assert_eq!(saved(&app), "");
}

/// Editing one block leaves the spacing and spelling of what stands beside it.
#[test]
fn an_edit_reaches_no_further_than_its_block() {
    let edited = |source: &str, at: usize| {
        let app = open(source);
        app.set_text(at, "new").unwrap();
        saved(&app)
    };
    assert_eq!(edited("a\n\n\n---\n", 0), "new\n\n\n---\n");
    assert_eq!(
        edited("a\n\n\n<b>\nc\n</b>\n", 0),
        "new\n\n\n<b>\nc\n</b>\n"
    );
    assert_eq!(
        edited("- a\n  - b __x__ **y**\n", 0),
        "- new\n  - b __x__ **y**\n"
    );
    assert_eq!(edited("- `a\nb`\n- c\n", 0), "- new\n- c\n");
    assert_eq!(edited("Title\n===\n\ntext\n", 0), "# new\n\ntext\n");
}

#[test]
fn a_new_item_takes_the_files_bullet() {
    let app = open("* a\n* b\n\ntext\n");
    app.insert(3, BlockKind::bullet(1), "new").unwrap();
    assert!(saved(&app).ends_with("text\n\n* new\n"));
}

/// A fence the file never closed is closed after its code, whatever its last line looks like.
#[test]
fn an_unclosed_fence_keeps_each_line_once() {
    let edited = |source: &str| {
        let app = open(source);
        app.set_text(0, "new").unwrap();
        saved(&app)
    };
    assert_eq!(edited("```sh\na\n`b`\n"), "```sh\nnew\n`b`\n```\n");
    assert_eq!(edited("```\na\nb\n"), "```\nnew\nb\n```\n");
    assert_eq!(edited("```\na\n`````\n"), "```\nnew\n`````\n");
    assert_eq!(edited("````\na\n```\n"), "````\nnew\n```\n````\n");
}

#[test]
fn a_reference_link_and_a_pictures_path_survive_an_edit() {
    let app = App::new();
    let png = b"\x89PNG\r\n\x1a\n-".to_vec();
    let source = "See [Here] and [there][Here] ![p](my%20pics/a.png)\n\n[here]: http://a.b\n";
    app.open_markdown("notes.md", source.as_bytes(), &|_: &str| Some(png.clone()))
        .unwrap();
    app.insert_text(
        grind_text::Caret {
            block: 0,
            offset: 0,
        },
        "x",
    )
    .unwrap();
    assert_eq!(saved(&app), format!("x{source}"));
}

/// Putting a picture from beside the Markdown file into it links to that file, whatever it is
/// called; one from elsewhere is copied beside it.
#[test]
fn a_picture_beside_the_file_is_linked_where_it_is() {
    let dir = std::env::temp_dir().join(format!("grind-md-link-{}", std::process::id()));
    let (docs, odd) = (dir.join("docs"), "100% #1 (a)?.png");
    std::fs::create_dir_all(docs.join("images")).unwrap();
    let notes = docs.join("notes.md");
    let insert = |picture: &Path, data: &[u8]| {
        std::fs::write(&notes, "Text\n").unwrap();
        // A picture Windows cannot name so is read back all the same where it can.
        let _ = std::fs::write(picture, data);
        let app = App::new();
        app.open_file(&notes).unwrap();
        app.link_picture(Some(&notes), picture, data);
        grind_text::picture::insert_below(&app, 0, "image/png", data.to_vec()).unwrap();
        app.save_file(&notes, grind_text::Form::Flat).unwrap();
        std::fs::read_to_string(&notes).unwrap()
    };
    let png = b"\x89PNG\r\n\x1a\n";
    assert_eq!(
        insert(&docs.join("images/a.png"), png),
        "Text\n\n![](images/a.png)\n"
    );
    // The same folder by another way round.
    assert_eq!(
        insert(&docs.join("images/../images/a.png"), png),
        "Text\n\n![](images/a.png)\n"
    );
    assert!(!docs.join("notes.images").exists(), "no copy is made");

    let written = insert(&docs.join("images").join(odd), png);
    assert_eq!(
        written,
        "Text\n\n![](<images/100%25%20%231%20(a)%3F.png>)\n"
    );
    if cfg!(unix) {
        let again = App::new();
        again.open_file(&notes).unwrap();
        let view = again.get_viewport(0..2);
        assert!(view.get(1).unwrap().runs[0].image.is_some(), "read back");
    }

    assert!(insert(&dir.join("b.png"), png).contains("](notes.images/img-"));
    assert!(docs.join("notes.images").exists());
    std::fs::remove_dir_all(&dir).unwrap();
}

/// Two files can hold the same picture. Each paragraph keeps the one it names, and a picture just
/// inserted names its own file.
#[test]
fn the_same_picture_in_two_files_keeps_both_paths() {
    let dir = std::env::temp_dir().join(format!("grind-md-same-{}", std::process::id()));
    std::fs::create_dir_all(dir.join("images")).unwrap();
    let (notes, png) = (dir.join("notes.md"), b"\x89PNG\r\n\x1a\n");
    for name in ["old.png", "images/a.png"] {
        std::fs::write(dir.join(name), png).unwrap();
    }
    let edited = |source: &str, edit: &dyn Fn(&App)| {
        std::fs::write(&notes, source).unwrap();
        let app = App::new();
        app.open_file(&notes).unwrap();
        edit(&app);
        app.save_file(&notes, grind_text::Form::Flat).unwrap();
        std::fs::read_to_string(&notes).unwrap()
    };
    let at = |offset| Caret { block: 0, offset };
    let both = "![](images/a.png)\n\n![](old.png)\n";
    assert_eq!(
        edited(both, &|app| app.insert_text(at(1), " new").unwrap()),
        "![](images/a.png) new\n\n![](old.png)\n"
    );
    assert_eq!(
        edited("![](old.png)\n", &|app| {
            app.link_picture(Some(&notes), &dir.join("images/a.png"), png);
            app.replace_image(at(0), "image/png".into(), png.to_vec())
                .unwrap();
        }),
        "![](images/a.png)\n",
        "replaced by the same picture from another file"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

/// What stands inside an item is not the end of its list: the next item is numbered on, in the
/// window and in the file LibreOffice reads. A list beside it starts again.
#[test]
fn a_list_numbers_on_past_what_its_items_hold() {
    let marks = |app: &App| -> Vec<String> {
        app.get_viewport(0..app.block_count())
            .iter()
            .filter_map(|block| Some(format!("{}{}", block.mark()?, block.text)))
            .collect()
    };
    for (source, want) in [
        ("1. a\n\n   more\n2. b\n", vec!["1.a", "2.b"]),
        (
            "1. a\n\n   ```\n   code\n   ```\n2. b\n3. c\n",
            vec!["1.a", "2.b", "3.c"],
        ),
        (
            "3. a\n\n   | A |\n   | --- |\n4. b\n\nText\n\n1. c\n",
            vec!["3.a", "4.b", "1.c"],
        ),
        (
            "1. a\n   1. b\n\n   more\n\n   1. c\n2. d\n",
            vec!["1.a", "1.b", "1.c", "2.d"],
        ),
    ] {
        let app = open(source);
        assert_eq!(marks(&app), want, "{source:?}");
        let odf = App::new();
        odf.open_bytes("x.fodt", &app.save_bytes(Form::Flat).unwrap())
            .unwrap();
        assert_eq!(marks(&odf), want, "{source:?} as ODF");
    }
}

/// An item's later paragraph is part of the item, and edits in and around it leave the file's
/// spelling of both alone.
#[test]
fn an_items_later_paragraph_stays_in_its_item() {
    const SOURCE: &str = "1. a\n\n   more\n2. b\n";
    let app = open(SOURCE);
    let view = app.get_viewport(0..3);
    assert_eq!(view.iter().nth(1).unwrap().kind, BlockKind::number(1));
    assert_eq!(saved(&app), SOURCE);

    app.set_text(1, "other").unwrap();
    assert_eq!(saved(&app), "1. a\n\n   other\n\n2. b\n");
    app.set_text(0, "new").unwrap();
    assert_eq!(saved(&app), "1. new\n\n   other\n\n2. b\n");

    // Moved in a level, it is an item of its own.
    let app = open(SOURCE);
    app.set_kind(1, BlockKind::number(2)).unwrap();
    assert_eq!(saved(&app), "1. a\n\n   1. more\n2. b\n");
    // And out of the list it is a paragraph, which Markdown has inside the item all the same.
    let app = open(SOURCE);
    app.set_kind(1, BlockKind::Paragraph).unwrap();
    assert_eq!(saved(&app), SOURCE);
}

/// `<br>` is how a table cell holds several lines; anywhere else it is carried as HTML.
#[test]
fn a_line_break_in_a_cell_is_one() {
    let source = "| A |\n| --- |\n| 1<br>2 |\n| 3<br/>4 |\n";
    let app = open(source);
    let texts: Vec<String> = app
        .get_viewport(0..app.block_count())
        .iter()
        .map(|block| block.text.clone())
        .collect();
    assert_eq!(texts, ["A", "1\n2", "3\n4"]);
    assert_eq!(saved(&app), source, "spelled as it was");
    app.set_text(0, "B").unwrap();
    assert_eq!(
        saved(&app),
        "| B |\n| --- |\n| 1<br>2 |\n| 3<br>4 |\n",
        "a changed table is written again"
    );
    assert_eq!(
        open("1<br>2\n")
            .get_viewport(0..1)
            .iter()
            .next()
            .unwrap()
            .text,
        "1<br>2"
    );
}

/// An address with brackets or spaces in it comes back as it was.
#[test]
fn a_links_address_is_not_rewritten() {
    for href in [
        "https://example.org/a_(b)",
        "my notes.odt",
        "https://example.org/a%20b",
    ] {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "word").unwrap();
        let at = |offset| Caret { block: 0, offset };
        app.set_link(at(0), at(4), Some(href)).unwrap();
        let markdown = app
            .export_markdown(0..1, &Pictures::Inline)
            .unwrap()
            .markdown;
        let back = grind_text::open_bytes("x.md", markdown.as_bytes()).unwrap();
        let got = back.blocks[0].runs.iter().find_map(|run| match run {
            grind_text::Run::Text { href, .. } => href.as_deref(),
            _ => None,
        });
        assert_eq!(got, Some(href), "{markdown}");
    }
}

/// A list that goes on after code between its nested items counts on, and keeps their level.
#[test]
fn a_nested_list_goes_on_after_code() {
    let app = open("1. a\n   - b\n\n     ```\n     x\n     ```\n   - c\n2. d\n");
    let markdown = app
        .export_markdown(0..5, &Pictures::Inline)
        .unwrap()
        .markdown;
    assert_eq!(
        markdown,
        "1. a\n   - b\n\n     ```\n     x\n     ```\n\n   - c\n2. d\n"
    );
    let back = open(&markdown);
    assert_eq!(
        back.get_viewport(0..5)
            .iter()
            .map(|b| b.kind.clone())
            .collect::<Vec<_>>(),
        app.get_viewport(0..5)
            .iter()
            .map(|b| b.kind.clone())
            .collect::<Vec<_>>()
    );
}
