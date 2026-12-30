// SPDX-FileCopyrightText: 2026 Florian Wilhelm <fwilhelm.wgt+github@gmail.com>
//
// SPDX-License-Identifier: AGPL-3.0-or-later

//! `grind_text::App` — the shape every shell drives.

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use grind_text::{App, BlockKind, Caret, Counts, Form, Observer, loc};

/// Build a document *through the App*, which means the setup is itself undoable — every
/// helper below accounts for that rather than pretending history starts empty.
///
/// The **first** paragraph is typed into the one a new document already has rather than inserted
/// in front of it (`Document::default` — a new document is one empty paragraph, not zero blocks,
/// which is what gives a caret somewhere to be). One action either way, which is what the
/// undo-counting tests below rest on.
fn app(paragraphs: &[&str]) -> App {
    let app = App::new();
    for (i, text) in paragraphs.iter().enumerate() {
        match i {
            0 => app.set_text(0, text).expect("sets"),
            _ => app.insert(i, BlockKind::Paragraph, text).expect("inserts"),
        }
    }
    app
}

/// Undo until there is nothing left, and report how many steps it took.
fn undo_all(app: &App) -> usize {
    let mut steps = 0;
    while app.undo() {
        steps += 1;
    }
    steps
}

fn text(app: &App) -> String {
    app.get_viewport(0..app.block_count())
        .iter()
        .map(|b| b.text.clone())
        .collect::<Vec<_>>()
        .join("\n")
}

/// The test `doc/plan.md` rule 3 exists for, and the reason `App::mutate` drops the write lock
/// before notifying. Without that, this hangs forever rather than failing.
#[test]
fn an_observer_may_read_the_app_without_deadlocking() {
    struct Reader {
        app: Mutex<Option<Arc<App>>>,
        seen: AtomicUsize,
    }
    impl Observer for Reader {
        fn changed(&self) {
            let app = self.app.lock().unwrap().clone().expect("wired up");
            // Straight back in, for a *read*, while the mutation that notified us is on the
            // stack. This is exactly what a shell does when it repaints.
            let _ = app.get_viewport(0..app.block_count());
            self.seen.fetch_add(1, Ordering::SeqCst);
        }
    }

    let app = Arc::new(App::new());
    let observer = Arc::new(Reader {
        app: Mutex::new(Some(app.clone())),
        seen: AtomicUsize::new(0),
    });
    app.set_observer(observer.clone());

    app.insert(0, BlockKind::Paragraph, "hello")
        .expect("inserts");
    assert_eq!(observer.seen.load(Ordering::SeqCst), 1);
}

#[test]
fn a_failed_or_empty_operation_notifies_nobody() {
    struct Counter(AtomicUsize);
    impl Observer for Counter {
        fn changed(&self) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }
    // One empty paragraph and no history.
    let app = App::new();
    let counter = Arc::new(Counter(AtomicUsize::new(0)));
    app.set_observer(counter.clone());

    let at = |block, offset| Caret { block, offset };
    assert!(app.erase(at(0, 1), at(0, 0)).is_err(), "runs backwards");
    assert!(app.join_block(0).is_err(), "nothing follows the only block");
    assert!(app.set_text(9, "x").is_err());
    assert!(!app.undo(), "nothing to undo");
    assert!(!app.redo(), "nothing to redo");
    assert_eq!(counter.0.load(Ordering::SeqCst), 0);

    app.set_text(0, "x").unwrap();
    assert_eq!(counter.0.load(Ordering::SeqCst), 1);
}

#[test]
fn a_viewport_is_clamped_to_the_document_however_much_is_asked() {
    let app = app(&["a", "b", "c"]);
    let all = app.get_viewport(0..usize::MAX);
    assert_eq!((all.blocks.clone(), all.len()), (0..3, 3));
    assert!(!all.is_empty());
    assert!(app.get_viewport(usize::MAX..usize::MAX).is_empty());
    #[expect(
        clippy::reversed_empty_ranges,
        reason = "an inverted range is what is tested"
    )]
    let inverted = app.get_viewport(2..1);
    assert!(inverted.is_empty());
}

#[test]
fn a_viewport_is_a_window_and_reading_past_the_end_is_not_an_error() {
    let app = app(&["a", "b", "c"]);
    let view = app.get_viewport(1..2);
    assert_eq!(view.len(), 1);
    assert_eq!(view.get(1).expect("in the window").text, "b");
    assert!(view.get(0).is_none(), "outside the window is None");

    // Scrolling into blank space is normal.
    let past = app.get_viewport(10..20);
    assert!(past.is_empty());
    assert_eq!(app.get_viewport(0..100).len(), 3, "short, not an error");
}

#[test]
fn every_edit_undoes_and_redoes_in_one_step() {
    let app = app(&["one", "two", "three"]);
    let before = text(&app);

    app.set_text(1, "changed").expect("sets");
    app.set_style(0..3, Some("Body".into())).expect("styles");
    app.delete(0..2).expect("deletes");
    assert_eq!(text(&app), "three");
    assert!(app.can_undo() && !app.can_redo());

    // Three edits, three undos — a batch is one step, not three. `set_style` over three
    // blocks and `delete` over two are each *one* entry.
    assert!(app.undo() && app.undo() && app.undo());
    assert_eq!(text(&app), before);
    assert!(app.can_redo());

    assert!(app.redo() && app.redo() && app.redo());
    assert_eq!(text(&app), "three");

    // And unwinding the whole history — the three edits plus the three inserts that built the
    // document — leaves nothing, which is what says no entry was lost or doubled.
    assert_eq!(undo_all(&app), 6);
    assert_eq!(text(&app), "");
    assert!(!app.can_undo());
}

// --- the caret-level edits ---
//
// The four operations a continuous-flow editor is made of, in the core because three shells
// writing their own would disagree about the answers below, and the CLI has to do them anyway
// (rule 4).

/// Turn an address into a caret the way every caller does — through `loc`, which is the only
/// place a 1-based `p12+40` becomes indices.
fn caret(app: &App, address: &str) -> grind_text::Caret {
    app.resolve_caret(&loc::parse(address).expect("parses"))
        .expect("resolves")
}

#[test]
fn typing_puts_characters_at_a_caret() {
    let app = app(&["hello world"]);
    app.insert_text(caret(&app, "p1+5"), ",").expect("types");
    assert_eq!(text(&app), "hello, world");

    // The two ends, which is where an off-by-one would show.
    app.insert_text(caret(&app, "p1+0"), ">> ").expect("types");
    let end = app.input_text(0).expect("reads").chars().count();
    app.insert_text(
        app.resolve_caret(&loc::parse(&format!("p1+{end}")).unwrap())
            .expect("resolves"),
        "!",
    )
    .expect("types");
    assert_eq!(text(&app), ">> hello, world!");

    // Three keystrokes, three undo steps — typing is not batched, because the granularity a
    // shell wants (a word? a pause?) is a shell's decision and it can only coarsen what the
    // core gives it, never refine it.
    assert!(app.undo() && app.undo() && app.undo());
    assert_eq!(text(&app), "hello world");
}

#[test]
fn an_inserted_image_is_one_caret_position_like_a_tab() {
    let app = app(&["hello world"]);
    app.insert_image(
        caret(&app, "p1+5"),
        "image/png".to_owned(),
        vec![1, 2, 3, 4],
        Some("5cm".to_owned()),
        Some("5cm".to_owned()),
    )
    .expect("inserts the image");

    // The object replacement character stands in for it in plain text, one character wide —
    // what `Block::len` and every caret arithmetic in this crate count against.
    assert_eq!(text(&app), "hello\u{fffc} world");
    assert_eq!(app.input_text(0).expect("reads").chars().count(), 12);

    // Backspace at the position right after it removes it whole, not by however many bytes
    // its data happens to be.
    let after = caret(&app, "p1+6");
    let before = grind_text::Caret {
        block: 0,
        offset: 5,
    };
    app.erase(before, after).expect("erases");
    assert_eq!(text(&app), "hello world");

    assert!(app.undo() && app.undo());
    assert_eq!(text(&app), "hello world");
}

#[test]
fn typed_text_takes_the_formatting_of_the_run_at_the_caret() {
    // "plain" then "bold" in a span, which is what reading `<text:span>` produces.
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "").expect("inserts");
    let styled = |text: &str, style: Option<&str>| grind_text::Run::Text {
        text: text.to_owned(),
        style: style.map(str::to_owned),
        props: grind_text::CharStyle::default(),
        href: None,
    };
    let doc = |app: &App| {
        let bytes = app.save_bytes(Form::Flat).expect("saves");
        String::from_utf8(bytes).expect("utf-8")
    };

    // Build the two runs by writing and reading back, so the test drives the real path.
    // `empty`, not `new`: this document is exactly the one block below, where a *new* one would
    // carry the paragraph `Document::default` starts with.
    let mut d = grind_text::Document::empty();
    let id = d.next_id();
    let mut block = grind_text::Block::new(id, BlockKind::Paragraph);
    block.runs = vec![styled("plain", None), styled("bold", Some("T1"))];
    d.blocks.push(block);
    let bytes = grind_text::write_bytes(&d, Form::Flat).expect("writes");
    app.open_bytes("doc", &bytes).expect("opens");
    assert_eq!(text(&app), "plainbold");

    // Inside the styled run: styled. `T1` appearing twice would mean the run was fragmented.
    app.insert_text(caret(&app, "p1+7"), "XX").expect("types");
    assert_eq!(text(&app), "plainboXXld");
    assert_eq!(doc(&app).matches("T1").count(), 1, "one span, not three");

    // At the boundary between them the left wins: typing continues what you just typed.
    let app2 = App::new();
    app2.open_bytes("doc", &bytes).expect("opens");
    app2.insert_text(caret(&app2, "p1+5"), "YY").expect("types");
    assert_eq!(app2.formatting().len(), 1);
    assert!(
        doc(&app2).contains("plainYY"),
        "the plain run absorbed it: {}",
        doc(&app2)
    );

    // At the very front there is nothing to the left, so the run to the right decides.
    let app3 = App::new();
    app3.open_bytes("doc", &bytes).expect("opens");
    app3.insert_text(caret(&app3, "p1+0"), "ZZ").expect("types");
    assert!(doc(&app3).contains("ZZplain"), "{}", doc(&app3));
}

#[test]
fn erasing_within_one_block_removes_exactly_the_span() {
    let app = app(&["hello, world"]);
    let (from, to) = app
        .resolve_caret_range(&loc::parse_range("p1+5:p1+7").expect("parses"))
        .expect("resolves");
    assert_eq!(app.erase(from, to).expect("erases"), 2);
    assert_eq!(text(&app), "helloworld");

    // A bare address is the whole block's text — the block stays, empty. `delete` is the verb
    // that removes a block; `erase` only ever removes characters.
    let (from, to) = app
        .resolve_caret_range(&loc::parse_range("p1").expect("parses"))
        .expect("resolves");
    app.erase(from, to).expect("erases");
    assert_eq!(app.block_count(), 1);
    assert_eq!(text(&app), "");

    assert!(app.undo() && app.undo());
    assert_eq!(text(&app), "hello, world");
}

#[test]
fn erasing_across_blocks_leaves_one_and_undoes_in_a_single_step() {
    let app = app(&["first line", "middle", "last line"]);
    app.set_kind(0, BlockKind::Heading { level: 1 }).expect("h");

    let (from, to) = app
        .resolve_caret_range(&loc::parse_range("p1+5:p3+4").expect("parses"))
        .expect("resolves");
    // " line" + "\n" + "middle" + "\n" + "last" — the two closed-up boundaries count one each.
    assert_eq!(app.erase(from, to).expect("erases"), 5 + 1 + 6 + 1 + 4);
    assert_eq!(app.block_count(), 1);
    // "first" and the " line" left at the end of p3, which is a coincidence worth naming so
    // nobody reads it as the erase having done nothing.
    assert_eq!(text(&app), "first line");
    assert_eq!(
        app.get_viewport(0..1).get(0).expect("there").kind,
        BlockKind::Heading { level: 1 },
        "the survivor is the first block, so its kind wins"
    );

    // One step, whatever it took internally — four Ctrl+Z would be the surprise.
    assert!(app.undo());
    assert_eq!(text(&app), "first line\nmiddle\nlast line");
}

#[test]
fn erasing_counts_each_boundary_it_closes_and_nothing_to_erase_is_no_edit() {
    let app = app(&["head", "first line", "middle", "last line"]);
    let (from, to) = app
        .resolve_caret_range(&loc::parse_range("p2+5:p4+5").expect("parses"))
        .expect("resolves");
    // " line" + "\n" + "middle" + "\n" + "last "
    assert_eq!(app.erase(from, to).expect("erases"), 5 + 1 + 6 + 1 + 5);
    assert_eq!(text(&app), "head\nfirstline");
    let revision = app.revision();
    let here = Caret {
        block: 1,
        offset: 2,
    };
    assert_eq!(app.erase(here, here).expect("erases"), 0);
    assert_eq!(app.revision(), revision);
}

#[test]
fn erasing_keeps_an_anchor_it_passes_over_but_not_one_whose_block_is_gone() {
    let app = app(&["hello there", "middle", "tail end"]);
    app.set_bookmark("inner", Some(0)).expect("marks");
    app.set_bookmark("doomed", Some(1)).expect("marks");

    // `inner` is at offset 0 of p1, inside the span being erased: it survives, collapsed to
    // the caret, exactly as `set_text` keeps one through a rewrite.
    let (from, to) = app
        .resolve_caret_range(&loc::parse_range("p1+0:p3+4").expect("parses"))
        .expect("resolves");
    app.erase(from, to).expect("erases");
    assert_eq!(text(&app), " end");

    let names: Vec<String> = app.bookmarks().into_iter().map(|(n, _)| n).collect();
    assert_eq!(
        names,
        vec!["inner".to_owned()],
        "the anchor in a surviving block stays; the one whose block ceased to exist does not, \
         which is what `delete` already does"
    );
}

#[test]
fn splitting_and_joining_are_the_return_and_backspace_keys() {
    let app = app(&["one sentence. two sentence."]);
    app.split_block(caret(&app, "p1+14")).expect("splits");
    assert_eq!(text(&app), "one sentence. \ntwo sentence.");
    assert_eq!(app.block_count(), 2);

    // Joining puts it back, and the first block's kind is the one that survives.
    app.join_block(0).expect("joins");
    assert_eq!(text(&app), "one sentence. two sentence.");
    assert_eq!(app.block_count(), 1);

    // Each is one undo step even though each is two actions.
    assert!(app.undo() && app.undo());
    assert_eq!(text(&app), "one sentence. two sentence.");

    // Nothing follows the last block, so there is nothing to join it to.
    assert!(app.join_block(app.block_count() - 1).is_err());
    assert!(app.split_block(caret(&app, "p1+0")).is_ok(), "at the front");
    assert_eq!(text(&app), "\none sentence. two sentence.");
}

#[test]
fn return_at_the_end_of_a_heading_starts_a_paragraph_and_in_the_middle_does_not() {
    let app = app(&["Chapter One"]);
    app.set_kind(0, BlockKind::Heading { level: 2 }).expect("h");
    app.set_style(0..1, Some("Heading_20_2".into())).expect("s");

    let end = caret(&app, "p1+11");
    app.split_block(end).expect("splits");
    let view = app.get_viewport(0..2);
    assert_eq!(
        view.get(1).expect("there").kind,
        BlockKind::Paragraph,
        "a heading followed by an empty heading is never what anyone meant"
    );
    assert_eq!(
        view.get(1).expect("there").style,
        None,
        "and it does not keep the heading's style either"
    );

    // In the middle it is a title being divided, so both halves stay headings.
    app.undo();
    app.split_block(caret(&app, "p1+8")).expect("splits");
    let view = app.get_viewport(0..2);
    assert_eq!(
        view.get(1).expect("there").kind,
        BlockKind::Heading { level: 2 }
    );
    assert_eq!(
        view.get(1).expect("there").style.as_deref(),
        Some("Heading_20_2")
    );

    // A list item is the other way round: Return at the end of one continues the list.
    let list = self::app(&["item"]);
    list.set_kind(0, BlockKind::bullet(2)).expect("li");
    list.split_block(caret(&list, "p1+4")).expect("splits");
    assert_eq!(
        list.get_viewport(0..2).get(1).expect("there").kind,
        BlockKind::bullet(2)
    );
}

#[test]
fn a_caret_edit_past_the_end_is_an_error_rather_than_a_panic() {
    let app = app(&["a"]);
    let past = grind_text::Caret {
        block: 9,
        offset: 0,
    };
    assert!(app.insert_text(past, "x").is_err());
    assert!(app.erase(past, past).is_err());
    assert!(app.split_block(past).is_err());
    assert!(app.join_block(9).is_err());
    // Backwards is refused too, rather than quietly erasing nothing.
    let here = |offset| grind_text::Caret { block: 0, offset };
    assert!(app.erase(here(1), here(0)).is_err());
    assert_eq!(text(&app), "a");
    assert_eq!(undo_all(&app), 1, "no failure reached the undo stack");
}

// --- caret movement by line (doc/text-layout.md, Path C) --------------------------------------
//
// The operations that reopened the layout fork. Every one is defined in terms of a *line*, so
// every one is here rather than in a shell — and every one is answerable with `Fixed`, i.e.
// with no font and no display, which is what makes rule 4 satisfiable.

/// One unit per character, so a width of 10 means ten characters. Every assertion below is
/// exact because of it.
const M: grind_text::Fixed = grind_text::Fixed;

/// Every block set alike, in [`M`] — what a test that is not *about* faces asks through.
fn plain(width: f32) -> grind_text::Uniform<'static> {
    grind_text::Uniform::new(width, &grind_text::Fixed)
}

#[test]
fn a_block_wraps_into_lines_at_a_width() {
    let app = app(&["the cat sat on the mat"]);
    let layout = app.layout_block(0, 10.0, &M).expect("lays out");
    assert_eq!(layout.lines().len(), 3);
    assert_eq!(
        layout.lines()[0].end,
        8,
        "\"the cat \" fits, \"the cat sat\" does not"
    );
    // No width means no wrapping, which is what a CLI printing a document plainly asks for.
    assert_eq!(
        app.layout_block(0, 0.0, &M)
            .expect("lays out")
            .lines()
            .len(),
        1
    );
    assert!(app.layout_block(9, 10.0, &M).is_err(), "no such block");
}

/// An empty paragraph is a line of the provider's own height, not of nothing.
///
/// Found by the GTK shell, where the difference is visible: `wrap` takes a line's height
/// from the fragments it was handed, and a block with no runs has none — so the height it
/// fell back to was one unit, which is a correct line in a terminal and a one-pixel gap on a
/// screen. `Tall` below is what makes the difference assertable at all.
#[test]
fn an_empty_block_is_still_one_line_of_the_metrics_own_height() {
    struct Tall;
    impl grind_text::Metrics for Tall {
        fn advances(&self, text: &str, _: &grind_core::style::TextStyle, out: &mut Vec<f32>) {
            for (index, _) in text.chars().enumerate() {
                out.push((index + 1) as f32);
            }
        }
        fn line_height(&self, _: &grind_core::style::TextStyle) -> f32 {
            17.0
        }
    }

    let app = app(&["", "text"]);
    for block in 0..2 {
        let layout = app.layout_block(block, 10.0, &Tall).expect("lays out");
        assert_eq!(layout.lines().len(), 1, "block {block}");
        assert_eq!(layout.height(), 17.0, "block {block}");
    }
}

/// Each run is measured as it looks: a bold run in bold.
#[test]
fn a_run_is_measured_in_its_own_formatting() {
    struct Bold;
    impl grind_text::Metrics for Bold {
        fn advances(&self, text: &str, style: &grind_core::style::TextStyle, out: &mut Vec<f32>) {
            let each = if style.font_weight.as_deref() == Some("bold") {
                2.0
            } else {
                1.0
            };
            for (index, _) in text.chars().enumerate() {
                out.push((index + 1) as f32 * each);
            }
        }
        fn line_height(&self, _: &grind_core::style::TextStyle) -> f32 {
            1.0
        }
    }
    let app = app(&["abcd"]);
    app.set_char_style(at(2), at(4), &bold()).expect("bolds");
    let layout = app.layout_block(0, 0.0, &Bold).expect("lays out");
    assert_eq!(layout.x_at(4), 6.0, "two plain, two bold");
}

#[test]
fn down_and_up_move_by_line_and_keep_the_goal_column() {
    let app = app(&["the cat sat on the mat"]);
    let start = caret(&app, "p1+3"); // "the|"
    let goal = app.caret_x(start, &plain(10.0)).expect("measures");
    assert_eq!(goal, 3.0);

    let down = app.caret_line(start, 1, goal, &plain(10.0)).expect("moves");
    assert_eq!(
        down,
        grind_text::Caret {
            block: 0,
            offset: 11
        },
        "\"sat|\" on line 2"
    );
    let back = app.caret_line(down, -1, goal, &plain(10.0)).expect("moves");
    assert_eq!(back, start, "and back to where it came from");

    // Two lines at once — Page Down is the same operation with a bigger number.
    let far = app.caret_line(start, 2, goal, &plain(10.0)).expect("moves");
    assert_eq!(app.caret_x(far, &plain(10.0)).expect("measures"), 3.0);
}

#[test]
fn down_carries_into_the_next_block_and_stops_at_the_document_edge() {
    let app = app(&["first", "second", "third"]);
    let start = caret(&app, "p1+2");
    let goal = app.caret_x(start, &plain(20.0)).expect("measures");

    // Each block is one line at this width, so Down is a block move — the behaviour that makes
    // a document one flow rather than a list of boxes.
    let next = app.caret_line(start, 1, goal, &plain(20.0)).expect("moves");
    assert_eq!(
        next,
        grind_text::Caret {
            block: 1,
            offset: 2
        }
    );
    let last = app.caret_line(next, 1, goal, &plain(20.0)).expect("moves");
    assert_eq!(last.block, 2);

    // Off the bottom: it stops rather than erroring. A caret that cannot move is not a failure.
    assert_eq!(
        app.caret_line(last, 1, goal, &plain(20.0)).expect("stops"),
        last
    );
    let top = grind_text::Caret {
        block: 0,
        offset: 2,
    };
    assert_eq!(
        app.caret_line(top, -1, goal, &plain(20.0)).expect("stops"),
        top
    );
}

#[test]
fn up_carries_onto_the_last_line_of_the_block_above() {
    let app = app(&["the cat sat on the mat", "end"]);
    let start = caret(&app, "p2+1");
    let goal = app.caret_x(start, &plain(10.0)).expect("measures");
    let up = app
        .caret_line(start, -1, goal, &plain(10.0))
        .expect("moves");
    let (home, _) = app
        .caret_line_bounds(caret(&app, "p1+22"), &plain(10.0))
        .expect("bounds");
    assert_eq!(
        up,
        grind_text::Caret {
            block: 0,
            offset: home.offset + 1
        },
        "the last line, not the first"
    );
    assert_eq!(app.caret_line(up, 1, goal, &plain(10.0)).unwrap(), start);

    let app = self::app(&["end", "the cat sat on the mat"]);
    let down = app
        .caret_line(caret(&app, "p1+1"), 1, goal, &plain(10.0))
        .expect("moves");
    assert_eq!(
        down,
        caret(&app, "p2+1"),
        "and Down onto the first line below"
    );
}

/// A motion that crosses a block boundary measures the block it *arrives* in: Down-arrow out of a
/// heading must measure the paragraph below in the paragraph's face, so the provider is looked up
/// per block ([`grind_text::Faces`]) rather than one for the whole motion. `Scaled` makes it
/// assertable: two units per character for a heading, one for everything else.
#[test]
fn a_motion_by_line_measures_the_block_it_arrives_in() {
    struct Scaled(f32);
    impl grind_text::Metrics for Scaled {
        fn advances(&self, text: &str, _: &grind_core::style::TextStyle, out: &mut Vec<f32>) {
            for (index, _) in text.chars().enumerate() {
                out.push((index + 1) as f32 * self.0);
            }
        }
        fn line_height(&self, _: &grind_core::style::TextStyle) -> f32 {
            self.0
        }
    }

    /// A heading twice as wide per character as a paragraph, at one measure — the two-face
    /// document every GUI shell actually draws, with nothing but the scale left in it.
    struct Faces {
        heading: Scaled,
        body: Scaled,
    }
    impl grind_text::Faces for Faces {
        fn of(
            &self,
            _index: usize,
            kind: &BlockKind,
            _style: Option<&str>,
        ) -> (f32, &dyn grind_text::Metrics) {
            match kind {
                BlockKind::Heading { .. } => (100.0, &self.heading),
                _ => (100.0, &self.body),
            }
        }
    }
    let faces = Faces {
        heading: Scaled(2.0),
        body: Scaled(1.0),
    };

    let app = App::new();
    app.insert(0, BlockKind::Heading { level: 1 }, "Heading")
        .expect("inserts");
    app.insert(1, BlockKind::Paragraph, "abcdefghij")
        .expect("inserts");

    // Three characters into the heading is six units across the window, and six units across
    // the window is six characters into the body paragraph.
    let start = caret(&app, "p1+3");
    let goal = app.caret_x(start, &faces).expect("measures");
    assert_eq!(goal, 6.0);
    assert_eq!(
        app.caret_line(start, 1, goal, &faces).expect("moves"),
        Caret {
            block: 1,
            offset: 6
        },
        "the paragraph is measured in the paragraph's own face"
    );

    // And the bug, stated as the thing this is not: told the heading's face for the whole
    // document, the same move lands three characters in — half the width and the wrong caret.
    assert_eq!(
        app.caret_line(
            start,
            1,
            goal,
            &grind_text::Uniform::new(100.0, &Scaled(2.0))
        )
        .expect("moves"),
        Caret {
            block: 1,
            offset: 3
        }
    );

    // Home and End are the same question about one block, and they are asked the same way, so
    // the caret's own face is looked up rather than passed in.
    let (home, end) = app.caret_line_bounds(start, &faces).expect("bounds");
    assert_eq!((home.offset, end.offset), (0, 7));
}

#[test]
fn home_and_end_are_the_visual_line_not_the_paragraph() {
    let app = app(&["the cat sat on the mat"]);
    // A caret on the middle line: Home and End must give that line's ends, not the block's.
    // `sat on the` fills the ten exactly, its trailing space hanging past the margin.
    let at = caret(&app, "p1+11");
    let (home, end) = app.caret_line_bounds(at, &plain(10.0)).expect("bounds");
    assert_eq!(home.offset, 8);
    assert_eq!(end.offset, 19);

    // Unwrapped, the same caret's line is the whole block — which is the same code answering a
    // different question, not a special case.
    let (home, end) = app.caret_line_bounds(at, &plain(0.0)).expect("bounds");
    assert_eq!((home.offset, end.offset), (0, 22));
}

#[test]
fn a_line_break_run_ends_a_line_even_with_no_width() {
    // `text:line-break` is a mandatory break, so it is one whether or not anything wraps —
    // which is the difference between it and a space, and is why the model keeps it as a run.
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "one\ntwo")
        .expect("inserts");
    let layout = app.layout_block(0, 0.0, &M).expect("lays out");
    assert_eq!(layout.lines().len(), 2);
    assert_eq!(
        layout.lines()[0].end,
        4,
        "the break stays on the line it ended"
    );
}

#[test]
fn a_change_of_kind_takes_off_our_styles_only_and_is_one_undo_step() {
    let app = app(&["one", "two", "three"]);
    app.set_style(0..1, Some("Quotations".to_owned())).unwrap();
    app.set_style(1..2, Some("Title".to_owned())).unwrap();
    let blocks = |app: &App| {
        app.get_viewport(0..3)
            .iter()
            .map(|b| (b.kind.clone(), b.style.clone()))
            .collect::<Vec<_>>()
    };
    let before = blocks(&app);
    let heading = BlockKind::Heading { level: 2 };
    assert_eq!(app.set_kinds(0..3, &heading, None).unwrap(), 3);
    assert_eq!(
        blocks(&app),
        [
            (heading.clone(), Some("Quotations".to_owned())),
            (heading.clone(), None),
            (heading.clone(), None),
        ]
    );
    assert_eq!(app.set_kinds(0..3, &heading, None).unwrap(), 0);
    app.undo();
    assert_eq!(blocks(&app), before, "one step, and none for no change");

    app.set_kinds(0..2, &BlockKind::Paragraph, Some("Subtitle"))
        .unwrap();
    assert_eq!(
        blocks(&app)[..2],
        [
            (BlockKind::Paragraph, Some("Subtitle".to_owned())),
            (BlockKind::Paragraph, Some("Subtitle".to_owned())),
        ]
    );
}

#[test]
fn a_paragraph_becomes_a_heading_and_the_outline_follows() {
    let app = app(&["Title", "prose", "Part", "more"]);
    app.set_kind(0, BlockKind::Heading { level: 1 })
        .expect("h1");
    app.set_kind(2, BlockKind::Heading { level: 2 })
        .expect("h2");

    let outline = app.outline();
    assert_eq!(outline.len(), 2);
    assert_eq!(outline[0].address(), "\u{a7}1");
    assert_eq!(outline[1].address(), "\u{a7}1.1");
    assert_eq!(outline[1].text, "Part");

    // And the address resolves back to the block it names.
    let at = loc::parse("\u{a7}1.1").expect("parses");
    assert_eq!(app.resolve(&at).expect("resolves"), 2);
}

#[test]
fn moving_a_section_takes_its_blocks_with_it() {
    let app = app(&["A", "a-text", "B", "b-text", "C"]);
    app.set_kind(0, BlockKind::Heading { level: 1 }).expect("h");
    app.set_kind(2, BlockKind::Heading { level: 1 }).expect("h");
    app.set_kind(4, BlockKind::Heading { level: 1 }).expect("h");

    // Move section B (blocks 2..4) to the very front.
    app.move_blocks(2..4, 0).expect("moves");
    assert_eq!(text(&app), "B\nb-text\nA\na-text\nC");

    // One undo, because a move is one batch.
    assert!(app.undo());
    assert_eq!(text(&app), "A\na-text\nB\nb-text\nC");
}

/// A heading dropped on another in an outline: its section goes before that heading when it came
/// from below, after that heading's section when it came from above.
#[test]
fn a_dropped_section_takes_the_place_of_the_heading_it_lands_on() {
    let app = app(&["A", "a-text", "B", "B1", "b-text", "C"]);
    for (index, level) in [(0, 1), (2, 1), (3, 2), (5, 1)] {
        app.set_kind(index, BlockKind::Heading { level })
            .expect("h");
    }

    assert_eq!(app.move_section(0, 2).expect("moves"), 3..5);
    assert_eq!(text(&app), "B\nB1\nb-text\nA\na-text\nC");
    assert!(app.undo());

    assert_eq!(app.move_section(5, 0).expect("moves"), 0..1);
    assert_eq!(text(&app), "C\nA\na-text\nB\nB1\nb-text");
    assert!(app.undo());

    // By keyboard, from inside a section: B1's own subsection goes up past B.
    assert_eq!(app.move_section_by(4, false).expect("moves"), 2..4);
    assert_eq!(text(&app), "A\na-text\nB1\nb-text\nB\nC");
    assert!(app.undo());
    assert_eq!(app.move_section_by(1, true).expect("moves"), 3..5);
    assert_eq!(text(&app), "B\nB1\nb-text\nA\na-text\nC");
    assert!(app.undo());
    assert!(app.move_section_by(0, false).is_err(), "the first section");

    assert!(app.move_section(2, 3).is_err(), "into itself");
    assert!(app.move_section(1, 0).is_err(), "not a heading");
    assert_eq!(text(&app), "A\na-text\nB\nB1\nb-text\nC");
}

#[test]
fn a_range_cannot_be_moved_into_its_own_middle() {
    let app = app(&["a", "b", "c", "d"]);
    assert!(app.move_blocks(0..3, 1).is_err());
    assert_eq!(text(&app), "a\nb\nc\nd", "a refused move changes nothing");
    assert!(app.move_blocks(0..1, 5).is_err(), "past the end");
    app.move_blocks(1..2, 1).expect("onto its own start");
    app.move_blocks(0..2, 2).expect("onto its own end");
    assert_eq!(text(&app), "a\nb\nc\nd");
    app.move_blocks(0..1, 4).expect("to the very end");
    assert_eq!(text(&app), "b\nc\nd\na");
}

/// A span may run forwards or be empty; only one that runs backwards is refused. The end of the
/// document is a place too.
#[test]
fn an_empty_span_is_a_span_and_the_end_is_a_place() {
    let app = app(&["hello world"]);
    let (here, before) = (at(5), at(4));
    let plain = grind_text::CharStyle::default();
    assert!(app.set_char_style(here, before, &plain).is_err());
    app.set_char_style(here, here, &plain)
        .expect("an empty span");
    assert!(app.link(here, before).is_err());
    assert_eq!(app.link(here, here).expect("an empty span"), None);
    assert!(
        app.set_link(here, before, Some("https://example.org"))
            .is_err()
    );
    app.set_link(here, here, Some("https://example.org"))
        .expect("an empty span");
    assert!(app.erase(here, before).is_err());
    app.erase(here, here).expect("an empty span");
    assert_eq!(text(&app), "hello world");

    assert!(
        app.import_markdown(2, "x", &grind_text::commonmark::nowhere)
            .is_err()
    );
    app.import_markdown(1, "after", &grind_text::commonmark::nowhere)
        .expect("at the end");
    let pictures = grind_text::commonmark::Pictures::Inline;
    assert!(
        app.export_markdown(0..3, &pictures).is_err(),
        "past the end"
    );
    #[expect(clippy::reversed_empty_ranges, reason = "the range under test")]
    let backwards = 1..0;
    assert!(app.export_markdown(backwards, &pictures).is_err());
    assert!(
        app.export_markdown(2..2, &pictures).is_ok(),
        "nothing, at the end"
    );
    app.insert_contents(2, 2, "Contents").expect("at the end");
    assert!(app.insert_contents(9, 2, "Contents").is_err());
}

#[test]
fn a_bookmark_survives_the_paragraph_being_retyped() {
    let app = app(&["intro text", "other"]);
    app.set_bookmark("intro", Some(0)).expect("sets");
    assert_eq!(app.bookmarks(), vec![("intro".to_owned(), 0)]);

    // Rewriting the sentence must not lose the anchor — otherwise `#intro` is useless the
    // first time anyone edits the paragraph it names.
    app.set_text(0, "completely rewritten").expect("sets");
    assert_eq!(app.bookmarks(), vec![("intro".to_owned(), 0)]);
    assert_eq!(app.input_text(0).expect("reads"), "completely rewritten");

    // Setting it again moves it rather than leaving two.
    assert!(app.set_bookmark("intro", Some(1)).expect("moves"));
    assert_eq!(app.bookmarks(), vec![("intro".to_owned(), 1)]);
    assert_eq!(app.get_viewport(0..1).get(0).unwrap().marks, []);

    assert!(app.set_bookmark("intro", None).expect("removes"));
    assert!(app.bookmarks().is_empty(), "{:?}", app.bookmarks());
    assert!(!app.set_bookmark("intro", None).expect("nothing to remove"));
    assert!(app.set_bookmark("fresh", Some(0)).expect("sets"));
}

#[test]
fn a_block_shows_where_its_bookmarks_are_but_not_a_contents_anchor() {
    let app = App::new();
    app.open_bytes(
        "marks.fodt",
        br#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:body><office:text><text:p>hello <text:bookmark text:name="mid"/>world<text:bookmark text:name="__RefHeading___Toc1"/></text:p></office:text></office:body>
</office:document>"#,
    )
    .expect("opens");
    assert_eq!(
        app.get_viewport(0..1).get(0).unwrap().marks,
        [(6, "mid".to_owned())]
    );
}

#[test]
fn find_reports_addresses_a_user_can_type_back_in() {
    let app = app(&["the cat sat", "on the mat"]);
    let hits = app.find("the");
    assert_eq!(hits.len(), 2);
    assert_eq!(hits[0].address(), "p1+0");
    assert_eq!(hits[1].address(), "p2+3");
    assert!(app.find("").is_empty(), "an empty needle matches nothing");
}

#[test]
fn finding_ignoring_case_counts_characters_not_bytes() {
    let app = app(&["Über die Brücke, über den Fluss", "ÜBER alles"]);
    let hits = app.find_ignoring_case("über");
    let addresses: Vec<String> = hits.iter().map(grind_text::Match::address).collect();
    assert_eq!(addresses, ["p1+0", "p1+17", "p2+0"]);
    assert_eq!(
        app.find("über").len(),
        1,
        "and `find` itself still minds case"
    );
    assert!(
        app.find_ignoring_case("").is_empty(),
        "{:?}",
        app.find_ignoring_case("")
    );
    assert_eq!(
        app.find_ignoring_case("aa").len(),
        0,
        "no false hit across the end of a block"
    );
}

#[test]
fn replace_changes_every_occurrence_and_undoes_as_one_step() {
    let app = app(&["a b a", "c", "a"]);
    assert_eq!(
        app.replace("a", "z").expect("replaces"),
        2,
        "blocks changed"
    );
    assert_eq!(text(&app), "z b z\nc\nz");
    assert!(app.undo());
    assert_eq!(text(&app), "a b a\nc\na");
    let revision = app.revision();
    assert_eq!(app.replace("absent", "z").expect("replaces"), 0);
    assert_eq!(app.revision(), revision, "nothing found is no edit");
    assert!(app.redo(), "and leaves the undone step to redo");
}

#[test]
fn formatting_lists_only_what_carries_a_style_of_its_own() {
    let app = app(&["plain", "styled", "plain too"]);
    assert!(app.formatting().is_empty(), "{:?}", app.formatting());

    app.set_style(1..2, Some("Quote".into())).expect("styles");
    let styled = app.formatting();
    assert_eq!(styled.len(), 1);
    assert_eq!(styled[0].text, "styled");
    assert_eq!(styled[0].style.as_deref(), Some("Quote"));
}

/// The counts kept between changes, recounted only where a change was, agree with counting
/// the whole document again after every kind of change.
#[test]
fn counts_kept_across_changes_are_counted_again_where_they_changed() {
    fn at(block: usize, offset: usize) -> Caret {
        Caret { block, offset }
    }
    let app = app(&["one two three", "four", "five six", "seven"]);
    let edits: [fn(&App); 9] = [
        |app| app.insert_text(at(1, 4), " and more").map(drop).unwrap(),
        |app| app.split_block(at(0, 3)).map(drop).unwrap(),
        |app| app.join_block(2).map(drop).unwrap(),
        |app| app.set_kind(0, BlockKind::Heading { level: 1 }).unwrap(),
        |app| app.delete(1..2).map(drop).unwrap(),
        |app| app.compose(at(0, 0), "x y ", None).unwrap(),
        |app| app.insert_text(at(2, 0), "z").map(drop).unwrap(),
        |app| assert!(app.undo()),
        |app| assert!(app.undo()),
    ];
    for edit in edits {
        app.counts();
        edit(&app);
        let view = app.get_viewport(0..app.block_count());
        let words: usize = view.iter().map(|b| b.text.split_whitespace().count()).sum();
        let characters: usize = view.iter().map(|b| b.text.chars().count()).sum();
        let counts = app.counts();
        assert_eq!((counts.words, counts.characters), (words, characters));
        assert_eq!(counts.blocks, app.block_count());
    }
}

#[test]
fn a_selection_counts_what_it_covers_in_either_order() {
    let app = app(&["one two three", "four", "five six"]);
    let at = |block, offset| Caret { block, offset };
    let inside = app.counts_between(at(0, 4), at(0, 13));
    assert_eq!((inside.words, inside.characters, inside.blocks), (2, 9, 1));
    let half_word = app.counts_between(at(0, 5), at(0, 6));
    assert_eq!(half_word.words, 1, "part of a word is a word");
    let across = app.counts_between(at(2, 4), at(0, 8));
    assert_eq!((across.words, across.blocks), (3, 3), "three, four, five");
    assert_eq!(app.counts_between(at(1, 2), at(1, 2)), Counts::default());
    let past = app.counts_between(at(2, 5), at(9, 0));
    assert_eq!(past.words, 1, "a span past the end stops at it");
}

#[test]
fn counts_are_what_a_status_bar_shows() {
    let app = app(&["one two three", "four"]);
    app.set_kind(0, BlockKind::Heading { level: 1 }).expect("h");
    let counts = app.counts();
    assert_eq!(counts.words, 4);
    assert_eq!(counts.blocks, 2);
    assert_eq!(counts.headings, 1);
    assert_eq!(counts.characters, "one two three".len() + "four".len());
    assert_eq!(
        counts.reading_minutes(),
        1,
        "a few words still take a minute"
    );
    assert_eq!(
        Counts::default().reading_minutes(),
        0,
        "nothing takes no time"
    );
    let essay = Counts {
        words: 231,
        ..Counts::default()
    };
    assert_eq!(essay.reading_minutes(), 2, "rounded up, never down");
}

#[test]
fn a_document_survives_being_saved_and_opened() {
    let app = app(&["Title", "body  text", "item"]);
    app.set_kind(0, BlockKind::Heading { level: 1 }).expect("h");
    app.set_kind(2, BlockKind::bullet(1)).expect("li");
    app.set_bookmark("here", Some(1)).expect("marks");

    for form in [Form::Flat, Form::Package] {
        let bytes = app.save_bytes(form).expect("saves");
        let back = App::new();
        back.open_bytes("doc", &bytes).expect("opens");
        assert_eq!(text(&back), text(&app), "{form:?}");
        assert_eq!(back.outline().len(), 1, "{form:?}");
        assert_eq!(back.bookmarks().len(), 1, "{form:?}");
    }
}

#[test]
fn opening_a_spreadsheet_is_refused_with_the_command_that_would_work() {
    let app = App::new();
    let ods = br#"<?xml version="1.0"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  office:mimetype="application/vnd.oasis.opendocument.spreadsheet"/>"#;
    let err = app.open_bytes("book.ods", ods).expect_err("refused");
    assert!(err.to_string().contains("grind sheet"), "{err}");
}

#[test]
fn an_edit_past_the_end_is_an_error_rather_than_a_panic() {
    let app = app(&["a"]);
    assert!(app.set_text(9, "x").is_err());
    assert!(app.delete(0..9).is_err());
    assert!(app.set_style(0..9, None).is_err());
    assert!(app.set_kind(9, BlockKind::Paragraph).is_err());
    assert_eq!(text(&app), "a");
    // Exactly one entry: the insert that built the document. None of the four failures above
    // pushed anything, which is the property — a refused edit is not half an edit.
    assert_eq!(
        undo_all(&app),
        1,
        "a failed edit must not reach the undo stack"
    );
    assert_eq!(text(&app), "");
}

// --- character formatting -------------------------------------------------------------

fn bold() -> grind_text::CharStyle {
    let mut style = grind_text::CharStyle::default();
    style.set_bold(true);
    style
}

/// The shape a toolbar drives: read what is there, change one field, write the whole thing
/// back. The same contract `grind_sheet::App::set_style` offers, so a shell that has learned
/// one has learned both.
#[test]
fn formatting_a_span_leaves_its_neighbours_alone() {
    let app = app(&["one two three"]);
    let (from, to) = (caret(&app, "p1+4"), caret(&app, "p1+7"));
    assert_eq!(app.set_char_style(from, to, &bold()).expect("styles"), 1);

    assert_eq!(text(&app), "one two three", "formatting is not content");
    assert!(app.char_style(from, to).expect("reads").is_bold());
    assert!(
        !app.char_style(caret(&app, "p1+0"), caret(&app, "p1+3"))
            .expect("reads")
            .is_bold(),
        "the word before it is untouched"
    );
    // Over the whole paragraph nothing is agreed, which is what a toolbar shows for a mixed
    // selection — neither on nor off.
    assert!(
        app.char_style(caret(&app, "p1+0"), caret(&app, "p1+13"))
            .expect("reads")
            .is_plain()
    );

    // Setting *replaces*, so an empty style is "plain again" rather than a no-op.
    assert_eq!(
        app.set_char_style(from, to, &grind_text::CharStyle::default())
            .expect("clears"),
        1
    );
    assert!(app.char_style(from, to).expect("reads").is_plain());
}

/// One `Action::Batch` across however many blocks it touched, so formatting a section is one
/// Ctrl+Z — the property that makes a toolbar usable and a shell unable to get wrong.
#[test]
fn formatting_across_blocks_is_one_undo_step() {
    let app = app(&["first", "second", "third"]);
    let changed = app
        .set_char_style(caret(&app, "p1+2"), caret(&app, "p3+2"), &bold())
        .expect("styles");
    assert_eq!(changed, 3, "every block the span touched");

    assert!(app.undo(), "one step takes all three back");
    for address in ["p1+2", "p2+2", "p3+2"] {
        let at = caret(&app, address);
        assert!(
            app.char_style(at, at).expect("reads").is_plain(),
            "{address}"
        );
    }
    assert_eq!(undo_all(&app), 3, "and the three inserts that built it");
}

/// A caret is an empty span, and what it reports is what the *next keystroke* will look like —
/// the run to its left. Anything else and a toolbar would show one thing while typing produced
/// another.
#[test]
fn a_caret_reports_the_formatting_the_next_keystroke_will_take() {
    let app = app(&["one two"]);
    app.set_char_style(caret(&app, "p1+4"), caret(&app, "p1+7"), &bold())
        .expect("styles");

    let at = |address: &str| {
        let c = caret(&app, address);
        app.char_style(c, c).expect("reads")
    };
    assert!(!at("p1+4").is_bold(), "at the front, the run to the left");
    assert!(at("p1+5").is_bold(), "inside it");
    assert!(at("p1+7").is_bold(), "at the very end, still the left run");

    app.insert_text(caret(&app, "p1+7"), "!").expect("types");
    assert!(
        at("p1+8").is_bold(),
        "so typing at the end of a bold word continues bold"
    );
}

/// The property the whole feature rests on: direct formatting is written as a generated
/// `style:style` and read back as the same properties, in both physical forms.
#[test]
fn direct_formatting_survives_a_save_and_a_load() {
    let app = app(&["one two three"]);
    let mut style = bold();
    style.font_family = Some("Georgia".to_owned());
    style.font_size = Some("14pt".to_owned());
    style.color = Some("#001f3f".to_owned());
    app.set_char_style(caret(&app, "p1+4"), caret(&app, "p1+7"), &style)
        .expect("styles");

    for form in [Form::Flat, Form::Package] {
        let bytes = app.save_bytes(form).expect("saves");
        let back = App::new();
        back.open_bytes("doc", &bytes).expect("opens");
        assert_eq!(text(&back), text(&app), "{form:?}");
        assert_eq!(
            back.char_style(caret(&back, "p1+4"), caret(&back, "p1+7"))
                .expect("reads"),
            style,
            "{form:?}"
        );
        assert!(
            back.char_style(caret(&back, "p1+0"), caret(&back, "p1+3"))
                .expect("reads")
                .is_plain(),
            "{form:?}: and the plain part stayed plain"
        );
    }
}

/// R6: a formatting edit whose style the file already declares splices like any other, so one
/// bold word is one line of `git diff` rather than a regenerated document.
#[test]
fn reusing_a_style_the_file_already_has_still_splices() {
    // Two paragraphs, the second already bold — so the file declares a bold text style.
    let app = app(&["one two", "three four"]);
    app.set_char_style(caret(&app, "p2+0"), caret(&app, "p2+5"), &bold())
        .expect("styles");
    let bytes = app.save_bytes(Form::Flat).expect("saves");

    let opened = App::new();
    opened.open_bytes("doc.fodt", &bytes).expect("opens");
    opened
        .set_char_style(caret(&opened, "p1+0"), caret(&opened, "p1+3"), &bold())
        .expect("styles");
    let after = opened.save_bytes(Form::Flat).expect("saves");

    let before = String::from_utf8(bytes).expect("utf-8");
    let after = String::from_utf8(after).expect("utf-8");
    let changed = before
        .lines()
        .zip(after.lines())
        .filter(|(a, b)| a != b)
        .count();
    assert_eq!(
        before.lines().count(),
        after.lines().count(),
        "no new lines"
    );
    assert_eq!(changed, 1, "one paragraph edited, one line different");
}

/// The bug a real `grind text image` run found: a document with no image never declared
/// `draw:`/`svg:`, and splicing patches one block element without ever touching the root tag
/// that would have to carry the declaration — so an image inserted into one of those has to
/// force a regenerate, or the spliced file comes back with an undeclared namespace prefix that
/// nothing, including this crate's own reader, can parse as the image it is.
#[test]
fn an_image_that_needs_a_namespace_the_file_never_declared_forces_a_regenerate() {
    let app = app(&["a tiny picture"]);
    let bytes = app.save_bytes(Form::Flat).expect("saves");
    assert!(
        !String::from_utf8_lossy(&bytes).contains("xmlns:draw"),
        "the fixture must not already declare it, or this proves nothing"
    );

    let opened = App::new();
    opened.open_bytes("doc.fodt", &bytes).expect("opens");
    opened
        .insert_image(
            caret(&opened, "p1+0"),
            "image/png".to_owned(),
            vec![1, 2, 3],
            None,
            None,
        )
        .expect("inserts");
    let after = opened.save_bytes(Form::Flat).expect("saves");
    let after = String::from_utf8(after).expect("utf-8");
    // Every prefix it now spells, and no other: an image with no size of its own carries no
    // `svg:` attribute, so `svg` is declared only if one appears.
    assert!(
        after.contains("xmlns:draw") && (!after.contains(" svg:") || after.contains("xmlns:svg")),
        "a regenerated document declares what it now uses: {after}"
    );

    // And the result is not just well-formed-looking but actually readable — the same image
    // comes back out.
    let reread = App::new();
    reread
        .open_bytes("doc.fodt", after.as_bytes())
        .expect("the regenerated document parses");
    assert_eq!(
        reread.input_text(0).expect("reads"),
        "\u{fffc}a tiny picture"
    );
}

// --- markdown-shaped typing (`doc/tui-shell.md`, `grind_text::markdown`) ----------------

/// Type a string one character at a time, the way a shell with a keyboard does — carrying the
/// `resume` the previous keystroke handed back.
fn type_markdown(app: &App, at: Caret, text: &str) -> Caret {
    let mut typed = grind_text::Typed {
        caret: at,
        resume: None,
    };
    for c in text.chars() {
        typed = app
            .type_markdown(typed.caret, &c.to_string(), typed.resume.as_ref())
            .expect("types");
    }
    typed.caret
}

#[test]
fn typing_markdown_formats_the_span_and_takes_the_markers_out() {
    for (source, want, set) in [
        ("**bold**", "bold", "weight"),
        ("*slant*", "slant", "style"),
        ("__under__", "under", "underline"),
        ("~~struck~~", "struck", "strike"),
        ("`code`", "code", "family"),
    ] {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "").expect("inserts");
        let end = type_markdown(
            &app,
            Caret {
                block: 0,
                offset: 0,
            },
            source,
        );

        let view = app.get_viewport(0..1);
        let block = view.get(0).expect("the block");
        assert_eq!(block.text, want, "{source}: the markers are gone");
        assert_eq!(end.offset, want.len(), "{source}: the caret after the span");
        let props = &block.runs.first().expect("a run").props;
        let on = match set {
            "weight" => props.font_weight.is_some(),
            "style" => props.font_style.is_some(),
            "underline" => props.underline.is_some(),
            "strike" => props.line_through.is_some(),
            _ => props.font_family.as_deref() == Some(grind_text::markdown::MONOSPACE),
        };
        assert!(on, "{source}: the span carries {set} — {props:?}");
    }
}

/// Quotes, dashes and dots as typed become their typographic forms, and one undo gives back
/// the characters typed.
#[test]
fn typing_sets_quotes_and_dashes_and_undo_gives_back_what_was_typed() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "").expect("inserts");
    let at = Caret {
        block: 0,
        offset: 0,
    };
    type_markdown(&app, at, "\"Pages 4--6...\" `a--b`");
    assert_eq!(
        app.input_text(0).unwrap(),
        "\u{201c}Pages 4\u{2013}6\u{2026}\u{201d} a--b"
    );

    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "").expect("inserts");
    let end = type_markdown(&app, at, "a--");
    assert_eq!(app.input_text(0).unwrap(), "a\u{2013}");
    assert_eq!(end.offset, 2);
    assert!(app.undo());
    assert_eq!(app.input_text(0).unwrap(), "a--", "the dashes as typed");
    assert!(app.undo());
    assert_eq!(app.input_text(0).unwrap(), "a-");
}

/// In a code paragraph, and in a run set in monospace, quotes are meant as typed.
#[test]
fn code_keeps_its_straight_quotes() {
    let at = Caret {
        block: 0,
        offset: 0,
    };
    let code = App::new();
    code.set_style(0..1, Some(grind_text::markdown::PREFORMATTED.into()))
        .expect("styles");
    type_markdown(&code, at, "\"x\"");
    assert_eq!(code.input_text(0).unwrap(), "\"x\"");

    let app = app(&["code"]);
    let monospace = grind_text::CharStyle {
        font_family: Some(grind_text::markdown::MONOSPACE.into()),
        ..grind_text::CharStyle::default()
    };
    app.set_char_style(at, caret(&app, "p1+4"), &monospace)
        .expect("styles");
    type_markdown(&app, caret(&app, "p1+2"), "\"");
    assert_eq!(app.input_text(0).unwrap(), "co\"de");
}

/// What the spelling crate chooses a language through, and attaches its dictionary by.
#[test]
fn spelling_reads_the_stated_language_and_the_first_words() {
    use grind_core::spell::{Lexicon, Spelled};
    struct Known;
    impl Lexicon for Known {
        fn knows(&self, word: &str) -> bool {
            word != "Fehller"
        }
        fn suggest(&self, _: &str) -> Vec<String> {
            Vec::new()
        }
        fn language(&self) -> &'static str {
            "de-DE"
        }
    }
    let app = App::new();
    app.open_bytes(
        "de.fodt",
        br#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:styles>
  <style:default-style style:family="paragraph">
   <style:text-properties fo:language="de" fo:country="DE"/>
  </style:default-style>
 </office:styles>
 <office:body><office:text><text:p>Ein Fehller hier.</text:p></office:text></office:body>
</office:document>"#,
    )
    .expect("opens");
    assert_eq!(Spelled::stated_language(&app).as_deref(), Some("de-DE"));
    assert_eq!(Spelled::sample(&app), ["Ein", "Fehller", "hier"]);
    assert_eq!(Spelled::spelling_language(&app), None);
    Spelled::set_lexicon(&app, Some(Arc::new(Known)));
    assert_eq!(Spelled::spelling_language(&app).as_deref(), Some("de-DE"));
    let wrong: Vec<String> = app.misspellings(0..1).into_iter().map(|w| w.word).collect();
    assert_eq!(wrong, ["Fehller"]);
}

/// The marks are the paragraph language's: German opens low.
#[test]
fn typed_quotes_follow_the_document_language() {
    let app = App::new();
    app.open_bytes(
        "de.fodt",
        br#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0"
  xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0"
  xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0"
  xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0"
  office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:styles>
  <style:default-style style:family="paragraph">
   <style:text-properties fo:language="de" fo:country="DE"/>
  </style:default-style>
 </office:styles>
 <office:body><office:text><text:p/></office:text></office:body>
</office:document>"#,
    )
    .expect("opens");
    type_markdown(
        &app,
        Caret {
            block: 0,
            offset: 0,
        },
        "\"Ja\", sagt's.",
    );
    assert_eq!(
        app.input_text(0).unwrap(),
        "\u{201e}Ja\u{201c}, sagt\u{2019}s."
    );
}

/// A second Enter after the last list item ends the list: the empty item becomes a paragraph, a
/// nested one first steps out a level, and the caret stays on it.
#[test]
fn enter_on_an_empty_list_item_leaves_the_list() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "").expect("inserts");
    let end = type_markdown(
        &app,
        Caret {
            block: 0,
            offset: 0,
        },
        "- one",
    );
    let next = app.enter(end).expect("enters");
    assert_eq!(
        next,
        Caret {
            block: 1,
            offset: 0
        }
    );
    let kind = |app: &App, i: usize| app.get_viewport(i..i + 1).get(i).unwrap().kind.clone();
    assert_eq!(kind(&app, 1), BlockKind::bullet(1));

    let blocks = app.block_count();
    assert_eq!(app.enter(next).expect("enters"), next, "the caret stays");
    assert_eq!(app.block_count(), blocks, "no block added");
    assert_eq!(kind(&app, 1), BlockKind::Paragraph);
    assert!(app.undo());
    assert_eq!(kind(&app, 1), BlockKind::bullet(1));

    app.set_kind(1, BlockKind::bullet(2)).expect("nests");
    app.enter(next).expect("enters");
    assert_eq!(kind(&app, 1), BlockKind::bullet(1));
}

/// **One action, one undo step.** A shell doing this as "erase, erase, restyle" would need
/// three presses, and the third would be the one that surprised somebody.
#[test]
fn a_completed_notation_undoes_in_one_step() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "").expect("inserts");
    // One call, one action — which is what a shell typing a whole line does.
    app.type_markdown(
        Caret {
            block: 0,
            offset: 0,
        },
        "say **this** now",
        None,
    )
    .expect("types");
    assert_eq!(app.input_text(0).unwrap(), "say this now");
    assert!(app.undo());
    assert_eq!(
        app.input_text(0).unwrap(),
        "",
        "the whole line came back out"
    );
}

/// The bug a shell would have without `resume`: text after the closing marker joins the run
/// that was just formatted.
#[test]
fn typing_after_a_closing_marker_is_not_emphasised() {
    for source in [
        "**b** tail",
        "*i* tail",
        "__u__ tail",
        "~~s~~ tail",
        "`c` tail",
    ] {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "").expect("inserts");
        type_markdown(
            &app,
            Caret {
                block: 0,
                offset: 0,
            },
            source,
        );
        let view = app.get_viewport(0..1);
        let last = view.get(0).unwrap().runs.last().expect("a run").clone();
        assert!(
            last.props.is_plain(),
            "{source}: the tail is plain — {last:?}"
        );
        assert!(last.text.ends_with("tail"), "{source}: {:?}", last.text);
    }
}

#[test]
fn a_block_prefix_sets_the_kind_and_a_fence_the_style() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "title")
        .expect("inserts");
    let end = type_markdown(
        &app,
        Caret {
            block: 0,
            offset: 0,
        },
        "## ",
    );
    let view = app.get_viewport(0..1);
    assert_eq!(view.get(0).unwrap().kind, BlockKind::Heading { level: 2 });
    assert_eq!(view.get(0).unwrap().text, "title", "the prefix is gone");
    assert_eq!(end.offset, 0, "the caret where the prefix was");

    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "").expect("inserts");
    type_markdown(
        &app,
        Caret {
            block: 0,
            offset: 0,
        },
        "```",
    );
    assert_eq!(
        app.get_viewport(0..1).get(0).unwrap().style.as_deref(),
        Some(grind_text::markdown::PREFORMATTED)
    );
    // And a second fence ends it.
    type_markdown(
        &app,
        Caret {
            block: 0,
            offset: 0,
        },
        "```",
    );
    assert_eq!(app.get_viewport(0..1).get(0).unwrap().style, None);
}

/// A code block continues over Enter — `split_block` already carries a named style to the
/// second block, so nothing in a shell has to.
#[test]
fn a_split_carries_the_preformatted_style_so_a_fence_continues() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "one").expect("inserts");
    app.set_style(0..1, Some(grind_text::markdown::PREFORMATTED.to_owned()))
        .expect("styles");
    app.split_block(Caret {
        block: 0,
        offset: 3,
    })
    .expect("splits");
    assert_eq!(
        app.get_viewport(1..2).get(1).unwrap().style.as_deref(),
        Some(grind_text::markdown::PREFORMATTED)
    );
}

/// The rules that keep prose out of it, through the whole edit rather than only in the
/// notation.
#[test]
fn ordinary_prose_types_as_itself() {
    for source in ["2*3*4", "snake_case_name", "a**b**"] {
        let app = App::new();
        app.insert(0, BlockKind::Paragraph, "").expect("inserts");
        type_markdown(
            &app,
            Caret {
                block: 0,
                offset: 0,
            },
            source,
        );
        assert_eq!(app.input_text(0).unwrap(), source, "{source}");
        assert!(!app.get_viewport(0..1).get(0).unwrap().styled, "{source}");
    }
}

/// The third physical form, through the same door as the other two. Loop F holds the property
/// (`text/tests/loop_f.rs`, over the corpus); this checks that `App` reaches it at all.
#[test]
fn a_document_saves_as_a_projection_and_opens_again() {
    let app = App::new();
    app.insert(0, BlockKind::Paragraph, "Hello")
        .expect("inserts");
    let bytes = app.save_bytes(Form::Projection).expect("writes");
    let text = String::from_utf8(bytes.clone()).expect("a projection is text");
    assert!(text.starts_with("grind text\n"), "{text}");

    assert_eq!(app.project().text(), text);
    assert!(
        app.source_anchors().is_empty(),
        "not read from a projection"
    );

    let reopened = App::new();
    reopened.open_bytes("x.grind", &bytes).expect("opens");
    assert_eq!(reopened.input_text(0).unwrap(), "Hello");
    assert_ne!(reopened.source_anchors(), []);
}

// --- an input method's composition ------------------------------------------------------------

/// A composition is in the document as the same text typed would be — same lines, same
/// offsets — but is no edit: nothing on the undo stack, nothing saved, and the next change, the
/// commit's typing, starts from the document without it.
#[test]
fn a_composition_shows_as_typing_would_and_is_no_edit() {
    let app = app(&["the cat sat on the mat"]);
    let saved = app.save_bytes(Form::Flat).expect("writes");
    let at = caret(&app, "p1+4");
    app.compose(at, "bi", None).expect("composes");
    app.compose(at, "big ", None)
        .expect("composes again, in place of the first");
    assert_eq!(text(&app), "the big cat sat on the mat", "shown");
    let composing = app.layout_block(0, 10.0, &M).expect("lays out");
    assert_eq!(
        app.save_bytes(Form::Flat).expect("writes"),
        saved,
        "not saved"
    );
    assert!(!app.can_redo());

    app.insert_text(at, "big ").expect("the commit types");
    assert_eq!(text(&app), "the big cat sat on the mat", "once");
    assert_eq!(app.layout_block(0, 10.0, &M).expect("lays out"), composing);
    assert!(app.undo());
    assert_eq!(text(&app), "the cat sat on the mat", "one step, the typing");

    app.compose(at, "x", None).expect("composes");
    app.compose(at, "", None).expect("ends");
    assert_eq!(text(&app), "the cat sat on the mat", "an empty one ends it");
}

/// A change that fails leaves a composition where it was.
#[test]
fn a_failed_edit_keeps_the_composition() {
    let app = app(&["one"]);
    app.compose(caret(&app, "p1+3"), "two", None)
        .expect("composes");
    let nowhere = grind_text::Caret {
        block: 9,
        offset: 0,
    };
    assert!(app.insert_text(nowhere, "x").is_err());
    assert_eq!(text(&app), "onetwo");
    assert!(app.compose(nowhere, "x", None).is_err());
    assert_eq!(text(&app), "onetwo");
}

/// Composed at the end of a bold word, it is bold — and `resume` overrides that, the way the
/// next typed character after a closed `**span**` would.
#[test]
fn a_composition_takes_the_formatting_the_next_character_would() {
    let app = app(&["plain bold"]);
    let bold = grind_text::CharStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    app.set_char_style(caret(&app, "p1+6"), caret(&app, "p1+10"), &bold)
        .expect("bolds");
    let end = caret(&app, "p1+10");
    let weight = |app: &App| {
        app.get_viewport(0..1)
            .get(0)
            .expect("a block")
            .runs
            .last()
            .and_then(|run| run.props.font_weight.clone())
    };
    app.compose(end, "é", None).expect("composes");
    assert_eq!(weight(&app).as_deref(), Some("bold"));
    app.compose(end, "é", Some(&grind_text::CharStyle::default()))
        .expect("composes");
    assert_eq!(weight(&app), None, "resumed plain");
}

// --- hyperlinks (`App::set_link`, `link`, `link_at`) --------------------------------------

/// The runs of block 0 as `(text, href)` pairs.
fn links(app: &App) -> Vec<(String, Option<String>)> {
    app.get_viewport(0..1)
        .get(0)
        .expect("the block")
        .runs
        .iter()
        .map(|run| (run.text.clone(), run.href.clone()))
        .collect()
}

fn at(offset: usize) -> Caret {
    Caret { block: 0, offset }
}

#[test]
fn a_span_is_linked_and_unlinked_in_one_step_each() {
    let app = app(&["read the spec today"]);
    let before = undo_all_depth(&app);
    assert_eq!(
        app.set_link(at(9), at(13), Some("https://x.org")).unwrap(),
        1
    );
    assert_eq!(
        links(&app),
        [
            ("read the ".to_owned(), None),
            ("spec".to_owned(), Some("https://x.org".to_owned())),
            (" today".to_owned(), None),
        ]
    );
    assert_eq!(
        app.link(at(9), at(13)).unwrap().as_deref(),
        Some("https://x.org")
    );
    assert_eq!(
        app.link(at(5), at(13)).unwrap(),
        None,
        "half linked is not linked"
    );
    assert_eq!(
        app.link(at(9), at(15)).unwrap(),
        None,
        "nor linked then not"
    );
    assert_eq!(
        app.link(at(13), at(13)).unwrap().as_deref(),
        Some("https://x.org"),
        "a caret at a link's end is on it"
    );

    // A bare caret anywhere on it — its first letter, its last, or just past it — finds the
    // whole link, which is what "edit this link" needs.
    for offset in [9, 11, 13] {
        let link = app.link_at(at(offset)).unwrap().expect("on the link");
        assert_eq!(
            (link.from, link.to),
            (at(9), at(13)),
            "from offset {offset}"
        );
        assert_eq!(link.href, "https://x.org");
    }
    assert_eq!(app.link_at(at(4)).unwrap(), None);

    assert_eq!(app.set_link(at(9), at(13), None).unwrap(), 1);
    assert_eq!(links(&app), [("read the spec today".to_owned(), None)]);
    assert_eq!(
        app.set_link(at(9), at(13), None).unwrap(),
        0,
        "nothing to unlink"
    );
    let depth = undo_all_depth(&app);
    assert_eq!(
        app.set_char_style(at(14), at(14), &grind_text::CharStyle::default())
            .unwrap(),
        0
    );
    assert_eq!(app.set_style(0..1, None).unwrap(), 0);
    assert_eq!(
        undo_all_depth(&app),
        depth,
        "nothing changed, no step to undo"
    );
    assert!(app.undo() && app.undo());
    assert_eq!(undo_all_depth(&app), before, "two edits, two undo steps");
    assert!(
        app.set_link(at(0), at(4), Some("  ")).is_err(),
        "an empty target"
    );
}

/// One command links a selection, edits the link a bare caret is on, or with neither puts the
/// target in as its own linked text.
#[test]
fn linking_here_takes_the_selection_the_link_or_inserts_the_target() {
    let app = app(&["read the spec"]);
    assert_eq!(app.link_span(at(2), at(2)).unwrap(), None);
    assert_eq!(
        app.link_here(at(9), at(13), "https://x.org").unwrap(),
        at(13)
    );
    assert_eq!(
        app.link_span(at(11), at(11)).unwrap(),
        Some((at(9), at(13)))
    );
    app.link_here(at(11), at(11), "https://y.org").unwrap();
    assert_eq!(
        app.link(at(9), at(13)).unwrap().as_deref(),
        Some("https://y.org")
    );
    assert_eq!(app.link_here(at(0), at(0), "#top").unwrap(), at(4));
    assert_eq!(links(&app)[0], ("#top".to_owned(), Some("#top".to_owned())));
    assert!(app.link_here(at(0), at(0), " ").is_err(), "an empty target");
}

/// Typing just after a link, or just before it, is not more link — every word processor's
/// rule. Typing *inside* one still is.
#[test]
fn typed_text_joins_a_link_only_from_inside_it() {
    let app = app(&["a link here"]);
    app.set_link(at(2), at(6), Some("https://x")).unwrap();
    app.insert_text(at(6), "!").unwrap();
    app.insert_text(at(2), "<").unwrap();
    app.insert_text(at(5), "-").unwrap();
    assert_eq!(
        links(&app),
        [
            ("a <".to_owned(), None),
            ("li-nk".to_owned(), Some("https://x".to_owned())),
            ("! here".to_owned(), None),
        ]
    );
}

/// The formatting a link's label wears is its own: `[a **bold** word](url)` is one link
/// across three runs, and linking never touches formatting.
#[test]
fn a_link_spans_runs_of_different_formatting() {
    let app = app(&["one two three"]);
    let mut bold = grind_text::CharStyle::default();
    bold.set_bold(true);
    app.set_char_style(at(4), at(7), &bold).unwrap();
    app.set_link(at(0), at(13), Some("#top")).unwrap();
    let link = app.link_at(at(5)).unwrap().expect("a link");
    assert_eq!((link.from, link.to), (at(0), at(13)));
    assert_eq!(app.link(at(0), at(13)).unwrap().as_deref(), Some("#top"));
    let view = app.get_viewport(0..1);
    let runs = &view.get(0).unwrap().runs;
    assert_eq!(runs.len(), 3, "the bold run is still its own");
    assert!(runs[1].props.font_weight.is_some());
}

#[test]
fn typing_a_markdown_link_links_the_label_and_ends_there() {
    let app = App::new();
    let caret = type_markdown(&app, at(0), "see [the **spec**](https://x.org/a_b)");
    assert_eq!(caret, at(12), "at the label's end");
    let caret = type_markdown(&app, caret, " now");
    assert_eq!(text(&app), "see the spec now");
    assert_eq!(caret, at(16));
    let link = app.link_at(at(6)).unwrap().expect("linked");
    assert_eq!((link.from, link.to), (at(4), at(12)));
    assert_eq!(link.href, "https://x.org/a_b");
    assert_eq!(app.link_at(at(14)).unwrap(), None, "what follows is plain");

    // One keystroke, one undo step: past the four of " now", the `)` that completed the link
    // goes, and every marker it took comes back with it.
    for _ in 0..4 {
        assert!(app.undo());
    }
    assert_eq!(text(&app), "see the spec");
    assert!(app.undo());
    assert_eq!(
        text(&app),
        "see [the spec](https://x.org/a_b",
        "the `)` with it"
    );
}

/// The link survives a save in both forms, and the Markdown export spells it.
#[test]
fn a_link_is_written_and_read_back() {
    let app = app(&["read the spec"]);
    app.set_link(at(9), at(13), Some("https://x.org")).unwrap();
    for form in [Form::Flat, Form::Package] {
        let bytes = app.save_bytes(form).unwrap();
        let back = App::new();
        back.open_bytes("x", &bytes).unwrap();
        assert_eq!(
            back.link_at(at(10)).unwrap().map(|l| l.href).as_deref(),
            Some("https://x.org"),
            "{form:?}"
        );
    }
    assert_eq!(
        app.export_markdown(0..1, &grind_text::commonmark::Pictures::Inline)
            .unwrap()
            .markdown
            .trim(),
        "read the [spec](https://x.org)"
    );
}

/// How many undo steps a document has, without losing them.
fn undo_all_depth(app: &App) -> usize {
    let mut steps = 0;
    while app.undo() {
        steps += 1;
    }
    for _ in 0..steps {
        app.redo();
    }
    steps
}

/// Every master page is read with the page layout it names, so a paragraph that opens a page on
/// a master of its own — a letter in a series — is set on *that* page's margins, header and
/// footer, not the body's (`Document::masters`).
#[test]
fn every_master_page_keeps_its_own_page_layout() {
    let template = r#"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:automatic-styles>
  <style:page-layout style:name="One"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1cm" fo:margin-bottom="1cm" fo:margin-left="2.5cm" fo:margin-right="2cm"/></style:page-layout>
  <style:page-layout style:name="Rest"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1.5cm" fo:margin-bottom="1cm" fo:margin-left="2.5cm" fo:margin-right="2cm"/></style:page-layout>
 </office:automatic-styles>
 <office:master-styles>
  <style:master-page style:name="First" style:page-layout-name="One" style:next-style-name="Standard"><style:header><text:p>Letterhead</text:p></style:header></style:master-page>
  <style:master-page style:name="Standard" style:page-layout-name="Rest"/>
 </office:master-styles>
 <office:body><office:text><text:p>x</text:p></office:text></office:body>
</office:document>"#;
    let app = grind_text::App::new();
    app.open_bytes("t.fodt", template.as_bytes())
        .expect("opens");
    let first = app.master("First").expect("the first master");
    assert_eq!(first.geometry.expect("a layout").top, 10.0);
    assert_eq!(first.next.as_deref(), Some("Standard"));
    assert!(first.header.is_some());
    let standard = app.master("Standard").expect("the body's master");
    assert_eq!(standard.geometry.expect("a layout").top, 15.0);
    assert_eq!(app.rest_master().as_deref(), Some("Standard"));
}

/// A `draw:line` in a master page's header — a DIN 5008 letter's fold and punch marks — is read
/// with the paragraph it is anchored in: its stroke from its graphic style, its ends in
/// millimetres, and the box they count from, the paragraph when the style names none.
#[test]
fn a_line_in_a_header_is_read_with_its_paragraph() {
    let template = r##"<?xml version="1.0" encoding="UTF-8"?>
<office:document xmlns:office="urn:oasis:names:tc:opendocument:xmlns:office:1.0" xmlns:style="urn:oasis:names:tc:opendocument:xmlns:style:1.0" xmlns:text="urn:oasis:names:tc:opendocument:xmlns:text:1.0" xmlns:fo="urn:oasis:names:tc:opendocument:xmlns:xsl-fo-compatible:1.0" xmlns:draw="urn:oasis:names:tc:opendocument:xmlns:drawing:1.0" xmlns:svg="urn:oasis:names:tc:opendocument:xmlns:svg-compatible:1.0" office:version="1.4" office:mimetype="application/vnd.oasis.opendocument.text">
 <office:automatic-styles>
  <style:style style:name="Mark" style:family="graphic"><style:graphic-properties svg:stroke-width="0.1cm" svg:stroke-color="#ff0000"/></style:style>
  <style:page-layout style:name="One"><style:page-layout-properties fo:page-width="21cm" fo:page-height="29.7cm" fo:margin-top="1cm" fo:margin-bottom="1cm" fo:margin-left="2cm" fo:margin-right="2cm"/></style:page-layout>
 </office:automatic-styles>
 <office:master-styles>
  <style:master-page style:name="Standard" style:page-layout-name="One"><style:header><text:p>Head<draw:line draw:style-name="Mark" text:anchor-type="page" svg:x1="0.4cm" svg:y1="10.5cm" svg:x2="0.9cm" svg:y2="10.5cm"/></text:p></style:header></style:master-page>
 </office:master-styles>
 <office:body><office:text><text:p>x</text:p></office:text></office:body>
</office:document>"##;
    let app = grind_text::App::new();
    app.open_bytes("t.fodt", template.as_bytes())
        .expect("opens");
    let header = app.master("Standard").expect("a master").header;
    let lines = &header.expect("a header").paragraphs[0].lines;
    assert_eq!(lines.len(), 1, "{lines:?}");
    assert_eq!(
        lines[0].rel,
        ("paragraph".to_owned(), "paragraph".to_owned())
    );
    assert_eq!(lines[0].from, (4.0, 105.0));
    assert_eq!(lines[0].to, (9.0, 105.0));
    assert_eq!(lines[0].width, 1.0);
    assert_eq!(lines[0].color, "#ff0000");
}

#[test]
fn a_read_only_document_refuses_every_edit_until_another_is_opened() {
    let bytes = app(&["Read me."]).save_bytes(Form::Flat).unwrap();
    let app = App::new();
    app.open_read_only("guide.fodt", &bytes).unwrap();
    assert!(app.is_read_only());
    let revision = app.revision();
    let start = Caret {
        block: 0,
        offset: 0,
    };
    assert!(matches!(
        app.insert_text(start, "x"),
        Err(grind_text::Error::ReadOnly)
    ));
    assert!(matches!(
        app.compose(start, "x", None),
        Err(grind_text::Error::ReadOnly)
    ));
    assert!(app.insert(1, BlockKind::Paragraph, "x").is_err());
    assert!(!app.undo());
    assert_eq!(app.revision(), revision);
    assert_eq!(text(&app), "Read me.");
    // A copy can still be saved, and opening another document ends it.
    assert!(app.save_bytes(Form::Flat).is_ok());
    app.open_bytes("other.fodt", &bytes).unwrap();
    assert!(!app.is_read_only());
    app.insert_text(start, "x").unwrap();
}

/// A document read into an `App` of its own, on a worker thread say, is held as one opened here:
/// its history gone, its revision with it, and whoever watches told once.
#[test]
fn a_document_opened_elsewhere_is_taken_over() {
    struct Count(std::sync::atomic::AtomicUsize);
    impl grind_core::Observer for Count {
        fn changed(&self) {
            self.0.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        }
    }
    let window = app(&["The old one."]);
    let told = std::sync::Arc::new(Count(0.into()));
    window.set_observer(told.clone());
    let opened = app(&["The new one."]);
    let revision = opened.revision();
    window.take_over(opened).unwrap();
    assert_eq!(text(&window), "The new one.");
    assert_eq!(window.revision(), revision);
    assert!(!window.can_undo() && !window.can_redo());
    assert_eq!(told.0.load(std::sync::atomic::Ordering::Relaxed), 1);

    let guide = App::new();
    let bytes = window.save_bytes(Form::Flat).unwrap();
    guide.open_read_only("guide.fodt", &bytes).unwrap();
    window.take_over(guide).unwrap();
    assert!(window.is_read_only());
    window.take_over(app(&["Mine."])).unwrap();
    assert!(!window.is_read_only());
}

/// A window's properties edit: read back at once, written by every save in either form, undone
/// in one step.
#[test]
fn properties_set_in_the_window_are_saved_and_undo() {
    let app = app(&["Hello."]);
    let changes = grind_core::odf::MetaChanges {
        title: Some("Letter".into()),
        author: Some("Ada".into()),
        ..Default::default()
    };
    app.set_meta(&changes).unwrap();
    assert_eq!(app.meta().title.as_deref(), Some("Letter"));
    for form in [Form::Flat, Form::Package] {
        let saved = grind_core::odf::Meta::read(&app.save_bytes(form).unwrap()).unwrap();
        assert_eq!(saved.title.as_deref(), Some("Letter"), "{form:?}");
        assert_eq!(saved.author(), Some("Ada"), "{form:?}");
    }
    let projected = app.save_bytes(Form::Projection).unwrap();
    assert!(
        projected.starts_with(b"grind text\n"),
        "a projection carries no ODF metadata"
    );
    let reopened = App::new();
    reopened
        .open_bytes("letter.odt", &app.save_bytes(Form::Package).unwrap())
        .unwrap();
    assert_eq!(reopened.meta().title.as_deref(), Some("Letter"));
    assert_eq!(text(&reopened), text(&app));

    assert!(app.undo());
    assert_eq!(app.meta().title, None);
    let saved = grind_core::odf::Meta::read(&app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(saved.title, None);
    assert!(app.redo());
    assert_eq!(app.meta().author(), Some("Ada"));
    app.set_anonymous(true);
    let saved = grind_core::odf::Meta::read(&app.save_bytes(Form::Flat).unwrap()).unwrap();
    assert_eq!(saved.author(), None, "saved with no name");
}

#[test]
fn an_edit_moves_the_revision_and_says_which_block_it_changed() {
    let app = app(&["one", "two", "three"]);
    let before = app.revision();
    app.set_text(1, "changed").unwrap();
    assert_ne!(app.revision(), before);
    let changed = app.changed_since(before).expect("recent enough to follow");
    assert_eq!((changed.blocks, changed.before), (1..2, 1));
}

#[test]
fn a_document_compared_with_an_earlier_one_says_what_changed() {
    let earlier = app(&["one", "two"]);
    let later = app(&["one", "two", "three"]);
    assert!(!later.diff(&earlier).is_empty());
    assert!(later.diff(&later).is_empty());
}

/// An undo or a redo names the blocks it wrote, so a shell can light them up; a removed block has
/// nothing left to show, and any other edit clears it.
#[test]
fn undo_and_redo_say_where_they_landed() {
    let app = app(&["one", "two", "three"]);
    app.set_text(1, "TWO").unwrap();
    assert_eq!(app.touched(), None, "an edit is not an undo");

    assert!(app.undo());
    assert_eq!(app.touched(), Some(1..2));
    assert!(app.redo());
    assert_eq!(app.touched(), Some(1..2));

    app.insert(3, BlockKind::Paragraph, "four").unwrap();
    assert_eq!(app.touched(), None);
    assert!(app.undo());
    assert_eq!(app.touched(), None, "the undone paragraph is gone");
    assert!(app.redo());
    assert_eq!(app.touched(), Some(3..4));

    // An empty paragraph that comes back is lit with the one before it.
    app.insert(4, BlockKind::Paragraph, "").unwrap();
    let at = |block, offset| Caret { block, offset };
    app.erase(at(3, 4), at(4, 0)).unwrap();
    assert!(app.undo());
    assert_eq!(app.touched(), Some(3..5));
}

/// The history names its next step as a menu says it after *Undo* or *Redo*.
#[test]
fn undo_and_redo_name_their_next_step() {
    let app = app(&["one", "two"]);
    app.set_text(1, "TWO").unwrap();
    assert_eq!(app.undo_name(), Some("Typing"));

    let bold = grind_text::CharStyle {
        font_weight: Some("bold".into()),
        ..Default::default()
    };
    let at = |offset| Caret { block: 0, offset };
    app.set_char_style(at(0), at(3), &bold).unwrap();
    assert_eq!(app.undo_name(), Some("Formatting"));

    app.delete(1..2).unwrap();
    assert_eq!(app.undo_name(), Some("Delete Paragraph"));
    assert!(app.undo());
    assert_eq!(app.redo_name(), Some("Delete Paragraph"));
    assert_eq!(app.undo_name(), Some("Formatting"));
}

/// A document is written to a file, in the form its name says, and remembers the form it was
/// read in.
#[test]
fn a_document_is_written_where_it_is_told_and_knows_its_form() {
    let dir = std::env::temp_dir().join(format!("grind-text-write-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("written.fodt");
    let doc =
        grind_text::read_bytes("x.fodt", &app(&["hello"]).save_bytes(Form::Flat).unwrap()).unwrap();
    grind_text::write_file(&doc, &path, Form::Package).unwrap();
    let back = App::new();
    back.open_bytes("written.fodt", &std::fs::read(&path).unwrap())
        .unwrap();
    assert_eq!(text(&back), "hello");
    assert_eq!(back.source_form(), Some(Form::Flat), "the name said flat");
    assert_eq!(App::new().source_form(), None);
    std::fs::remove_dir_all(&dir).ok();
}

/// A move whose range runs past the end is refused, whatever its destination.
#[test]
fn a_move_past_the_end_is_refused() {
    let app = App::new();
    let refused = app.move_blocks(0..5, 0).unwrap_err();
    assert!(refused.to_string().contains("past the end"), "{refused}");
}

/// A file that ends in the middle opens with its beginning and says so, wherever the cut is, and
/// what is saved over it is whole again.
#[test]
fn a_file_cut_short_opens_says_so_and_saves_whole() {
    let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/numbered-list.fodt");
    let bytes = std::fs::read(path).unwrap();
    let app = App::new();
    app.open_bytes("whole.fodt", &bytes).unwrap();
    assert!(!app.is_cut_short());

    let find = |what: &[u8], from| {
        let at = bytes[from..].windows(what.len()).position(|w| w == what);
        from + at.unwrap()
    };
    let body = find(b"</text:p>", find(b"<office:text", 0));
    let end = bytes.trim_ascii_end().len();
    for cut in (body..end).step_by(end.div_ceil(200)).chain([end - 1]) {
        app.open_bytes("cut.fodt", &bytes[..cut])
            .unwrap_or_else(|e| panic!("cut at {cut}: {e}"));
        assert!(app.is_cut_short(), "cut at {cut}");
        app.set_text(0, "typed").unwrap();
        let saved = app.save_bytes(grind_text::Form::Flat).unwrap();
        app.open_bytes("saved.fodt", &saved).unwrap();
        assert!(!app.is_cut_short(), "cut at {cut}");
        assert_eq!(app.get_viewport(0..1).iter().next().unwrap().text, "typed");
    }
}
